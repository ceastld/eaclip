use super::*;
use std::time::Instant;
use windows::{
    core::w,
    Win32::{
        Foundation::{LPARAM, WPARAM},
        UI::WindowsAndMessaging::{
            FindWindowExW, GetWindowThreadProcessId, PostMessageW, HWND_MESSAGE,
        },
    },
};

// RegisterHotKey returns ERROR_REQUIRES_INTERACTIVE_WINDOWSTATION in a private
// window station. Use an unshown, randomly named desktop in the current station.
// Never switch the input desktop or register anything on the caller's desktop.
mod isolated {
    use std::ffi::c_void;
    use windows::Win32::System::Threading::GetCurrentThreadId;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetThreadDesktop(thread: u32) -> isize;
        fn SetThreadDesktop(desktop: isize) -> i32;
        fn CreateDesktopW(
            name: *const u16,
            device: *const u16,
            mode: *const c_void,
            flags: u32,
            access: u32,
            security: *const c_void,
        ) -> isize;
        fn CloseDesktop(desktop: isize) -> i32;
        fn GetUserObjectInformationW(
            object: isize,
            index: i32,
            info: *mut c_void,
            size: u32,
            needed: *mut u32,
        ) -> i32;
    }

    pub(super) struct Desktop {
        previous: isize,
        handle: isize,
        pub(super) name: String,
    }

    impl Desktop {
        pub(super) fn create() -> Self {
            let name = format!("EaClipHotkeyTest_{}", uuid::Uuid::new_v4().simple());
            let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
            unsafe {
                let previous = GetThreadDesktop(GetCurrentThreadId());
                assert_ne!(previous, 0);
                // Read/write desktop objects and create windows. No DESKTOP_SWITCHDESKTOP.
                let handle = CreateDesktopW(
                    wide.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                    0x83,
                    std::ptr::null(),
                );
                assert_ne!(
                    handle,
                    0,
                    "CreateDesktop: {}",
                    std::io::Error::last_os_error()
                );
                let desktop = Self {
                    previous,
                    handle,
                    name,
                };
                desktop.attach();
                desktop
            }
        }
        pub(super) fn attach(&self) {
            assert_ne!(
                unsafe { SetThreadDesktop(self.handle) },
                0,
                "SetThreadDesktop: {}",
                std::io::Error::last_os_error()
            );
            self.verify_current();
        }
        pub(super) fn verify_current(&self) {
            let mut input: i32 = 1;
            let mut needed = 0;
            unsafe {
                let desktop = GetThreadDesktop(GetCurrentThreadId());
                assert_ne!(desktop, self.previous);
                assert_eq!(desktop, self.handle);
                // UOI_IO is true only for the active input desktop. Refuse on any query error.
                assert_ne!(
                    GetUserObjectInformationW(
                        desktop,
                        6,
                        (&mut input as *mut i32).cast(),
                        4,
                        &mut needed
                    ),
                    0,
                    "UOI_IO: {}",
                    std::io::Error::last_os_error()
                );
                assert_eq!(
                    input, 0,
                    "Refusing to register a binding on an input desktop"
                );
            }
        }
    }
    impl Drop for Desktop {
        fn drop(&mut self) {
            unsafe {
                let _ = SetThreadDesktop(self.previous);
                let _ = CloseDesktop(self.handle);
            }
        }
    }
}

