//! An outgoing drag only crosses into AppKit when the pointer actually leaves
//! the list. Until then GPUI retains the ordinary move, copy and folder targets.
use super::*;
use tokio::sync::oneshot;

fn outside(position: [f32; 2], size: [f32; 2], left: bool) -> bool {
    let [x, y] = position;
    let [w, h] = size;
    left && w > 0.
        && h > 0.
        && [x, y, w, h].iter().all(|v| v.is_finite())
        && (x < -6. || y < -6. || x > w + 6. || y > h + 6.)
}

impl ContentDrag {
    // Do not call while merely crossing or checking a destination. AppKit's
    // willBegin callback competes with internal drops and cancellation.
    fn transfer_to_appkit(&self) -> bool {
        if self
            .state
            .state
            .compare_exchange(0, 2, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return false;
        }
        self.state.native.store(1, Ordering::Release);
        true
    }
}

// The provisional native source owns no lease until AppKit accepts it.
// Dropping it during preflight therefore preserves GPUI's original gesture.
struct Handoff {
    gesture: ContentDrag,
    committed: AtomicBool,
    started: Mutex<Option<oneshot::Sender<()>>>,
}

impl Handoff {
    fn new(gesture: ContentDrag, started: oneshot::Sender<()>) -> Self {
        Self {
            gesture,
            committed: AtomicBool::new(false),
            started: Mutex::new(Some(started)),
        }
    }

    fn current(&self) -> bool {
        self.committed.load(Ordering::Acquire) || self.gesture.active()
    }

    fn begin(&self) -> bool {
        let Ok(mut started) = self.started.lock() else {
            return false;
        };
        let Some(tx) = started.take() else {
            return false;
        };
        if tx.is_closed() || !self.gesture.transfer_to_appkit() {
            return false;
        }
        self.committed.store(true, Ordering::Release);
        let _ = tx.send(());
        true
    }
}

impl Drop for Handoff {
    fn drop(&mut self) {
        if self.committed.load(Ordering::Acquire) {
            self.gesture.state.native.store(2, Ordering::Release);
            self.gesture.state.release();
        }
    }
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
mod native {
    use super::*;
    use cliphost_core::host::{MacDragExport, MacHistoryShortcut};
    use raw_window_handle::RawWindowHandle;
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
        promise: *const c_char,
    }

    unsafe extern "C" {
        fn ec_drag_out_crossed(view: *mut c_void) -> bool;
        fn ec_drag_out_start(
            view: *mut c_void,
            parts: *const Part,
            count: usize,
            context: *mut c_void,
            verify: extern "C" fn(*mut c_void, u8) -> bool,
            begin: extern "C" fn(*mut c_void) -> bool,
            release: extern "C" fn(*mut c_void),
            accept: extern "C" fn(*mut c_void) -> *mut c_void,
            write: extern "C" fn(*mut c_void, usize, *const u8, usize) -> bool,
            retire: extern "C" fn(*mut c_void),
        );
    }

    struct Transfer {
        handoff: Handoff,
        // Keeps the immutable buffers borrowed by the AppKit providers alive.
        payload: Arc<Mutex<MacDragExport>>,
        checks: SyncSender<SyncSender<bool>>,
        valid: Arc<AtomicBool>,
    }

    impl Drop for Transfer {
        fn drop(&mut self) {
            if !self.valid.swap(false, Ordering::AcqRel) && self.handoff.gesture.active() {
                // A failed validation retires the export, not the in-app
                // drag. Avoid spawning another worker for every mouse move.
                if let Ok(mut slot) = self.handoff.gesture.state.export.try_lock() {
                    if matches!(slot.as_ref(), Some(Ok(value)) if Arc::ptr_eq(value, &self.payload))
                    {
                        *slot = Some(Err(changed()));
                    }
                }
            }
        }
    }

