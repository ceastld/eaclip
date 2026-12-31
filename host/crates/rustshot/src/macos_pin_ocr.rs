//! Vision supplies NSStrings. Classify the same logical lines as Windows,
//! then return NSRange offsets in UTF-16, never byte offsets or text copies.
use crate::ocr_sensitive_formats::{classify_line, SensitiveKind, MAX_CANDIDATES};

#[path = "macos_ocr_filter.rs"]
mod editor_filter;

#[repr(C)]
#[derive(Default, Clone, Copy, Debug, PartialEq)]
struct Match {
    start: u32,
    length: u32,
    kind: u32,
}

#[no_mangle]
unsafe extern "C" fn rustshot_pin_matches(
    bytes: *const u8,
    length: usize,
    output: *mut Match,
    capacity: usize,
) -> i32 {
    if bytes.is_null() || output.is_null() || length > 16_384 || capacity > MAX_CANDIDATES {
        return -1;
    }
    std::panic::catch_unwind(|| {
        // Both buffers belong to the synchronous caller, for this line only.
        let raw = unsafe { std::slice::from_raw_parts(bytes, length) };
        let Ok(line) = std::str::from_utf8(raw) else {
            return -1;
        };
        let Some(found) = classify_line(line) else {
            return -1;
        };
        if found.len() > capacity {
            return -1;
        }
        for (index, (kind, range)) in found.iter().enumerate() {
            let hit = Match {
                start: line[..range.start].encode_utf16().count() as u32,
                length: line[range.clone()].encode_utf16().count() as u32,
                kind: match kind {
                    SensitiveKind::Email => 1,
                    SensitiveKind::Phone => 2,
                    SensitiveKind::NationalId => 3,
                },
            };
            unsafe { output.add(index).write(hit) };
        }
        found.len() as i32
    })
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_pin_formats_return_utf16_ranges_and_verified_ids() {
        let line = "测试 🎨：a@example.org，电话：138-0000-1234，证件 11010519491231002X";
        let mut ranges = [Match::default(); 3];
        let n = unsafe { rustshot_pin_matches(line.as_ptr(), line.len(), ranges.as_mut_ptr(), 3) };
        assert_eq!(n, 3);
        let utf16: Vec<_> = line.encode_utf16().collect();
        for (i, expected) in ["a@example.org", "138-0000-1234", "11010519491231002X"]
            .iter()
            .enumerate()
        {
            let hit = ranges[i];
            assert_eq!(hit.kind, i as u32 + 1);
            assert_eq!(
                String::from_utf16(&utf16[hit.start as usize..(hit.start + hit.length) as usize])
                    .unwrap(),
                *expected
            );
        }
        assert!(classify_line("110105194912310021").unwrap().is_empty());
    }

    #[test]
    fn macos_smart_review_enforces_remaining_match_budget_across_lines() {
        fn matches(line: &str, output: &mut [Match]) -> i32 {
            unsafe {
                rustshot_pin_matches(line.as_ptr(), line.len(), output.as_mut_ptr(), output.len())
            }
        }

        let mut out = [Match::default(); MAX_CANDIDATES];
        let first = "a@example.org ".repeat(MAX_CANDIDATES - 1);
        let used = matches(&first, &mut out);
        assert_eq!(used, (MAX_CANDIDATES - 1) as i32);
        let rest = &mut out[used as usize..];
        assert_eq!(matches("a@example.org b@example.com", rest), -1);
        assert_eq!(rest[0], Match::default());
        assert_eq!(matches("🎨 b@example.com", rest), 1);
        assert_eq!(rest[0].start, 3);
        assert_eq!(matches("no matches", &mut []), 0);
        assert_eq!(matches("a@example.org", &mut []), -1);
    }

    #[test]
    fn macos_pin_matches_refuse_partial_output_and_bad_input() {
        let mut out = Match::default();
        let two = "a@example.org b@example.com";
        unsafe {
            assert_eq!(
                rustshot_pin_matches(two.as_ptr(), two.len(), &mut out, 1),
                -1
            );
            assert_eq!(rustshot_pin_matches([0xff].as_ptr(), 1, &mut out, 1), -1);
            assert_eq!(rustshot_pin_matches(two.as_ptr(), 16_385, &mut out, 1), -1);
        }
        assert_eq!(out, Match::default());
    }
}
