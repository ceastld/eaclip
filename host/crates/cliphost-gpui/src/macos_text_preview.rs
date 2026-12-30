//! Color an authorized snapshot in memory. The file preview worker owns the
//! original string. Only its display name and UTF-16 ranges go to AppKit with it.
use crate::text_preview::{detect_language, highlight, Language, Token};
use std::path::Path;

// These limits apply only to styling. They never trim the visible/copyable text.
const MAX_BYTES: usize = 256 * 1024;
const MAX_LINES: usize = 4096;
const MAX_LINE_BYTES: usize = 4096;
const MAX_RUNS: usize = 8192;

// Keep in sync with ECSyntaxRun and ecSyntaxColor in macos_text_preview.m.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Run {
    start: u32,
    length: u32,
    color: u32,
}

fn color(token: Token) -> u32 {
    match token {
        Token::Keyword => 1,
        Token::String => 2,
        Token::Comment => 3,
        Token::Number => 4,
        Token::Name => 5,
        Token::Meta => 6,
    }
}

fn runs(name: &str, text: &str) -> Option<Vec<Run>> {
    if text.is_empty() || text.len() > MAX_BYTES {
        return None;
    }
    // detect_language inspects only the name and the in-memory snapshot.
    // Do not use read_preview/decode_preview here: prefix truncation and
    // expanded tabs would change the offsets of AppKit's unmodified string.
    let language = detect_language(Path::new(name), text);
    if language == Language::Plain {
        return None;
    }
    let mut lines = Vec::new();
    let mut starts = Vec::new();
    let mut offset = 0;
    let mut after_cr = false;
    for part in text.split_inclusive(['\r', '\n']) {
        // CRLF contributes two code units but only one logical line.
        if !(after_cr && part == "\n") {
            let line = part.trim_end_matches(['\r', '\n']);
            if line.len() > MAX_LINE_BYTES || lines.len() == MAX_LINES {
                return None;
            }
            starts.push(offset);
            lines.push(line.to_owned());
        }
        after_cr = part.ends_with('\r');
        offset += part.encode_utf16().count();
    }

    let mut result = Vec::new();
    for ((line, mut location), spans) in lines.iter().zip(starts).zip(highlight(language, &lines)) {
        let mut cursor = 0;
        for (range, token) in spans {
            // Multi-line comments and strings can contain empty lines.
            if range.is_empty() {
                continue;
            }
            if result.len() == MAX_RUNS {
                return None;
            }
            // Walk each byte once. Invalid, overlapping or non-boundary
            // ranges from a lexer cause a plain display of the entire file.
            location += line.get(cursor..range.start)?.encode_utf16().count();
            let length = line.get(range.clone())?.encode_utf16().count();
            result.push(Run {
                start: u32::try_from(location).ok()?,
                length: u32::try_from(length).ok()?,
                color: color(token),
            });
            location += length;
            cursor = range.end;
        }
    }
    Some(result)
}

pub(crate) struct Preview {
    name: String,
    text: String,
    runs: Vec<Run>,
}

impl Preview {
    pub(super) fn file(path: &str, text: String) -> Self {
        let name = path.rsplit('/').next().unwrap_or_default();
        Self {
            name: name.to_owned(),
            runs: runs(name, &text).unwrap_or_default(),
            text,
        }
    }

    // OCR and other non-file text use the same window. Even a code-like
    // title or a valid JSON body should not turn on syntax styling here.
    pub(super) fn plain(title: &str, text: String) -> Self {
        Self {
            name: title.to_owned(),
            text,
            runs: Vec::new(),
        }
    }

