//! An outgoing drag only crosses into AppKit when the pointer actually leaves
//! the list. Until then GPUI retains the ordinary move, copy and folder targets.
use super::*;

fn outside(position: [f32; 2], size: [f32; 2], left: bool) -> bool {
    let [x, y] = position;
    let [w, h] = size;
    left && w > 0. && h > 0. && [x, y, w, h].iter().all(|v| v.is_finite())
        && (x < -6. || y < -6. || x > w + 6. || y > h + 6.)
}

impl ContentDrag {
    // Neither an internal drop nor a move. Keep the owner's host lease until
    // the native session ends, including cancellation and failed startup.
    fn transfer_to_appkit(&self) -> bool {
        if self.state.state.compare_exchange(0, 2, Ordering::AcqRel, Ordering::Acquire).is_err() {
            return false;
        }
        self.state.native.store(1, Ordering::Release);
        true
    }
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
mod native {
    use super::*;
    use cliphost_core::host::{MacDragExport, MacHistoryShortcut};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::{
        ffi::{c_char, c_void},
        sync::mpsc::{self, SyncSender},
        time::Duration,
    };

    #[repr(C)]
    struct Part {
        index: usize,
        kind: *const c_char,
        bytes: *const u8,
        len: usize,
    }

    unsafe extern "C" {
        fn ec_drag_out_crossed(view: *mut c_void) -> bool;
        fn ec_drag_out_start(
            view: *mut c_void,
            parts: *const Part,
            count: usize,
            context: *mut c_void,
            verify: extern "C" fn(*mut c_void, bool) -> bool,
            release: extern "C" fn(*mut c_void),
        );
    }

    struct Transfer {
        gesture: Arc<Session>,
        // Keeps the immutable buffers borrowed by the AppKit providers alive.
        _payload: Arc<Mutex<MacDragExport>>,
        checks: SyncSender<SyncSender<bool>>,
        valid: Arc<AtomicBool>,
    }

    impl Drop for Transfer {
        fn drop(&mut self) {
            self.valid.store(false, Ordering::Release);
            self.gesture.native.store(2, Ordering::Release);
            self.gesture.release();
        }
    }

    impl Transfer {
        fn create(
            gesture: Arc<Session>,
            payload: MacDragExport,
        ) -> Result<(Box<Self>, Vec<Part>), String> {
            let mut parts = Vec::new();
            for (index, item) in payload.items().iter().enumerate() {
                for (kind, bytes) in item {
                    parts.push(Part {
                        index,
                        kind: kind.as_ptr(),
                        bytes: bytes.as_ptr(),
                        len: bytes.len(),
                    });
                }
            }
            let payload = Arc::new(Mutex::new(payload));
            let worker = payload.clone();
            let valid = Arc::new(AtomicBool::new(true));
            let live = valid.clone();
            let (checks, rx) = mpsc::sync_channel::<SyncSender<bool>>(1);
            // No SQL or file traversal on an AppKit callback. Revalidate on
            // demand and also retire eagerly while a receiver is hovering.
            std::thread::Builder::new()
                .name("eaclip-drag-check".into())
                .spawn(move || {
                    while live.load(Ordering::Acquire) {
                        let reply = match rx.recv_timeout(Duration::from_millis(160)) {
                            Ok(reply) => Some(reply),
                            Err(mpsc::RecvTimeoutError::Timeout) => None,
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        };
                        let ok = worker.lock().is_ok_and(|export| export.verify());
                        if !ok {
                            live.store(false, Ordering::Release);
                        }
                        if let Some(tx) = reply {
                            let _ = tx.send(ok);
                        }
                    }
                })
                .map_err(|_| changed())?;
            Ok((Box::new(Self { gesture, _payload: payload, checks, valid }), parts))
        }
    }

    extern "C" fn verify(context: *mut c_void, full: bool) -> bool {
        // AppKit serializes its provider and terminal release using the same lock.
        let transfer = unsafe { &*context.cast::<Transfer>() };
        if !transfer.valid.load(Ordering::Acquire) {
            return false;
        }
        if full {
            let (tx, rx) = mpsc::sync_channel(1);
            if transfer.checks.try_send(tx).is_err()
                || rx.recv_timeout(Duration::from_millis(220)) != Ok(true)
            {
                transfer.valid.store(false, Ordering::Release);
                return false;
            }
        }
        transfer.valid.load(Ordering::Acquire)
    }

    extern "C" fn release(context: *mut c_void) {
        // The native entry always consumes exactly one Box, also on failure.
        drop(unsafe { Box::from_raw(context.cast::<Transfer>()) });
    }

