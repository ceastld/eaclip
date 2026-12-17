use std::ffi::OsString;

/// CreateProcessW 和宿主的 CommandLineToArgvW 使用同一套引号和反斜杠规则。
pub fn append_quoted(line: &mut Vec<u16>, value: impl Iterator<Item = u16>) {
    if !line.is_empty() {
        line.push(b' ' as u16);
    }
    line.push(b'"' as u16);
    let mut slashes = 0;
    for unit in value {
        if unit == b'\\' as u16 {
            slashes += 1;
            continue;
        }
        line.extend(std::iter::repeat_n(
            b'\\' as u16,
            if unit == b'"' as u16 {
                2 * slashes + 1
            } else {
                slashes
            },
        ));
        slashes = 0;
        line.push(unit);
    }
    line.extend(std::iter::repeat_n(b'\\' as u16, 2 * slashes));
    line.push(b'"' as u16);
}

// 仅校验新数组入口。旧宿主省略类型时默认采集剪贴板，还会忽略多余参数。
fn validate_collect(args: &[OsString]) -> Result<(), &'static str> {
    let mut tokens = args.iter().peekable();
    let kind = tokens.next().and_then(|arg| arg.to_str()).unwrap_or("");
    match kind.to_ascii_lowercase().as_str() {
        "text" => {}
        "clip" | "clipboard" | "file" | "link" | "icon" => return Ok(()),
        _ => return Err("Specify a supported collect type after collect."),
    }

    let mut data = tokens
        .next_if(|arg| arg.to_str().is_some_and(|s| !s.starts_with('-')))
        .is_some();
    let mut title = false;
    while let Some(key) = tokens.next() {
        match key.to_str() {
            Some("-d" | "--data") if !data => data = true,
            Some("-t" | "--title") if !title => title = true,
            _ => return Err("Unexpected or duplicate collect text argument."),
        }
        // 值位可为显式空串或形似选项的原文，不能再次当作键解析。
        tokens.next().ok_or("Missing collect text option value.")?;
    }
    if !data {
        return Err("Provide one text argument or --data followed by its value.");
    }
    Ok(())
}

/// 宿主仍接收一行字符串。普通词保持原样，显式目标校验依赖精确的 "clip toggle" 等命令。
pub fn verb_line(mut args: impl Iterator<Item = OsString>) -> Result<String, &'static str> {
    let name = args.next().ok_or("Missing host verb after --.")?;
    let name = name.to_str().ok_or("Invalid host verb.")?;
    // 宿主会把未知动词当成空操作并记录整行。新入口拒绝拼写错误，不回显用户数据。
    if !matches!(
        name.to_ascii_lowercase().as_str(),
        "search"
            | "ceabox"
            | "clip"
            | "favor"
            | "sync"
            | "collect"
            | "panel"
            | "paste"
            | "setting"
            | "menu"
    ) {
        return Err("Expected a single supported ClipHost verb after --.");
    }
    let args: Vec<_> = args.collect();
    if name.eq_ignore_ascii_case("collect") {
        validate_collect(&args)?;
    }
    let mut line: Vec<u16> = name.encode_utf16().collect();
    for arg in args {
        let text = arg
            .to_str()
            .ok_or("Verb arguments must be valid Unicode.")?;
        if text.contains('\0') {
            return Err("Verb arguments cannot contain NUL.");
        }
        if text.is_empty() || text.contains('"') || text.contains(char::is_whitespace) {
            append_quoted(&mut line, text.encode_utf16());
        } else {
            line.push(b' ' as u16);
            line.extend(text.encode_utf16());
        }
    }
    String::from_utf16(&line).map_err(|_| "Invalid Unicode in host command.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(args: &[&str]) -> Result<String, &'static str> {
        verb_line(args.iter().map(OsString::from))
    }

    #[test]
    fn collect_requires_an_explicit_host_kind() {
        for kind in ["clip", "clipboard", "file", "link", "icon"] {
            assert_eq!(line(&["collect", kind]).unwrap(), format!("collect {kind}"));
        }
        for args in [
            &["collect"][..],
            &["collect", ""],
            &["collect", "--data", "PRIVATE"],
            &["collect", "PRIVATE"],
        ] {
            assert!(!line(args).unwrap_err().contains("PRIVATE"));
        }
    }

    #[test]
    fn collect_text_preserves_explicit_values_and_aliases() {
        assert_eq!(
            line(&["collect", "text", "", "-t", ""]).unwrap(),
            r#"collect text "" -t """#
        );
        assert_eq!(
            line(&["COLLECT", "Text", "-t", "--json", "-d", "--title"]).unwrap(),
            "COLLECT Text -t --json -d --title"
        );
        assert_eq!(
            line(&[
                "collect",
                "text",
                "--data",
                " 甲\n乙 ",
                "--title",
                "--data=原文"
            ])
            .unwrap(),
            "collect text --data \" 甲\n乙 \" --title --data=原文"
        );
        assert_eq!(
            line(&["collect", "text", "订单 A", "--title", "标题"]).unwrap(),
            "collect text \"订单 A\" --title 标题"
        );
    }

    #[test]
    fn collect_text_rejects_ignored_or_overwritten_arguments_without_echoing_them() {
        for tail in [
            &[][..],
            &["--title", "PRIVATE"],
            &["--data"],
            &["PRIVATE", "-t"],
            &["PRIVATE", "other"],
            &["--data", "PRIVATE", "--json"],
            &["--data", "--title", "PRIVATE"],
            &["--data=PRIVATE"],
            &["body", "--title=PRIVATE"],
            &["PRIVATE", "-d", "other"],
            &["-d", "", "--data", "PRIVATE"],
            &["body", "--title", "", "-t", "PRIVATE"],
        ] {
            let mut args = vec!["collect", "text"];
            args.extend_from_slice(tail);
            assert!(!line(&args).unwrap_err().contains("PRIVATE"));
        }
    }
}
