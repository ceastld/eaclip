//! Vision ranges use UTF-16. Compute the copy decisions once on the OCR
//! worker. No rewritten text or alternate selection coordinates are retained.
use crate::{
    geometry::Rect,
    recognition::{
        layout::{CopyLayoutMode, CopySpanKind},
        HorizontalDirection, RecognizedLine, RecognizedText, RecognizedWord,
    },
};

const MAX_UNITS: usize = 100 * 1024;
const MAX_LINES: usize = 4096;
const MAX_BOXES: usize = MAX_LINES + 16384;

#[derive(Clone, Copy)]
#[repr(C)]
struct Measured {
    start: u32,
    length: u32,
    word: u32,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

fn decisions(text: &str, boxes: &[Measured], units: usize) -> Option<Vec<u8>> {
    if text.contains(['\r', '\0']) || text.encode_utf16().count() != units {
        return None;
    }
    let mut offsets = vec![usize::MAX; units + 1];
    let mut offset = 0;
    for (i, c) in text.char_indices() {
        offsets[offset] = i;
        offset += c.len_utf16();
    }
    offsets[units] = text.len();
    let mut source = RecognizedText {
        text: text.to_owned(),
        lines: Vec::new(),
        regions: Vec::new(),
        words: Vec::new(),
    };
    let mut next_line = 0;
    let mut next_word = 0;
    let mut previous_right = 0;
    let ltr = HorizontalDirection::LeftToRight;
    for m in boxes {
        let end = m.start.checked_add(m.length)? as usize;
        let from = *offsets.get(m.start as usize)?;
        let to = *offsets.get(end)?;
        let value = text.get(from..to)?;
        let rect = Rect {
            x: m.x,
            y: m.y,
            width: m.width,
            height: m.height,
        };
        if value.is_empty() || value.contains('\n') || !rect.valid(32768, 32768) {
            return None;
        }
        match m.word {
            0 if from == next_line && source.lines.len() < MAX_LINES => {
                if to < text.len() && text.as_bytes()[to] != b'\n' {
                    return None;
                }
                next_line = to + 1;
                next_word = from;
                previous_right = rect.x;
                // Vision only provides a bounding rectangle here. Keep the
                // original breaks for text with possible RTL reading order.
                let rtl = value.chars().any(|c| {
                    matches!(c,
                    '\u{0590}'..='\u{08ff}' | '\u{200f}' | '\u{202a}'..='\u{202e}' |
                    '\u{2066}'..='\u{2069}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}')
                });
                source.lines.push(RecognizedLine {
                    text: value.to_owned(),
                    rect: Some(rect),
                    horizontal_direction: if rtl {
                        HorizontalDirection::RightToLeft
                    } else {
                        ltr
                    },
                    geometry: None,
                    graphemes: None,
                });
            }
            1 if from >= next_word && to < next_line && rect.x >= previous_right => {
                let line = source.lines.len().checked_sub(1)?;
                if rect.intersection(source.lines[line].rect?) != Some(rect) {
                    return None;
                }
                next_word = to;
                previous_right = rect.x + rect.width;
                source.regions.push(rect);
                source.words.push(RecognizedWord {
                    text: value.to_owned(),
                    rect,
                    line,
                    horizontal_direction: ltr,
                    geometry: None,
                });
            }
            _ => return None,
        }
    }
    if next_line != text.len() + 1 {
        return None;
    }
    let mapped = source
        .copy_layout()
        .copy_mapped(0..text.len(), CopyLayoutMode::Auto)
        .ok()?;
    let mut out = vec![0; units];
    let mut index = 0;
    for span in mapped.spans {
        let original = text.get(span.source_range)?;
        if span.kind == CopySpanKind::LineJoin {
            if original != "\n" {
                return None;
            }
            *out.get_mut(index)? = match mapped.text.get(span.output_range)? {
                "" => 1,
                " " => 2,
                _ => return None,
            };
        }
        index += original.encode_utf16().count();
    }
    (index == units).then_some(out)
}

#[no_mangle]
unsafe extern "C" fn rustshot_macos_paragraph_breaks(
    bytes: *const u8,
    length: usize,
    boxes: *const Measured,
    count: usize,
    output: *mut u8,
    units: usize,
) -> bool {
    if bytes.is_null()
        || boxes.is_null()
        || !boxes.is_aligned()
        || output.is_null()
        || !(1..=MAX_UNITS * 4).contains(&length)
        || !(2..=MAX_BOXES).contains(&count)
        || !(1..=MAX_UNITS).contains(&units)
    {
        return false;
    }
    // AppKit owns separate, live buffers for this synchronous request.
    let result = std::panic::catch_unwind(|| {
        let bytes = unsafe { std::slice::from_raw_parts(bytes, length) };
        let boxes = unsafe { std::slice::from_raw_parts(boxes, count) };
        decisions(std::str::from_utf8(bytes).ok()?, boxes, units)
    });
    if let Ok(Some(flags)) = result {
        unsafe { std::ptr::copy_nonoverlapping(flags.as_ptr(), output, units) };
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<Measured> {
        let mut start = 0;
        text.split('\n')
            .enumerate()
            .map(|(row, line)| {
                let length = line.encode_utf16().count() as u32;
                let entry = Measured {
                    start,
                    length,
                    word: 0,
                    x: 10,
                    y: 10 + row as u32 * 26,
                    width: 240,
                    height: 20,
                };
                start += length + 1;
                entry
            })
            .collect()
    }

    fn flags(text: &str, boxes: &[Measured]) -> Vec<u8> {
        let mut output = vec![255; text.encode_utf16().count()];
        assert!(unsafe {
            rustshot_macos_paragraph_breaks(
                text.as_ptr(),
                text.len(),
                boxes.as_ptr(),
                boxes.len(),
                output.as_mut_ptr(),
                output.len(),
            )
        });
        output
    }

    #[test]
    fn macos_paragraph_keeps_utf16_offsets_and_cjk_punctuation() {
        for (text, join) in [
            ("Alpha 🎨\nBravo beta", 2),
            ("first e\u{301} 👩‍💻\nsecond line", 2),
            ("这是第一行，\n后面继续。", 1),
            ("wrapped alpha-\nbetical", 1),
            ("1. List item\n2. Another", 0),
            ("value = 1;\nnext();", 0),
            ("first | second\nthird | fourth", 0),
            ("مرحبا بالعالم\nEnglish prose", 0),
        ] {
            let rows = lines(text);
            let mut expected = vec![0; text.encode_utf16().count()];
            expected[rows[0].length as usize] = join;
            assert_eq!(flags(text, &rows), expected, "{text}");
        }
    }

    #[test]
    fn macos_paragraph_never_crosses_columns_or_wide_gaps() {
        let text = "left right\nmore prose";
        let mut rows = lines(text);
        assert_eq!(flags(text, &rows)[10], 2);
        rows[1].x = 300;
        assert_eq!(flags(text, &rows)[10], 0);
        rows[1].x = 10;
        rows[1].y = 80;
        assert_eq!(flags(text, &rows)[10], 0);
        let rows = lines(text);
        let left = Measured {
            word: 1,
            length: 4,
            width: 48,
            ..rows[0]
        };
        let right = Measured {
            word: 1,
            start: 5,
            length: 5,
            x: 200,
            width: 50,
            ..rows[0]
        };
        assert_eq!(flags(text, &[rows[0], left, right, rows[1]])[10], 0);
    }

    #[test]
    fn macos_paragraph_rejects_split_surrogates_invalid_boxes_and_truncated_output() {
        let text = "Alpha 🎨\nBravo beta";
        let rows = lines(text);
        let units = text.encode_utf16().count();
        for invalid in [
            Measured {
                length: 7,
                ..rows[0]
            },
            Measured {
                start: u32::MAX,
                ..rows[0]
            },
            Measured {
                width: 0,
                ..rows[0]
            },
            Measured {
                height: u32::MAX,
                ..rows[0]
            },
            Measured { word: 1, ..rows[0] },
        ] {
            assert!(decisions(text, &[invalid, rows[1]], units).is_none());
        }
        let mut output = vec![255; units];
        for (length, count, capacity) in [
            (text.len(), rows.len(), units - 1),
            (text.len(), MAX_BOXES + 1, units),
            (MAX_UNITS * 4 + 1, rows.len(), units),
        ] {
            assert!(!unsafe {
                rustshot_macos_paragraph_breaks(
                    text.as_ptr(),
                    length,
                    rows.as_ptr(),
                    count,
                    output.as_mut_ptr(),
                    capacity,
                )
            });
            assert!(output.iter().all(|&b| b == 255));
        }
    }
}