    fn changed() -> String {
        tr(
            "无法拖出。请确认内容未变化、未遮挡，且文件仍在本机。",
            "Cannot drag out. Check that the items are unchanged, unmasked and locally available.",
        ).to_owned()
    }

    impl ContentDrag {
        pub(crate) fn prepare_export(&self, history: Option<MacHistoryShortcut>, cx: &mut App) {
            let favorite = match &self.source {
                DragSource::Favorite { revision, .. } => Some(revision.clone()),
                DragSource::History { .. } => None,
            };
            let Some((host, lease)) = self.state.leases.lock().unwrap().first().cloned() else {
                return;
            };
            if !macos_interactive() || !self.active() {
                return;
            }
            let Some(ticket) = host.macos_drag_ticket().filter(|_| {
                history.is_some() != favorite.is_some() && (1..=50).contains(&self.item_ids.len())
                    && cx.try_global::<gpui::TextPaintMask>().is_none()
            }) else {
                *self.state.export.lock().unwrap() = Some(Err(changed()));
                return;
            };
            let drag = self.clone();
            cx.background_executor().spawn(async move {
                if !drag.active() {
                    return;
                }
                let payload = host.prepare_macos_drag_out(
                    &drag.item_ids, history.as_ref(), favorite.as_deref(), lease, ticket,
                );
                let mut slot = drag.state.export.lock().unwrap();
                if drag.active() {
                    *slot = Some(payload.map_err(|_| changed()));
                }
            }).detach();
        }

        pub(crate) fn outside_for_export(&self, event: &MouseMoveEvent, window: &Window) -> bool {
            let size = window.viewport_size();
            self.active() && outside(
                [event.position.x.into(), event.position.y.into()],
                [size.width.into(), size.height.into()],
                event.pressed_button == Some(MouseButton::Left),
            )
        }

        pub(crate) fn export_if_ready(
            &self, window: &mut Window, cx: &mut App,
        ) -> Result<bool, String> {
            let owner = window.window_handle();
            if !macos_interactive() || !window.is_window_active() || !cx.has_active_drag()
                || !cx.try_global::<Routing>().is_some_and(|routing| {
                    routing.current.as_ref().is_some_and(|(current, handle)|
                        *handle == owner && Arc::ptr_eq(&current.state, &self.state))
                })
            {
                return Ok(false);
            }
            let Ok(handle) = HasWindowHandle::window_handle(&*window) else {
                return Ok(false);
            };
            let RawWindowHandle::AppKit(app) = handle.as_raw() else {
                return Ok(false);
            };
            let view = app.ns_view.as_ptr();
            if !unsafe { ec_drag_out_crossed(view) } {
                return Ok(false);
            }
            let Some(result) = self.state.export.lock().unwrap().take() else {
                return Ok(false);
            };
            let export = result?;
            if !export.current() || cx.try_global::<gpui::TextPaintMask>().is_some() {
                return Err(changed());
            }
            let (transfer, parts) = Transfer::create(self.state.clone(), export)?;
            if !self.transfer_to_appkit() {
                return Ok(false);
            }
            cx.global_mut::<Routing>().current.take();
            cx.stop_active_drag(window);
            cx.stop_propagation();
            clear_target(window);
            // Native code captures only this drag event and weak source view,
            // then starts AppKit outside the GPUI input/entity borrow.
            unsafe {
                ec_drag_out_start(
                    view, parts.as_ptr(), parts.len(), Box::into_raw(transfer).cast(),
                    verify, release,
                );
            }
            Ok(true)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_drag_out_requires_explicit_boundary_and_a_single_owner() {
        let size = [460., 600.];
        for pos in [[10., 0.], [460., 599.], [464., 600.], [0., -4.], [f32::NAN, 0.]] {
            assert!(!outside(pos, size, true));
        }
        for pos in [[-8., 100.], [485., 240.], [200., -7.], [420., 607.]] {
            assert!(outside(pos, size, true));
            assert!(!outside(pos, size, false));
        }
        let drag = ContentDrag::history(vec!["entry".into()], "".into(), 1, 2, "row".into());
        let alias = drag.clone();
        assert!(drag.transfer_to_appkit());
        assert!(!alias.active() && !alias.is_claimed() && alias.went_native());
        assert!(!alias.claim() && !alias.transfer_to_appkit());
        let favorite = ContentDrag::favorite(
            None, vec!["entry".into()], vec![], "rev".into(), 5, 9, "favorite".into(),
        );
        assert!(favorite.claim());
        assert!(!favorite.transfer_to_appkit());
    }
}
