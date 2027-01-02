//! A context menu is a deferred child of the window that received the click.
//! Keep the AppKit lifetime/keyboard guard, without opening a panel or changing
//! the first responder. Items, leases, scrolling and submenus use HistoryMenu.
use super::*;
use gpui::{anchored, deferred, point, AnyWindowHandle, Bounds, Entity, Pixels, Size};

pub(crate) struct InlineAnchor {
    owner: AnyWindowHandle,
    viewport: Size<Pixels>,
    trigger: Rect,
    button: bool,
    snapshot: popup::Anchor,
    guard: popup::ContextAnchor,
}

impl InlineAnchor {
    pub(crate) fn capture(window: &Window, _: &App) -> Option<Self> {
        let p = window.mouse_position();
        let guard = popup::ContextAnchor::capture(window)?;
        Self::new(window, (p.x.into(), p.y.into(), 1., 1.), false, guard)
    }

    pub(crate) fn button(window: &Window, _: &App, bounds: Bounds<Pixels>) -> Option<Self> {
        let p = bounds.center();
        let guard = popup::ContextAnchor::button(window, p.x.into(), p.y.into())?;
        Self::new(
            window,
            (
                bounds.left().into(),
                bounds.top().into(),
                bounds.size.width.into(),
                bounds.size.height.into(),
            ),
            true,
            guard,
        )
    }

    fn new(
        window: &Window,
        trigger: Rect,
        button: bool,
        guard: popup::ContextAnchor,
    ) -> Option<Self> {
        Some(Self {
            owner: window.window_handle(),
            viewport: window.viewport_size(),
            trigger,
            button,
            snapshot: guard.anchor(),
            guard,
        })
    }

    pub(crate) fn anchor(&self) -> popup::Anchor {
        self.snapshot
    }

    pub(in crate::menu::history) fn current(&self, window: &Window) -> bool {
        self.valid(window, false)
    }

    fn valid(&self, window: &Window, rendering: bool) -> bool {
        self.owner == window.window_handle()
            && self.viewport == window.viewport_size()
            && self.guard.inline_current(rendering)
    }

    pub(in crate::menu::history) fn take_key(&self) -> Option<&'static str> {
        self.guard.inline_key()
    }

    pub(in crate::menu::history) fn clear_keys(&self) {
        self.guard.clear_inline_keys();
    }
}

#[derive(Clone)]
pub(crate) enum MacMenu {
    Inline(Entity<ContextMenuPopup>),
    #[cfg(debug_assertions)]
    Fixture(WindowHandle<ContextMenuPopup>),
}

impl MacMenu {
    pub(super) fn show(
        host: &HostState,
        lease: u64,
        scope: MenuScope,
        anchor: InlineAnchor,
        groups: Groups,
        context: HistoryMenuContext,
        peers: Vec<HistoryMenuPeer>,
        tokens: DesignTokens,
        dark: bool,
        selected: HistorySelectHandler,
        cx: &mut App,
    ) -> Option<Self> {
        let viewport = (
            f32::from(anchor.viewport.width),
            f32::from(anchor.viewport.height),
        );
        let width = model::ROOT_WIDTH.min(viewport.0 - model::SHADOW * 2.);
        let layout = Layout::in_window(
            viewport,
            anchor.trigger,
            anchor.button,
            groups.height(width, context.count > 1),
            groups.max_child_height(peers.len()),
        )?;
        let owner = anchor.owner;
        let entity = cx.new(|cx| {
            let mut state = HistoryMenu::new(
                host.clone(),
                scope,
                context,
                peers,
                groups,
                layout,
                cx.focus_handle(),
                selected,
            );
            state.inline = Some(anchor);
            ContextMenuPopup {
                host: None,
                tokens,
                dark,
                lease,
                blocks: Vec::new(),
                card_width: width,
                capped: false,
                on_select: Rc::new(|_, _, _| {}),
                history: Some(state),
            }
        });
        let weak = entity.downgrade();
        // The request may arrive inside an owner update. Wait for that borrow
        // to finish and reject invalidated clicks before the first paint.
        cx.defer(move |app| {
            let started = owner
                .update(app, |_, window, app| {
                    weak.update(app, |menu, cx| {
                        if !menu.history_current() || !menu.inline_current(window, false) {
                            return false;
                        }
                        menu.watch_history(window, cx);
                        window.refresh();
                        true
                    })
                    .unwrap_or(false)
                })
                .unwrap_or(false);
            if !started {
                let _ = weak.update(app, |menu, cx| {
                    menu.select_history(lease, MenuSelection::Dismiss, cx);
                });
            }
        });
        Some(Self::Inline(entity))
    }

    pub(crate) fn layer(&self, window: &Window, cx: &App) -> Option<AnyElement> {
        let entity = match self {
            Self::Inline(entity) => entity,
            #[cfg(debug_assertions)]
            Self::Fixture(_) => return None,
        };
        let menu = entity.read(cx);
        if !menu.history_current() || !menu.inline_current(window, true) {
            return None;
        }
        let size = window.viewport_size();
        // Explicit window coordinates escape a scrolled gallery, a narrow
        // favorites column or the footer's own content mask.
        Some(
            deferred(
                anchored()
                    .position(point(px(0.), px(0.)))
                    .snap_to_window()
                    .child(div().w(size.width).h(size.height).child(entity.clone())),
            )
            .with_priority(4)
            .into_any_element(),
        )
    }

