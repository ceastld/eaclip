//! Recovery is limited to a paste chord for which Windows accepted zero events.
//! Never replay a partial shortcut, typed text, Enter, or a copy command.
use super::{
    chord_inputs, finish_keyboard_inputs, modifiers_down, send_input_batch, sleep_input_delay,
    verify_clipboard_sequence, InputTarget,
};
use crate::i18n::tr;
use windows::Win32::{
    Foundation::{
        GetLastError, SetLastError, ERROR_ACCESS_DENIED, ERROR_SUCCESS, HWND, LPARAM, WPARAM,
    },
    System::{DataExchange::IsClipboardFormatAvailable, Ole::CF_UNICODETEXT},
    UI::{Input::KeyboardAndMouse::INPUT, WindowsAndMessaging::*},
};

pub(super) fn send(
    target: InputTarget,
    shift_insert: bool,
    expected_sequence: Option<u32>,
    mut guard: impl FnMut() -> Result<(), String>,
) -> Result<(), String> {
    let inputs = if shift_insert {
        chord_inputs(true, false, 0x2d)
    } else {
        chord_inputs(false, true, 0x56)
    };
    let sequence = expected_sequence.unwrap_or_else(crate::clipboard::sequence_number);
    let focus = focused_control(target);
    let mut check = || {
        guard()?;
        // A retry must never activate a window or follow the user into another field.
        target.verify()?;
        verify_clipboard_sequence(Some(sequence), crate::clipboard::sequence_number())
    };
    check()?;
    let recheck = || {
        check()?;
        if sequence == 0 || focus.is_none() {
            return Err(manual_paste_hint(shift_insert));
        }
        verify_retry_focus(focus, focused_control(target), modifiers_down())
    };
    let mut last_error = 0;
    let send_batch = |batch: &[INPUT]| {
        unsafe {
            SetLastError(ERROR_SUCCESS);
        }
        let sent = send_input_batch(batch);
        if sent == 0 {
            last_error = unsafe { GetLastError() }.0;
        }
        sent
    };
    let result = send_with_recovery(&inputs, send_batch, recheck, sleep_input_delay, || {
        // Shift+Insert is an explicit application-specific choice. Do not
        // translate it into an edit-control command.
        if let Some(hwnd) = focus.filter(|_| !shift_insert) {
            let eligible = unsafe {
                IsWindowVisible(hwnd).as_bool()
                    && IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok()
            };
            if eligible && paste_to_text_edit(hwnd)? {
                return Ok(());
            }
        }
        Err(manual_paste_hint(shift_insert))
    });
    if result.is_err() {
        // Windows does not reliably report why SendInput was blocked. Never
        // record the clipboard payload, window title or selected text.
        tracing::warn!(shift_insert, last_error, "Paste shortcut did not complete");
    }
    result
}

fn verify_retry_focus(
    original: Option<HWND>,
    current: Option<HWND>,
    held: bool,
) -> Result<(), String> {
    if original.is_none() || original != current {
        return Err(tr("焦点已变化，已停止粘贴。", "Focus changed. Paste stopped.").into());
    }
    if held {
        return Err(tr(
            "请松开修饰键后重新粘贴。",
            "Release modifier keys and paste again.",
        )
        .into());
    }
    Ok(())
}

fn send_with_recovery(
    inputs: &[INPUT],
    mut send: impl FnMut(&[INPUT]) -> u32,
    mut recheck: impl FnMut() -> Result<(), String>,
    mut wait: impl FnMut(u64),
    fallback: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    for delay in [0, 35, 85] {
        if delay != 0 {
            wait(delay);
            recheck()?;
        }
        let sent = send(inputs);
        if sent != 0 {
            return finish_keyboard_inputs(inputs, sent as usize, send);
        }
    }
    recheck()?;
    fallback()
}

fn manual_paste_hint(shift_insert: bool) -> String {
    let key = if shift_insert {
        "Shift+Insert"
    } else {
        "Ctrl+V"
    };
    format!(
        "{} {key}",
        tr("自动粘贴受阻，请手动按", "Auto-paste blocked. Press")
    )
}

