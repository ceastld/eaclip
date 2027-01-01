//! Font names travel with the document; native indexes do not. Both hosts
//! expose the same ordered glyph controls and bundled icon names.
pub(crate) fn font_name_valid(name: &str) -> bool {
    !name.is_empty() && name.len() <= 256 && !name.chars().any(char::is_control)
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(crate) enum Glyph {
    Bold,
    Italic,
    Underline,
    Strike,
}
pub(crate) const GLYPHS: [Glyph; 4] = [Glyph::Bold, Glyph::Italic, Glyph::Underline, Glyph::Strike];

impl Glyph {
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Bold => "bold",
            Self::Italic => "italic",
            Self::Underline => "underline",
            Self::Strike => "strike",
        }
    }
    pub(crate) fn label(self, chinese: bool) -> &'static str {
        let (zh, en) = match self {
            Self::Bold => ("粗体", "Bold"),
            Self::Italic => ("斜体", "Italic"),
            Self::Underline => ("下划线", "Underline"),
            Self::Strike => ("删除线", "Strikethrough"),
        };
        if chinese {
            zh
        } else {
            en
        }
    }
}

#[cfg(any(target_os = "macos", test))]
#[no_mangle]
unsafe extern "C" fn rustshot_text_glyph(
    index: usize,
    label: bool,
    chinese: bool,
    out: *mut u8,
    capacity: usize,
) -> bool {
    let Some(glyph) = GLYPHS.get(index) else {
        return false;
    };
    let text = if label {
        glyph.label(chinese)
    } else {
        glyph.id()
    };
    if out.is_null() || text.len() >= capacity {
        return false;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(text.as_ptr(), out, text.len());
        out.add(text.len()).write(0);
    }
    true
}

#[cfg(any(target_os = "macos", test))]
#[no_mangle]
unsafe extern "C" fn rustshot_text_font_allowed(bytes: *const u8, len: usize) -> bool {
    if bytes.is_null() || !(1..=256).contains(&len) {
        return false;
    }
    let Ok(name) = std::str::from_utf8(unsafe { std::slice::from_raw_parts(bytes, len) }) else {
        return false;
    };
    // Only user-facing local family names are eligible, never hidden system
    // faces, a font file path, a collection URL or a string of whitespace.
    font_name_valid(name)
        && name.trim() == name
        && !name.starts_with('.')
        && !name.contains(['/', '\\', ':', '\u{2028}', '\u{2029}'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_family_names_are_bounded_utf8_and_not_paths() {
        let allowed = |name: &str| unsafe { rustshot_text_font_allowed(name.as_ptr(), name.len()) };
        for name in ["Menlo", "苹方-简", "Hiragino Sans", "Helvetica Neue"] {
            assert!(font_name_valid(name) && allowed(name));
        }
        for name in [
            "",
            " ",
            ".SF NS",
            "File\nName",
            "A\0B",
            "/font.ttf",
            "dir\\file",
            "https://font",
            "A\u{2028}B",
        ] {
            assert!(!allowed(name));
        }
        assert!(allowed(&"A".repeat(256)));
        assert!(!allowed(&"汉".repeat(86)));
        assert!(!unsafe { rustshot_text_font_allowed([0xff].as_ptr(), 1) });
    }

    #[test]
    fn glyph_commands_use_the_same_order_and_labels_on_both_hosts() {
        for (i, id) in ["bold", "italic", "underline", "strike"].iter().enumerate() {
            let mut out = [0u8; 32];
            assert!(unsafe { rustshot_text_glyph(i, false, false, out.as_mut_ptr(), out.len()) });
            assert_eq!(
                std::ffi::CStr::from_bytes_until_nul(&out)
                    .unwrap()
                    .to_bytes(),
                id.as_bytes()
            );
            assert_ne!(GLYPHS[i].label(false), GLYPHS[i].label(true));
            assert!(!unsafe { rustshot_text_glyph(i, false, false, out.as_mut_ptr(), id.len()) });
        }
        assert!(!unsafe { rustshot_text_glyph(4, true, false, std::ptr::null_mut(), 0) });
    }
}
