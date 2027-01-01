use super::*;

fn fixture() -> (tempfile::TempDir, HostState) {
    crate::clipboard::force_headless(true);
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .join(".tmp");
    std::fs::create_dir_all(&base).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("macos-text-actions-")
        .tempdir_in(base)
        .unwrap();
    let host =
        HostState::open_isolated_visual(AppPaths::from_data_root(dir.path().to_owned()), 29065)
            .unwrap();
    host.set_window_runtime_ready(true);
    host.set_clipboard_web_view_ready(true);
    {
        let mut inner = host.inner.lock();
        inner.host_hwnd = 100;
        inner.window_visible = true;
        inner.ui.clipboard_route = "/clipboard".into();
    }
    (dir, host)
}

fn run(action: &Value, input: &str) -> Result<String, String> {
    Rule::parse(action)?.apply(input)
}

#[test]
fn macos_text_action_builtin_catalog_is_local_and_read_only() {
    let (_dir, host) = fixture();
    let list = host.macos_text_action_list();
    assert_eq!(list["types"].as_array().unwrap().len(), 5);
    assert!(list["types"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["id"] == "ZExpression"));
    let options = list["regexOptions"].as_array().unwrap();
    assert_eq!(options.len(), 6);
    assert!(options.iter().all(|option| option["id"] != "Compiled"));
    assert!(options.iter().any(|option| option["id"] == "IgnorePatternWhitespace"
        && option["label"] == tr("忽略模式空白和注释", "Ignore pattern whitespace and comments")));
    assert!(options.iter().any(|option| option["id"] == "ExplicitCapture"
        && option["label"] == tr("只捕获命名组", "Capture named groups only")));
    assert!(options.iter().any(|option| option["id"] == "RightToLeft"
        && option["label"] == tr("从右向左", "Right to left")));
    for (idx, (input, expected)) in [
        ("a\n\n \nb", "a\n \nb"),
        ("a\n\n \nb", "a\nb"),
        ("  hello  ", "hello"),
        (r#"{"a":1}"#, "{\n  \"a\": 1\n}"),
        ("{ \"a\" : 1 }", r#"{"a":1}"#),
    ]
    .into_iter()
    .enumerate()
    {
        let row = &list["actions"][idx];
        assert_eq!(row["builtin"], true);
        assert_eq!(row["supported"], true);
        assert_eq!(row["data"]["Type"], list["internalTypes"][idx]["id"]);
        assert_eq!(row["group"], "内置");
        let sample = host
            .macos_text_action_sample(&json!({"action":row,"input":input}))
            .unwrap();
        assert_eq!(sample["output"], expected);
        assert!(host
            .macos_text_action_delete(&json!({"id":row["id"],"expectedRuleToken":row["ruleToken"]}))
            .is_err());
    }
    assert!(host.inner.lock().text_actions.is_empty());
    assert!(!host
        .inner
        .lock()
        .paths
        .configs
        .join("TextActionData.json")
        .exists());
}

#[test]
fn macos_text_action_manager_checks_tokens_and_preserves_unsupported_rules() {
    let (_dir, host) = fixture();
    let external = json!({"Type":"QuickerAction","Data":{"Id":"external"}});
    host.inner.lock().text_actions.push(external.clone());
    let list = host.macos_text_action_list();
    let row = &list["actions"][0];
    assert_eq!(row["supported"], false);
    assert!(host
        .macos_text_action_delete(&json!({"id":row["id"],"expectedRuleToken":row["ruleToken"]}))
        .is_err());
    let saved = host
        .macos_text_action_upsert(&json!({"id":null,"type":"Pair",
        "group":"sample","simulate":false,"data":{"Prefix":"<","Suffix":">"}}))
        .unwrap();
    let star = json!({"id":saved["id"],"expectedRuleToken":saved["ruleToken"],"common":true});
    assert_eq!(
        host.macos_text_action_set_common(&star).unwrap()["common"],
        true
    );
    let list = host.macos_text_action_list();
    assert_eq!(list["actions"][0]["id"], saved["id"]);
    assert_eq!(list["actions"][0]["group"], "sample");
    assert_eq!(list["actions"][0]["ruleToken"], saved["ruleToken"]);
    let mut edit = json!({"id":saved["id"],"type":"Send","data":{"Text":"new"}});
    assert!(host.macos_text_action_upsert(&edit).is_err());
    edit["expectedRuleToken"] = saved["ruleToken"].clone();
    let changed = host.macos_text_action_upsert(&edit).unwrap();
    assert_eq!(changed["id"], saved["id"]);
    assert_eq!(changed["data"]["Text"], "new");
    assert_eq!(changed["common"], true);
    assert!(host.macos_text_action_set_common(&star).is_err());
    assert!(host.macos_text_action_delete(&star).is_err());
    assert!(host.macos_text_action_upsert(&edit).is_err());
    host.macos_text_action_delete(
        &json!({"id":changed["id"],"expectedRuleToken":changed["ruleToken"]}),
    )
    .unwrap();
    assert_eq!(host.inner.lock().text_actions, vec![external]);
}

#[test]
fn macos_text_action_bounded_replacements_preserve_legacy_syntax() {
    let literal =
        json!({"Type":2,"Data":{"Pattern":"\\t","EscapePattern":true,"ReplaceMent":"\\n"}});
    assert_eq!(run(&literal, "a\tb").unwrap(), "a\nb");
    let regex = json!({"type":"SingleReplace","data":{"UseRegex":true,"Pattern":r"^(?<word>abc)([0-9]+)",
        "Options":3,"ReplaceMent": "$1:${word}:$&:$$"}});
    let text = "ABC123\nabc2";
    assert_eq!(run(&regex, text).unwrap(), "123:ABC:ABC123:$\n2:abc:abc2:$");
    let pair = json!({"Type":6,"Data":{"Trim":true,"MultiLines":true,"Prefix":"[","Suffix":"]"}});
    assert_eq!(run(&pair, " a\r\n\nb ").unwrap(), "[a]\r\n[b]");
    let fixed = json!({"Type":7,"Data":{"Text":"$={text}"}});
    assert_eq!(run(&fixed, "sensitive").unwrap(), "$={text}");
}

fn regex_rule(pattern: &str, replacement: &str, options: i64) -> Value {
    json!({"Type":2, "Data":{"ObjType":2,"UseRegex":true,"Options":options,
        "Pattern":pattern, "ReplaceMent":replacement}})
}

#[test]
fn macos_text_action_explicit_capture_matches_windows_with_and_without_rtl() {
    for (pattern, replacement, flags, input, expected) in [
        ("([A-Z]+)-(?<id>[0-9]+)", "$1:${id}:$2", 0, "ABC-123", "ABC:123:123"),
        ("([A-Z]+)-(?<id>[0-9]+)", "$1:${id}:$2", 4, "ABC-123", "123:123:$2"),
        ("(甲|乙)", "[$1:$&]", 4, "甲乙", "[$1:甲][$1:乙]"),
        ("((?<id>[0-9])([0-9]))", "[$1:${id}:$2]", 4 | 64, "🧭123终", "🧭1[2:2:$2]终"),
        ("^(abc)-(?<id>[0-9]+)$", "<${id}>", 1 | 2 | 4 | 16 | 64,
            "ABC-12\nAbc-7\nX", "<12>\n<7>\nX"),
    ] {
        let rule = regex_rule(pattern, replacement, flags);
        assert_eq!(run(&rule, input).unwrap(), expected, "{pattern}");
        assert_eq!(actions::apply(&rule, input).unwrap(), expected, "{pattern}");
    }
}

#[test]
fn macos_text_action_explicit_capture_keeps_bounded_engine_limits() {
    let named = (0..33).map(|n| format!("(?<g{n}>x)")).collect::<String>();
    for pattern in [named.as_str(), r"(?=x)", r"(?<g>x)\1", "(x{200}){200}"] {
        assert!(run(&regex_rule(pattern, "$1", 4), "x").is_err());
    }
    let unnamed = "(x)".repeat(33);
    assert_eq!(run(&regex_rule(&unnamed, "ok", 4), &"x".repeat(33)).unwrap(), "ok");
    assert!(run(&regex_rule("x", "$_", 4), &"x".repeat(600)).is_err());
    assert!(run(&regex_rule("x", "y", 4 | 256), "x").is_err());
}

#[test]
fn macos_text_action_explicit_capture_import_edit_rechecks_history_preview() {
    let (_dir, host) = fixture();
    let path = host.inner.lock().paths.configs.join("TextActionData.json");
    let legacy = regex_rule("(abc)-(?<id>[0-9]+)", "$1/${id}", 1 | 4);
    actions::save(&path, &[legacy]).unwrap();
    host.inner.lock().text_actions = crate::config_compat::load_actions(&path).unwrap();
    let list = host.macos_text_action_list();
    let row = &list["actions"][0];
    assert_eq!(row["supported"], true);
    let sample = host.macos_text_action_sample(&json!({"action":row,"input":"ABC-123"})).unwrap();
    assert_eq!(sample["output"], "123/123");
    let record = ClipRecord::new_text("ABC-123", "fixture");
    host.store().lock().insert_clip(&record, true).unwrap();
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    let preview = host.prepare_macos_text_action(
        &[record.id], false, "0", row["ruleToken"].as_str().unwrap(), 42, &ticket,
    ).unwrap();
    assert_eq!(preview.output(), "123/123");
    let mut token = row["ruleToken"].clone();
    for (flags, expected) in [(1, "ABC/123"), (1 | 4 | 64, "123/123")] {
        let mut data = row["data"].clone();
        data["Options"] = json!(flags);
        let edited = host.macos_text_action_upsert(&json!({
            "id":row["id"], "expectedRuleToken":token, "type":"SingleReplace", "data":data,
        })).unwrap();
        token = edited["ruleToken"].clone();
        let saved = crate::config_compat::load_actions(&path).unwrap();
        assert_eq!(saved[0]["Data"]["Options"], flags);
        assert_eq!(actions::apply(&saved[0], "ABC-123").unwrap(), expected);
        assert_eq!(run(&saved[0], "ABC-123").unwrap(), expected);
        assert!(preview.verify(&host).is_err());
    }
}

#[test]
fn macos_text_action_pattern_whitespace_matches_windows_and_preserves_literals() {
    for (pattern, replacement, flags, input, expected) in [
        ("A B", "X", 0, "A B AB", "X AB"),
        ("A B", "X", 8, "A B AB", "X AB"),
        ("A B", "X", 32, "A B AB", "A B X"),
        ("订单 -   # 固定前缀\n(?<id>[0-9]+)  # 订单号", "编号 ${id}", 32, "订单-123", "编号 123"),
        ("[ ] [#] [0-9]+", " # $&", 32 | 8, "甲 #12乙", "甲 #  #12乙"),
        ("(ab) # group\r\n - (?<id>[0-9]+)", "$1:${id}", 1 | 4 | 8 | 32, "AB-12", "12:12"),
        ("[0-9] [0-9] # pair", "<$&>", 8 | 32 | 64, "🧭123", "🧭1<23>"),
        ("^ a . b $ # line", "X", 1 | 2 | 16 | 32, "A\nb\nacB", "X\nX"),
    ] {
        let rule = regex_rule(pattern, replacement, flags);
        assert_eq!(run(&rule, input).unwrap(), expected, "{pattern}");
        assert_eq!(actions::apply(&rule, input).unwrap(), expected, "{pattern}");
    }
}

#[test]
fn macos_text_action_pattern_whitespace_legacy_flags_survive_editing() {
    let (_dir, host) = fixture();
    let path = host.inner.lock().paths.configs.join("TextActionData.json");
    let legacy = regex_rule("a # prefix\n b", "A # B", 1 | 8 | 32);
    actions::save(&path, &[legacy]).unwrap();
    host.inner.lock().text_actions = crate::config_compat::load_actions(&path).unwrap();
    let list = host.macos_text_action_list();
    let row = &list["actions"][0];
    assert_eq!(row["supported"], true);
    let sample = host.macos_text_action_sample(&json!({"action":row,"input":"Ab"})).unwrap();
    assert_eq!(sample["output"], "A # B");
    let mut token = row["ruleToken"].clone();
    for (flags, expected) in [(1 | 8, "Ab"), (1 | 8 | 32, "A # B")] {
        let mut data = row["data"].clone();
        data["Options"] = json!(flags);
        let edited = host.macos_text_action_upsert(&json!({
            "id": row["id"], "expectedRuleToken":token, "type":"SingleReplace", "data":data,
        })).unwrap();
        token = edited["ruleToken"].clone();
        let saved = crate::config_compat::load_actions(&path).unwrap();
        assert_eq!(saved[0]["Data"]["Options"], flags);
        assert_eq!(run(&saved[0], "Ab").unwrap(), expected);
        assert_eq!(actions::apply(&saved[0], "Ab").unwrap(), expected);
    }
}

#[test]
fn macos_text_action_pattern_whitespace_keeps_bounded_engine_limits() {
    let flags = 8 | 32;
    for pattern in [r"(?=x) x", r"(x) \1", "(x{200}) {200}"] {
        assert!(run(&regex_rule(pattern, "y", flags), "xx").is_err());
    }
    let long_comment = format!("x #{}", " ".repeat(510));
    assert!(run(&regex_rule(&long_comment, "y", flags), "x").is_err());
    assert!(run(&regex_rule("x", "$_", flags), &"x".repeat(600)).is_err());
    assert!(run(&regex_rule("x", "y", flags | 256), "x").is_err());
}

#[test]
fn macos_text_action_rtl_matches_windows_captures_anchors_and_unicode() {
    assert_eq!(run(&regex_rule("[0-9]{2}", "X", 0), "123").unwrap(), "X3");
    for (pattern, replacement, flags, input, expected) in [
        ("[0-9]{2}", "X", 64, "123", "1X"),
        ("aa|a", "<$&>", 64, "aaa", "<a><aa>"),
        ("(?<lead>[0-9])([0-9])", "[$1:${lead}:$&]", 64, "🧭123终", "🧭1[3:2:23]终"),
        ("[0-9]{2}", "<$`|$&|$'|$_>", 64, "A123Z", "A1<A1|23|Z|A123Z>Z"),
        ("^|$", "!", 64, "甲🧭乙", "!甲🧭乙!"),
        ("^abc$", "<$&>", 64 | 1 | 2, "ABC\nAbc\nX", "<ABC>\n<Abc>\nX"),
        (".{2}", "[$&]", 64 | 16, "a\n🧭", "a[\n🧭]"),
    ] {
        let rule = regex_rule(pattern, replacement, flags);
        assert_eq!(run(&rule, input).unwrap(), expected, "{pattern}");
        assert_eq!(actions::apply(&rule, input).unwrap(), expected, "{pattern}");
    }
}

#[test]
fn macos_text_action_rtl_rejects_unsupported_options_and_retains_work_limits() {
    for options in [-1, 64 | 512, 64 | 256, 64 | 1024, 64 | (1i64 << 40)] {
        assert!(run(&regex_rule("a", "b", options), "a").is_err());
    }
    for pattern in [r"(?=private)", r"(private)\1", "(x{200}){200}"] {
        let error = run(&regex_rule(pattern, "x", 64), "private").unwrap_err();
        assert!(!error.contains("private"));
    }
    assert!(run(&regex_rule(&"a".repeat(513), "x", 64), "a").is_err());
    assert!(run(&regex_rule("a", &"$".repeat(129), 64), "a").is_err());
    assert!(run(&regex_rule("a", "$_", 64), &"a".repeat(600)).is_err());
    let rule = regex_rule("a", "x", 64);
    let edge = "b".repeat(32 * 1024);
    assert_eq!(run(&rule, &edge).unwrap(), edge);
    assert!(run(&rule, &(edge + "b")).is_err());
    // The output would fit, but searching every suffix exceeds the scan budget.
    assert!(run(&rule, &"a".repeat(32 * 1024)).is_err());
}

#[test]
fn macos_text_action_rtl_legacy_rules_round_trip_and_recheck_preview() {
    let (_dir, host) = fixture();
    let path = host.inner.lock().paths.configs.join("TextActionData.json");
    let legacy = regex_rule("[0-9]{2}", "X", 64);
    let hidden = regex_rule("secret", "x", 64 | 256);
    actions::save(&path, &[hidden.clone(), legacy]).unwrap();
    host.inner.lock().text_actions = crate::config_compat::load_actions(&path).unwrap();
    let list = host.macos_text_action_list();
    let rows = list["actions"].as_array().unwrap();
    assert_eq!(rows[0]["supported"], false);
    let row = &rows[1];
    assert_eq!(row["supported"], true);
    assert_eq!(row["data"]["Options"], 64);
    let sample = host.macos_text_action_sample(&json!({"action":row,"input":"123"})).unwrap();
    assert_eq!(sample["output"], "1X");
    let save = |token: &Value, options| {
        host.macos_text_action_upsert(&json!({
            "id":row["id"],"expectedRuleToken":token,"type":"SingleReplace",
            "data":{"UseRegex":true,"Pattern":"[0-9]{2}","ReplaceMent":"[$&]","Options":options}
        }))
    };
    let saved = save(&row["ruleToken"], 65).unwrap();
    let reloaded = crate::config_compat::load_actions(&path).unwrap();
    assert_eq!(reloaded[0]["Data"], hidden["Data"]);
    assert_eq!(reloaded[1]["Data"]["Options"], 65);
    assert_eq!(actions::apply(&reloaded[1], "123").unwrap(), "1[23]");

    let clips = [ClipRecord::new_text("123", "test"), ClipRecord::new_text("456", "test")];
    host.store().lock().insert_clips(&clips).unwrap();
    let ids = [clips[1].id.clone(), clips[0].id.clone()];
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    let preview = host.prepare_macos_text_action(
        &ids, false, "1", saved["ruleToken"].as_str().unwrap(), 42, &ticket,
    ).unwrap();
    assert_eq!(preview.output(), "4[56]\n1[23]");
    assert_eq!(preview.paste_source(&host).unwrap().3, 42);
    save(&saved["ruleToken"], 1).unwrap();
    assert!(preview.verify(&host).is_err());
    assert!(preview.paste_source(&host).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_text_action_rtl_favorite_uses_only_the_accepted_private_board_version() {
    let (_dir, host) = fixture();
    let rule = regex_rule("[0-9]{2}", "X", 64);
    let token = ui::rule_token(&rule);
    host.inner.lock().text_actions.push(rule);
    let favorite = host.favor_add_text_items(&json!({"text":"甲123乙"})).unwrap();
    let ids = [favorite["createdIds"][0].as_str().unwrap().to_owned()];
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    for stale in [true, false] {
        let expected = ClipRecord::new_text("甲1X乙", "fixture");
        let (payload, version) = crate::clipboard_payload::private_search_record(&expected).unwrap();
        let accepted = if stale { version + (1_i64 << 32) } else { version };
        let preview = host.prepare_macos_text_action(&ids, true, "0", &token, accepted, &ticket).unwrap();
        assert_eq!(preview.output(), "甲1X乙");
        assert_eq!(preview.publish(&host, payload).is_ok(), !stale);
    }
}

fn expression(source: &str) -> Value {
    json!({"type":"ZExpression","data":{"ObjType":4,"Expresstion":source}})
}

#[test]
fn macos_text_action_expressions_match_windows_local_text_and_list_semantics() {
    for (source, input, expected) in [
        ("$={text}", "中文\n\nA", "中文\n\nA"),
        ("$= {list} ", "甲\r\n \r乙\n\n丙", "甲\r\n \r\n乙\r\n丙"),
        (
            "$$📌 {list}\n原文 {text}",
            "甲\n\n乙",
            "📌 甲\r\n乙\n原文 甲\n\n乙",
        ),
        ("$$[{text}] {text}", "{list}", "[{list}] {list}"),
        (r#"$={text}.Trim('"')"#, "\"\"中文\"\"", "中文"),
        (r#"$={text}.Trim(new char[] { '\"', });"#, "\"abc\"", "abc"),
        ("$=true", "ignored", "True"),
        ("$=-42", "ignored", "-42"),
        (r#"$="中文\nA""#, "ignored", "中文\nA"),
    ] {
        let rule = expression(source);
        assert_eq!(run(&rule, input).unwrap(), expected);
        assert_eq!(actions::apply(&rule, input).unwrap(), expected);
    }
}

#[test]
fn macos_text_action_expressions_reject_external_references_and_ambiguous_data() {
    let (_dir, host) = fixture();
    for source in [
        "private",
        "$={data}",
        "$={text}.ToUpper()",
        r#"$={text}.Trim('"').ToString()"#,
        "$={text}+1",
        "$={list}[0]",
        "$={[cliptext]}",
        "$$private {[cliptext]}",
        "$${{text}}",
        "$${private}",
        "$${text",
        "$=null",
        "$=[]",
        r#"$="a\u0000b""#,
        "$$a\0b",
    ] {
        let rule = expression(source);
        let sample = host
            .macos_text_action_sample(&json!({"action":rule, "input":"private"}))
            .unwrap();
        assert_eq!(sample["supported"], false);
        assert_eq!(sample["output"], "");
        let reason = sample["unsupportedReason"].as_str().unwrap();
        assert!(!reason.is_empty() && !reason.contains("private"));
        assert_eq!(host.macos_text_action_upsert(&rule).unwrap_err(), reason);
    }
    for rule in [
        json!({"Type":4,"Data":{"ObjType":7,"Expresstion":"$={text}"}}),
        json!({"Type":4,"Data":{"Expression":"$={text}","Expresstion":"$={list}"}}),
        json!({"Type":4,"Data":{"Expression":"$={text}"},"Simulate":true}),
        json!({"Type":4,"Data":{"Expresstion":4}}),
        json!({"Type":4,"Data":{}}),
    ] {
        assert!(run(&rule, "private").is_err());
    }
    assert!(host.inner.lock().text_actions.is_empty());
}

#[test]
fn macos_text_action_expressions_bound_input_template_and_expansion_bytes() {
    let template = expression(&format!("$${}", "中".repeat(1364)));
    assert_eq!(run(&template, "").unwrap().len(), 4092);
    assert_eq!(
        run(&expression(&format!("$${}", "中".repeat(1365))), "").unwrap_err(),
        local::too_large()
    );
    let repeat = expression("$${text}{text}");
    let half = "🧭".repeat(local::LIMIT / 8);
    assert_eq!(run(&repeat, &half).unwrap().len(), local::LIMIT);
    assert_eq!(run(&repeat, &(half + "x")).unwrap_err(), local::too_large());
    let list = expression(&format!("$${}", "{list}".repeat(682)));
    assert!(run(&list, &"\n".repeat(local::LIMIT)).unwrap().is_empty());
    assert_eq!(
        run(&list, &"x\n".repeat(local::LIMIT / 2)).unwrap_err(),
        local::too_large()
    );
    assert_eq!(
        run(&expression("$=1"), &"x".repeat(local::LIMIT + 1)).unwrap_err(),
        local::too_large()
    );
}

#[test]
fn macos_text_action_expressions_preserve_aliases_and_check_receipts_before_paste() {
    let (_dir, host) = fixture();
    let unsupported = json!({"Type":4,"Data":{"Expression":"$={[cliptext]}"}});
    let legacy = json!({"Type":4,"Data":{"Expression":"$$原文 {text}"}});
    host.inner.lock().text_actions = vec![unsupported.clone(), legacy.clone()];
    let list = host.macos_text_action_list();
    assert_eq!(list["actions"][0]["supported"], false);
    let row = &list["actions"][1];
    assert_eq!(row["data"]["Expresstion"], "$$原文 {text}");
    assert_eq!(row["ruleToken"], ui::rule_token(&legacy));
    assert_eq!(host.inner.lock().text_actions[1], legacy);
    let saved = host
        .macos_text_action_upsert(&json!({
            "id":"1", "expectedRuleToken":row["ruleToken"], "type":"ZExpression",
            "data":{"expresstion":"$$摘要 {list}"}
        }))
        .unwrap();
    assert_eq!(
        saved["data"],
        json!({"Expresstion":"$$摘要 {list}","ObjType":4})
    );
    let sample = host
        .macos_text_action_sample(&json!({"action":saved,"input":"甲\n\n乙"}))
        .unwrap();
    assert_eq!(sample["inputNeeded"], true);
    assert_eq!(sample["output"], "摘要 甲\r\n乙");
    let constant = host
        .macos_text_action_sample(&json!({"action":expression("$=42")}))
        .unwrap();
    assert_eq!(constant["inputNeeded"], false);
    assert_eq!(constant["output"], "42");
    let clip = ClipRecord::new_text("甲\n\n乙", "fixture");
    host.store().lock().insert_clip(&clip, true).unwrap();
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    let preview = host
        .prepare_macos_text_action(
            &[clip.id],
            false,
            "1",
            saved["ruleToken"].as_str().unwrap(),
            22,
            &ticket,
        )
        .unwrap();
    assert_eq!(preview.output(), "摘要 甲\r\n乙");
    assert_eq!(preview.paste_source(&host).unwrap().3, 22);
    host.macos_text_action_upsert(&json!({
        "id":"1", "expectedRuleToken":saved["ruleToken"],
        "type":"ZExpression", "data":{"Expresstion":"$={text}"}
    }))
    .unwrap();
    assert!(preview.verify(&host).is_err());
    assert!(preview.paste_source(&host).is_err());
    assert_eq!(host.inner.lock().text_actions[0], unsupported);
}

#[test]
fn macos_text_action_rejects_dynamic_actions_oversized_results_and_parser_leaks() {
    for raw in [
        json!({"type":"ZExpression","data":{"Expresstion":"private"}}),
        json!({"Type":5,"Data":{"Id":"private"}}),
        json!({"Type":"script","Data":{"Pattern":"private"}}),
        json!({"type":"Send","simulate":true,"data":{"Text":"private"}}),
        json!({"type":"Send","data":{"ObjType":4,"Text":"private"}}),
        json!({"type":"Internal","data":{"Type":"private"}}),
        json!({"type":"Internal","data":{"Type":"FormatJson"}}),
    ] {
        let err = run(&raw, "private").unwrap_err();
        assert!(!err.contains("private"));
    }
    for pattern in [
        r"(?=private)",
        r"(private)\1",
        r"(private",
        r"a{50000000}",
        r"(x{200}){200}",
    ] {
        let re = json!({"type":"SingleReplace","data":{"UseRegex":true,"Pattern":pattern}});
        assert!(!run(&re, "private").unwrap_err().contains("private"));
    }
    let re =
        json!({"type":"SingleReplace","data":{"UseRegex":true,"Pattern":"a","ReplaceMent":"$_"}});
    assert!(run(&re, &"a".repeat(600)).is_err());
    assert!(run(&re, &"b".repeat(32769)).is_err());
    let literal =
        json!({"type":"SingleReplace","data":{"Pattern":"a","ReplaceMent":"a".repeat(4096)}});
    assert!(run(&literal, &"a".repeat(65)).is_err());
    let pair = json!({"Type":"Pair","Data":{"Prefix":"x".repeat(4096),"MultiLines":true}});
    assert!(run(&pair, &"y\n".repeat(65)).is_err());
    assert!(run(&pair, &"y".repeat(local::LIMIT + 1)).is_err());
    let pretty = json!({"type":"Internal","data":{"Type":"FormatJson"}});
    let deep = format!("{}0{}{}", "[".repeat(40), ",0".repeat(3500), "]".repeat(40));
    assert!(run(&pretty, &deep).is_err());
}

fn preview(
    host: &HostState,
    ids: &[String],
    favorite: bool,
    version: i64,
) -> Result<MacTextPreview, String> {
    let id = "builtin:RemoveEmptyLine";
    let token = ui::rule_token(&local::builtin(id).unwrap());
    let request = host.capture_native_clipboard_action(None)?;
    host.prepare_macos_text_action(ids, favorite, id, &token, version, &request)
}

#[test]
fn macos_text_action_paste_rechecks_rule_input_output_and_settings() {
    let (_dir, host) = fixture();
    let clip = ClipRecord::new_text("A\n\nB", "fixture");
    host.store().lock().insert_clip(&clip, true).unwrap();
    let ids = [clip.id];
    let plan = || preview(&host, &ids, false, 42).unwrap();
    let mut forged = plan();
    forged.output.push('!');
    assert!(forged.paste_source(&host).is_err());
    let mut edited = plan();
    edited.input = "A\nB".to_owned();
    assert!(edited.paste_source(&host).is_err());
    let mut empty = plan();
    empty.output.clear();
    assert!(empty.paste_source(&host).is_err());
    let mut stale = plan();
    stale.rule_token.clear();
    assert!(stale.paste_source(&host).is_err());
    let reviewed = plan();
    assert_eq!(reviewed.output(), "A\nB");
    assert_eq!(reviewed.paste_source(&host).unwrap().3, 42);
    let mut inner = host.inner.lock();
    assert!(reviewed.paste_current(&host, &inner));
    inner.config.paste_with_new_line ^= true;
    assert!(!reviewed.paste_current(&host, &inner));
    inner.config.paste_with_new_line ^= true;
    inner.fifo_generation += 1;
    assert!(!reviewed.paste_current(&host, &inner));
}

#[test]
fn macos_text_action_history_keeps_order_and_rechecks_full_source() {
    fn shareable<T: Send + Sync>() {}
    shareable::<MacTextPreview>();
    let (_dir, host) = fixture();
    let first = ClipRecord::new_text("first", "fixture");
    let mut second = ClipRecord::new_text("second", "fixture");
    second.kind = ClipKind::HtmlClipItem;
    second.html_data = Some("<b>second</b>".into());
    let ids = [second.id.clone(), first.id.clone()];
    host.store().lock().insert_clips(&[first, second]).unwrap();
    let plan = preview(&host, &ids, false, 9).unwrap();
    assert_eq!(plan.input(), "second\nfirst");
    assert_eq!(plan.output(), plan.input());
    assert_eq!(plan.version, 9);
    plan.verify(&host).unwrap();
    {
        let store = host.store();
        let _busy = store.lock();
        assert!(plan.verify(&host).is_err());
    }
    assert!(preview(&host, &[ids[0].clone(), ids[0].clone()], false, 9).is_err());
    assert!(preview(&host, &[ids[0].clone(), "missing".into()], false, 9).is_err());
    host.inner
        .lock()
        .deferred_hidden
        .lock()
        .insert(ids[1].clone());
    assert!(plan.verify(&host).is_err());
    host.inner.lock().deferred_hidden.lock().remove(&ids[1]);
    let mut edited = host.store().lock().get_clip(&ids[0]).unwrap();
    edited.html_data = Some("<i>second</i>".into());
    host.store().lock().save_clip(&edited).unwrap();
    assert!(plan.verify(&host).is_err());
    let mut command = ClipRecord::new_text("body", "fixture");
    command.kind = ClipKind::CmdClipItem;
    host.store().lock().insert_clip(&command, true).unwrap();
    assert!(preview(&host, &[command.id], false, 9).is_err());
}

#[test]
fn macos_text_action_favorite_sidebar_and_page_recheck_rule_ticket_and_row() {
    let (_dir, host) = fixture();
    let added = host
        .favor_add_text_items(&json!({"text":"selected"}))
        .unwrap();
    let ids = [added["createdIds"][0].as_str().unwrap().to_owned()];
    let sidebar = preview(&host, &ids, true, 1).unwrap();
    assert_eq!(sidebar.output(), "selected");
    assert!(preview(&host, &[ids[0].clone(), "other".into()], true, 1).is_err());
    host.inner.lock().ui.clipboard_route = "/favorites?parentId=root".into();
    assert!(sidebar.verify(&host).is_err());
    let page = preview(&host, &ids, true, 1).unwrap();
    let rule = host
        .macos_text_action_upsert(&json!({"type":"Pair","data":{"Prefix":"["}}))
        .unwrap();
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    let custom = host
        .prepare_macos_text_action(
            &ids,
            true,
            "0",
            rule["ruleToken"].as_str().unwrap(),
            1,
            &ticket,
        )
        .unwrap();
    assert_eq!(custom.output(), "[selected");
    host.macos_text_action_delete(&json!({"id":"0","expectedRuleToken":rule["ruleToken"]}))
        .unwrap();
    assert!(custom.verify(&host).is_err());
    page.verify(&host).unwrap();
    let mut row = host.store().lock().get_favor(&ids[0]).unwrap();
    row.body_text = Some("changed".into());
    host.store().lock().save_favor(&row).unwrap();
    assert!(page.verify(&host).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_text_action_private_board_requires_full_version_and_live_ticket() {
    let (_dir, host) = fixture();
    let clip = ClipRecord::new_text("a\n\nb", "fixture");
    host.store().lock().insert_clip(&clip, true).unwrap();
    let ids = [clip.id];
    assert!(host
        .macos_text_action_copy(preview(&host, &ids, false, 1).unwrap())
        .is_err());
    for step in 0..3 {
        let output = ClipRecord::new_text("a\nb", "fixture");
        let (payload, version) = crate::clipboard_payload::private_search_record(&output).unwrap();
        let expected = if step == 1 {
            version + (1_i64 << 32)
        } else {
            version
        };
        let accepted = preview(&host, &ids, false, expected).unwrap();
        assert_eq!(accepted.output(), "a\nb");
        if step == 2 {
            host.inner.lock().window_visible = false;
        }
        assert_eq!(accepted.publish(&host, payload).is_ok(), step == 0);
    }
}