    impl Transfer {
        fn create(
            gesture: ContentDrag,
            payload: Arc<Mutex<MacDragExport>>,
            started: oneshot::Sender<()>,
        ) -> Result<Option<(Box<Self>, Vec<Part>)>, String> {
            // An abandoned preflight may still be checking these immutable
            // buffers. Leave GPUI in charge and try on another move.
            let Ok(snapshot) = payload.try_lock() else {
                return Ok(None);
            };
            let mut parts = Vec::new();
            for (index, item) in snapshot.items().iter().enumerate() {
                for (kind, bytes) in item {
                    parts.push(Part {
                        index,
                        kind: kind.as_ptr(),
                        bytes: bytes.as_ptr(),
                        len: bytes.len(),
                        promise: snapshot
                            .promise_name(index)
                            .map_or(std::ptr::null(), |name| name.as_ptr()),
                    });
                }
            }
            drop(snapshot);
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
            Ok(Some((
                Box::new(Self {
                    handoff: Handoff::new(gesture, started),
                    payload,
                    checks,
                    valid,
                }),
                parts,
            )))
        }
    }

    extern "C" fn verify(context: *mut c_void, mode: u8) -> bool {
        // AppKit retains the context for a background preflight. After launch,
        // it serializes its provider and terminal release using the same lock.
        let transfer = unsafe { &*context.cast::<Transfer>() };
        let live = || transfer.valid.load(Ordering::Acquire) && transfer.handoff.current();
        if !live() {
            return false;
        }
        if mode != 0 {
            // A synchronous main-thread data request must fail closed on
            // contention. The longer launch check runs entirely off main.
            let wait = Duration::from_millis(if mode == 2 { 50 } else { 220 });
            let (tx, rx) = mpsc::sync_channel(1);
            if transfer.checks.try_send(tx).is_err() || rx.recv_timeout(wait) != Ok(true) {
                transfer.valid.store(false, Ordering::Release);
                return false;
            }
        }
        live()
    }

    extern "C" fn begin(context: *mut c_void) -> bool {
        // Main thread, without touching a GPUI borrow. Until this succeeds
        // the original drag, its offer and its lease are all untouched.
        let transfer = unsafe { &*context.cast::<Transfer>() };
        transfer.valid.load(Ordering::Acquire) && transfer.handoff.begin()
    }

    extern "C" fn release(context: *mut c_void) {
        // The native entry always consumes exactly one Box, also on failure.
        drop(unsafe { Box::from_raw(context.cast::<Transfer>()) });
    }

    // AppKit releases the source at mouse-up. A promise owns only the frozen
    // export, never the gesture, GPUI window, lease or verification worker.
    type Promises = Arc<Mutex<MacDragExport>>;

    extern "C" fn accept_promises(context: *mut c_void) -> *mut c_void {
        let transfer = unsafe { &*context.cast::<Transfer>() };
        if !transfer.handoff.committed.load(Ordering::Acquire)
            || !transfer.valid.load(Ordering::Acquire)
            || !transfer.payload.try_lock().is_ok_and(|mut p| p.accept_promises())
        {
            return std::ptr::null_mut();
        }
        Box::into_raw(Box::new(transfer.payload.clone())).cast()
    }

    extern "C" fn write_promise(
        context: *mut c_void,
        index: usize,
        bytes: *const u8,
        len: usize,
    ) -> bool {
        if context.is_null() || bytes.is_null() || !(1..=4096).contains(&len) {
            return false;
        }
        // The serial promise queue keeps both pointers alive until return.
        let payload = unsafe { &*context.cast::<Promises>() };
        let Ok(path) = std::str::from_utf8(unsafe { std::slice::from_raw_parts(bytes, len) }) else {
            return false;
        };
        payload.lock().is_ok_and(|mut export| {
            export.write_promise(index, std::path::Path::new(path)).is_ok()
        })
    }

    extern "C" fn retire_promises(context: *mut c_void) {
        drop(unsafe { Box::from_raw(context.cast::<Promises>()) });
    }

    fn changed() -> String {
        tr(
            "无法拖出。请确认内容未变化、未遮挡，且文件仍在本机。",
            "Cannot drag out. Check that the items are unchanged, unmasked and locally available.",
        )
        .to_owned()
    }

