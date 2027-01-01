//! Projection for the retained macOS text-action manager. The core is the
//! execution boundary. Keep the same local-only choices in every UI entry,
//! including route-driven editing, keyboard creation and draft previews.
use super::*;

pub(super) const KINDS: [&str; 5] = ["Internal", "SingleReplace", "Pair", "Send", "ZExpression"];
const REGEX_OPTIONS: [&str; 6] = [
    "IgnoreCase", "Multiline", "Singleline", "RightToLeft", "ExplicitCapture",
    "IgnorePatternWhitespace",
];
const INTERNAL: [&str; 5] = [
    "RemoveEmptyLine",
    "RemoveWhiteSpaceLine",
    "StandardText",
    "FormatJson",
    "ZipJson",
];

pub(super) fn editable(row: &Value) -> bool {
    row["supported"] == true
        && row["builtin"] == false
        && row["simulate"] != true
        && row["type"].as_str().is_some_and(|kind| KINDS.contains(&kind))
        && (row["type"] != "ZExpression" || row["data"]["Expresstion"].is_string())
        && row["id"].as_str().is_some_and(|id| !id.trim().is_empty())
        && row["ruleToken"].as_str().is_some_and(|token| !token.trim().is_empty())
}

pub(super) fn project(mut list: Value) -> Value {
    // Keep the original positional IDs and version tokens. The other rules
    // remain in the user's configuration and are never sent back as a list.
    if let Some(rows) = list.get_mut("actions").and_then(Value::as_array_mut) {
        let hidden = rows.iter().any(|row| row["type"] == "ZExpression" && !editable(row));
        rows.retain(editable);
        list["hiddenExpressions"] = json!(hidden);
    }
    for (key, allow) in [
        ("types", KINDS.as_slice()),
        ("internalTypes", INTERNAL.as_slice()),
        ("regexOptions", REGEX_OPTIONS.as_slice()),
    ] {
        if let Some(rows) = list.get_mut(key).and_then(Value::as_array_mut) {
            rows.retain(|row| row["id"].as_str().is_some_and(|id| allow.contains(&id)));
        }
    }
    list
}

pub(super) fn local_draft(action: &Value) -> bool {
    if action["simulate"] == true || !action["data"].is_object() {
        return false;
    }
    let data = &action["data"];
    match action["type"].as_str() {
        Some("Internal") => data["Type"].as_str().is_some_and(|id| INTERNAL.contains(&id)),
        Some("SingleReplace") => {
            // Imported .NET rules may request compiled execution. Preserve
            // that bit on edits without offering an ineffective switch.
            const COMPILED: u64 = 8;
            let allowed = REGEX_OPTIONS.iter().fold(COMPILED, |bits, id| bits | regex_bit(id));
            data["Options"].is_null()
                || data["Options"].as_u64().is_some_and(|bits| bits & !allowed == 0)
        }
        Some("Pair" | "Send") => true,
        // Syntax, size and the local-only operation allowlist are checked in
        // core for both preview and save, so users get the same specific error.
        Some("ZExpression") => data["Expresstion"].is_string(),
        _ => false,
    }
}

pub(super) fn sample(action: &Value, input: &str) -> Result<Value, String> {
    if !local_draft(action) {
        return Err(unsupported());
    }
    // Do not send display fields, UI state, metadata or a stored command
    // through the preview path. The sample runner accepts an unsaved draft.
    Ok(json!({
        "action": {"type": action["type"], "data": action["data"], "simulate": false},
        "input": input,
    }))
}