    pub(crate) fn dismiss(slot: &mut Option<Self>, cx: &mut App) {
        if let Some(menu) = slot.take() {
            menu.hide_matching(None, cx);
        }
    }

    pub(super) fn hide_matching(self, lease: Option<u64>, cx: &mut App) -> bool {
        match self {
            Self::Inline(entity) => entity.update(cx, |menu, cx| {
                if menu.lease == 0 || lease.is_some_and(|id| id != menu.lease) {
                    return false;
                }
                // Drop only the guard for this presentation. Closing the owner
                // window or resetting its native hit mask would hide the list.
                menu.retire();
                cx.notify();
                true
            }),
            #[cfg(debug_assertions)]
            Self::Fixture(handle) => ContextMenuPopup::hide_matching(handle, lease, cx),
        }
    }

    #[cfg(debug_assertions)]
    pub(super) fn fixture(self) -> WindowHandle<ContextMenuPopup> {
        match self {
            Self::Fixture(handle) => handle,
            Self::Inline(_) => panic!("expected isolated menu fixture"),
        }
    }
}

impl ContextMenuPopup {
    fn inline_current(&self, window: &Window, rendering: bool) -> bool {
        self.history
            .as_ref()
            .and_then(|history| history.inline.as_ref())
            .is_some_and(|anchor| anchor.valid(window, rendering))
    }
}

#[cfg(debug_assertions)]
impl ContextMenuPopup {
    /// Exercise the production overlay on the isolated clipboard list. Native
    /// button coordinates avoid requiring the CI machine's physical pointer.
    #[doc(hidden)]
    pub async fn exercise_mac_inline_menu(
        owner: WindowHandle<crate::view::ClipboardPreview>,
        host: &HostState,
        tokens: &DesignTokens,
        cx: &mut gpui::AsyncApp,
    ) {
        assert!(cliphost_core::is_headless());
        assert_eq!(
            std::env::var("EACLIP_MAC_WORKSPACE_VISUAL").as_deref(),
            Ok("1")
        );
        let windows = cx.update(|app| app.windows().len()).unwrap();
        for button in [true, false] {
            host.request_show();
            let lease = crate::menu::next_lease();
            assert!(host.acquire_native_context_menu(lease, "clipboard"));
            let (tx, rx) = oneshot::channel();
            let handle = owner
                .update(cx, |view, window, cx| {
                    let bounds = if button {
                        let size = window.viewport_size();
                        Bounds::new(
                            point(size.width - px(56.), size.height - px(38.)),
                            gpui::size(px(28.), px(26.)),
                        )
                    } else {
                        Bounds::new(point(px(32.), px(88.)), gpui::size(px(1.), px(1.)))
                    };
                    let mut anchor =
                        InlineAnchor::button(window, cx, bounds).expect("live clipboard owner");
                    anchor.button = button;
                    let menu = Self::show_mac_history_commands(
                        host,
                        lease,
                        anchor,
                        tokens.clone(),
                        false,
                        tx,
                        cx,
                    )
                    .unwrap();
                    view.inline_menu = Some(menu.clone());
                    cx.notify();
                    menu
                })
                .unwrap();
            Timer::after(Duration::from_millis(400)).await;
            let position = owner
                .update(cx, |_, window, cx| {
                    assert_eq!(cx.windows().len(), windows, "menu created a window");
                    assert!(window.is_window_active());
                    let MacMenu::Inline(entity) = &handle else {
                        panic!("expected inline menu")
                    };
                    let menu = entity.read(cx);
                    let state = menu.history.as_ref().unwrap();
                    let card = state.card_regions.borrow()[&0];
                    let trigger = state.inline.as_ref().unwrap().trigger;
                    let (left, top, width, height) = state.layout.root;
                    // The probe is inside the card's one-point border.
                    assert!((card.0 + model::SHADOW - left).abs() <= 1.5);
                    assert!((card.1 + model::SHADOW - top).abs() <= 1.5);
                    if button {
                        assert!((left + width - trigger.0 - trigger.2).abs() < 1.);
                        assert!((top + height + 4. - trigger.1).abs() < 1.);
                        let rect =
                            state.row_bounds.borrow()[&format!("{:?}", Target::Action("add-text"))];
                        point(px(rect.0 + rect.2 / 2.), px(rect.1 + rect.3 / 2.))
                    } else {
                        assert_eq!((left, top), (trigger.0, trigger.1));
                        let _ = popup::fixture_snapshot(window, "history-inline-light.png");
                        point(window.viewport_size().width - px(40.), px(160.))
                    }
                })
                .unwrap();
            popup::fixture_click(AnyWindowHandle::from(owner), position, cx);
            let answer = tokio::select! {
                result = Self::wait_for_selection(handle, lease, rx, cx, |_| true) => result,
                _ = Timer::after(Duration::from_secs(3)) => panic!("menu did not handle click"),
            };
            assert_eq!(answer, Some(button.then_some("add-text")));
            owner
                .update(cx, |view, _, cx| {
                    MacMenu::dismiss(&mut view.inline_menu, cx);
                    cx.notify();
                })
                .unwrap();
            assert!(host.release_native_context_menu(lease));
        }
        println!(
            "GPUI clipboard menus stayed in one window at button and pointer positions on Metal."
        );
    }
}