#[test]
#[ignore = "run in a dedicated process with a new non-input desktop"]
fn global_hotkey_private_desktop_event_pump() {
    assert_eq!(
        std::env::var("CLIPHOST_RUN_PRIVATE_HOTKEY_TESTS").as_deref(),
        Ok("1"),
        "Run this exact ignored test alone in an explicitly isolated test process"
    );
    let desktop = Arc::new(isolated::Desktop::create());
    let (tx, rx) = mpsc::channel();
    let wake = Arc::new(CommandSignal::new().unwrap());
    let listener = GlobalHotkeyListener {
        tx,
        wake: wake.clone(),
    };
    let (initial_reply, initial_results) = mpsc::channel();
    // Queue and signal before the worker even exists. The initialization race
    // must not drop either the command or the wakeup.
    listener
        .tx
        .send(ListenerCmd::Replace {
            bindings: vec![(HOTKEY_ID_CLIP_TOGGLE, MOD_NOREPEAT, 0x87)], // F24 on the private desktop only.
            reply: initial_reply,
        })
        .unwrap();
    wake.signal();
    let (hotkey, received_hotkey) = mpsc::channel();
    let (done, stopped) = mpsc::channel();
    let worker_desktop = desktop.clone();
    let worker = thread::spawn(move || {
        worker_desktop.attach();
        unsafe {
            pump(
                rx,
                wake,
                Arc::new(move |id| {
                    let _ = hotkey.send(id);
                }),
            );
        }
        done.send(()).unwrap();
    });
    assert_eq!(
        initial_results
            .recv_timeout(Duration::from_secs(2))
            .unwrap(),
        vec![(HOTKEY_ID_CLIP_TOGGLE, 0)]
    );
    assert!(received_hotkey
        .recv_timeout(Duration::from_millis(60))
        .is_err());

    // Replacing bindings must wake a completely idle message pump immediately.
    let started = Instant::now();
    assert_eq!(
        listener.replace_bindings(vec![(HOTKEY_ID_FAVOR_TOGGLE, MOD_NOREPEAT, 0x86)]),
        vec![(HOTKEY_ID_FAVOR_TOGGLE, 0)]
    ); // F23 on the private desktop.
    let replace_ms = started.elapsed().as_millis();
    assert!(replace_ms < 1000);
    desktop.verify_current();
    // A second owner on this unshown desktop blocks only F24. The listener
    // must still register F23 and accept a later retry once F24 is released.
    let reserved = 700;
    assert_eq!(unsafe { register_one(Default::default(), reserved, MOD_NOREPEAT, 0x87) }, 0);
    let pair = vec![
        (HOTKEY_ID_CLIP_TOGGLE, MOD_NOREPEAT, 0x87),
        (HOTKEY_ID_FAVOR_TOGGLE, MOD_NOREPEAT, 0x86),
    ];
    let partial = listener.replace_bindings(pair.clone());
    unsafe { unregister_all(Default::default(), &mut vec![reserved]); }
    assert_eq!(partial, vec![(HOTKEY_ID_CLIP_TOGGLE, ERROR_HOTKEY_ALREADY_REGISTERED), (HOTKEY_ID_FAVOR_TOGGLE, 0)]);
    assert_eq!(listener.replace_bindings(pair), vec![(HOTKEY_ID_CLIP_TOGGLE, 0), (HOTKEY_ID_FAVOR_TOGGLE, 0)]);
    let hwnd = unsafe {
        FindWindowExW(HWND_MESSAGE, None, w!("ClipHostTauriGlobalHotkey"), None).unwrap()
    };
    let mut owner_pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut owner_pid));
    }
    assert_eq!(
        owner_pid,
        std::process::id(),
        "Fixture may only address its own listener"
    );
    let started = Instant::now();
    // Address the owned hidden window directly; no keyboard input is injected.
    unsafe {
        PostMessageW(
            hwnd,
            WM_HOTKEY,
            WPARAM(HOTKEY_ID_FAVOR_TOGGLE as usize),
            LPARAM(0),
        )
        .unwrap();
    }
    assert_eq!(
        received_hotkey
            .recv_timeout(Duration::from_secs(1))
            .unwrap(),
        HOTKEY_ID_FAVOR_TOGGLE
    );
    let hotkey_ms = started.elapsed().as_millis();
    assert!(received_hotkey
        .recv_timeout(Duration::from_millis(60))
        .is_err());

    #[cfg(feature = "fusion")]
    {
        let id = shortcut("HotkeyCapture").unwrap().native_id().unwrap();
        desktop.verify_current();
        assert_eq!(
            listener.replace_bindings(vec![(id, MOD_NOREPEAT, 0x85)]),
            vec![(id, 0)]
        );
        // F22 is reserved only on the private desktop. Exercise the same message queue as a capture.
        unsafe {
            PostMessageW(hwnd, WM_HOTKEY, WPARAM(id as usize), LPARAM(0)).unwrap();
        }
        let received = received_hotkey
            .recv_timeout(Duration::from_secs(1))
            .unwrap();
        assert_eq!(
            command_for_id(received),
            Some(Command::Capture {
                id,
                action: "capture"
            })
        );
        assert!(listener.replace_bindings(vec![]).is_empty());
    }

    let started = Instant::now();
    drop(listener);
    stopped
        .recv_timeout(Duration::from_secs(1))
        .expect("Idle hotkey listener did not stop");
    worker.join().unwrap();
    let stop_ms = started.elapsed().as_millis();
    let receipt_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.tmp/global-hotkey-event-pump");
    std::fs::create_dir_all(&receipt_root).unwrap();
    std::fs::write(
        receipt_root.join("result.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "privateDesktop": desktop.name, "queuedBeforeStartupRegistered": true,
            "idleReplaceMs": replace_ms, "ownedHotkeyMessageMs": hotkey_ms, "idleStopMs": stop_ms,
        }))
        .unwrap(),
    )
    .unwrap();
}
