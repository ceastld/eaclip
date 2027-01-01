use super::*;

fn styled_document(css: &str, selection: &str) -> String {
    crate::cf_html::build_clipboard_html(
        &format!(
            "<html><head><title>private-title</title><style type=\"text/css\">{css}</style></head>\
             <body>before 🦀<!--StartFragment-->{selection}<!--EndFragment-->after</body></html>"
        ),
        Some("https://source.invalid/private"),
    )
}

#[test]
fn macos_rich_wrapper_styles_preserve_visibility_and_drop_hidden_text() {
    let css = ".hide{display:none}.blue{color:#08c;font-weight:700}.private{visibility:hidden}";
    for (body, expected) in [
        ("<div><span class=blue>公开</span><span class=hide>内部</span></div>", "公开"),
        ("<p class=blue>公开<i class=private>内部</i></p>", "公开"),
        ("<div><table><tr><td class=blue>甲</td><td class=hide>内部</td><td>乙</td></tr></table></div>", "甲\t乙"),
    ] {
        for raw in [
            styled_document(css, body),
            format!("<html><head><style>{css}</style></head><body>{body}</body></html>"),
        ] {
            let html = output_fragment(&raw).unwrap();
            assert!(!html.contains("内部"), "{html}");
            assert!(html.contains("color:#0088cc"), "{html}");
            assert!(html.contains("font-weight:700"), "{html}");
            assert_eq!(html_text(&raw).as_deref(), Some(expected));
            let (text, rtf) = from_rtf(&to_rtf(&raw).unwrap()).unwrap();
            assert_eq!(text, expected);
            assert!(rtf.contains("color:#0088cc"));
            assert_eq!(from_rtf(&to_rtf(&html).unwrap()).unwrap().0, expected);
        }
    }
}

#[test]
fn macos_rich_wrapper_unsafe_projection_falls_back_without_exposing_content() {
    for (css, body) in [
        (".hide{display:none}", "<div class=hide>内部</div>"),
        ("div .hide{visibility:hidden}", "<div><i class=hide>内部</i></div>"),
        ("@media screen{.hide{display:none}}", "<div class=hide>内部</div>"),
        (".hide{opacity:0}", "<div class=hide>内部</div>"),
        (r".hide{displ\61 y:none}", "<div class=hide>内部</div>"),
        (".hide{display:var(--masked)}", "<div class=hide>内部</div>"),
        (".hide{display:none}", "<div class=hide>内部"),
        (".hide{display:none}", "<div><a href='https://example.invalid'>visible</a><i class=hide>内部</i></div>"),
    ] {
        let raw = styled_document(css, body);
        assert!(output_fragment(&raw).is_none(), "{css} {body}");
        assert!(html_text(&raw).is_none(), "{css} {body}");
        assert!(to_rtf(&raw).is_none(), "{css} {body}");
    }
}

#[test]
fn macos_rich_wrapper_respects_selection_ancestors_and_style_budgets() {
    let selection = |css: &str, ancestor: &str| {
        crate::cf_html::build_clipboard_html(
            &format!(
                "<html><head><style>{css}</style></head><body>outside<div {ancestor}>\
                 <!--StartFragment--><b>正文</b><!--EndFragment--></div>outside</body></html>"
            ),
            None,
        )
    };
    let visible = selection(".blue{color:blue}", "class=blue");
    let html = output_fragment(&visible).unwrap();
    assert!(html.contains("color:#0000ff"));
    assert!(html.contains("<b>正文</b>"));
    assert!(!html.contains("outside"));
    assert_eq!(html_text(&visible).as_deref(), Some("正文"));
    for raw in [
        selection(".private{visibility:hidden}", "class=private"),
        selection("", "hidden"),
        selection("", "style='display:none'"),
        selection(&format!("{}.x{{display:none}}", ".x{color:red}".repeat(257)), "class=x"),
        selection(&format!("{}.x{{display:none}}", " ".repeat(128 * 1024)), "class=x"),
        styled_document(".x{display:none}", "<article class=x><span>正文</span></article>"),
    ] {
        assert!(output_fragment(&raw).is_none());
        assert!(html_text(&raw).is_none());
        assert!(to_rtf(&raw).is_none());
    }
}

