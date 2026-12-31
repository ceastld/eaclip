//! One opt-in return to the application that opened the clipboard. A menu
//! or shortcut can only consume the destination it was actually shown.
use std::cell::Cell;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Destination {
    token: u64,
    pub(crate) name: String,
    pub(crate) shortcuts: HistoryShortcuts,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct HistoryShortcuts {
    pub(crate) numbers: bool,
    pub(crate) double_click: bool,
    pub(crate) single_click: bool,
    pub(crate) enter: bool,
}

impl HistoryShortcuts {
    fn from_menu(bits: u32, favorites_page: bool) -> Self {
        // A conflicting click mode is never an invitation to paste.
        if favorites_page || bits & !15 != 0 || bits & 6 == 6 {
            return Self::default();
        }
        Self {
            numbers: bits & 1 != 0,
            double_click: bits & 2 != 0,
            single_click: bits & 4 != 0,
            enter: bits & 8 != 0,
        }
    }

    pub(crate) fn pointer(self) -> bool {
        self.single_click || self.double_click
    }
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
impl Destination {
    pub(crate) fn token(&self) -> u64 {
        self.token
    }
}

#[cfg(all(test, target_os = "macos", feature = "fusion"))]
impl Destination {
    pub(crate) fn test_destination(token: u64) -> Self {
        Self {
            token,
            name: "Notes".into(),
            shortcuts: HistoryShortcuts::default(),
        }
    }
}

fn destination_name(bytes: &[u8]) -> Option<String> {
    let raw = std::str::from_utf8(bytes).ok()?;
    let name: String = raw
        .chars()
        .filter(|ch| {
            !ch.is_control()
                && !matches!(ch, '\u{061c}' | '\u{200b}'..='\u{200f}' |
            '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
        })
        .collect();
    let name = name.trim();
    // A truncated or missing app name could make two destinations look alike.
    (!name.is_empty() && name.chars().count() <= 64).then(|| name.to_owned())
}

struct Offer {
    destination: Destination,
    activation: (isize, u64),
    favorites_page: bool,
    claimed: Cell<bool>,
}

// Setting the initial CeaBox window id advances its generation once. A second
// show, a hide or a replacement invocation must not inherit the pending token.
fn search_binding(
    generation: u64,
    before: cliphost_core::host::CeaBoxNativeSnapshot,
    after: cliphost_core::host::CeaBoxNativeSnapshot,
) -> bool {
    before.visible
        && before.generation == generation
        && after.visible
        && after.hwnd != 0
        && after.generation == generation.wrapping_add(u64::from(before.hwnd != after.hwnd))
}

impl Offer {
    fn matches(&self, activation: (isize, u64), route: &str) -> bool {
        self.activation == activation
            && self.activation.0 != 0
            && route.split(['?', '#']).next().is_some_and(|path| {
                let page = if self.favorites_page {
                    "/favorites"
                } else {
                    "/clipboard"
                };
                path == page
                    || path
                        .strip_prefix(page)
                        .is_some_and(|tail| tail.starts_with('/'))
            })
    }

    fn claim(&self, target: &Destination, count: usize, favorite: bool) -> bool {
        target == &self.destination
            && target.token != 0
            && (1..=50).contains(&count)
            && (!self.favorites_page || favorite)
            && (!favorite || count == 1)
            && !self.claimed.replace(true)
    }
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub(crate) use native::{
    bind_search, claim_search, destination, paste, returning, route_changed, search_destination,
    HistoryGesture,
};
#[cfg(all(target_os = "macos", feature = "fusion"))]
pub use native::{show, show_search};

#[cfg(all(target_os = "macos", feature = "fusion"))]
mod native {
    use super::*;
    use crate::view::ClipboardPreview;
    use cliphost_core::{
        host::{MacHistoryShortcut, MacListPaste, MacPasteTarget},
        i18n::tr,
        HostState,
    };
    use gpui::{App, AsyncApp, Timer, Window, WindowHandle};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::{
        cell::RefCell,
        ffi::c_void,
        rc::Rc,
        sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        },
        time::Duration,
    };

    unsafe extern "C" {
        fn ec_history_return_shortcuts() -> u32;
        fn ec_return_bind(
            token: u64,
            view: *mut c_void,
            cancel: extern "C" fn(u64),
            version: *mut i64,
            name: *mut u8,
            capacity: usize,
        ) -> usize;
        fn ec_return_end(token: u64);
        fn ec_return_latest(token: u64) -> bool;
        fn ec_return_stage(token: u64) -> i32;
        fn ec_return_activate(token: u64) -> bool;
        fn ec_return_take(token: u64) -> *mut c_void;
    }
    const OPENING: i32 = 1;
    const CHOOSING: i32 = 2;
    const RETURNING: i32 = 3;
    const ARRIVED: i32 = 4;

    struct Session {
        offer: Offer,
        search: bool,
        host: Arc<HostState>,
        version: i64,
        cancelled: Arc<AtomicBool>,
        presentation: Cell<Option<(isize, u64, u64, bool)>>,
    }

    thread_local! {
        static ACTIVE: RefCell<Option<Rc<Session>>> = const { RefCell::new(None) };
        static PENDING_SEARCH: RefCell<Option<(std::sync::Weak<HostState>, u64, u64)>> =
            const { RefCell::new(None) };
    }

    fn active() -> Option<Rc<Session>> {
        ACTIVE.with(|slot| slot.borrow().clone())
    }

    // Called synchronously on the main thread even during focus callbacks.
    // Do not borrow GPUI or query AppKit while it is notifying its observers.
    extern "C" fn cancel(token: u64) {
        let _ = ACTIVE.try_with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot
                .as_ref()
                .is_some_and(|s| s.offer.destination.token == token)
            {
                if let Some(s) = slot.take() {
                    s.cancelled.store(true, Ordering::Release);
                }
            }
        });
    }

    fn bind(token: u64, window: &Window) -> Option<(Destination, i64)> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::AppKit(app) = handle.as_raw() else {
            return None;
        };
        let mut bytes = [0u8; 512];
        let mut version = -1;
        let len = unsafe {
            ec_return_bind(
                token,
                app.ns_view.as_ptr(),
                cancel,
                &mut version,
                bytes.as_mut_ptr(),
                bytes.len(),
            )
        };
        let name = destination_name(bytes.get(..len)?)?;
        (version >= 0).then_some((
            Destination {
                token,
                name,
                shortcuts: HistoryShortcuts::default(),
            },
            version,
        ))
    }

    fn stale() -> String {
        tr(
            "回贴目标或剪贴板已变化，请从目标应用重新打开列表。",
            "Destination or clipboard changed. Reopen the list from the target app.",
        )
        .into()
    }

    impl Session {
        fn stage(&self) -> i32 {
            if self.cancelled.load(Ordering::Acquire) {
                return 0;
            }
            unsafe { ec_return_stage(self.offer.destination.token) }
        }

        fn current(&self) -> bool {
            if self.search {
                let s = self.host.ceabox_native_snapshot();
                return s.visible
                    && (s.hwnd, s.generation) == self.offer.activation
                    && !self.cancelled.load(Ordering::Acquire);
            }
            self.offer.matches(
                self.host.native_clipboard_activation_stamp(),
                &self.host.native_clipboard_route(),
            ) && self.presentation.get() == Some(self.host.native_clipboard_presentation_stamp())
                && self.host.native_clipboard_list_presented()
                && !self.cancelled.load(Ordering::Acquire)
        }

        fn end(&self) {
            unsafe {
                ec_return_end(self.offer.destination.token);
            }
        }

        async fn deliver(&self, prepared: MacListPaste, cx: &mut AsyncApp) -> Result<(), String> {
            let host = self.host.clone();
            let token = self.offer.destination.token;
            if !self.current()
                || !host.macos_list_paste_current(&prepared)
                || !unsafe { ec_return_activate(token) }
            {
                return Err(stale());
            }
            // AppKit accepting activateWithOptions does not imply the app has
            // actually regained focus. Never capture a replacement receiver.
            loop {
                Timer::after(Duration::from_millis(25)).await;
                match self.stage() {
                    RETURNING => continue,
                    ARRIVED => break,
                    _ => return Err(stale()),
                }
            }
            // Keep the original AppKit ticket (including board and focus
            // guards) alive until the wait ends. Only then transfer it to AX.
            prepared
                .wait_after_activation(
                    &host,
                    || self.current() && self.stage() == ARRIVED,
                    Timer::after,
                )
                .await?;
            let snapshot = unsafe { ec_return_take(token) };
            if snapshot.is_null() {
                return Err(stale());
            }
            // SAFETY: native take transfers the original +1 AX snapshot once.
            let target = unsafe { MacPasteTarget::from_raw(snapshot) };
            let cancelled = self.cancelled.clone();
            cx.background_executor()
                .spawn(async move { host.macos_commit_list_paste(prepared, target, cancelled) })
                .await
        }
    }

    // The status callback runs before CeaBox exists. Defer activation until
    // bind_search can bind exactly that command's actual GPUI window.
    pub fn show_search(
        handle: WindowHandle<ClipboardPreview>,
        host: &Arc<HostState>,
        token: u64,
        cx: &mut App,
    ) {
        use crate::instance::macos_activation::SearchRequest;
        let generation = host.ceabox_native_snapshot().generation.wrapping_add(1);
        if !handle.read(cx).is_ok_and(|view| view.macos_accepts_search(cx))
            || !SearchRequest::Show(cliphost_core::ceabox::CeaBoxSource::All).present(host)
        {
            unsafe { ec_return_end(token) };
            return;
        }
        PENDING_SEARCH.with(|slot| {
            slot.replace((token != 0).then(|| (Arc::downgrade(host), generation, token)))
        });
        if token == 0 {
            cx.activate(true);
        }
    }

    pub(crate) fn bind_search(
        host: &Arc<HostState>,
        before: cliphost_core::host::CeaBoxNativeSnapshot,
        window: &Window,
        cx: &mut App,
    ) {
        let Some((owner, generation, token)) = PENDING_SEARCH.with(|slot| slot.take()) else {
            return;
        };
        let s = host.ceabox_native_snapshot();
        let bound = (search_binding(generation, before, s) && owner.ptr_eq(&Arc::downgrade(host)))
            .then(|| bind(token, window))
            .flatten();
        let Some((destination, version)) = bound else {
            unsafe { ec_return_end(token) };
            return;
        };
        let session = Rc::new(Session {
            offer: Offer {
                activation: (s.hwnd, s.generation),
                destination,
                favorites_page: false,
                claimed: Cell::new(false),
            },
            search: true,
            host: host.clone(),
            version,
            cancelled: Arc::new(AtomicBool::new(false)),
            presentation: Cell::new(None),
        });
        ACTIVE.with(|slot| slot.replace(Some(session.clone())));
        cx.spawn(async move |cx| {
            while session.current() && session.stage() == OPENING {
                Timer::after(Duration::from_millis(30)).await;
            }
            let _ = cx.update(|cx| cx.refresh_windows());
            while session.current() && session.stage() != 0 {
                Timer::after(Duration::from_millis(150)).await;
            }
            session.end();
            let _ = cx.update(|cx| cx.refresh_windows());
        })
        .detach();
    }

    pub(crate) fn search_destination(host: &Arc<HostState>) -> Option<Destination> {
        let s = active()?;
        (s.search
            && Arc::ptr_eq(host, &s.host)
            && !s.offer.claimed.get()
            && s.current()
            && s.stage() == CHOOSING
            && host.macos_history_output_idle())
        .then(|| s.offer.destination.clone())
    }

    pub(crate) struct SearchReturn(Rc<Session>);

    pub(crate) fn claim_search(host: &Arc<HostState>, shown: &Destination) -> Option<SearchReturn> {
        let s = active()?;
        if !s.search
            || !Arc::ptr_eq(host, &s.host)
            || !s.current()
            || s.stage() != CHOOSING
            || !host.macos_history_output_idle()
            || !s.offer.claim(shown, 1, false)
        {
            return None;
        }
        Some(SearchReturn(s))
    }

    impl SearchReturn {
        pub(crate) fn version(&self) -> i64 {
            self.0.version
        }
        pub(crate) async fn deliver(
            self,
            data: MacListPaste,
            cx: &mut AsyncApp,
        ) -> Result<(), String> {
            self.0.deliver(data, cx).await
        }
    }

    impl Drop for SearchReturn {
        fn drop(&mut self) {
            self.0.end();
        }
    }

    /// A normal show has no AX snapshot. Only the status item's explicit
    /// opt-in path can create one, before EaClip becomes the foreground app.
    pub fn show(
        handle: WindowHandle<ClipboardPreview>,
        host: Arc<HostState>,
        token: u64,
        favorites_page: bool,
        cx: &mut App,
    ) {
        let binding = if token != 0 {
            handle
                .update(cx, |_, window, _| bind(token, window))
                .ok()
                .flatten()
        } else {
            None
        };
        host.show_web_route(if favorites_page {
            "/favorites"
        } else {
            "/clipboard"
        });
        cx.activate(true);
        let Some((mut destination, version)) = binding else {
            unsafe { ec_return_end(token) };
            return;
        };
        // The menu invalidates the native token on every change. Favorites
        // and the separate search panel never inherit history gestures.
        destination.shortcuts =
            HistoryShortcuts::from_menu(unsafe { ec_history_return_shortcuts() }, favorites_page);
        let offer = Offer {
            destination,
            activation: host.native_clipboard_activation_stamp(),
            favorites_page,
            claimed: Cell::new(false),
        };
        let session = Rc::new(Session {
            offer,
            search: false,
            host,
            version,
            cancelled: Arc::new(AtomicBool::new(false)),
            presentation: Cell::new(None),
        });
        ACTIVE.with(|slot| slot.replace(Some(session.clone())));
        cx.spawn(async move |cx| {
            // GPUI may still be presenting a different route for the first frame.
            for _ in 0..100 {
                Timer::after(Duration::from_millis(30)).await;
                let stage = session.stage();
                if stage != OPENING && stage != CHOOSING {
                    break;
                }
                if stage == CHOOSING
                    && session.host.native_clipboard_list_presented()
                    && session.offer.matches(
                        session.host.native_clipboard_activation_stamp(),
                        &session.host.native_clipboard_route(),
                    )
                {
                    session
                        .presentation
                        .set(Some(session.host.native_clipboard_presentation_stamp()));
                    let _ = cx.update(|cx| cx.refresh_windows());
                    break;
                }
            }
            // End on a real window/route change, clipboard replacement or timeout.
            // During delivery this also propagates app switches to the AX worker.
            while session.current() && session.stage() != 0 {
                Timer::after(Duration::from_millis(200)).await;
            }
            session.end();
            let _ = cx.update(|cx| cx.refresh_windows());
        })
        .detach();
    }

    // The list input epoch also changes during regular menu tracking. Retire
    // on the actual page transition instead, even if Tab is pressed twice
    // between consecutive workspace checks.
    pub(crate) fn route_changed(host: &Arc<HostState>, route: &str) {
        if let Some(s) = active() {
            if !s.search
                && Arc::ptr_eq(host, &s.host)
                && s.presentation.get().is_some()
                && !s
                    .offer
                    .matches(host.native_clipboard_activation_stamp(), route)
            {
                s.end();
            }
        }
    }

    pub(crate) fn destination(host: &Arc<HostState>) -> Option<Destination> {
        let s = active()?;
        (!s.search
            && Arc::ptr_eq(host, &s.host)
            && !s.offer.claimed.get()
            && s.current()
            && s.stage() == CHOOSING)
            .then(|| s.offer.destination.clone())
    }

    pub(crate) fn returning(host: &Arc<HostState>) -> bool {
        active().is_some_and(|s| !s.search && Arc::ptr_eq(host, &s.host) && s.offer.claimed.get())
    }

    pub(crate) enum HistoryGesture {
        Row(MacHistoryShortcut),
        Enter(MacHistoryShortcut),
        // An explicit toolbar click needs no digit or row-click permission.
        // Retain the page stamp or the favorite tree revision through preparation.
        HoverHistory(MacHistoryShortcut),
        HoverFavorite(String),
    }

    pub(crate) fn paste(
        host: Arc<HostState>,
        target: Destination,
        ids: Vec<String>,
        favorite: bool,
        plain: bool,
        prepared: Option<MacListPaste>,
        shortcut: Option<HistoryGesture>,
        cx: &mut App,
    ) -> Result<(), String> {
        let s = active().ok_or_else(stale)?;
        let request = host.capture_native_clipboard_action(None)?;
        if s.search
            || !Arc::ptr_eq(&host, &s.host)
            || !s.current()
            || s.stage() != CHOOSING
            || shortcut.as_ref().is_some_and(|seen| {
                plain
                    || prepared.is_some()
                    || match seen {
                        HistoryGesture::Row(page) => {
                            favorite || ids.len() != 1
                                || !(target.shortcuts.numbers || target.shortcuts.pointer())
                                || !page.current(&host)
                        }
                        HistoryGesture::Enter(page) => {
                            favorite || !target.shortcuts.enter || !page.current(&host)
                        }
                        HistoryGesture::HoverHistory(page) => {
                            favorite || ids.len() != 1 || !page.current(&host)
                        }
                        HistoryGesture::HoverFavorite(revision) => {
                            !favorite || ids.len() != 1 || revision.is_empty()
                        }
                    }
            })
            || prepared.as_ref().is_some_and(|batch| {
                let matches = if plain {
                    batch.matches_text_result(&ids, favorite, s.version)
                        || (!favorite && batch.matches_history_text(&ids, s.version))
                } else {
                    !favorite && batch.matches_history(&ids, s.version)
                };
                !matches || !host.macos_list_paste_current(batch)
            })
            || !s.offer.claim(&target, ids.len(), favorite)
        {
            return Err(stale());
        }
        let toolbar = matches!(&shortcut, Some(HistoryGesture::HoverHistory(_) | HistoryGesture::HoverFavorite(_)));
        cx.refresh_windows();
        cx.spawn(async move |cx| {
            let prepared = if let Some(batch) = prepared {
                // Use the exact batch or text result already confirmed.
                Ok(batch)
            } else {
                let worker = host.clone();
                let version = s.version;
                cx.background_executor()
                    .spawn(async move {
                        let plan = worker
                            .macos_prepare_list_paste(&ids, favorite, plain, version, &request)?;
                        if shortcut.as_ref().is_some_and(|seen| match seen {
                            HistoryGesture::Row(page) | HistoryGesture::HoverHistory(page) =>
                                !plan.matches_history_shortcut(page),
                            HistoryGesture::Enter(page) => !plan.matches_history_enter(page, &ids),
                            HistoryGesture::HoverFavorite(revision) =>
                                worker.favorite_drag_revision().as_ref().ok() != Some(revision),
                        }) {
                            return Err(stale());
                        }
                        Ok(plan)
                    })
                    .await
            };
            let result = match prepared {
                Ok(_) if toolbar && !cx.update(|cx| {
                    !crate::macos_menu_url::masked(cx) && !cx.has_active_drag()
                        && !crate::editor::has_active_input_windows()
                }).unwrap_or(false) => Err(stale()),
                Ok(data) => s.deliver(data, cx).await,
                Err(error) => Err(error),
            };
            let still_current = s.current();
            // A denied activation or a changed board cancels the capability
            // before delivering its error. Still explain an explicit attempt,
            // without showing an old error in a newly opened list.
            let same_invocation = s.offer.activation == host.native_clipboard_activation_stamp();
            s.end();
            match result {
                Ok(()) if still_current && !host.hide_snapshot().is_pinned => {
                    host.hide_native_clipboard_if_current(s.offer.activation);
                }
                Err(error) if same_invocation && unsafe { ec_return_latest(target.token) } => {
                    host.show_host_toast(
                        &error,
                        "warning",
                        Some(tr("回贴未完成", "Paste Back Incomplete")),
                        Some(5000),
                        None,
                    );
                }
                _ => {}
            }
            let _ = cx.update(|cx| cx.refresh_windows());
        })
        .detach();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(favorites_page: bool) -> Offer {
        Offer {
            destination: Destination {
                token: 18,
                name: "Notes".into(),
                shortcuts: HistoryShortcuts::default(),
            },
            activation: (31, 5),
            favorites_page,
            claimed: Cell::new(false),
        }
    }

    #[test]
    fn macos_hover_paste_without_row_shortcuts_still_needs_the_original_target() {
        for favorite in [false, true] {
            let mut offer = sample(favorite);
            let target = offer.destination.clone();
            assert!(!target.shortcuts.pointer() && !target.shortcuts.enter && !target.shortcuts.numbers);
            let mut same_app = target.clone();
            same_app.token += 1;
            assert!(!offer.claim(&same_app, 1, favorite));
            assert!(offer.claim(&target, 1, favorite));
            assert!(!offer.claim(&target, 1, favorite));
            offer.destination.token = 0;
            offer.claimed.set(false);
            assert!(!offer.claim(&offer.destination, 1, favorite));
        }
    }

    #[test]
    fn macos_return_search_binds_only_the_requested_presentation() {
        let first = cliphost_core::host::CeaBoxNativeSnapshot {
            visible: true,
            pinned: false,
            generation: 4,
            hwnd: 0,
            source: cliphost_core::ceabox::CeaBoxSource::All,
            executing: false,
        };
        let shown = cliphost_core::host::CeaBoxNativeSnapshot {
            generation: 5,
            hwnd: 31,
            ..first
        };
        assert!(search_binding(4, first, shown));
        assert!(search_binding(5, shown, shown));
        assert!(!search_binding(4, first, first));
        assert!(!search_binding(4, shown, shown));
        let mut next = shown;
        next.visible = false;
        assert!(!search_binding(4, first, next));
        next.visible = true;
        next.generation += 1;
        assert!(!search_binding(4, first, next));
        assert!(!search_binding(5, shown, next));
    }

    #[test]
    fn macos_return_shortcuts_bind_only_opted_in_history_invocations() {
        for bits in 0..=3 {
            let mode = HistoryShortcuts::from_menu(bits, false);
            assert_eq!(mode.numbers, bits == 1 || bits == 3);
            assert_eq!(mode.double_click, bits >= 2);
            assert_eq!(
                HistoryShortcuts::from_menu(bits, true),
                HistoryShortcuts::default()
            );
        }
        assert_eq!(
            HistoryShortcuts::from_menu(16, false),
            HistoryShortcuts::default()
        );
        let mut session = sample(false);
        let old = session.destination.clone();
        session.destination.shortcuts = HistoryShortcuts::from_menu(3, false);
        assert!(!session.claim(&old, 1, false));
        assert!(session.claim(&session.destination, 1, false));
        assert!(!session.claim(&session.destination, 1, false));
    }

    #[test]
    fn macos_return_single_click_and_enter_require_unambiguous_history_offers() {
        for bits in 0..16 {
            let shortcuts = HistoryShortcuts::from_menu(bits, false);
            assert_eq!(
                HistoryShortcuts::from_menu(bits, true),
                HistoryShortcuts::default()
            );
            if bits & 6 == 6 {
                assert_eq!(shortcuts, HistoryShortcuts::default());
                continue;
            }
            assert_eq!(shortcuts.single_click, bits & 4 != 0);
            assert_eq!(shortcuts.double_click, bits & 2 != 0);
            assert_eq!(shortcuts.enter, bits & 8 != 0);
            assert_eq!(shortcuts.pointer(), bits & 6 != 0);
        }
        for invalid in [16, 17, 32, u32::MAX] {
            assert_eq!(
                HistoryShortcuts::from_menu(invalid, false),
                HistoryShortcuts::default()
            );
        }
        let mut offer = sample(false);
        offer.destination.shortcuts = HistoryShortcuts::from_menu(12, false);
        let mut changed = offer.destination.clone();
        changed.shortcuts = HistoryShortcuts::from_menu(10, false);
        assert!(!offer.claim(&changed, 1, false));
        assert!(!offer.claim(&offer.destination, 51, false));
        assert!(offer.claim(&offer.destination, 50, false));
        assert!(!offer.claim(&offer.destination, 1, false));
    }

    #[test]
    fn macos_return_binds_the_original_application_and_presentation_once() {
        let session = sample(false);
        assert!(session.matches((31, 5), "/clipboard?tab=images"));
        assert!(!session.matches((31, 6), "/clipboard"));
        assert!(!session.matches((30, 5), "/clipboard"));
        assert!(!session.matches((31, 5), "/clipboardOther"));
        assert!(!session.matches((31, 5), "/favorites"));
        let mut old = session.destination.clone();
        old.token -= 1;
        assert!(!session.claim(&old, 1, false));
        old = session.destination.clone();
        old.name = "Other".into();
        assert!(!session.claim(&old, 1, false));
        assert!(!session.claim(&session.destination, 0, false));
        assert!(!session.claim(&session.destination, 51, false));
        assert!(session.claim(&session.destination, 50, false));
        assert!(!session.claim(&session.destination, 1, false));
    }

    #[test]
    fn macos_return_accepts_single_favorites_and_never_uses_an_ambiguous_label() {
        for page in [true, false] {
            let session = sample(page);
            assert_eq!(session.matches((31, 5), "/favorites/folder?filter=1"), page);
            if page {
                assert!(!session.claim(&session.destination, 1, false));
            }
            assert!(!session.claim(&session.destination, 2, true));
            assert!(session.claim(&session.destination, 1, true));
        }
        assert_eq!(
            destination_name("  文\u{202e}稿\n".as_bytes()).as_deref(),
            Some("文稿")
        );
        assert!(destination_name(b"\0 \r\n").is_none());
        assert!(destination_name(&[0xff]).is_none());
        assert!(destination_name("x".repeat(65).as_bytes()).is_none());
    }
}
