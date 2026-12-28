//! Per-launch consent. A pause invalidates even queued main-thread reads.
#[derive(Default)]
struct Monitor {
    epoch: u64,
    baseline: Option<i64>,
    own_write: Option<i64>,
}

impl Monitor {
    fn reset(&mut self, baseline: Option<i64>) {
        self.epoch = self.epoch.wrapping_add(1);
        self.baseline = baseline;
        self.own_write = None;
    }

    fn session(&self) -> Option<u64> {
        self.baseline.map(|_| self.epoch)
    }

    fn eligible(&self, session: u64, version: i64) -> bool {
        self.session() == Some(session)
            && self.baseline != Some(version)
            && self.own_write != Some(version)
    }
}

#[cfg(target_os = "macos")]
pub(super) mod native {
    use super::super::{
        is_headless, ClipboardRead, ClipboardReadFailure, ClipboardSnapshot, MAX_TEXT_UTF16,
    };
    use super::Monitor;
    use parking_lot::Mutex;
    use std::ffi::c_void;
    use std::sync::{mpsc, LazyLock};
    use std::time::{Duration, Instant};

    static STATE: LazyLock<Mutex<Monitor>> = LazyLock::new(Default::default);

    unsafe extern "C" {
        fn eaclip_clipboard_is_main() -> bool;
        fn eaclip_clipboard_queue(context: *mut c_void, task: extern "C" fn(*mut c_void));
        fn eaclip_clipboard_version(request_access: bool) -> i64;
        fn eaclip_clipboard_text(version: i64, output: *mut u16, capacity: usize) -> i32;
    }

    fn allowed() -> bool {
        !cfg!(test) && !crate::NATIVE_ACCEPTANCE_BUILD && !is_headless()
    }

    pub(in crate::clipboard) fn session() -> Option<u64> {
        if !allowed() {
            return None;
        }
        STATE.lock().session()
    }

    pub fn macos_text_monitoring() -> bool {
        session().is_some()
    }

    /// Enable only from an explicit user action on the AppKit main thread.
    /// Check macos_text_monitoring() afterwards: permission may still be pending.
    pub fn set_macos_text_monitoring(enabled: bool) {
        if !enabled || !allowed() {
            STATE.lock().reset(None);
        } else if !macos_text_monitoring() && unsafe { eaclip_clipboard_is_main() } {
            let epoch = STATE.lock().epoch;
            let version = unsafe { eaclip_clipboard_version(true) };
            let mut state = STATE.lock();
            if state.epoch == epoch && version >= 0 && allowed() {
                state.reset(Some(version));
            }
        }
    }

    pub(crate) fn mark_macos_self_write(version: i64) {
        STATE.lock().own_write = Some(version);
    }