    impl ContentDrag {
        pub(crate) fn prepare_panel_export(&self, cx: &mut App) {
            let DragSource::Favorite { parent_id: Some(folder), revision } = &self.source else {
                return;
            };
            let Some((host, lease)) = self.state.leases.lock().unwrap().first().cloned() else {
                return;
            };
            if !macos_interactive() || !self.active() || cx.try_global::<gpui::TextPaintMask>().is_some() {
                return;
            }
            let Some(ticket) = host.macos_panel_drag_ticket(lease, folder, &self.item_ids, revision) else {
                *self.state.export.lock().unwrap() = Some(Err(changed()));
                return;
            };
            self.queue_export(cx, move |_| host.prepare_macos_panel_drag_out(ticket));
        }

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
                history.is_some() != favorite.is_some()
                    && (1..=50).contains(&self.item_ids.len())
                    && cx.try_global::<gpui::TextPaintMask>().is_none()
            }) else {
                *self.state.export.lock().unwrap() = Some(Err(changed()));
                return;
            };
            self.queue_export(cx, move |drag| {
                host.prepare_macos_drag_out(
                    &drag.item_ids, history.as_ref(), favorite.as_deref(), lease, ticket,
                )
            });
        }

        fn queue_export(
            &self,
            cx: &mut App,
            prepare: impl FnOnce(&ContentDrag) -> Result<MacDragExport, String> + Send + 'static,
        ) {
            let drag = self.clone();
            cx.background_executor()
                .spawn(async move {
                    if !drag.active() {
                        return;
                    }
                    let payload = prepare(&drag);
                    let mut slot = drag.state.export.lock().unwrap();
                    if drag.active() {
                        *slot = Some(
                            payload
                                .map(|value| Arc::new(Mutex::new(value)))
                                .map_err(|_| changed()),
                        );
                    }
                })
                .detach();
        }

        pub(crate) fn outside_for_export(&self, event: &MouseMoveEvent, window: &Window) -> bool {
            let size = window.viewport_size();
            self.active()
                && outside(
                    [event.position.x.into(), event.position.y.into()],
                    [size.width.into(), size.height.into()],
                    event.pressed_button == Some(MouseButton::Left),
                )
        }

        pub(crate) fn export_if_ready(
            &self,
            window: &mut Window,
            cx: &mut App,
        ) -> Result<bool, String> {
            let owner = Window::window_handle(window);
            if !macos_interactive()
                || !window.is_window_active()
                || !cx.has_active_drag()
                || !cx.try_global::<Routing>().is_some_and(|routing| {
                    routing.current.as_ref().is_some_and(|(current, handle)| {
                        *handle == owner && Arc::ptr_eq(&current.state, &self.state)
                    })
                })
            {
                return Ok(false);
            }
            let Ok(handle) = raw_window_handle::HasWindowHandle::window_handle(&*window) else {
                return Ok(false);
            };
            let RawWindowHandle::AppKit(app) = handle.as_raw() else {
                return Ok(false);
            };
            let view = app.ns_view.as_ptr();
            if !unsafe { ec_drag_out_crossed(view) } {
                return Ok(false);
            }
            let export = {
                let mut slot = self.state.export.lock().unwrap();
                match slot.as_ref() {
                    Some(Ok(payload)) => Arc::clone(payload),
                    Some(Err(_)) => {
                        slot.take();
                        return Err(changed());
                    }
                    None => return Ok(false),
                }
            };
            if cx.try_global::<gpui::TextPaintMask>().is_some() {
                return Err(changed());
            }
            let (started, handoff) = oneshot::channel();
            let Some((transfer, parts)) = Transfer::create(self.clone(), export, started)? else {
                return Ok(false);
            };
            let state = Arc::downgrade(&self.state);
            cx.spawn(async move |cx| {
                if handoff.await.is_err() {
                    return;
                }
                let _ = owner.update(cx, |_, window, cx| {
                    // An old callback must not stop a newer gesture.
                    if cx.try_global::<Routing>().is_some_and(|routing| {
                        routing.current.as_ref().is_some_and(|(current, handle)| {
                            *handle == owner && state.ptr_eq(&Arc::downgrade(&current.state))
                        })
                    }) {
                        cx.global_mut::<Routing>().current.take();
                        cx.stop_active_drag(window);
                        clear_target(window);
                    }
                });
            })
            .detach();
            // Native code captures only this drag event and weak source view,
            // then starts AppKit outside the GPUI input/entity borrow.
            unsafe {
                ec_drag_out_start(
                    view,
                    parts.as_ptr(),
                    parts.len(),
                    Box::into_raw(transfer).cast(),
                    verify,
                    begin,
                    release,
                    accept_promises,
                    write_promise,
                    retire_promises,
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
    fn macos_drag_out_preflight_preserves_internal_drop_and_only_commits_once() {
        let gesture = || ContentDrag::history(vec!["entry".into()], "".into(), 1, 2, "row".into());
        let drag = gesture();
        let (tx, mut rx) = oneshot::channel();
        let pending = Handoff::new(drag.clone(), tx);
        assert!(pending.current() && drag.active() && !drag.went_native());
        drop(pending); // returned to the window, or AppKit rejected startup
        assert!(matches!(
            rx.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        ));
        assert!(drag.active() && !drag.went_native());
        let (tx, _rx) = oneshot::channel();
        let late = Handoff::new(drag.clone(), tx);
        assert!(drag.claim());
        assert!(!late.current() && !late.begin() && drag.is_claimed() && !drag.went_native());

        let cancelled = gesture();
        let (tx, rx) = oneshot::channel();
        let abandoned = Handoff::new(cancelled.clone(), tx);
        drop(rx);
        assert!(!abandoned.begin() && cancelled.active() && !cancelled.went_native());
        cancelled.cancel();
        assert!(!abandoned.current());

        let drag = gesture();
        let (tx, mut rx) = oneshot::channel();
        let started = Handoff::new(drag.clone(), tx);
        assert!(started.begin() && started.current() && !started.begin());
        assert!(rx.try_recv().is_ok());
        assert!(!drag.active() && drag.went_native() && !drag.claim());
        drop(started);
        assert_eq!(drag.state.native.load(Ordering::Acquire), 2);
    }

    #[test]
    fn macos_drag_out_panel_handoff_keeps_internal_drop_or_commits_copy_once() {
        let panel = || ContentDrag::favorite(
            Some("guides".into()), vec!["leaf".into()], vec![vec!["guides".into(), "leaf".into()]],
            "revision".into(), 7, 9, "Panel".into(),
        );
        let internal = panel();
        let (tx, _rx) = oneshot::channel();
        let pending = Handoff::new(internal.clone(), tx);
        assert!(internal.claim());
        assert!(!pending.begin() && !pending.current());
        assert!(internal.is_claimed() && !internal.went_native());
        let external = panel();
        let (tx, mut rx) = oneshot::channel();
        let committed = Handoff::new(external.clone(), tx);
        assert!(committed.begin() && rx.try_recv().is_ok());
        assert!(!external.claim() && !committed.begin());
        assert_eq!(external.verb(false, true), tr("复制", "Copy"));
        assert_eq!(external.verb(true, true), tr("复制", "Copy"));
        drop(committed);
        assert!(!external.active() && !external.is_claimed());
    }

    #[test]
    fn macos_drag_out_requires_explicit_boundary_and_a_single_owner() {
        let size = [460., 600.];
        for pos in [
            [10., 0.],
            [460., 599.],
            [464., 600.],
            [0., -4.],
            [f32::NAN, 0.],
        ] {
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
            None,
            vec!["entry".into()],
            vec![],
            "rev".into(),
            5,
            9,
            "favorite".into(),
        );
        assert!(favorite.claim());
        assert!(!favorite.transfer_to_appkit());
    }
}
