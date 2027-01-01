//! The Mac app has one interactive host. Menu callbacks and image workers can
//! outlive a preference change, even one followed immediately by re-enabling.
use std::sync::atomic::{AtomicU64, Ordering};

const ON: u64 = 1;
const CHANGING: u64 = 2;
const STATE: u64 = ON | CHANGING;

struct Gate(AtomicU64);

impl Gate {
    const fn new(on: bool) -> Self {
        Self(AtomicU64::new(on as u64))
    }

    fn epoch(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }

    fn current(&self, accepted: u64) -> bool {
        accepted & STATE == ON && self.epoch() == accepted
    }

    // Only the GPUI foreground thread changes this value. Workers can read it.
    fn begin(&self, on: bool, idle: impl FnOnce() -> bool) -> Result<u64, SwitchError> {
        let old = self.epoch();
        if old & CHANGING != 0 || (old & ON != 0) == on {
            return Err(SwitchError::Changed);
        }
        if !on && !idle() {
            return Err(SwitchError::Busy);
        }
        // Freeze new operations before handing the preference write to a worker.
        let transition = old | CHANGING;
        self.0
            .compare_exchange(old, transition, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| SwitchError::Changed)?;
        Ok(transition)
    }

    fn finish(&self, transition: u64, saved: bool) -> bool {
        let on = (transition & ON) ^ u64::from(saved);
        let final_state = (transition & !STATE).wrapping_add(4) | on;
        self.0
            .compare_exchange(transition, final_state, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
}

#[derive(Debug, PartialEq, Eq)]
enum SwitchError {
    Changed,
    Busy,
}

static CAPTURE: Gate = Gate::new(true);

pub fn enabled() -> bool {
    epoch() & STATE == ON
}

pub fn epoch() -> u64 {
    CAPTURE.epoch()
}

pub fn current(accepted: u64) -> bool {
    CAPTURE.current(accepted)
}

/// A queued menu notification must still belong to the same live session.
/// A queued Stop must not affect a newer recording after a mode change.
/// An active recording prevents switching, so its live Stop remains available.
pub fn accepts_status(command: u32, accepted: u64) -> bool {
    !matches!(command, 2..=7 | 9..=11 | 18 | 20..=22 | 24..=89) || current(accepted)
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub use interactive::{install, set_enabled};

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub(crate) use interactive::capture_for_favorite;

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub fn refresh_presentations() {
    if !cliphost_core::is_headless() {
        crate::macos_quick::capture_feature_changed();
        crate::macos_notice::capture_feature_changed();
    }
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
mod interactive {
    use super::*;
    use cliphost_core::{i18n::tr, HostState};
    use gpui::{App, AsyncApp};
    use std::{
        cell::Cell,
        rc::Rc,
        sync::{Arc, Weak},
    };

    type Apply = fn(&HostState, &mut App);

    struct Session {
        host: Weak<HostState>,
        pending_capture: Rc<Cell<bool>>,
        apply: Apply,
    }

    impl gpui::Global for Session {}

    pub fn install(
        host: &Arc<HostState>,
        pending_capture: Rc<Cell<bool>>,
        apply: Apply,
        cx: &mut App,
    ) {
        let initial = host.capture_enabled();
        let generation = (CAPTURE.epoch() & !STATE).wrapping_add(4);
        CAPTURE
            .0
            .store(generation | u64::from(initial), Ordering::Release);
        cx.set_global(Session {
            host: Arc::downgrade(host),
            pending_capture,
            apply,
        });
    }

    fn unavailable() -> String {
        tr(
            "截图服务已变化，请稍后重试。",
            "Capture settings changed. Try again.",
        )
        .to_owned()
    }

    struct PendingCapture(Rc<Cell<bool>>);

    impl Drop for PendingCapture {
        fn drop(&mut self) {
            self.0.set(false);
        }
    }

    pub(crate) async fn capture_for_favorite(
        host: &Arc<HostState>,
        generation: u64,
        cx: &mut AsyncApp,
    ) -> Result<Option<Vec<u8>>, String> {
        use rustshot::{macos_capture as capture, macos_editor as editor};
        let (tx, rx) = tokio::sync::oneshot::channel();
        cx.update(|cx| {
            let session = cx.try_global::<Session>().ok_or_else(unavailable)?;
            if !session.host.ptr_eq(&Arc::downgrade(host))
                || !current(generation)
                || !host.capture_enabled()
                || cliphost_core::is_headless()
            {
                return Err(unavailable());
            }
            if editor::is_active() || session.pending_capture.replace(true) {
                return Err(editor::EditorError::Busy.to_string());
            }
            let pending = PendingCapture(session.pending_capture.clone());
            let display = editor::pointer_display().map_err(|e| e.to_string())?;
            if !capture::has_permission() && !capture::request_permission() {
                return Err(capture::CaptureError::PermissionDenied.to_string());
            }
            if !current(generation) {
                return Err(unavailable());
            }
            // The panel may outlive the originating view. Release the shared
            // capture slot on completion even if the receiver has gone away.
            editor::capture_favorite_region(display, move |answer| {
                drop(pending);
                let _ = tx.send(answer);
            })
            .map_err(|e| e.to_string())
        })
        .map_err(|_| unavailable())??;
        let result = rx.await.map_err(|_| unavailable())?;
        if !current(generation) {
            return Err(unavailable());
        }
        result.map_err(|_| tr(
            "未能截取选区，请检查屏幕录制权限或缩小选区后重试。",
            "Could not capture the selection. Check Screen Recording access or select a smaller area.",
        ).to_owned())
    }

    // Never hold the core's settings lock while waiting for the AppKit thread.
    // The view can close while saving. The application still owns the commit.
    pub async fn set_enabled(
        host: Arc<HostState>,
        on: bool,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        let transition = cx.update(|cx| {
            let session = cx.try_global::<Session>().ok_or_else(unavailable)?;
            if !session.host.ptr_eq(&Arc::downgrade(&host)) || host.capture_enabled() != enabled() {
                return Err(unavailable());
            }
            CAPTURE.begin(on, || {
                !session.pending_capture.get() && rustshot::macos_capture::can_disable()
            }).map_err(|error| match error {
                SwitchError::Changed => unavailable(),
                SwitchError::Busy => tr(
                    "请先结束截图或录屏，关闭贴图（含已隐藏的贴图）、图库和图片工具，再关闭此功能。",
                    "Finish capturing or recording and close all pins (including hidden pins), the gallery and image tools first.",
                ).to_owned(),
            })
        }).map_err(|_| unavailable())??;
        let worker = host.clone();
        let saved = cx
            .background_executor()
            .spawn(async move { worker.set_capture_enabled(on) })
            .await;
        cx.update(|cx| {
            if !CAPTURE.finish(transition, saved.is_ok()) {
                return Err(unavailable());
            }
            let session = cx.try_global::<Session>().ok_or_else(unavailable)?;
            let apply = session.apply;
            // Even a failed write retires actions belonging to the old epoch.
            refresh_presentations();
            if saved.is_ok() {
                apply(&host, cx);
            }
            cx.refresh_windows();
            saved
        })
        .map_err(|_| unavailable())?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_capture_feature_busy_and_failed_writes_keep_the_last_mode() {
        let gate = Gate::new(true);
        let original = gate.epoch();
        assert_eq!(gate.begin(false, || false), Err(SwitchError::Busy));
        assert!(gate.current(original));
        let pending = gate.begin(false, || true).unwrap();
        assert!(!gate.current(original));
        assert!(!gate.current(pending));
        assert_eq!(gate.begin(false, || true), Err(SwitchError::Changed));
        assert_eq!(gate.begin(true, || true), Err(SwitchError::Changed));
        assert!(gate.finish(pending, false));
        assert!(gate.current(gate.epoch()));
        assert!(!gate.current(original));
        assert!(!gate.finish(pending, true));
        let off = Gate::new(false);
        let pending = off
            .begin(true, || panic!("enabling needs no idle check"))
            .unwrap();
        assert!(off.finish(pending, false));
        assert!(!off.current(off.epoch()));
    }

    #[test]
    fn macos_capture_feature_rejects_old_commands_after_reenable() {
        let gate = Gate::new(true);
        let before = gate.epoch();
        let pending = gate.begin(false, || true).unwrap();
        assert!(gate.finish(pending, true));
        let disabled = gate.epoch();
        assert!(!gate.current(disabled));
        let pending = gate.begin(true, || false).unwrap();
        assert!(gate.finish(pending, true));
        assert!(!gate.current(before));
        assert!(!gate.current(disabled));
        assert!(gate.current(gate.epoch()));
        // The standalone panel is available in clipboard-only sessions.
        assert!(accepts_status(92, 0));
        for command in 1..=89 {
            let clipboard_or_cleanup = matches!(command, 1 | 8 | 12..=17 | 19 | 23);
            assert_eq!(
                accepts_status(command, 0),
                clipboard_or_cleanup,
                "{command}"
            );
        }
    }
}