    #[cfg(all(target_os = "macos", feature = "fusion"))]
    pub(super) fn open(self) -> Result<(), String> {
        unsafe extern "C" {
            fn ec_text_preview_code(
                name: *const u8,
                name_len: usize,
                text: *const u8,
                len: usize,
                english: bool,
                runs: *const Run,
                count: usize,
            ) -> bool;
        }
        // SAFETY: AppKit copies all three borrowed buffers synchronously.
        if unsafe {
            ec_text_preview_code(
                self.name.as_ptr(),
                self.name.len(),
                self.text.as_ptr(),
                self.text.len(),
                cliphost_core::i18n::is_english(),
                self.runs.as_ptr(),
                self.runs.len(),
            )
        } {
            Ok(())
        } else {
            Err(
                cliphost_core::i18n::tr("无法显示文本预览。", "Cannot display the text preview.")
                    .to_owned(),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn styled(name: &str, text: &str) -> Vec<(String, u32)> {
        let utf16: Vec<_> = text.encode_utf16().collect();
        let mut end = 0;
        runs(name, text)
            .unwrap()
            .into_iter()
            .map(|run| {
                assert!(run.start >= end && run.length > 0);
                end = run.start + run.length;
                let slice = &utf16[run.start as usize..end as usize];
                (String::from_utf16(slice).unwrap(), run.color)
            })
            .collect()
    }

    #[test]
    fn macos_text_preview_preserves_utf16_positions_across_tabs_and_mixed_newlines() {
        let raw = "🎬中\r\n\tlet x = \"雪🎨\"; /* 注\r\n\r续 */\nfn Foo() { 42 }";
        let preview = Preview::file("/never/opened/example.RS", raw.to_owned());
        assert_eq!(preview.name, "example.RS");
        assert_eq!(preview.text, raw);
        assert_eq!(preview.runs[0].start, 6);
        assert_eq!(
            styled(&preview.name, raw),
            [
                ("let".into(), 1),
                ("\"雪🎨\"".into(), 2),
                ("/* 注".into(), 3),
                ("续 */".into(), 3),
                ("fn".into(), 1),
                ("Foo".into(), 5),
                ("42".into(), 4),
            ]
        );
    }

    #[test]
    fn macos_text_preview_handles_multiline_and_literal_markup_without_opening_paths() {
        let yaml = styled("file.yml", "label: \"a # 🎨\" # 中文");
        assert_eq!(yaml[1], ("\"a # 🎨\"".into(), 2));
        assert_eq!(yaml[2], ("# 中文".into(), 3));
        let html = styled("note.html", "<a href=\"https://example.invalid/\">中文</a>");
        assert_eq!(html[1], ("href".into(), 6));
        assert_eq!(html[2], ("\"https://example.invalid/\"".into(), 2));
        let py = styled("tool.py", "def x():\r\n  \"\"\"a\n\n🎨\"\"\" # done");
        assert_eq!(py[2], ("🎨\"\"\"".into(), 2));
        assert_eq!(
            styled("example.sql", "🎨 SeLeCt 1")[0],
            ("SeLeCt".into(), 1)
        );
        assert_eq!(styled("Dockerfile", "# 👋\n")[0].1, 3);
        assert_eq!(styled("readme.md", "# 标题\n")[0].1, 5);
        assert_eq!(styled("data.txt", "{\"value\":1}")[1].1, 4);
    }

    #[test]
    fn macos_text_preview_falls_back_atomically_without_trimming_plain_or_large_text() {
        assert!(runs("a.txt", "let x = 42;").is_none());
        assert!(Preview::plain("data.rs", "fn x() {}".into())
            .runs
            .is_empty());
        for text in [
            "fn ".repeat(MAX_BYTES / 3 + 1),
            "x".repeat(MAX_LINE_BYTES + 1),
            "let\n".repeat(MAX_LINES + 1),
            "1 2 3\n".repeat(MAX_RUNS / 3 + 1),
        ] {
            let preview = Preview::file("a.rs", text.clone());
            assert_eq!(preview.text, text);
            assert!(preview.runs.is_empty());
        }
        let at_limit = "1 2\r\n".repeat(MAX_LINES);
        assert_eq!(runs("a.rs", &at_limit).unwrap().len(), MAX_RUNS);
    }
}