fn focused_control(target: InputTarget) -> Option<HWND> {
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetGUIThreadInfo(0, &mut info).ok()?;
        if info.hwndActive.0 as isize != target.hwnd()
            || info.hwndFocus.0.is_null()
            || info.flags.0 & (GUI_INMENUMODE.0 | GUI_POPUPMENUMODE.0 | GUI_SYSTEMMENUMODE.0) != 0
            || GetAncestor(info.hwndFocus, GA_ROOT) != info.hwndActive
        {
            return None;
        }
    }
    Some(info.hwndFocus)
}

// WM_PASTE is a text edit command, not a general substitute for Ctrl+V.
// A timeout has an unknown outcome, so never issue another command afterwards.
fn paste_to_text_edit(hwnd: HWND) -> Result<bool, String> {
    let class = crate::explorer::window_class_name(hwnd.0 as i64);
    if !matches!(
        class.to_ascii_lowercase().as_str(),
        "edit" | "richedit" | "richedit20a" | "richedit20w" | "richedit50w"
    ) {
        return Ok(false);
    }
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE);
        if style & (ES_READONLY | ES_PASSWORD | WS_DISABLED.0 as i32) != 0 {
            return Ok(false);
        }
        SetLastError(ERROR_SUCCESS);
        if SendMessageTimeoutW(
            hwnd,
            WM_PASTE,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
            150,
            None,
        )
        .0 != 0
        {
            return Ok(true);
        }
        if GetLastError() == ERROR_ACCESS_DENIED {
            return Ok(false);
        }
        Err(tr(
            "未确认粘贴结果，请先检查目标窗口。",
            "Check the target before pasting again.",
        )
        .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::KEYEVENTF_KEYUP;

    // Intercept WM_PASTE in an owned message-only window, so this can run
    // headlessly and never opens or changes the system clipboard.
    #[test]
    fn paste_fallback_delivers_once_only_to_writable_edits() {
        use std::cell::Cell;
        use windows::{
            core::w,
            Win32::{
                Foundation::LRESULT,
                UI::Shell::{DefSubclassProc, SetWindowSubclass},
            },
        };
        unsafe extern "system" fn probe(
            hwnd: HWND,
            msg: u32,
            w: WPARAM,
            l: LPARAM,
            _: usize,
            data: usize,
        ) -> LRESULT {
            if msg == WM_PASTE {
                let count = &*(data as *const Cell<usize>);
                count.set(count.get() + 1);
                return LRESULT(0);
            }
            DefSubclassProc(hwnd, msg, w, l)
        }
        for (class, style, expected) in [
            (w!("EDIT"), 0, true),
            (w!("EDIT"), ES_READONLY, false),
            (w!("EDIT"), ES_PASSWORD, false),
            (w!("EDIT"), WS_DISABLED.0 as i32, false),
            (w!("STATIC"), 0, false),
        ] {
            unsafe {
                let count = Cell::new(0usize);
                let hwnd = CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    class,
                    w!(""),
                    WINDOW_STYLE(style as u32),
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    None,
                    None,
                    None,
                )
                .unwrap();
                assert!(
                    SetWindowSubclass(hwnd, Some(probe), 1, &count as *const _ as usize).as_bool()
                );
                let result = send_with_recovery(
                    &chord_inputs(false, true, 0x56),
                    |_| 0,
                    || Ok(()),
                    |_| {},
                    || {
                        if paste_to_text_edit(hwnd)? {
                            Ok(())
                        } else {
                            Err("unsupported".into())
                        }
                    },
                );
                DestroyWindow(hwnd).unwrap();
                assert_eq!(result.is_ok(), expected, "{result:?}");
                assert_eq!(count.get(), usize::from(expected));
            }
        }
    }

    #[test]
    fn retry_requires_the_same_focused_control_and_released_modifiers() {
        let original = Some(HWND(1usize as *mut _));
        let other = Some(HWND(2usize as *mut _));
        for (current, held) in [(other, false), (None, false), (original, true)] {
            let mut sends = 0;
            let result = send_with_recovery(
                &chord_inputs(false, true, 0x56),
                |_| {
                    sends += 1;
                    0
                },
                || verify_retry_focus(original, current, held),
                |_| {},
                || panic!("unsafe fallback"),
            );
            assert!(result.is_err());
            assert_eq!(sends, 1);
        }
        verify_retry_focus(original, original, false).unwrap();
    }

    #[test]
    fn zero_events_retry_only_the_same_shortcut_and_stop_on_success() {
        for shift in [false, true] {
            let inputs = chord_inputs(shift, !shift, if shift { 0x2d } else { 0x56 });
            for blocked in 0..=2 {
                let mut calls = 0;
                let mut delays = Vec::new();
                let mut checks = 0;
                send_with_recovery(
                    &inputs,
                    |batch| {
                        assert_eq!(batch.as_ptr(), inputs.as_ptr());
                        calls += 1;
                        if calls <= blocked {
                            0
                        } else {
                            batch.len() as u32
                        }
                    },
                    || {
                        checks += 1;
                        Ok(())
                    },
                    |delay| delays.push(delay),
                    || panic!("a successful paste cannot be replayed"),
                )
                .unwrap();
                assert_eq!(calls, blocked + 1);
                assert_eq!(checks, blocked);
                assert_eq!(delays, [35, 85][..blocked]);
            }
        }
    }

    #[test]
    fn partial_paste_even_after_zero_only_releases_keys() {
        let chord = chord_inputs(false, true, 0x56);
        for accepted in 1..=3 {
            for blocked in 0..=2 {
                let mut calls = 0;
                let error = send_with_recovery(
                    &chord,
                    |batch| {
                        calls += 1;
                        if calls <= blocked {
                            return 0;
                        }
                        if calls == blocked + 1 {
                            return accepted;
                        }
                        assert!(batch.iter().all(|event| unsafe {
                            event.Anonymous.ki.dwFlags.contains(KEYEVENTF_KEYUP)
                        }));
                        batch.len() as u32
                    },
                    || Ok(()),
                    |_| {},
                    || panic!("partial paste replayed"),
                )
                .unwrap_err();
                assert!(error.contains(&format!("{accepted}/4 events")));
                assert_eq!(calls, blocked + 2);
            }
        }
    }

    #[test]
    fn retries_and_edit_fallback_stop_on_retired_request_or_changed_clipboard() {
        for stop in 1..=3 {
            for retired in [true, false] {
                let mut checks = 0;
                let mut attempts = 0;
                let error = send_with_recovery(
                    &chord_inputs(false, true, 0x56),
                    |_| {
                        attempts += 1;
                        0
                    },
                    || {
                        checks += 1;
                        if checks != stop {
                            return Ok(());
                        }
                        if retired {
                            Err("retired".into())
                        } else {
                            verify_clipboard_sequence(Some(9), 10)
                        }
                    },
                    |_| {},
                    || panic!("stale paste"),
                )
                .unwrap_err();
                assert!(error == "retired" || error.contains("剪贴板内容已变化"));
                assert_eq!(attempts, stop);
            }
        }
    }

    #[test]
    fn persistent_zero_events_use_a_single_fallback_and_propagate_failure() {
        let mut attempts = 0;
        let mut checks = 0;
        let error = send_with_recovery(
            &chord_inputs(false, true, 0x56),
            |_| {
                attempts += 1;
                0
            },
            || {
                checks += 1;
                Ok(())
            },
            |_| {},
            || Err(manual_paste_hint(false)),
        )
        .unwrap_err();
        assert_eq!((attempts, checks), (3, 3));
        assert!(error.contains("Ctrl+V"));
        assert!(manual_paste_hint(true).contains("Shift+Insert"));
    }
}