pub(super) fn unsupported() -> String {
    tr(
        "此规则不支持在 Mac 上处理，请选择本地文本规则。",
        "This rule is unavailable on Mac. Choose a local text rule.",
    )
    .into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shortcut {
    Find,
    Create,
    Save,
    Preview,
}

pub(super) fn shortcut(key: &str, modifiers: gpui::Modifiers) -> Option<Shortcut> {
    if !modifiers.platform || modifiers.number_of_modifiers() != 1 {
        return None;
    }
    match key {
        "f" => Some(Shortcut::Find),
        "n" => Some(Shortcut::Create),
        "s" => Some(Shortcut::Save),
        "enter" => Some(Shortcut::Preview),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_text_actions_filter_without_renumbering_or_rewriting_hidden_rules() {
        let local = json!({"id":"4", "type":"Pair", "supported":true, "builtin":false,
            "group":"docs", "title":"My wrapper", "ruleToken":"revision", "data":{"ObjType":6}});
        let mut rows = vec![local.clone()];
        for (key, value) in [
            ("type", json!("QuickerAction")),
            ("type", json!("ZExpression")),
            ("type", json!("Script")),
            ("type", json!("unknown")),
            ("supported", json!(false)),
            ("builtin", json!(true)),
            ("simulate", json!(true)),
            ("ruleToken", json!("")),
        ] {
            let mut bad = local.clone();
            bad[key] = value;
            rows.push(bad);
        }
        let catalog = json!({"actions": rows, "types":[{"id":"QuickerAction"},{"id":"Pair"}],
            "internalTypes":[{"id":"ZipJson"},{"id":"Run"}],
            "regexOptions":[{"id":"IgnoreCase"},{"id":"RightToLeft"},{"id":"ECMAScript"}]});
        let result = project(catalog.clone());
        assert_eq!(result["actions"], json!([local]));
        assert_eq!(catalog["actions"].as_array().unwrap().len(), 9);
        let matches = cliphost_core::text_actions_ui::filter_actions(
            result["actions"].as_array().unwrap(), "transform", Some("docs"), false, "wrapper");
        assert_eq!(matches[0]["id"], "4");
        assert_eq!(editor_draft(matches.first(), "")["expectedRuleToken"], "revision");
        assert_eq!(result["types"], json!([{"id":"Pair"}]));
        assert_eq!(result["internalTypes"], json!([{"id":"ZipJson"}]));
        assert_eq!(result["regexOptions"], json!([{"id":"IgnoreCase"},{"id":"RightToLeft"}]));
    }

    #[test]
    fn macos_text_action_rtl_editor_preserves_combined_flags_and_rule_token() {
        let rule = json!({"id":"7","ruleToken":"v1","type":"SingleReplace",
            "builtin":false,"supported":true,"data":{"ObjType":2,"Options":83,
                "UseRegex":true,"Pattern":"[0-9]{2}","ReplaceMent":"X"}});
        let catalog = project(json!({"actions":[rule],
            "regexOptions":cliphost_core::text_actions::regex_options()}));
        let options = catalog["regexOptions"].as_array().unwrap();
        assert_eq!(options.len(), 6);
        let rtl = options.iter().find(|option| option["id"] == "RightToLeft").unwrap();
        let bit = regex_bit(rtl["id"].as_str().unwrap());
        assert_eq!(bit, 64);
        let mut draft = editor_draft(catalog["actions"].as_array().unwrap().first(), "");
        assert_eq!(draft["expectedRuleToken"], "v1");
        for flags in [83, 83 & !bit, 64] {
            draft["data"]["Options"] = json!(flags);
            let preview = sample(&draft, "123").unwrap();
            assert_eq!(preview["action"]["data"]["Options"], flags);
            assert_eq!(draft["expectedRuleToken"], "v1");
        }
        draft["data"]["Options"] = json!(bit | 256);
        assert!(sample(&draft, "123").is_err());
    }

    #[test]
    fn macos_text_action_explicit_capture_editor_keeps_other_flags_and_rule_token() {
        let rule = json!({"id":"8","ruleToken":"current","type":"SingleReplace",
            "builtin":false,"supported":true,"data":{"ObjType":2,"Options":69,
                "UseRegex":true,"Pattern":"(abc)-(?<id>[0-9]+)","ReplaceMent":"${id}"}});
        let catalog = project(json!({"actions":[rule],
            "regexOptions":cliphost_core::text_actions::regex_options()}));
        let option = catalog["regexOptions"].as_array().unwrap().iter()
            .find(|option| option["id"] == "ExplicitCapture").unwrap();
        let bit = regex_bit(option["id"].as_str().unwrap());
        assert_eq!(bit, 4);
        let mut draft = editor_draft(catalog["actions"].as_array().unwrap().first(), "");
        let saved = draft["data"]["Options"].as_u64().unwrap();
        assert_eq!(saved, 64 | 4 | 1);
        for flags in [saved & !bit, saved] {
            draft["data"]["Options"] = json!(flags);
            let preview = sample(&draft, "ABC-123").unwrap();
            assert_eq!(preview["action"]["data"]["Options"], flags);
            assert_eq!(preview["action"]["data"]["ReplaceMent"], "${id}");
            assert_eq!(draft["expectedRuleToken"], "current");
        }
        draft["data"]["Options"] = json!(saved | 256);
        assert!(sample(&draft, "ABC-123").is_err());
    }

    #[test]
    fn macos_text_action_pattern_whitespace_editor_retains_compiled_preference() {
        let mut options = cliphost_core::text_actions::regex_options();
        options.push(json!({"id":"Compiled"}));
        let rule = json!({"id":"9","ruleToken":"current","type":"SingleReplace",
            "builtin":false,"supported":true,"data":{"ObjType":2,"Options":41,
                "UseRegex":true,"Pattern":"a  # prefix\nb","ReplaceMent":"A # B"}});
        let catalog = project(json!({"actions":[rule],"regexOptions":options}));
        let choices = catalog["regexOptions"].as_array().unwrap();
        assert!(choices.iter().all(|choice| choice["id"] != "Compiled"));
        let option = choices.iter().find(|choice| choice["id"] == "IgnorePatternWhitespace").unwrap();
        let bit = regex_bit(option["id"].as_str().unwrap());
        assert_eq!(bit, 32);
        let mut draft = editor_draft(catalog["actions"].as_array().unwrap().first(), "");
        let original = draft["data"]["Options"].as_u64().unwrap();
        assert_eq!(original, 1 | 8 | 32);
        for flags in [original & !bit, original] {
            draft["data"]["Options"] = json!(flags);
            let preview = sample(&draft, "Ab").unwrap();
            assert_eq!(preview["action"]["data"]["Options"], flags);
            assert_eq!(preview["action"]["data"]["Pattern"], "a  # prefix\nb");
            assert_eq!(draft["expectedRuleToken"], "current");
        }
        draft["data"]["Options"] = json!(original | 256);
        assert!(sample(&draft, "Ab").is_err());
    }

    #[test]
    fn macos_text_actions_local_expression_filter_and_edit_preserve_tokens() {
        let rule = json!({"id":"7","ruleToken":"current","type":"ZExpression",
            "builtin":false,"supported":true,"data":{"ObjType":4,"Expresstion":"$$Note {text}"}});
        let hidden = json!({"id":"2","ruleToken":"old","type":"ZExpression",
            "builtin":false,"supported":false,"data":{"ObjType":4,"Expresstion":"$={[cliptext]}"}});
        let list = project(json!({"actions":[hidden,rule],"types":[{"id":"ZExpression"},{"id":"QuickerAction"}]}));
        assert_eq!(list["hiddenExpressions"], true);
        assert_eq!(list["types"], json!([{"id":"ZExpression"}]));
        let rows = cliphost_core::text_actions_ui::filter_actions(
            list["actions"].as_array().unwrap(), "external", None, false, "");
        assert_eq!(rows, vec![rule]);
        let draft = editor_draft(rows.first(), "");
        assert_eq!(draft["expectedRuleToken"], "current");
        assert_eq!(sample(&draft, "A").unwrap()["action"]["data"]["Expresstion"], "$$Note {text}");
    }

    #[test]
    fn macos_text_actions_sample_exposes_only_local_parameters() {
        for kind in KINDS {
            let draft = json!({"type":kind, "title":"hidden", "ruleToken":"v", "data":default_data(kind)});
            let sample = sample(&draft, "中文\nA").unwrap();
            assert_eq!(sample["input"], "中文\nA");
            assert_eq!(sample["action"], json!({"type":kind,"data":draft["data"],"simulate":false}));
        }
        for denied in [
            json!({"type":"ZExpression","data":{}}),
            json!({"type":"QuickerAction","data":{}}),
            json!({"type":"Internal","data":{"Type":"Run"}}),
            json!({"type":"SingleReplace","data":{"Options":256}}),
            json!({"type":"Send","simulate":true,"data":{"Text":"abc"}}),
            json!({"type":"Script","data":{}}),
        ] {
            assert!(sample(&denied, "sample").is_err());
        }
    }

    #[test]
    fn macos_text_actions_shortcuts_leave_typing_and_other_modifiers_alone() {
        for (key, action) in [("f", Shortcut::Find), ("s", Shortcut::Save),
            ("n", Shortcut::Create), ("enter", Shortcut::Preview)]
        {
            for bits in 0..32 {
                let modifiers = gpui::Modifiers {
                    control: bits & 1 != 0, alt: bits & 2 != 0, shift: bits & 4 != 0,
                    platform: bits & 8 != 0, function: bits & 16 != 0,
                };
                assert_eq!(shortcut(key, modifiers), (bits == 8).then_some(action));
            }
        }
    }
}