#[test]
fn macos_table_css_preserves_excel_cells_and_inline_precedence_in_html_and_rtf() {
    let css = r#"<!--
        /* Excel */ table {border-collapse:collapse}
        td.xl65 {color:#123456; mso-number-format:"0;[Red]0"; border:.5pt solid windowtext}
        .xl65, .xl66 {font-weight:700; background:#fec; font-size:12pt; color:red}
        tr {font-style:italic}
        td {color:blue; text-align:right}
    -->"#;
    let table = concat!(
        "<table><tr><td class=xl65 colspan=2>中文 &amp; 🦀</td>",
        "<td class='other xl66' style='color:rgb(0,64,255);font-weight:normal'>123</td></tr></table>"
    );
    let raw = styled_document(css, table);
    let html = output_fragment(&raw).unwrap();
    for expected in [
        "border-collapse:collapse",
        "colspan=\"2\"",
        "中文 &amp; 🦀",
        "border:0.5pt solid #000000",
        "color:#123456",
        "color:#0040ff",
        "background-color:#ffeecc",
        "font-size:12pt",
        "font-weight:700",
        "font-weight:normal",
        "font-style:italic",
        "text-align:right",
    ] {
        assert!(html.contains(expected), "missing {expected} in {html}");
    }
    assert!(!html.contains("color:#ff0000"));
    let bytes = to_rtf(&html).unwrap();
    let (plain, round_trip) = from_rtf(&bytes).unwrap();
    assert_eq!(plain, "中文 & 🦀\t123");
    assert!(round_trip.contains("<b><i>中文 &amp; 🦀</i></b>"));
    assert!(!round_trip.contains("<b><i>\t123"));
    for value in [
        "color:#123456",
        "color:#0040ff",
        "background-color:#ffeecc",
        "font-size:12pt",
    ] {
        assert!(round_trip.contains(value));
    }
    for word in [
        "before",
        "after",
        "source.invalid",
        "private",
        "class",
        "mso-number",
        "xl65",
    ] {
        assert!(!html.contains(word));
        assert!(!String::from_utf8_lossy(&bytes).contains(word));
    }
}

#[test]
fn macos_table_css_ignores_active_markup_external_styles_and_unselected_data() {
    let css = r#"
        @import "https://evil.invalid/x";
        @media screen {.cell{color:orange}}
        .unused {color:#bbffaa}
        .cell {color:#bad; background:url(file:///private); content:'secret;color:red;';
               border:1px solid url(https://evil.invalid); font-family:evil;
               font-size:expression(open()); font-weight:bold}
        .cell {color:#abc} .cell:hover {text-decoration:underline}
    "#;
    let selection = r#"<table onclick="bad()"><tr><td class=cell data-secret='1'
        style="font-weight:normal; background-image:url(https://evil.invalid)">
        甲&lt;&amp;&gt;乙<script>secret()</script><img src="file:///private">
        <iframe src="https://evil.invalid">secret</iframe></td></tr></table>"#;
    let raw = styled_document(css, selection);
    let output = output_fragment(&raw).unwrap();
    assert!(
        output.contains("style=\"color:#aabbcc;font-weight:normal;\""),
        "{output}"
    );
    assert!(output.contains("甲&lt;&amp;&gt;乙"));
    for forbidden in [
        "secret",
        "source.invalid",
        "http",
        "file:",
        "private",
        "url(",
        "evil",
        "script",
        "iframe",
        "onclick",
        "@import",
        "#bbffaa",
        "underline",
        "before",
        "after",
        "img",
    ] {
        assert!(!output.contains(forbidden), "{forbidden} in {output}");
    }
}

#[test]
fn macos_table_css_falls_back_to_the_selection_only_at_limits_or_with_attachments() {
    let table = "<table><tr><td class=x>A</td></tr></table>";
    for css in [
        "/* unfinished".to_owned(),
        "@media print {.x{color:red}}".to_owned(),
        ".x{color:red}".repeat(257),
        "x".repeat(128 * 1024 + 1),
    ] {
        assert_eq!(
            output_fragment(&styled_document(&css, table)).unwrap(),
            table
        );
    }
    for fragment in [
        "<b class=unrelated>keep this</b>",
        "<a style='display:inline-block' href='https://example.invalid/hidden'>kept</a>",
        "<table><tr><td class=x><img src='data:image/png;base64,YQ=='></td></tr></table>",
        "<table><tr><td class=x><a href='https://example.invalid'>A</a></td></tr></table>",
        "<table><tr><td class=x>malformed",
    ] {
        assert_eq!(
            output_fragment(&styled_document(".x{color:blue}", fragment)).unwrap(),
            fragment
        );
    }
    assert_eq!(output_fragment("Version:1.0\r\nStartHTML:5\r\n"), None);
}

#[test]
fn macos_table_css_honors_utf8_fragment_offsets_and_ignores_fake_styles() {
    let fragment = "<table><tr><td class='x'>🦀</td><td class='hidden'>secret</td></tr></table>";
    let css = ".x{color:#008844}.hidden{display:none}";
    let raw = styled_document(css, fragment);
    let expected = "<table><tr><td style=\"color:#008844;\">🦀</td></tr></table>";
    assert_eq!(
        output_fragment(&format!("\u{feff}{raw}")).unwrap(),
        expected
    );
    let numeric = raw
        .replace(
            "<!--StartFragment-->",
            &" ".repeat("<!--StartFragment-->".len()),
        )
        .replace(
            "<!--EndFragment-->",
            &" ".repeat("<!--EndFragment-->".len()),
        );
    assert_eq!(output_fragment(&numeric).unwrap(), expected);
    assert_eq!(
        output_fragment(&format!("\u{feff}{numeric}")).unwrap(),
        expected
    );
    let malicious = crate::cf_html::build_clipboard_html(
        &format!(
            "<html><head><script>\"<style>{css}</style>\"</script></head>\
             <body><!--StartFragment-->{fragment}<!--EndFragment--></body></html>"
        ),
        Some("https://source.invalid/<head><style>.x{color:red}</style></head>"),
    );
    assert_eq!(output_fragment(&malicious).unwrap(), fragment);
    let body_style = format!(
        "<html><body><style>{css}</style><!--StartFragment-->{fragment}<!--EndFragment--></body></html>"
    );
    // Unsupported styles outside the document head must not unhide a cell.
    assert!(output_fragment(&body_style).is_none());
}

#[test]
fn macos_table_css_numeric_ascii_selection_accepts_both_bom_conventions() {
    let numeric = crate::cf_html::build_clipboard_html(
        "<html><body>private<!--StartFragment-->selected<!--EndFragment-->after</body></html>",
        None,
    )
    .replace(
        "<!--StartFragment-->",
        &"X".repeat("<!--StartFragment-->".len()),
    )
    .replace(
        "<!--EndFragment-->",
        &"Y".repeat("<!--EndFragment-->".len()),
    );
    // All bytes around both offsets are valid ASCII. Choosing the wrong
    // coordinate system would silently return "XXXselec" or "ectedYYY".
    let mut counted = numeric.clone();
    for label in ["StartHTML:", "EndHTML:", "StartFragment:", "EndFragment:"] {
        let at = counted.find(label).unwrap() + label.len();
        let offset = counted[at..at + 10].parse::<usize>().unwrap() + '\u{feff}'.len_utf8();
        counted.replace_range(at..at + 10, &format!("{offset:010}"));
    }
    for raw in [
        numeric.clone(),
        format!("\u{feff}{numeric}"),
        format!("\u{feff}{counted}"),
    ] {
        assert_eq!(output_fragment(&raw).as_deref(), Some("selected"));
        assert_eq!(html_text(&raw).as_deref(), Some("selected"));
        assert_eq!(from_rtf(&to_rtf(&raw).unwrap()).unwrap().0, "selected");
    }
}

#[test]
fn macos_table_css_html_only_fallback_excludes_hidden_rows_and_entire_tables() {
    let css = ".hidden{display:none}.invisible{visibility:hidden}";
    let documents = |cells: &str| {
        [
            styled_document(css, cells),
            format!("<html><head><style>{css}</style></head><body>{cells}</body></html>"),
        ]
    };
    for raw in
        documents("<table><tr><td>甲</td><td class=hidden>secret</td><td>乙</td></tr></table>")
    {
        assert_eq!(html_text(&raw).as_deref(), Some("甲\t乙"));
        assert_eq!(from_rtf(&to_rtf(&raw).unwrap()).unwrap().0, "甲\t乙");
        assert!(!output_fragment(&raw).unwrap().contains("secret"));
    }
    for html in [
        "<table class=hidden><tr><td>secret</td></tr></table>",
        "<table><tr class=invisible><td>secret</td></tr></table>",
        "<table><tr><td class=hidden>secret</td></tr></table>",
        "<table><tr><td class=hidden><a href='https://example.invalid/'>secret</a></td></tr></table>",
    ] {
        for raw in documents(html) {
            assert!(html_text(&raw).is_none());
            assert!(output_fragment(&raw).is_none());
            assert!(to_rtf(&raw).is_none());
        }
    }
}

#[test]
fn macos_html_projects_visible_selection_without_loading_resources() {
    let html = r#"<html><head><style>p{color:red}</style><title>Ignore</title></head>
        <body><p>中文 &amp; &#x1F980;</p><script>if (a < b) leak()</script>
        <p><strong>bold</strong><br>line</p><img src="file:///ignored">
        <iframe src="https://example.invalid/">hidden</iframe>
        <span hidden>hidden</span><span style="display:none">secret</span>
        <table><tr><td>a</td><td>b</td></tr></table></body></html>"#;
    assert_eq!(html_text(html).unwrap(), "中文 & 🦀\nbold\nline\na\tb");
    let selected = crate::cf_html::build_clipboard_html(
        "<html><body>before<!--StartFragment--><b>选区</b><!--EndFragment-->after</body></html>",
        Some("https://example.invalid/"),
    );
    assert_eq!(html_text(&selected).unwrap(), "选区");
    let bytes = to_rtf(&selected).unwrap();
    assert_eq!(from_rtf(&bytes).unwrap().0, "选区");
}

#[test]
fn macos_rtf_handles_codepages_unicode_and_ignores_objects_and_hidden_data() {
    assert_eq!(
        from_rtf(br"{\rtf1 a\u8232?b\u8233?c}").unwrap().0,
        "a\nb\nc"
    );
    assert_eq!(
        from_rtf(br"{\rtf1\ansi\ansicpg936 \'d6\'d0\'ce\'c4}")
            .unwrap()
            .0,
        "中文"
    );
    assert_eq!(
        from_rtf(br"{\rtf1\uc1\u20013?\u25991? \u-10178?\u-8832?}")
            .unwrap()
            .0,
        "中文 🦀"
    );
    let (body, html) = from_rtf(br"{\rtf1\ansi{\fonttbl{\f0 Arial;}}Caf\'e9 {\b bold} {\*\secret hidden}{\v hidden}{\pict\bin3 {}}}{\object untrusted}{\field{\*\fldinst INCLUDEPICTURE file:///secret}{\fldrslt label}}}").unwrap();
    assert_eq!(body, "Café bold label");
    assert_eq!(html_text(&html).unwrap(), body);
    assert!(html.contains("<b>bold</b>"));
    assert!(!html.contains("secret"));
}

#[test]
fn macos_basic_rich_styles_whitespace_and_literal_controls_round_trip() {
    let markup = r#"<span style="font-size:14pt;color:#123456"><b>中文 🦀</b></span><br><i>hi</i><pre><u><s>{\object} &lt;x&gt;  &amp; &#9;end</s></u></pre>"#;
    let bytes = to_rtf(markup).unwrap();
    let (body, html) = from_rtf(&bytes).unwrap();
    assert_eq!(body, "中文 🦀\nhi\n{\\object} <x>  & \tend");
    for expected in [
        "<b>中文 🦀</b>",
        "<i>hi</i>",
        "color:#123456",
        "font-size:14pt",
        "<u><s>",
        "&lt;x&gt;",
    ] {
        assert!(html.contains(expected), "missing {expected}");
    }
    assert_eq!(html_text(&html).unwrap(), body);
    assert_eq!(from_rtf(&to_rtf(&html).unwrap()).unwrap().0, body);
}

#[test]
fn macos_rich_rejects_malformed_or_over_budget_documents() {
    for bad in [
        r"{\rtf1 unclosed",
        r"{\rtf1 broken\bin8 x}",
        r"{\rtf1\u-10178?}",
        r"{\rtf1 a}extra",
        r"{\rtf1{\object ignored}}",
    ] {
        assert!(from_rtf(bad.as_bytes()).is_none());
    }
    assert!(from_rtf(
        format!(
            r"{{\rtf1 {}x{}}}",
            "{".repeat(MAX_DEPTH),
            "}".repeat(MAX_DEPTH)
        )
        .as_bytes()
    )
    .is_none());
    assert!(html_text(&format!("{}x", "<i>".repeat(MAX_DEPTH + 1))).is_none());
    assert!(html_text(&"x".repeat(MAX_TEXT_UTF16 + 1)).is_none());
    assert!(html_text(&" ".repeat(MAX_RICH_BYTES + 1)).is_none());
    assert!(from_rtf(&vec![b'x'; MAX_RICH_BYTES + 1]).is_none());
    assert!(to_rtf(&"<b>x</b>y".repeat(MAX_RUNS)).is_none());
}
