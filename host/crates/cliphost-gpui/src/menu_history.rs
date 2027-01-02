//! History-specific menu, retaining the generic popup's one no-activate HWND.
use super::{color, ContextMenuPopup, MenuAction, MenuEntry};
use crate::{
    motion, platform,
    preview::{DesignTokens, ThemeTokens},
    smooth_wheel::SmoothWheelExt,
};
use cliphost_core::{i18n::tr, window_place::overlay_work_area_from_point, HostState};
use gpui::{
    canvas, div, prelude::*, px, relative, AnimationExt, AnyElement, App, Context, FocusHandle,
    KeyDownEvent, MouseButton, ScrollHandle, SharedString, Task, Timer, Window, WindowHandle,
};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    time::{Duration, Instant},
};

#[path = "menu_history_model.rs"]
mod model;
use model::{contains, shadow, Groups, Layout, Rect};

#[cfg(all(windows, debug_assertions))]
#[path = "menu_history_fixture.rs"]
pub mod fixture;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuSelection {
    Action(&'static str),
    LanDevice(String),
    Dismiss,
}
pub type HistorySelectHandler = Rc<dyn Fn(u64, MenuSelection, &mut App)>;

#[derive(Clone, Debug)]
pub struct HistoryMenuContext {
    pub title: String,
    pub kind_label: String,
    pub icon: String,
    pub count: usize,
}
#[derive(Clone, Debug)]
pub struct HistoryMenuPeer {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub online: bool,
    pub paired: bool,
}

struct HistoryTooltip {
    text: String,
    theme: ThemeTokens,
}
impl Render for HistoryTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(300.0))
            .px(px(8.0))
            .py(px(5.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(color(&self.theme.border))
            .bg(color(&self.theme.surface))
            .text_size(px(12.0))
            .text_color(color(&self.theme.text))
            .child(self.text.clone())
    }
}
fn history_tooltip(
    text: String,
    theme: ThemeTokens,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView {
    move |_, cx| {
        cx.new(|_| HistoryTooltip {
            text: text.clone(),
            theme: theme.clone(),
        })
        .into()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Target {
    Action(&'static str),
    Child(&'static str),
    LanArrow,
    AllDevices,
    Peer(String),
}

impl Target {
    fn is_child(&self) -> bool {
        matches!(self, Self::Child(_) | Self::AllDevices | Self::Peer(_))
    }

    fn trigger(key: &'static str) -> Self {
        if key == "lan-share" {
            Self::LanArrow
        } else {
            Self::Action(key)
        }
    }

    fn opens(&self, groups: &Groups) -> Option<&'static str> {
        match self {
            Self::LanArrow => Some("lan-share"),
            Self::Action(key) if groups.submenus.contains_key(key) => Some(key),
            _ => None,
        }
    }
}

const REVIEW_DEVICE_SHARE: bool = cfg!(all(target_os = "macos", feature = "fusion"));

fn has_all_row(count: usize) -> bool {
    // The native Mac confirmation can cover at most eight devices. Keep the
    // empty placeholder for the generic desktop popup with no live peers.
    !REVIEW_DEVICE_SHARE || count == 0 || (2..=8).contains(&count)
}

fn can_choose_all(count: usize) -> bool {
    count != 0 && has_all_row(count)
}

fn child_targets(key: &str, groups: &Groups, peers: &[HistoryMenuPeer]) -> Vec<Target> {
    if key == "lan-share" {
        has_all_row(peers.len()).then_some(Target::AllDevices).into_iter()
            .chain(peers.iter().map(|peer| Target::Peer(peer.id.clone())))
            .collect()
    } else {
        groups.submenus[key]
            .iter()
            .map(|action| Target::Child(action.key))
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActionStyle {
    Primary,
    Row,
    Child,
}

/// A secondary window can own its menu without acquiring the clipboard
/// window's input lease. Only the originating panel keeps the strong token.
#[derive(Clone, Default)]
struct MenuScope {
    #[cfg(all(target_os = "macos", feature = "fusion"))]
    window: Option<(u64, std::sync::Weak<()>)>,
}

impl MenuScope {
    fn current(&self, host: &HostState, lease: u64) -> bool {
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        if let Some((id, owner)) = &self.window {
            return lease != 0 && lease == *id && owner.strong_count() != 0;
        }
        host.native_context_menu_is_current(lease)
    }

    fn keyboard_owner(&self, host: &HostState) -> Option<HostState> {
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        if self.window.is_some() {
            return None;
        }
        Some(host.clone())
    }
}

pub(super) struct HistoryMenu {
    host: HostState,
    scope: MenuScope,
    context: HistoryMenuContext,
    peers: Vec<HistoryMenuPeer>,
    groups: Groups,
    layout: Layout,
    focus: FocusHandle,
    focus_epoch: u64,
    active: Option<Target>,
    hovered: Option<Target>,
    submenu: Option<&'static str>,
    child_generation: u64,
    open_task: Option<(&'static str, Task<()>)>,
    outside_since: Option<Instant>,
    keyboard_pointer: Option<(i32, i32)>,
    finished: bool,
    opening_foreground: isize,
    row_bounds: Rc<RefCell<BTreeMap<String, Rect>>>,
    card_regions: Rc<RefCell<BTreeMap<usize, Rect>>>,
    previous_regions: Rc<RefCell<Vec<Rect>>>,
    root_scroll: ScrollHandle,
    root_scroll_y: f32,
    child_scroll: ScrollHandle,
    tweens: motion::Tweens<Target>,
    on_select: HistorySelectHandler,
    #[cfg(all(target_os = "macos", feature = "fusion"))]
    inline: Option<mac::InlineAnchor>,
}

impl HistoryMenu {
    #[allow(clippy::too_many_arguments)]
    fn new(
        host: HostState, scope: MenuScope, context: HistoryMenuContext,
        peers: Vec<HistoryMenuPeer>, groups: Groups, layout: Layout, focus: FocusHandle,
        on_select: HistorySelectHandler,
    ) -> Self {
        let active = groups
            .primary
            .first()
            .or_else(|| groups.actions().next())
            .map(|action| Target::Action(action.key));
        Self {
            host,
            scope,
            context,
            peers,
            groups,
            layout,
            focus,
            focus_epoch: 0,
            active,
            hovered: None,
            submenu: None,
            child_generation: 0,
            open_task: None,
            outside_since: None,
            keyboard_pointer: None,
            finished: false,
            opening_foreground: cliphost_core::window_menu::foreground_hwnd(),
            row_bounds: Rc::new(RefCell::new(BTreeMap::new())),
            card_regions: Rc::new(RefCell::new(BTreeMap::new())),
            previous_regions: Rc::new(RefCell::new(Vec::new())),
            root_scroll: ScrollHandle::new(),
            root_scroll_y: 0.0,
            child_scroll: ScrollHandle::new(),
            tweens: motion::Tweens::default(),
            on_select,
            #[cfg(all(target_os = "macos", feature = "fusion"))]
            inline: None,
        }
    }

    fn cursor(&self, window: &Window) -> Option<(i32, i32)> {
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        if self.inline.is_some() {
            let p = window.mouse_position();
            return Some((f32::from(p.x) as i32, f32::from(p.y) as i32));
        }
        history_cursor(window)
    }

    fn trigger_rect(&self, key: &'static str) -> Option<Rect> {
        let id = if key == "lan-share" {
            "lan-row".to_owned()
        } else {
            format!("{:?}", Target::Action(key))
        };
        self.row_bounds.borrow().get(&id).copied()
    }

    fn child_rect(&self, key: &'static str) -> Rect {
        self.layout.child(
            self.trigger_rect(key)
                .map_or(self.layout.root.1, |row| row.1),
            self.groups.child_height(key, self.peers.len()),
        )
    }

    fn accepts_child(&self, generation: u64) -> bool {
        self.submenu.is_some() && self.child_generation == generation
    }
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
#[path = "macos_history_popup.rs"]
pub(crate) mod mac;

enum HistoryOwner {
    Desktop(isize),
    #[cfg(all(target_os = "macos", feature = "fusion"))]
    Attached(gpui::DisplayId, Option<platform::popup::ContextAnchor>, MenuScope),
}

impl HistoryOwner {
    fn options(&self, _layout: Layout) -> gpui::WindowOptions {
        match self {
            Self::Desktop(_) => platform::popup::passive_options(),
            #[cfg(all(target_os = "macos", feature = "fusion"))]
            Self::Attached(display, _anchor, _) => {
                let options = platform::popup::options(Some(*display), _layout.window);
                #[cfg(debug_assertions)]
                if _anchor.is_none() && cliphost_core::is_headless()
                    && std::env::var("EACLIP_MAC_WORKSPACE_VISUAL").as_deref() == Ok("1")
                {
                    return gpui::WindowOptions { show: true, ..options };
                }
                options
            }
        }
    }

    fn present(self, window: &mut Window, layout: Layout) -> Result<(), String> {
        use crate::platform::popup::Target;
        let target = match self {
            Self::Desktop(owner) => Target::Desktop(owner),
            #[cfg(all(target_os = "macos", feature = "fusion"))]
            Self::Attached(display, anchor, _) => Target::Context(
                display,
                anchor.ok_or_else(|| tr("菜单已关闭。", "The menu has closed.").to_owned())?,
            ),
        };
        target.present(window, layout.window, vec![shadow(layout.root)])
    }
}

fn history_cursor(_window: &Window) -> Option<(i32, i32)> {
    #[cfg(all(target_os = "macos", feature = "fusion"))]
    { platform::popup::local_pointer(_window) }
    #[cfg(not(all(target_os = "macos", feature = "fusion")))]
    { platform::cursor_position() }
}

impl ContextMenuPopup {
    #[allow(clippy::too_many_arguments)]
    pub fn show_history(
        existing: &mut Option<WindowHandle<Self>>,
        host: &HostState,
        owner_hwnd: isize,
        lease: u64,
        point: (i32, i32),
        entries: Vec<MenuEntry>,
        context: HistoryMenuContext,
        peers: Vec<HistoryMenuPeer>,
        tokens: DesignTokens,
        dark: bool,
        on_select: HistorySelectHandler,
        cx: &mut App,
    ) -> Result<(), String> {
        if context.count == 0 || !host.native_context_menu_is_current(lease) {
            return Err(tr("菜单已关闭。", "The menu has closed.").into());
        }
        let area = overlay_work_area_from_point(point.0, point.1).ok_or_else(|| {
            tr(
                "无法确定菜单所在屏幕。",
                "Could not determine the menu's monitor.",
            )
            .to_owned()
        })?;
        let work = (
            area.work.left.round() as i32,
            area.work.top.round() as i32,
            area.work.width.round() as i32,
            area.work.height.round() as i32,
        );
        let groups = Groups::new(entries);
        let peers: Vec<_> = peers.into_iter().filter(|peer| peer.paired).collect();
        let layout = Layout::place(
            point,
            work,
            area.dpi_scale_y,
            groups.height(model::ROOT_WIDTH, context.count > 1),
            groups.max_child_height(peers.len()),
        );
        Self::show_history_layout(
            existing, host, HistoryOwner::Desktop(owner_hwnd), lease, groups, context, peers, layout, tokens, dark,
            on_select, cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn show_history_layout(
        existing: &mut Option<WindowHandle<Self>>,
        host: &HostState,
        owner: HistoryOwner,
        lease: u64,
        groups: Groups,
        context: HistoryMenuContext,
        peers: Vec<HistoryMenuPeer>,
        layout: Layout,
        tokens: DesignTokens,
        dark: bool,
        on_select: HistorySelectHandler,
        cx: &mut App,
    ) -> Result<(), String> {
        let scope = match &owner {
            HistoryOwner::Desktop(_) => MenuScope::default(),
            #[cfg(all(target_os = "macos", feature = "fusion"))]
            HistoryOwner::Attached(_, _, scope) => scope.clone(),
        };
        let guard_scope = scope.clone();
        let guarded_host = host.clone();
        let _guard = platform::guard_condition_inherited(move || {
            guard_scope.current(&guarded_host, lease)
        });
        Self::present_window(
            existing,
            owner.options(layout),
            scope.keyboard_owner(host),
            lease,
            tokens,
            dark,
            cx,
            |this, window, cx| {
                this.history = Some(HistoryMenu::new(
                    host.clone(), scope, context, peers, groups, layout, cx.focus_handle(), on_select,
                ));
                window.focus(&this.history.as_ref().unwrap().focus);
                #[cfg(windows)]
                {
                    let hwnd = platform::hwnd(window)?.0 as isize;
                    if !host.set_native_context_menu_hwnd(lease, hwnd) {
                        return Err(tr("菜单已关闭。", "The menu has closed.").into());
                    }
                    if !host.register_native_context_menu_keyboard(
                        lease,
                        hwnd,
                        cliphost_core::NativeContextMenuKeyboardScope {
                            presentation: lease,
                            focus: 0,
                        },
                    ) {
                        return Err(tr("菜单已关闭。", "The menu has closed.").into());
                    }
                }
                cx.notify();
                #[cfg(all(target_os = "macos", feature = "fusion", debug_assertions))]
                if matches!(owner, HistoryOwner::Attached(_, None, _)) && cliphost_core::is_headless() {
                    return Ok(());
                }
                owner.present(window, layout)?;
                this.watch_history(window, cx);
                Ok(())
            },
        )
    }

    /// The owner drains the core's lease-bound no-activate keyboard queue.
    pub fn handle_history_key(
        handle: WindowHandle<Self>,
        lease: u64,
        key: &str,
        cx: &mut App,
    ) -> bool {
        handle
            .update(cx, |this, window, cx| {
                if this.lease != lease || !this.history_current() {
                    return false;
                }
                this.history_key(key, window, cx)
            })
            .unwrap_or(false)
    }

    fn history_current(&self) -> bool {
        self.lease != 0
            && self.history.as_ref().is_some_and(|history| {
                !history.finished && history.scope.current(&history.host, self.lease)
            })
    }

    fn select_history(&mut self, lease: u64, selection: MenuSelection, cx: &mut Context<Self>) {
        if self.lease != lease || !self.history_current() {
            return;
        }
        let history = self.history.as_mut().unwrap();
        if matches!(selection, MenuSelection::Action("lan-share"))
            && !can_choose_all(history.peers.len())
        {
            return;
        }
        history.finished = true;
        history.open_task = None;
        let host = history.host.clone();
        let scope = history.scope.clone();
        let select = history.on_select.clone();
        // The two favorites import handlers only capture changeCount and
        // complete a oneshot. Sampling after a defer could bind a later copy.
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        if matches!(selection, MenuSelection::Action("add-clipboard-text" | "add-clipboard-media")) {
            select(lease, selection, cx);
            return;
        }
        cx.defer(move |cx| {
            if scope.current(&host, lease) {
                select(lease, selection, cx);
            }
        });
    }

    fn history_pointer_focus(
        &mut self,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.history_current() {
            return;
        }
        let history = self.history.as_mut().unwrap();
        if history.active.as_ref() == Some(&target) && history.hovered.as_ref() == Some(&target) {
            return;
        }
        history.active = Some(target.clone());
        history.hovered = Some(target);
        history.keyboard_pointer = None;
        // Pointer focus invalidates keys queued for the old target. Navigation
        // keys themselves do not advance this scope, preserving a drained batch.
        self.history_advance_scope(window);
        cx.notify();
    }

    fn history_advance_scope(&mut self, window: &mut Window) {
        let Some(history) = self.history.as_mut() else {
            return;
        };
        history.focus_epoch = history.focus_epoch.wrapping_add(1);
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        if let Some(anchor) = &history.inline {
            anchor.clear_keys();
        } else {
            platform::popup::clear_keys(window);
        }
        #[cfg(windows)]
        if let Ok(hwnd) = platform::hwnd(window) {
            history.host.register_native_context_menu_keyboard(
                self.lease,
                hwnd.0 as isize,
                cliphost_core::NativeContextMenuKeyboardScope {
                    presentation: self.lease,
                    focus: history.focus_epoch,
                },
            );
        }
    }

    fn history_submenu(
        &mut self,
        submenu: Option<&'static str>,
        keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(history) = self.history.as_mut() else {
            return;
        };
        history.open_task = None;
        history.outside_since = None;
        let previous = history.submenu;
        let changed = previous != submenu;
        if changed {
            history.child_generation = history.child_generation.wrapping_add(1);
            history.child_scroll = ScrollHandle::new();
        }
        history.submenu = submenu;
        if submenu.is_some() {
            history.root_scroll_y = f32::from(history.root_scroll.offset().y);
        }
        history.keyboard_pointer = if keyboard && submenu.is_some() {
            history.cursor(window)
        } else {
            None
        };
        if let Some(key) = submenu {
            if keyboard {
                history.active = child_targets(key, &history.groups, &history.peers)
                    .into_iter()
                    .next();
            } else if history.active.as_ref().is_some_and(Target::is_child) {
                history.active = Some(Target::trigger(key));
            }
        } else if history.active.as_ref().is_some_and(Target::is_child) {
            history.active = previous.map(Target::trigger);
        }
        history.hovered = None;
        if !changed && keyboard {
            history
                .child_scroll
                .set_offset(gpui::point(px(0.0), px(0.0)));
        }
        if changed && !keyboard {
            self.history_advance_scope(window);
        }
        cx.notify();
    }

    fn history_submenu_hover(
        &mut self,
        lease: u64,
        key: &'static str,
        entered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.lease != lease || !self.history_current() {
            return;
        }
        let history = self.history.as_mut().unwrap();
        if !entered {
            if history
                .open_task
                .as_ref()
                .is_some_and(|(pending, _)| *pending == key)
            {
                history.open_task = None;
            }
            return;
        }
        history.open_task = None;
        history.outside_since = None;
        if history.submenu == Some(key) {
            return;
        }
        history.open_task = Some((
            key,
            cx.spawn_in(window, async move |this, cx| {
                Timer::after(motion::HISTORY_MENU_DEVICE_OPEN).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.lease == lease && this.history_current() {
                        this.history_submenu(Some(key), false, window, cx);
                    }
                });
            }),
        ));
    }

    fn watch_history(&self, window: &mut Window, cx: &mut Context<Self>) {
        let lease = self.lease;
        cx.spawn_in(window, async move |this, cx| loop {
            Timer::after(Duration::from_millis(40)).await;
            let keep = this
                .update_in(cx, |this, window, cx| {
                    if this.lease != lease || !this.history_current() {
                        return false;
                    }
                    #[cfg(all(target_os = "macos", feature = "fusion"))]
                    {
                        let live = match &this.history.as_ref().unwrap().inline {
                            Some(anchor) => anchor.current(window),
                            None => platform::popup::local_pointer(window).is_some(),
                        };
                        if !live {
                            this.select_history(lease, MenuSelection::Dismiss, cx);
                            return false;
                        }
                        // The owner stays key, including when the menu is in its tree.
                        while let Some(key) = match &this.history.as_ref().unwrap().inline {
                            Some(anchor) => anchor.take_key(),
                            None => platform::popup::take_key(window),
                        } {
                            this.history_key(key, window, cx);
                            if !this.history_current() { return false; }
                        }
                    }
                    #[cfg(windows)]
                    if let Ok(hwnd) = platform::hwnd(window) {
                        let history = this.history.as_ref().unwrap();
                        if !history.host.register_native_context_menu_keyboard(
                            lease,
                            hwnd.0 as isize,
                            cliphost_core::NativeContextMenuKeyboardScope {
                                presentation: lease,
                                focus: history.focus_epoch,
                            },
                        ) {
                            this.select_history(lease, MenuSelection::Dismiss, cx);
                            return false;
                        }
                        let foreground = cliphost_core::window_menu::foreground_hwnd();
                        if foreground != 0
                            && foreground != hwnd.0 as isize
                            && foreground != history.host.host_hwnd()
                            && foreground != history.opening_foreground
                        {
                            this.select_history(lease, MenuSelection::Dismiss, cx);
                            return false;
                        }
                    }
                    let history = this.history.as_mut().unwrap();
                    let scroll_y = f32::from(history.root_scroll.offset().y);
                    let root_scrolled = (scroll_y - history.root_scroll_y).abs() > 0.1;
                    history.root_scroll_y = scroll_y;
                    let Some(key) = history.submenu else {
                        return true;
                    };
                    if root_scrolled {
                        this.history_submenu(None, false, window, cx);
                        return true;
                    }
                    let cursor = history.cursor(window);
                    // A keyboard-opened submenu has no pointer-leave event.
                    // Keep its keyboard path until the pointer actually moves.
                    if history.keyboard_pointer.is_some() && history.keyboard_pointer == cursor {
                        history.outside_since = None;
                        return true;
                    }
                    history.keyboard_pointer = None;
                    let inside = cursor.is_some_and(|(x, y)| {
                        #[cfg(all(target_os = "macos", feature = "fusion"))]
                        let (x, y) = (x as f32, y as f32);
                        #[cfg(not(all(target_os = "macos", feature = "fusion")))]
                        let (x, y) = {
                            if !history.host.native_context_menu_pointer_inside(lease, x, y) {
                                return false;
                            }
                            let fallback = (history.layout.window.0, history.layout.window.1, history.layout.scale);
                            #[cfg(windows)]
                            let (left, top, scale) = platform::geometry(window)
                                .map(|g| (g.left, g.top, g.scale))
                                .unwrap_or(fallback);
                            #[cfg(not(windows))]
                            let (left, top, scale) = fallback;
                            ((f64::from(x - left) / scale) as f32, (f64::from(y - top) / scale) as f32)
                        };
                        history
                            .trigger_rect(key)
                            .is_some_and(|rect| contains(rect, x, y))
                            || contains(history.child_rect(key), x, y)
                    });
                    if inside {
                        history.outside_since = None;
                    } else if history
                        .outside_since
                        .get_or_insert_with(Instant::now)
                        .elapsed()
                        >= motion::HISTORY_MENU_DEVICE_LEAVE
                    {
                        this.history_submenu(None, false, window, cx);
                    }
                    true
                })
                .unwrap_or(false);
            if !keep {
                break;
            }
        })
        .detach();
    }

    fn activate_history_target(
        &mut self,
        target: Target,
        pointer: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        if !cliphost_core::is_headless() && !match &self.history.as_ref().unwrap().inline {
            Some(anchor) => anchor.current(window),
            None => platform::popup::local_pointer(window).is_some(),
        } {
            self.select_history(self.lease, MenuSelection::Dismiss, cx);
            return;
        }
        let history = self.history.as_ref().unwrap();
        let open = if target == Target::Action("lan-share") && !has_all_row(history.peers.len()) {
            Some("lan-share")
        } else {
            target.opens(&history.groups)
        };
        if let Some(key) = open {
            self.history_submenu(Some(key), true, window, cx);
            if pointer {
                self.history_advance_scope(window);
            }
            return;
        }
        let selection = match target {
            Target::Action(key) | Target::Child(key) => MenuSelection::Action(key),
            Target::AllDevices => MenuSelection::Action("lan-share"),
            Target::Peer(id) => MenuSelection::LanDevice(id),
            Target::LanArrow => return,
        };
        self.select_history(self.lease, selection, cx);
    }

    fn history_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let lease = self.lease;
        self.history.as_mut().unwrap().open_task = None;
        if key == "tab" {
            self.select_history(lease, MenuSelection::Dismiss, cx);
            return true;
        }
        if key == "escape" {
            if self.history.as_ref().unwrap().submenu.is_some() {
                self.history_submenu(None, true, window, cx);
            } else {
                self.select_history(lease, MenuSelection::Dismiss, cx);
            }
            return true;
        }
        let shortcut = match key {
            "ctrl-c" => Some("copy-only"),
            "ctrl-p" => Some("pin-toggle"),
            "delete" => Some("delete"),
            _ => None,
        };
        if let Some(key) = shortcut {
            if self
                .history
                .as_ref()
                .unwrap()
                .groups
                .actions()
                .any(|action| action.key == key)
            {
                self.select_history(lease, MenuSelection::Action(key), cx);
            }
            return true;
        }
        let history = self.history.as_ref().unwrap();
        if key == "left" && history.submenu.is_some() {
            self.history_submenu(None, true, window, cx);
            return true;
        }
        if key == "right" {
            let key = match history.active.as_ref() {
                Some(Target::Action("lan-share")) => Some("lan-share"),
                target => target.and_then(|t| t.opens(&history.groups)),
            };
            if key.is_some() {
                self.history_submenu(key, true, window, cx);
                return true;
            }
        }
        if matches!(key, "enter" | "space") {
            if let Some(target) = history.active.clone() {
                self.activate_history_target(target, false, window, cx);
            }
            return true;
        }
        if !matches!(key, "up" | "down" | "left" | "right" | "home" | "end") {
            return false;
        }
        let active_child = history
            .submenu
            .filter(|_| history.active.as_ref().is_some_and(Target::is_child));
        let targets: Vec<_> = if let Some(key) = active_child {
            child_targets(key, &history.groups, &history.peers)
        } else {
            history
                .groups
                .actions()
                .flat_map(|action| {
                    let mut targets = vec![Target::Action(action.key)];
                    if action.key == "lan-share" {
                        targets.push(Target::LanArrow);
                    }
                    targets
                })
                .collect()
        };
        if targets.is_empty() {
            return true;
        }
        let position = history
            .active
            .as_ref()
            .and_then(|target| targets.iter().position(|item| item == target))
            .unwrap_or(0);
        let next = match key {
            "home" => 0,
            "end" => targets.len() - 1,
            "up" | "left" => (position + targets.len() - 1) % targets.len(),
            _ => (position + 1) % targets.len(),
        };
        if active_child.is_none() && history.submenu.is_some() {
            self.history_submenu(None, true, window, cx);
        }
        let history = self.history.as_mut().unwrap();
        history.active = Some(targets[next].clone());
        history.hovered = None;
        if active_child.is_some() {
            history.keyboard_pointer = history.cursor(window);
            history.outside_since = None;
        }
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        let focus_menu = history.inline.is_none();
        #[cfg(not(all(target_os = "macos", feature = "fusion")))]
        let focus_menu = true;
        if focus_menu {
            history.focus.focus(window);
        }
        self.history_reveal_active();
        cx.notify();
        true
    }

    fn history_reveal_active(&self) {
        let Some(history) = self.history.as_ref() else {
            return;
        };
        let Some(target) = history.active.as_ref() else {
            return;
        };
        let Some(rect) = history
            .row_bounds
            .borrow()
            .get(&format!("{target:?}"))
            .copied()
        else {
            return;
        };
        let (viewport, scroll) = if let Some(key) = history.submenu.filter(|_| target.is_child()) {
            (history.child_rect(key), &history.child_scroll)
        } else {
            (history.layout.root, &history.root_scroll)
        };
        let delta = if rect.1 < viewport.1 + 5.0 {
            viewport.1 + 5.0 - rect.1
        } else if rect.1 + rect.3 > viewport.1 + viewport.3 - 5.0 {
            viewport.1 + viewport.3 - 5.0 - rect.1 - rect.3
        } else {
            0.0
        };
        if delta != 0.0 {
            let offset = scroll.offset();
            scroll.set_offset(gpui::point(offset.x, offset.y + px(delta)));
        }
    }

    fn history_button(
        &mut self,
        target: Target,
        tooltip: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lease = self.lease;
        let theme = self.tokens.theme(self.dark).clone();
        let history = self.history.as_mut().unwrap();
        let active =
            history.active.as_ref() == Some(&target) || history.hovered.as_ref() == Some(&target);
        let now = Instant::now();
        let progress = history.tweens.value(
            target.clone(),
            if active { 1.0 } else { 0.0 },
            motion::HOVER,
            motion::EASE,
            now,
        );
        if history.tweens.any_active(now) {
            window.request_animation_frame();
        }
        let hover_target = target.clone();
        let move_target = target.clone();
        let click_target = target.clone();
        let child_generation = target.is_child().then_some(history.child_generation);
        let probe = history.row_bounds.clone();
        let probe_id = format!("{target:?}");
        let hover = if matches!(&target, Target::Action("delete")) {
            color(&theme.error).opacity(0.1)
        } else {
            color(&theme.hover)
        };
        div()
            .id(SharedString::from(format!(
                "history-menu-{lease}-{child_generation:?}-{target:?}"
            )))
            .relative()
            .flex()
            .items_center()
            .flex_none()
            .min_w_0()
            .rounded(px(5.0))
            .cursor_pointer()
            .gap(px(8.0))
            .bg(motion::mix_hsla(
                color(&theme.surface).opacity(0.0),
                hover,
                progress,
            ))
            .tooltip(history_tooltip(tooltip, theme))
            .on_hover(cx.listener(move |this, entered: &bool, window, cx| {
                if this.lease != lease {
                    return;
                }
                if child_generation.is_some_and(|generation| {
                    this.history
                        .as_ref()
                        .is_none_or(|history| !history.accepts_child(generation))
                }) {
                    return;
                }
                if *entered {
                    this.history_pointer_focus(hover_target.clone(), window, cx);
                } else if let Some(history) = this.history.as_mut() {
                    if history.hovered.as_ref() == Some(&hover_target) {
                        history.hovered = None;
                        cx.notify();
                    }
                }
            }))
            .on_mouse_move(cx.listener(move |this, _, window, cx| {
                if this.lease != lease
                    || child_generation.is_some_and(|generation| {
                        this.history
                            .as_ref()
                            .is_none_or(|history| !history.accepts_child(generation))
                    })
                {
                    return;
                }
                this.history_pointer_focus(move_target.clone(), window, cx);
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                if this.lease != lease || !this.history_current() {
                    return;
                }
                if child_generation.is_some_and(|generation| {
                    this.history
                        .as_ref()
                        .is_none_or(|history| !history.accepts_child(generation))
                }) {
                    return;
                }
                this.activate_history_target(click_target.clone(), true, window, cx);
            }))
            .child(
                canvas(
                    move |bounds, _, _| {
                        probe.borrow_mut().insert(
                            probe_id.clone(),
                            (
                                f32::from(bounds.left()),
                                f32::from(bounds.top()),
                                f32::from(bounds.size.width),
                                f32::from(bounds.size.height),
                            ),
                        );
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
    }

    fn history_action(
        &mut self,
        action: &MenuAction,
        style: ActionStyle,
        scope: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.theme(self.dark).clone();
        let history = self.history.as_ref().unwrap();
        let count = history.context.count;
        let primary = style == ActionStyle::Primary;
        let target = if style == ActionStyle::Child {
            Target::Child(action.key)
        } else {
            Target::Action(action.key)
        };
        let trigger = target.opens(&history.groups).is_some();
        let reviewed = REVIEW_DEVICE_SHARE && action.key == "lan-share";
        let label = if reviewed {
            tr("发送到设备…", "Send to device…").to_owned()
        } else if action.key == "lan-share" {
            tr("发送到局域网", "Send to device").to_owned()
        } else {
            action.label.clone()
        };
        let tip = if reviewed && can_choose_all(history.peers.len()) {
            tr("核对后发送给所有已配对设备", "Review before sending to all paired devices").to_owned()
        } else if reviewed {
            tr("选择接收设备", "Pick device").to_owned()
        } else if action.key == "lan-share" {
            tr("单击发送到所有已配对设备", "Send to all paired devices").to_owned()
        } else if primary && count > 1 {
            format!("{label} · {}", history.context.kind_label)
        } else if let Some(scope) = scope {
            format!("{label} · {scope}")
        } else {
            label.clone()
        };
        let tint = color(if action.danger {
            &theme.error
        } else {
            &theme.text
        });
        let icon_tint = color(if action.danger {
            &theme.error
        } else {
            &theme.text_secondary
        });
        let icon = match action.key {
            "lan-share" => Some("desktop"),
            "distinct" => Some("filter"),
            "split-lines" => Some("list"),
            "split-files" => Some("file"),
            "fifo-paste" => Some("list"),
            _ => action.icon(),
        };
        let mut button = self
            .history_button(target, tip, window, cx)
            .text_color(tint)
            .line_height(px(18.0))
            .text_size(px(12.0))
            .children(icon.and_then(|key| self.icon(key, 16.0, icon_tint)));
        if primary {
            button = button
                .h(px(model::PRIMARY_HEIGHT))
                .flex_1()
                .justify_center()
                .px(px(6.0));
        } else {
            button = button.w_full().h_full().px(px(7.0)).py(px(5.0)).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(style == ActionStyle::Child || (cfg!(target_os = "macos") && style == ActionStyle::Row), |label| label.truncate())
                    .child(label),
            );
        }
        if trigger {
            button = button.children(self.icon("chevron-right", 14.0, color(&theme.text_muted)));
        }
        if action.key == "lan-share" && self.history.as_ref().unwrap().peers.is_empty() {
            button = button.opacity(0.4).cursor_default();
        }
        if let Some(scope) = scope {
            button = button.child(
                div()
                    .flex_none()
                    .text_size(px(10.0))
                    .text_color(color(&theme.text_muted))
                    .child(scope.to_owned()),
            );
        }
        if primary && action.key == "pin-toggle" && action.is_unpin() {
            button = button.child(
                div()
                    .absolute()
                    .right(px(5.0))
                    .top(px(4.0))
                    .size(px(4.0))
                    .rounded_full()
                    .bg(color(&theme.text_secondary)),
            );
        }
        if primary && action.key == "delete" {
            button = button.child(
                div()
                    .absolute()
                    .left(px(-2.0))
                    .top(px(7.0))
                    .bottom(px(7.0))
                    .w(px(1.0))
                    .bg(color(&theme.border)),
            );
        }
        button.into_any_element()
    }

    fn history_grid(
        &mut self,
        actions: &[MenuAction],
        location: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = self.history.as_ref().unwrap().layout.root.2 - 10.0;
        let theme = self.tokens.theme(self.dark).clone();
        let multiple = self.history.as_ref().unwrap().context.count > 1;
        let mut section = div()
            .flex()
            .flex_col()
            .flex_none()
            .pt(px(if location { 3.0 } else { 2.0 }))
            .pb(px(3.0))
            .gap(px(2.0))
            .border_t_1()
            .border_color(color(&theme.border));
        for pair in actions.chunks(2) {
            let mut row = div()
                .flex()
                .flex_none()
                .gap(px(2.0))
                .h(px(model::secondary_height(
                    pair,
                    width,
                    location && multiple,
                )));
            for action in pair {
                let button = self.history_action(
                    action,
                    ActionStyle::Row,
                    if location && multiple {
                        Some(tr("首项", "First"))
                    } else {
                        None
                    },
                    window,
                    cx,
                );
                row = row.child(div().flex_1().min_w_0().h_full().child(button));
            }
            section = section.child(row);
        }
        section.into_any_element()
    }

    fn history_trigger_row(
        &mut self,
        action: &MenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lease = self.lease;
        let key = action.key;
        let theme = self.tokens.theme(self.dark).clone();
        let expanded = self.history.as_ref().unwrap().submenu == Some(key);
        let wrapper = div()
            .id(SharedString::from(format!(
                "history-menu-{key}-row-{lease}"
            )))
            .relative()
            .flex()
            .h(px(30.0))
            .flex_none()
            .when(expanded, |row| row.bg(color(&theme.hover)).rounded(px(5.0)))
            .on_hover(cx.listener(move |this, entered: &bool, window, cx| {
                this.history_submenu_hover(lease, key, *entered, window, cx)
            }));
        if key != "lan-share" {
            return wrapper
                .child(self.history_action(action, ActionStyle::Row, None, window, cx))
                .into_any_element();
        }
        // LAN keeps its split action: the label sends to all paired devices.
        let probe = self.history.as_ref().unwrap().row_bounds.clone();
        let show_all = has_all_row(self.history.as_ref().unwrap().peers.len());
        let row = self.history_action(
            action,
            ActionStyle::Row,
            show_all.then_some(tr("全部", "All")),
            window,
            cx,
        );
        let arrow = self
            .history_button(
                Target::LanArrow,
                tr("选择接收设备", "Pick device").into(),
                window,
                cx,
            )
            .w(px(26.0))
            .h_full()
            .justify_center()
            .rounded_tl(px(0.0))
            .rounded_bl(px(0.0))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(7.0))
                    .bottom(px(7.0))
                    .w(px(1.0))
                    .bg(color(&theme.border)),
            )
            .children(self.icon("chevron-right", 14.0, color(&theme.text_muted)));
        wrapper
            .child(div().flex_1().min_w_0().h_full().child(row))
            .child(arrow)
            .child(
                canvas(
                    move |bounds, _, _| {
                        probe.borrow_mut().insert(
                            "lan-row".into(),
                            (
                                f32::from(bounds.left()),
                                f32::from(bounds.top()),
                                f32::from(bounds.size.width),
                                f32::from(bounds.size.height),
                            ),
                        );
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .into_any_element()
    }

    fn history_card_probe(&self, index: usize) -> AnyElement {
        let regions = self.history.as_ref().unwrap().card_regions.clone();
        canvas(
            move |bounds, _, _| {
                regions.borrow_mut().insert(
                    index,
                    shadow((
                        f32::from(bounds.left()),
                        f32::from(bounds.top()),
                        f32::from(bounds.size.width),
                        f32::from(bounds.size.height),
                    )),
                );
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
    }

    pub(super) fn render_history(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let render_lease = self.lease;
        let theme = self.tokens.theme(self.dark).clone();
        let history = self.history.as_ref().unwrap();
        let layout = history.layout;
        let context = &history.context;
        let groups = history.groups.clone();
        let focus = history.focus.clone();
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        let inline = history.inline.is_some();
        #[cfg(not(all(target_os = "macos", feature = "fusion")))]
        let inline = false;
        let root_scroll = history.root_scroll.clone();
        history.card_regions.borrow_mut().clear();
        let mut contents = div().flex().flex_col().min_h_0();
        if !groups.primary.is_empty() {
            let mut strip = div()
                .h(px(model::PRIMARY_HEIGHT))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(2.0));
            // The count is a label, not an extra keyboard target. On very
            // narrow screens preserve the buttons and their tooltips.
            if context.count > 1 && groups.fits_count(layout.root.2) {
                let muted = color(&theme.text_muted);
                let tip = format!("{} · {}", context.kind_label, context.title);
                strip = strip.child(
                    div()
                        .id("history-menu-context")
                        .flex_none()
                        .flex()
                        .items_center()
                        .h(px(18.0))
                        .pl(px(6.0))
                        .pr(px(9.0))
                        .gap(px(4.0))
                        .border_r_1()
                        .border_color(color(&theme.border))
                        .text_color(muted)
                        .text_size(px(12.0))
                        .children(self.icon(&context.icon, 14.0, muted))
                        .child(context.count.to_string())
                        .tooltip(history_tooltip(tip, theme.clone())),
                );
            }
            for action in &groups.primary {
                strip = strip.child(self.history_action(
                    action,
                    ActionStyle::Primary,
                    None,
                    window,
                    cx,
                ));
            }
            contents = contents.child(strip);
        }
        if !groups.paste.is_empty() {
            contents = contents.child(self.history_grid(&groups.paste, false, window, cx));
        }
        if !groups.location.is_empty() {
            contents = contents.child(self.history_grid(&groups.location, true, window, cx));
        }
        if !groups.rows.is_empty() {
            let mut rows = div()
                .flex_none()
                .flex()
                .flex_col()
                .py(px(3.0))
                .border_t_1()
                .border_color(color(&theme.border));
            for action in &groups.rows {
                rows = rows.child(
                    if action.key == "lan-share" || groups.submenus.contains_key(action.key) {
                        self.history_trigger_row(action, window, cx)
                    } else {
                        div()
                            .h(px(30.0))
                            .flex_none()
                            .child(self.history_action(action, ActionStyle::Row, None, window, cx))
                            .into_any_element()
                    },
                );
            }
            contents = contents.child(rows);
        }
        if !groups.global.is_empty() {
            let mut rows = div()
                .flex_none()
                .flex()
                .flex_col()
                .pt(px(3.0))
                .border_t_1()
                .border_color(color(&theme.border));
            for action in &groups.global {
                rows = rows.child(div().h(px(30.0)).flex_none().child(self.history_action(
                    action,
                    ActionStyle::Row,
                    Some(tr("全部历史", "All history")),
                    window,
                    cx,
                )));
            }
            contents = contents.child(rows);
        }
        let root_card = div()
            .id(SharedString::from(format!(
                "history-menu-card-{}",
                self.lease
            )))
            .absolute()
            .left(px(layout.root.0))
            .top(px(layout.root.1))
            .w(px(layout.root.2))
            .h(px(layout.root.3))
            .min_h_0()
            .p(px(4.0))
            .border_1()
            .border_color(color(&theme.border_secondary))
            .rounded(px(8.0))
            .bg(color(&theme.surface))
            .shadow_lg()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .id("history-menu-root-scroll")
                    .w_full()
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&root_scroll)
                    .smooth_wheel("history-menu-root-scroll", &root_scroll, cx)
                    .child(contents),
            )
            .child(self.history_card_probe(0))
            .with_animation(
                SharedString::from(format!("history-menu-enter-{}", self.lease)),
                motion::enter(motion::POPUP_ENTER, motion::EASE_OUT),
                |card, value| card.opacity(value),
            );
        let mut root = div()
            .size_full()
            .relative()
            .when(!inline, |root| root.track_focus(&focus))
            .bg(gpui::transparent_black())
            .font_family(self.tokens.typography.font_family.clone())
            .text_size(px(12.0))
            .line_height(relative(1.45))
            .text_color(color(&theme.text))
            .on_any_mouse_down(cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                if inline {
                    cx.stop_propagation();
                }
                if inline || matches!(event.button, MouseButton::Left | MouseButton::Right) {
                    this.select_history(render_lease, MenuSelection::Dismiss, cx);
                }
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if this.lease != render_lease {
                    return;
                }
                if event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    return;
                }
                let modifiers = &event.keystroke.modifiers;
                let key = if modifiers.control
                    && !modifiers.alt
                    && !modifiers.shift
                    && !modifiers.platform
                {
                    format!("ctrl-{}", event.keystroke.key)
                } else if modifiers.modified() && !(event.keystroke.key == "tab" && modifiers.shift)
                {
                    return;
                } else {
                    event.keystroke.key.to_string()
                };
                if this.history_current() && this.history_key(&key, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(root_card);
        if let Some(key) = self.history.as_ref().unwrap().submenu {
            root = root.child(self.render_history_submenu(key, &groups, window, cx));
        }
        let history = self.history.as_ref().unwrap();
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        if history.inline.is_some() {
            // The full owner absorbs outside clicks without exposing covered
            // rows. Never apply a native menu hit mask to the parent window.
            return root.occlude()
                .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_up(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                .into_any_element();
        }
        let (regions, previous) = (
            history.card_regions.clone(),
            history.previous_regions.clone(),
        );
        let (host, lease) = (history.host.clone(), self.lease);
        let scope = history.scope.clone();
        root.child(
            canvas(
                move |_, window, cx| {
                    let rectangles: Vec<_> = regions.borrow().values().copied().collect();
                    if rectangles.is_empty() || *previous.borrow() == rectangles {
                        return;
                    }
                    *previous.borrow_mut() = rectangles.clone();
                    let handle = window.window_handle();
                    cx.defer(move |cx| {
                        if !scope.current(&host, lease)
                            || *previous.borrow() != rectangles
                        {
                            return;
                        }
                        let guard_host = host.clone();
                        let guard_scope = scope.clone();
                        let _guard = platform::guard_condition_inherited(move || {
                            guard_scope.current(&guard_host, lease)
                        });
                        let _ = handle.update(cx, |_, window, _| {
                            platform::popup::refresh_regions(window, rectangles)
                        });
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .into_any_element()
    }

    fn history_device_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.tokens.theme(self.dark).clone();
        let peers = self.history.as_ref().unwrap().peers.clone();
        let mut contents = div().flex().flex_col().min_h_0().child(
            div()
                .h(px(23.0))
                .flex_none()
                .flex()
                .items_center()
                .px(px(7.0))
                .text_size(px(10.0))
                .text_color(color(&theme.text_muted))
                .child(tr("发送到", "Send to"))
                .child(div().flex_1())
                .child(format!("{} {}", peers.len(), tr("台已配对", "paired"))),
        );
        if has_all_row(peers.len()) {
            let tip = if REVIEW_DEVICE_SHARE {
                tr("核对后发送给所有已配对设备", "Review before sending to all paired devices")
            } else {
                tr("发送到所有已配对设备", "Send to all paired devices")
            };
            let mut all = self.history_button(Target::AllDevices, tip.into(), window, cx)
                .w_full().h(px(30.0)).px(px(7.0))
                .children(self.icon("all", 16.0, color(&theme.text_secondary)))
                .child(tr("所有设备", "All devices"));
            if peers.is_empty() {
                all = all.opacity(0.4).cursor_default();
            }
            contents = contents.child(all);
        } else {
            let hint = if peers.len() > 8 {
                tr("超过 8 台，请选择单台设备", "Over 8 paired. Pick one device.")
            } else {
                tr("选择后核对发送内容", "Review before sending")
            };
            contents = contents.child(div().h(px(30.0)).px(px(7.0)).flex_none()
                .flex().items_center().text_size(px(11.0))
                .text_color(color(&theme.text_muted)).child(hint));
        }
        contents = contents.child(
            div()
                .h(px(4.0))
                .flex_none()
                .mt(px(3.0))
                .border_t_1()
                .border_color(color(&theme.border)),
        );
        if peers.is_empty() {
            contents = contents.child(
                div()
                    .h(px(30.0))
                    .flex_none()
                    .px(px(7.0))
                    .flex()
                    .items_center()
                    .text_size(px(11.0))
                    .text_color(color(&theme.text_muted))
                    .child(tr("暂无已配对设备", "No paired devices")),
            );
        }
        for peer in peers {
            let tip = if REVIEW_DEVICE_SHARE {
                if peer.online {
                    format!("{}「{}」", tr("核对后发送到", "Review before sending to "), peer.name)
                } else {
                    format!("{}「{}」", tr("确认后排队，设备上线时发送到", "Review before queueing for "), peer.name)
                }
            } else if peer.online {
                format!("{}「{}」", tr("发送到", "Send to "), peer.name)
            } else {
                format!(
                    "{}「{}」{}",
                    tr("加入", "Queue for "),
                    peer.name,
                    tr("的发送队列，上线后自动发送", "; sends when online")
                )
            };
            let button = self
                .history_button(Target::Peer(peer.id), tip, window, cx)
                .w_full()
                .h(px(30.0))
                .px(px(7.0))
                .children(self.icon(&peer.icon, 16.0, color(&theme.text_secondary)))
                .child(div().flex_1().min_w_0().truncate().child(peer.name))
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .text_size(px(10.0))
                        .text_color(color(&theme.text_muted))
                        .child(div().size(px(4.0)).rounded_full().bg(if peer.online {
                            gpui::rgb(0x22c55e).into()
                        } else {
                            color(&theme.text_muted)
                        }))
                        .child(if peer.online {
                            tr("在线", "Online")
                        } else {
                            tr("离线·排队", "Offline · queue")
                        }),
                );
            contents = contents.child(button);
        }
        contents
    }

    fn render_history_submenu(
        &mut self,
        key: &'static str,
        groups: &Groups,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.theme(self.dark).clone();
        let history = self.history.as_ref().unwrap();
        let rect = history.child_rect(key);
        let scroll = history.child_scroll.clone();
        let generation = history.child_generation;
        let multiple = history.context.count > 1;
        let lease = self.lease;
        let contents = if key == "lan-share" {
            self.history_device_rows(window, cx)
        } else {
            let mut rows = div().flex().flex_col().min_h_0();
            for (index, action) in groups.submenus[key].iter().enumerate() {
                let scope = match action.key {
                    "distinct" => Some(tr("全部历史", "All history")),
                    "reveal-file" | "reveal-folder" if multiple => Some(tr("首项", "First")),
                    _ => None,
                };
                let separate =
                    index > 0 && matches!(action.key, "distinct" | "image-menu-settings");
                rows = rows.child(
                    div()
                        .h(px(30.0))
                        .flex_none()
                        .when(separate, |row| {
                            row.border_t_1().border_color(color(&theme.border))
                        })
                        .child(self.history_action(action, ActionStyle::Child, scope, window, cx)),
                );
            }
            rows
        };
        div()
            .id(SharedString::from(format!(
                "history-submenu-{lease}-{generation}"
            )))
            .absolute()
            .left(px(rect.0))
            .top(px(rect.1))
            .w(px(rect.2))
            .h(px(rect.3))
            .min_h_0()
            .p(px(4.0))
            .border_1()
            .border_color(color(&theme.border_secondary))
            .rounded(px(8.0))
            .bg(color(&theme.surface))
            .shadow_lg()
            // The upper card owns every hit in an overlap, including blank/header
            // pixels. A click cannot fall through to the parent's All action.
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .id("history-submenu-scroll")
                    .w_full()
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .smooth_wheel(
                        SharedString::from(format!("history-submenu-scroll-{lease}-{generation}")),
                        &scroll,
                        cx,
                    )
                    .child(contents),
            )
            .child(self.history_card_probe(1))
            .with_animation(
                SharedString::from(format!("history-submenu-enter-{lease}-{generation}")),
                motion::enter(motion::POPUP_ENTER, motion::EASE_OUT),
                |card, value| card.opacity(value),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_menu_submenu_navigation_is_scoped_and_lan_retains_split_action() {
        let groups = Groups::new(vec![
            MenuAction::submenu(
                "image-tools",
                "图片工具",
                vec![
                    MenuAction::new("image-pdf", "转为 PDF"),
                    MenuAction::new("image-batch", "批量导出"),
                ],
            ),
            MenuAction::row("lan-share", "发送到局域网"),
            MenuAction::submenu(
                "more-actions",
                "更多操作",
                vec![MenuAction::new("distinct", "去除重复")],
            ),
        ]);
        assert_eq!(Target::Action("lan-share").opens(&groups), None);
        assert_eq!(Target::trigger("lan-share"), Target::LanArrow);
        for (key, expected) in [
            (
                "image-tools",
                vec![Target::Child("image-pdf"), Target::Child("image-batch")],
            ),
            ("lan-share", vec![Target::AllDevices]),
            ("more-actions", vec![Target::Child("distinct")]),
        ] {
            let parent = Target::trigger(key);
            assert_eq!(parent.opens(&groups), Some(key));
            assert!(!parent.is_child());
            let children = child_targets(key, &groups, &[]);
            assert_eq!(children, expected);
            assert!(children
                .iter()
                .all(|target| target.is_child() && target.opens(&groups).is_none()));
        }
    }
}
