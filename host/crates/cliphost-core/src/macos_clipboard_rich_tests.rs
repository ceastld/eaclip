use super::*;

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
