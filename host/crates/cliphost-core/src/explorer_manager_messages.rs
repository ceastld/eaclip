//! Owned message-only windows. No manager discovery, visible UI, desktop input or clipboard.
use super::*;
use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, HMENU, WS_CHILD};

unsafe extern "system" fn fixture(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_USER + 50 {
        return match w.0 {
            1000 => LRESULT(2),
            9 | 10 => LRESULT(
                unsafe { GetDlgItem(hwnd, w.0 as i32) }
                    .unwrap_or_default()
                    .0 as isize,
            ),
            _ => LRESULT(0),
        };
    }
    if msg != WM_COPYDATA || l.0 == 0 {
        return unsafe { DefWindowProcW(hwnd, msg, w, l) };
    }
    let query = unsafe { &*(l.0 as *const COPYDATASTRUCT) };
    if query.dwData != 0x0040_0002 || query.cbData as usize != XY_QUERY.encode_utf16().count() * 2 {
        return LRESULT(0);
    }
    let answer: Vec<_> = format!("{}|C:\\音乐|D:\\A B\0", hwnd.0 as usize)
        .encode_utf16()
        .collect();
    let reply = |sender, kind| {
        let response = COPYDATASTRUCT {
            dwData: kind,
            cbData: (answer.len() * 2) as u32,
            lpData: answer.as_ptr().cast_mut().cast(),
        };
        send(
            HWND(w.0 as *mut _),
            WM_COPYDATA,
            sender,
            &response as *const _ as isize,
            Instant::now() + Duration::from_secs(1),
        )
    };
    let sender = hwnd.0 as usize;
    if reply(sender + 1, XY_TEXT) != Some(0) || reply(sender, 0x0040_0001) != Some(0) {
        return LRESULT(0);
    }
    LRESULT(reply(sender, XY_TEXT).unwrap_or(0) as isize)
}

#[test]
fn owned_message_windows_query_xy_and_both_total_panels() {
    let class = w!("EaClipManagerFixture");
    let instance = unsafe { GetModuleHandleW(None) }.unwrap();
    unsafe {
        let _ = RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(fixture),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        });
        let manager = CreateWindowExW(
            Default::default(),
            class,
            None,
            Default::default(),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            instance,
            None,
        )
        .unwrap();
        for (id, text) in [(9usize, w!("C:\\Left\\*.*")), (10, w!("D:\\右侧\\*.*"))] {
            let _ = CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                text,
                WS_CHILD,
                0,
                0,
                0,
                0,
                manager,
                HMENU(id as *mut _),
                instance,
                None,
            )
            .unwrap();
        }
        let end = Instant::now() + Duration::from_secs(2);
        let xy = xy_paths(manager, end);
        let total = total_paths(manager, end);
        let expired = xy_paths(manager, Instant::now());
        DestroyWindow(manager).unwrap();
        assert_eq!(xy.unwrap(), [r"C:\音乐", r"D:\A B"]);
        assert_eq!(total, [r"D:\右侧", r"C:\Left"]);
        assert!(expired.is_none());
    }
}