    // No state lock crosses an AppKit call. The main queue never waits for the
    // monitor, and an unresponsive main queue cannot block monitor shutdown.
    fn on_main<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        type Job = Box<dyn FnOnce() + Send>;
        extern "C" fn execute(context: *mut c_void) {
            // dispatch_async_f calls us once, with ownership of this boxed job.
            let task = unsafe { Box::from_raw(context.cast::<Job>()) };
            task();
        }
        let epoch = session()?;
        let deadline = Instant::now() + Duration::from_secs(1);
        let guarded = move || (Instant::now() < deadline && session() == Some(epoch)).then(work);
        if unsafe { eaclip_clipboard_is_main() } {
            return guarded();
        }
        let (tx, rx) = mpsc::channel();
        let job: Job = Box::new(move || {
            let _ = tx.send(guarded());
        });
        unsafe { eaclip_clipboard_queue(Box::into_raw(Box::new(job)).cast(), execute) };
        rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .ok()?
    }

    fn version_on_main() -> Option<i64> {
        let version = unsafe { eaclip_clipboard_version(false) };
        if version < 0 {
            set_macos_text_monitoring(false);
            return None;
        }
        Some(version)
    }

    pub(crate) fn macos_clipboard_version() -> Option<i64> {
        on_main(version_on_main).flatten()
    }

    pub(in crate::clipboard) fn read(sequence: u32) -> Result<ClipboardRead, ClipboardReadFailure> {
        let epoch = session().ok_or(ClipboardReadFailure::Unavailable)?;
        let data = on_main(move || {
            let version = version_on_main().ok_or(ClipboardReadFailure::Unavailable)?;
            if version as u32 != sequence {
                return Err(ClipboardReadFailure::Changed);
            }
            if !STATE.lock().eligible(epoch, version) {
                return Ok(None);
            }
            let mut units = vec![0u16; MAX_TEXT_UTF16];
            let count = unsafe { eaclip_clipboard_text(version, units.as_mut_ptr(), units.len()) };
            match count {
                -2 => Err(ClipboardReadFailure::Changed),
                0 => Ok(None),
                n if n > 0 && n as usize <= units.len() => {
                    units.truncate(n as usize);
                    Ok(Some(units))
                }
                _ => {
                    set_macos_text_monitoring(false);
                    Err(ClipboardReadFailure::Unavailable)
                }
            }
        })
        .ok_or(ClipboardReadFailure::Unavailable)??;
        if session() != Some(epoch) {
            return Err(ClipboardReadFailure::Changed);
        }
        let snapshot = data
            .and_then(|units| String::from_utf16(&units).ok())
            .map(|text| ClipboardSnapshot {
                text: Some(text),
                ..Default::default()
            });
        Ok(ClipboardRead { sequence, snapshot })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_monitor_skips_baseline_and_own_write_but_keeps_next_external_copy() {
        let mut monitor = Monitor::default();
        assert_eq!(monitor.session(), None);
        monitor.reset(Some(10));
        let epoch = monitor.session().unwrap();
        assert!(!monitor.eligible(epoch, 10));
        assert!(monitor.eligible(epoch, 11));
        monitor.own_write = Some(12);
        assert!(!monitor.eligible(epoch, 12));
        assert!(monitor.eligible(epoch, 13));
        monitor.reset(None);
        assert!(!monitor.eligible(epoch, 14));
        monitor.reset(Some(14));
        let resumed = monitor.session().unwrap();
        assert!(!monitor.eligible(epoch, 15));
        assert!(!monitor.eligible(resumed, 14));
        assert!(monitor.eligible(resumed, 15));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_tests_cannot_opt_into_the_general_pasteboard() {
        native::set_macos_text_monitoring(true);
        assert!(!native::macos_text_monitoring());
        assert_eq!(native::macos_clipboard_version(), None);
        assert!(native::read(1).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_private_pasteboard_filters_sensitive_stale_and_oversized_text() {
        use std::ffi::{c_char, CString};
        unsafe extern "C" {
            fn eaclip_clipboard_fixture(
                marker: *const c_char,
                stale: bool,
                out: *mut u16,
                capacity: usize,
            ) -> i32;
        }
        let read = |marker: Option<&str>, stale: bool, capacity: usize| {
            let marker = marker.map(|name| CString::new(name).unwrap());
            let mut out = vec![0u16; capacity];
            let count = unsafe {
                eaclip_clipboard_fixture(
                    marker.as_ref().map_or(std::ptr::null(), |m| m.as_ptr()),
                    stale,
                    out.as_mut_ptr(),
                    out.len(),
                )
            };
            let text = String::from_utf16(&out[..count.max(0) as usize]).unwrap();
            (count, text)
        };
        let expected = "中文 🦀\nsecond line";
        let length = expected.encode_utf16().count();
        assert_eq!(
            read(None, false, length),
            (length as i32, expected.to_owned())
        );
        assert_eq!(read(None, false, length - 1).0, 0);
        assert_eq!(read(None, true, length).0, -2);
        for marker in [
            "cc.alinko.eaclip.internal",
            "org.nspasteboard.ConcealedType",
            "org.nspasteboard.TransientType",
            "org.nspasteboard.AutoGeneratedType",
            "com.apple.is-remote-clipboard",
            "com.agilebits.onepassword",
        ] {
            assert_eq!(read(Some(marker), false, length).0, 0, "{marker}");
        }
    }
}
