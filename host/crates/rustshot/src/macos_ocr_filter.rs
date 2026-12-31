//! The editor keeps Vision's UTF-16 text and boxes. Rust owns only the line
//! decisions and their undo history, shared with the Windows OCR panel.
use crate::geometry::Rect;
use crate::recognition::{HorizontalDirection, RecognizedLine, RecognizedText};
use std::ffi::c_void;

#[cfg(target_os = "macos")]
#[path = "ocr_result_filter.rs"]
mod ocr_result_filter;
#[cfg(target_os = "macos")]
#[path = "ocr_result_selection.rs"]
mod ocr_result_selection;
#[cfg(windows)]
use crate::{ocr_result_filter, ocr_result_selection};
use self::ocr_result_selection::ResultSelection;

const MAX_LINES: usize = 4096;

#[derive(Clone, Copy)]
#[repr(C)]
struct Area {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

fn suggestions(text: &str, boxes: &[Area]) -> Option<Vec<u8>> {
    if text.contains(['\r', '\0']) || text.encode_utf16().count() > 16384 {
        return None;
    }
    let mut lines = Vec::with_capacity(boxes.len());
    let mut words = text.split('\n');
    for area in boxes {
        let value = words.next()?;
        let rect = Rect {
            x: area.x,
            y: area.y,
            width: area.width,
            height: area.height,
        };
        if value.is_empty() || !rect.valid(32768, 32768) {
            return None;
        }
        // Vision supplied axis-aligned boxes, not reading directions.
        // Exclude possible RTL observations from layout evidence.
        let rtl = value.chars().any(|ch| {
            matches!(ch, '\u{0590}'..='\u{08ff}' | '\u{200f}' | '\u{202a}'..='\u{202e}' |
                '\u{2066}'..='\u{2069}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}')
        });
        lines.push(RecognizedLine {
            text: value.into(),
            rect: Some(rect),
            horizontal_direction: if rtl {
                HorizontalDirection::RightToLeft
            } else {
                HorizontalDirection::LeftToRight
            },
            geometry: None,
            graphemes: None,
        });
    }
    if words.next().is_some() {
        return None;
    }
    let result = RecognizedText {
        text: text.into(),
        lines,
        regions: Vec::new(),
        words: Vec::new(),
    };
    Some(ocr_result_filter::classify(&result).iter().map(|r| u8::from(r.is_some())).collect())
}

// All slices are borrowed for one synchronous call on the recognition worker.
#[no_mangle]
unsafe extern "C" fn rustshot_ocr_suggestions(
    text: *const u8, len: usize, boxes: *const Area, count: usize, out: *mut u8,
) -> bool {
    if text.is_null() || boxes.is_null() || out.is_null()
        || !(1..=65536).contains(&len) || !(1..=MAX_LINES).contains(&count)
    {
        return false;
    }
    std::panic::catch_unwind(|| {
        let text = std::str::from_utf8(unsafe { std::slice::from_raw_parts(text, len) }).ok()?;
        let flags = suggestions(text, unsafe { std::slice::from_raw_parts(boxes, count) })?;
        unsafe { out.copy_from_nonoverlapping(flags.as_ptr(), count) };
        Some(())
    }).ok().flatten().is_some()
}

struct Filter {
    count: usize,
    model: ResultSelection,
}

// All filter handles belong to a single AppKit form on the main thread.
#[no_mangle]
unsafe extern "C" fn rustshot_ocr_filter_new(flags: *const u8, count: usize) -> *mut c_void {
    if flags.is_null() || !(1..=MAX_LINES).contains(&count) {
        return std::ptr::null_mut();
    }
    let flags = unsafe { std::slice::from_raw_parts(flags, count) };
    let model = ResultSelection::new(flags.iter().map(|value| *value == 1).collect());
    Box::into_raw(Box::new(Filter { count, model })).cast()
}

#[no_mangle]
unsafe extern "C" fn rustshot_ocr_filter_free(handle: *mut c_void) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle.cast::<Filter>()) });
    }
}

// Exclude and restore refer to original line indices even when adjacent
// displayed rows are no longer neighbors. Flags 1/2 distinguish automatic
// filtering from the only rows eligible for explicit erasure.
#[no_mangle]
unsafe extern "C" fn rustshot_ocr_filter_change(
    handle: *mut c_void, action: u32, first: usize, end: usize, out: *mut u8, count: usize,
) -> u32 {
    if handle.is_null() || out.is_null() || first > end || end > count {
        return 0;
    }
    let filter = unsafe { &mut *handle.cast::<Filter>() };
    if count != filter.count {
        return 0;
    }
    let model = &mut filter.model;
    let changed = match action {
        1 => {
            model.replace_selection(first..end);
            model.exclude_selected()
        }
        2 => model.restore(first..end),
        3 => model.undo(),
        4 => model.set_auto_filter(!model.auto_filter),
        _ => false,
    };
    if !changed {
        return 0;
    }
    model.selected.clear();
    model.trim_undo(64);
    let state = unsafe { std::slice::from_raw_parts_mut(out, count) };
    for (i, byte) in state.iter_mut().enumerate() {
        *byte = u8::from(model.is_hidden(i)) + u8::from(model.is_manually_excluded(i));
    }
    1 | (u32::from(model.can_undo()) << 1) | (u32::from(model.auto_filter) << 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_ocr_filter_classifies_only_matching_vision_lines() {
        let text = "Keep the original reading order\nSmall details remain available\nRecovery keeps the source intact\n⚙";
        let mut boxes = [Area { x: 100, y: 100, width: 300, height: 20 }; 4];
        boxes[1].y = 130;
        boxes[2].y = 160;
        boxes[3] = Area { x: 500, y: 30, width: 8, height: 8 };
        assert_eq!(suggestions(text, &boxes), Some(vec![0, 0, 0, 1]));
        assert!(suggestions(text, &boxes[..3]).is_none());
        boxes[3].width = 0;
        assert!(suggestions(text, &boxes).is_none());
    }

    #[test]
    fn macos_ocr_filter_separates_manual_erase_from_automatic_and_undo() {
        let input = [0u8, 1, 0, 0];
        let handle = unsafe { rustshot_ocr_filter_new(input.as_ptr(), input.len()) };
        assert!(!handle.is_null());
        let mut state = [0u8; 4];
        let mut change = |op, first, end| {
            let result = unsafe { rustshot_ocr_filter_change(handle, op, first, end, state.as_mut_ptr(), 4) };
            (result, state)
        };
        assert_eq!(change(4, 0, 0), (5, [0, 1, 0, 0]));
        assert_eq!(change(1, 0, 3), (7, [2, 1, 2, 0]));
        assert_eq!(change(2, 1, 2), (7, [2, 0, 2, 0]));
        assert_eq!(change(3, 0, 0), (7, [2, 1, 2, 0]));
        assert_eq!(change(2, 0, 4), (7, [0; 4]));
        assert_eq!(change(1, 0, 5), (0, [0; 4]));
        assert_eq!(change(4, 0, 0), (3, [0; 4]));
        assert_eq!(change(4, 0, 0), (7, [0; 4]));
        unsafe { rustshot_ocr_filter_free(handle) };
    }
}
