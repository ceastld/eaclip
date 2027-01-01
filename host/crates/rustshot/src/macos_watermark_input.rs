//! AppKit owns the field editor, the image and the immutable output tiles.
//! Text normalization, preview lifetime and the undo clock are shared with GPUI.
use crate::{
    watermark_edit::{EditKind, HistoryToken, WatermarkEdit},
    watermark_input::{field_width, single_line},
};
use std::time::Duration;

const LIMIT: usize = 4096;

// Strings are borrowed for a single call. Never decode an incomplete surrogate
// or silently truncate a paste to fit the field.
unsafe fn read_line(source: *const u16, count: usize) -> Option<String> {
    if count == 0 {
        return Some(String::new());
    }
    if source.is_null() || !source.is_aligned() || count > LIMIT {
        return None;
    }
    let units = unsafe { std::slice::from_raw_parts(source, count) };
    Some(single_line(&String::from_utf16(units).ok()?))
}

/// The caller supplies count readable and capacity writable UTF-16 units.
/// On an invalid buffer or malformed input leave the destination untouched.
#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_watermark_line(
    source: *const u16,
    count: usize,
    out: *mut u16,
    capacity: usize,
) -> usize {
    let Some(text) = (unsafe { read_line(source, count) }) else {
        return usize::MAX;
    };
    let length = text.encode_utf16().count();
    if length == 0 {
        return 0;
    }
    if length > capacity || out.is_null() || !out.is_aligned() {
        return usize::MAX;
    }
    for (i, unit) in text.encode_utf16().enumerate() {
        unsafe { out.add(i).write(unit) };
    }
    length
}

#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_watermark_field_width(wide: bool) -> f32 {
    field_width(wide)
}

#[derive(Default)]
struct Session {
    edit: WatermarkEdit,
    last: Option<HistoryToken>,
}

const BIND: u32 = 0;
const PREVIEW: u32 = 1;
const FINISH: u32 = 2;
const TEXT: u32 = 3;
const STYLE: u32 = 4;

const INVALID: u32 = 0;
const UNCHANGED: u32 = 1;
const RECORD: u32 = 2;
const MERGE: u32 = 3;

impl Session {
    fn update(&mut self, command: u32, text: &str, time: Duration) -> u32 {
        let binding = self.edit.binding();
        match command {
            BIND => {
                self.edit.bind((!text.is_empty()).then_some(1), text);
                self.last = None;
                UNCHANGED
            }
            PREVIEW => match self.edit.set_preview(binding, text) {
                Ok(()) => UNCHANGED,
                Err(_) => INVALID,
            },
            FINISH => {
                let _ = self.edit.cancel_preview(binding);
                self.edit.break_history();
                self.last = None;
                UNCHANGED
            }
            TEXT | STYLE => {
                // The caller has already rendered/validated this replacement.
                let change = if command == TEXT {
                    self.edit.prepare_text(binding, text, time)
                } else {
                    self.edit.prepare_style(binding, true, time)
                };
                let Ok(change) = change else { return INVALID };
                let Some(change) = change else {
                    let _ = self.edit.cancel_preview(binding);
                    return UNCHANGED;
                };
                let created = (change.kind == EditKind::Create).then_some(1);
                let group = change.history;
                let merge = group.is_some() && group == self.last;
                if self.edit.acknowledge(change, created).is_err() {
                    return INVALID;
                }
                self.last = group;
                if merge {
                    MERGE
                } else {
                    RECORD
                }
            }
            _ => INVALID,
        }
    }
}

#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_watermark_begin() -> *mut Session {
    Box::into_raw(Box::default())
}

/// Only the owning main-thread toolbar may pass this handle, once, at teardown.
#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_watermark_end(handle: *mut Session) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle) });
    }
}

/// The caller holds the only live reference to the session and supplies
/// count readable UTF-16 units. No pointers to native strings are retained.
#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_watermark_event(
    handle: *mut Session,
    command: u32,
    source: *const u16,
    count: usize,
    seconds: f64,
) -> u32 {
    let Some(session) = (unsafe { handle.as_mut() }) else {
        return INVALID;
    };
    let Ok(time) = Duration::try_from_secs_f64(seconds) else {
        return INVALID;
    };
    let Some(text) = (unsafe { read_line(source, count) }) else {
        return INVALID;
    };
    session.update(command, &text, time)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr;

    #[test]
    fn macos_watermark_line_preserves_composed_text_and_rejects_invalid_utf16() {
        let input: Vec<_> = "中文\r\n🦀\tA\u{85}e\u{301}\0".encode_utf16().collect();
        let mut out = [0xabcd; 32];
        let write = |input: &[u16], out: &mut [u16]| unsafe {
            rustshot_watermark_line(input.as_ptr(), input.len(), out.as_mut_ptr(), out.len())
        };
        let n = write(&input, &mut out);
        assert_eq!(String::from_utf16(&out[..n]).unwrap(), "中文 🦀 A e\u{301}");
        let snapshot = out;
        assert_eq!(write(&input, &mut out[..2]), usize::MAX);
        assert_eq!(write(&[0xd800], &mut out), usize::MAX);
        assert_eq!(write(&[42; LIMIT + 1], &mut out), usize::MAX);
        assert_eq!(write(&[], &mut out), 0);
        assert_eq!(out, snapshot);
        assert_eq!(rustshot_watermark_field_width(false), 120.);
        assert_eq!(rustshot_watermark_field_width(true), 168.);
    }

    #[test]
    fn macos_watermark_commits_use_the_windows_creation_and_grouping_boundaries() {
        let mut session = Session::default();
        let mut send = |cmd, text, ms| session.update(cmd, text, Duration::from_millis(ms));
        assert_eq!(send(BIND, "", 0), UNCHANGED);
        assert_eq!(send(STYLE, "", 0), UNCHANGED);
        assert_eq!(send(TEXT, " ", 1), UNCHANGED);
        assert_eq!(send(PREVIEW, "zhong", 4), UNCHANGED);
        assert_eq!(send(TEXT, "中", 5), RECORD);
        assert_eq!(send(TEXT, "中文", 8), RECORD);
        assert_eq!(send(STYLE, "", 2008), MERGE);
        assert_eq!(send(TEXT, "中文", 2700), UNCHANGED);
        assert_eq!(send(TEXT, "中文稿", 4009), RECORD);
        assert_eq!(send(FINISH, "", 4010), UNCHANGED);
        assert_eq!(send(TEXT, "新稿", 4011), RECORD);
        assert_eq!(send(TEXT, "", 4012), MERGE);
        assert_eq!(send(BIND, "旧稿", 4013), UNCHANGED);
        assert_eq!(send(TEXT, "新稿", 4014), RECORD);
    }

    #[test]
    fn macos_watermark_fields_isolate_marked_text_and_invalid_commands() {
        let session = rustshot_watermark_begin();
        let update = |command, input: &str, seconds| {
            let text: Vec<_> = input.encode_utf16().collect();
            unsafe {
                rustshot_watermark_event(session, command, text.as_ptr(), text.len(), seconds)
            }
        };
        assert_eq!(update(BIND, "原文", 0.), UNCHANGED);
        assert_eq!(update(PREVIEW, "候选", 1.), UNCHANGED);
        assert_eq!(update(TEXT, "错误", f64::NAN), INVALID);
        assert_eq!(update(99, "错误", 2.), INVALID);
        unsafe {
            assert_eq!((*session).edit.display_text(), "候选");
            assert_eq!((*session).edit.committed_text(), "原文");
            assert_eq!(
                rustshot_watermark_event(session, TEXT, ptr::null(), 1, 3.),
                INVALID
            );
        }
        assert_eq!(update(FINISH, "", 4.), UNCHANGED);
        unsafe {
            assert_eq!((*session).edit.display_text(), "原文");
            rustshot_watermark_end(session);
        }
    }
}
