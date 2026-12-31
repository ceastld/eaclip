//! Native CeaBox. Search and execution stay in HostState; this view owns only
//! presentation, committed input, selection and generation-scoped workers.

use std::{
    cell::RefCell,
    collections::HashSet,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use cliphost_core::{
    ceabox::{CeaBoxItem, CeaBoxPage, CeaBoxSearchUpdate, CeaBoxSource},
    host::HostState,
    i18n::{tr, Text},
};
use gpui::{
    div, list, prelude::*, px, relative, size, AnyElement, App, Context, Entity,
    FocusHandle, FontWeight, HighlightStyle, Hsla, KeyDownEvent, ListAlignment, ListState,
    MouseButton, SharedString, StyledText, Subscription, Task, Timer, Window, WindowBounds,
    WindowHandle, WindowOptions,
};
use gpui_rsx::rsx;
use serde_json::{json, Value};

use crate::{
    crisp_svg::svg,
    input::{InputColors, InputWindowDrag, SearchEvent, SearchInput},
    motion::{self, Tweens},
    platform,
    preview::DesignTokens,
    scrollbar::{ScrollbarState, ScrollbarStyle, ScrollbarTarget},
    view::color,
};

const PAGE_SIZE: usize = 100;
const FIXTURE_JSON: &str = include_str!("../../../../ui-design/ceabox.fixture.json");
const SEARCH_SOURCES: [CeaBoxSource; 3] = [
    CeaBoxSource::All,
    CeaBoxSource::Favorite,
    CeaBoxSource::Clipboard,
];
const SEARCH_PLACEHOLDER: Text = Text("搜索收藏和剪贴板历史…", "Search favorites and clipboard history…");
const EMPTY_SEARCH_HINT: Text = Text(
    "输入关键词搜索收藏和剪贴板历史",
    "Enter a keyword to search favorites and clipboard history",
);

#[cfg(any(debug_assertions, test))]
fn fixture_item(value: &Value) -> CeaBoxItem {
    let mut value = value.clone();
    value["target"] = json!({"source":value["source"], "id":value["id"]});
    value["isFolder"] = Value::Bool(false);
    serde_json::from_value(value).expect("CeaBox fixture items match the typed DTO")
}

/// Dropping the UI task alone cannot interrupt a synchronous worker. This lease
/// retires local scans on query changes and view teardown.
#[derive(Default)]
struct SearchLease(Arc<AtomicBool>);
impl Drop for SearchLease {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// watch holds a single latest snapshot, so a busy UI never accumulates batches.
#[derive(Clone, Default)]
struct SearchDelivery {
    update: Option<Arc<CeaBoxSearchUpdate>>,
    finished: bool,
    error: Option<String>,
}

impl SearchDelivery {
    fn publish_update(
        &mut self,
        sender: &tokio::sync::watch::Sender<Self>,
        update: CeaBoxSearchUpdate,
        preserving: bool,
        retain_count: usize,
    ) {
        let publish = !preserving || (update.complete && retain_count <= PAGE_SIZE);
        self.update = Some(Arc::new(update));
        // A first-page refresh cannot replace a longer list without losing its
        // selection and scroll anchor. The merged final range is sent below.
        if publish {
            sender.send_replace(self.clone());
        }
    }
}

fn source_name(source: CeaBoxSource) -> &'static str {
    match source {
        CeaBoxSource::All => "全部",
        CeaBoxSource::Favorite => "收藏",
        CeaBoxSource::Clipboard => "剪贴板",
    }
}

// Keep source_name/row_key stable across language changes; only labels translate.
fn source_label(source: CeaBoxSource) -> Text {
    match source {
        CeaBoxSource::All => Text("全部", "All"),
        CeaBoxSource::Favorite => Text("收藏", "Favorites"),
        CeaBoxSource::Clipboard => Text("剪贴板", "Clipboard"),
    }
}

fn row_key(item: &CeaBoxItem) -> String {
    format!("{}:{}", source_name(item.source), item.id)
}

fn retain_selection(
    previous: Option<String>,
    previous_index: usize,
    keys: &[String],
) -> Option<String> {
    previous.filter(|key| keys.contains(key)).or_else(|| {
        keys.get(previous_index.min(keys.len().saturating_sub(1)))
            .cloned()
    })
}

fn display_time(value: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(value)
        .map(|time| {
            time.with_timezone(&chrono::Local)
                .format("%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| value.to_string())
}

fn icon_name(item: &CeaBoxItem) -> &'static str {
    if item.is_folder {
        return "folder";
    }
    let kind = item.kind.to_ascii_lowercase();
    if kind == "actionclipitem" {
        "play"
    } else if kind.contains("image") {
        "image"
    } else if kind.contains("file") {
        "file"
    } else if kind.contains("link") || kind.contains("url") {
        "link"
    } else if kind.contains("code") || kind.contains("command") {
        "code"
    } else {
        "text"
    }
}

#[cfg(not(target_os = "macos"))]
fn is_quicker_action(item: &CeaBoxItem) -> bool {
    !item.is_folder
        && item.source == CeaBoxSource::Favorite
        && item.kind.eq_ignore_ascii_case("ActionClipItem")
}

#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MacResult {
    Copy,
    Folder,
    Unsupported,
}

#[cfg(any(target_os = "macos", test))]
fn mac_result(item: &CeaBoxItem) -> MacResult {
    if item.source == CeaBoxSource::All {
        return MacResult::Unsupported;
    }
    if item.is_folder || item.kind == "FavoriteClipItem" {
        return if item.source == CeaBoxSource::Favorite {
            MacResult::Folder
        } else {
            MacResult::Unsupported
        };
    }
    match item.kind.as_str() {
        "TextClipItem" | "HtmlClipItem" | "QQRichTextItem" | "ImageClipItem"
        | "FileClipItem" | "LinkClipItem" => MacResult::Copy,
        #[cfg(any(debug_assertions, test))]
        "text" | "link" | "image" | "file" | "code" => MacResult::Copy,
        _ => MacResult::Unsupported,
    }
}

#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MacCopyTarget {
    Input,
    Result,
    Ignore,
}

#[cfg(any(target_os = "macos", test))]
fn mac_copy_target(has_query_selection: bool, item: Option<MacResult>) -> MacCopyTarget {
    if has_query_selection {
        MacCopyTarget::Input
    } else if item == Some(MacResult::Copy) {
        MacCopyTarget::Result
    } else {
        MacCopyTarget::Ignore
    }
}

fn visible_error(error: String) -> String {
    // File and database errors can include paths and unmasked user content.
    if cfg!(target_os = "macos") {
        tr("操作未完成，请重新搜索后再试。", "Could not complete the action. Search again and retry.").into()
    } else {
        error
    }
}

fn execution_disabled(item: &CeaBoxItem) -> bool {
    #[cfg(target_os = "macos")]
    return mac_result(item) == MacResult::Unsupported;
    #[cfg(not(target_os = "macos"))]
    { !cfg!(windows) && is_quicker_action(item) }
}

#[cfg(any(target_os = "macos", test))]
fn mac_window_id(raw: u64) -> Result<isize, String> {
    isize::try_from(raw)
        .ok()
        .filter(|id| *id != 0)
        .ok_or_else(|| "Invalid GPUI CeaBox window ID.".to_owned())
}

#[cfg(any(target_os = "macos", test))]
#[derive(Debug, PartialEq, Eq)]
enum MacKey {
    FocusSearch,
    Close,
    Copy,
    PasteBack,
    Source(CeaBoxSource),
    ConsumeRepeat,
}

#[cfg(any(target_os = "macos", test))]
fn mac_key(
    key: &str,
    modifiers: &gpui::Modifiers,
    held: bool,
    composing: bool,
    source: CeaBoxSource,
) -> Option<MacKey> {
    if composing {
        return None;
    }
    let command = if key == "tab" && modifiers.number_of_modifiers() == u8::from(modifiers.shift) {
        let current = SEARCH_SOURCES.iter().position(|item| *item == source)?;
        let count = SEARCH_SOURCES.len();
        let step = if modifiers.shift { count - 1 } else { 1 };
        MacKey::Source(SEARCH_SOURCES[(current + step) % count])
    } else if modifiers.platform && modifiers.number_of_modifiers() == 1 {
        match key {
            "f" => MacKey::FocusSearch,
            "w" => MacKey::Close,
            "c" => MacKey::Copy,
            "enter" => MacKey::PasteBack,
            "1" => MacKey::Source(SEARCH_SOURCES[0]),
            "2" => MacKey::Source(SEARCH_SOURCES[1]),
            "3" => MacKey::Source(SEARCH_SOURCES[2]),
            _ => return None,
        }
    } else {
        return None;
    };
    Some(if held { MacKey::ConsumeRepeat } else { command })
}

fn dismiss_after_blur(activated: bool, pinned: bool, executing: bool, pending: bool) -> bool {
    activated && !pinned && !executing && !pending
}

#[cfg(any(all(target_os = "macos", feature = "fusion"), test))]
fn mac_name_fits(name: &str, width: f32) -> bool {
    !name.is_empty() && width >= 220.0 + 14.0 * name.chars().count() as f32
}

fn action_label(item: Option<&CeaBoxItem>) -> Text {
    #[cfg(target_os = "macos")]
    return match item.map(mac_result) {
        Some(MacResult::Folder) => Text("打开收藏夹", "Open folder"),
        Some(MacResult::Unsupported) => Text("不支持", "Unsupported"),
        _ => Text("复制", "Copy"),
    };
    #[cfg(not(target_os = "macos"))]
    match item {
        Some(item) if item.is_folder => Text("打开", "Open"),
        Some(item) if is_quicker_action(item) => {
            if cfg!(windows) { Text("运行", "Run") } else { Text("仅支持 Windows", "Windows only") }
        }
        Some(item)
            if item.source == CeaBoxSource::Favorite
                && matches!(icon_name(item), "link" | "file") =>
        {
            Text("打开", "Open")
        }
        _ => Text("粘贴", "Paste"),
    }
}

fn action_name(item: Option<&CeaBoxItem>) -> &'static str {
    action_label(item).get()
}

fn title_text(title: &str, query: &str) -> StyledText {
    let lowered = title.to_ascii_lowercase();
    let mut ranges = query
        .split_whitespace()
        .filter(|term| !term.is_empty())
        .flat_map(|term| {
            let term = term.to_ascii_lowercase();
            lowered
                .match_indices(&term)
                .map(|(start, found)| start..start + found.len())
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<std::ops::Range<usize>> = Vec::new();
    for range in ranges {
        if let Some(last) = merged.last_mut().filter(|last| range.start <= last.end) {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    StyledText::new(title.to_string()).with_highlights(merged.into_iter().map(|range| {
        (
            range,
            HighlightStyle {
                font_weight: Some(FontWeight::BOLD),
                ..Default::default()
            },
        )
    }))
}

struct Tip {
    text: SharedString,
    tokens: DesignTokens,
    dark: bool,
}
impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.tokens.theme(self.dark);
        rsx! { <div px_2 py_1 max_w={px(400.0)} rounded={px(4.0)} border_1
        bg={color(&t.surface)} border_color={color(&t.border)}
        text_size={px(12.0)} text_color={color(&t.text)}>{self.text.clone()}</div> }
    }
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
#[derive(Clone, PartialEq, Eq)]
struct ReturnHint {
    target: crate::macos_return::Destination,
    key: String,
    revision: [u8; 32],
    query: u64,
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
impl ReturnHint {
    fn matches(&self, view: &CeaBoxWindow) -> bool {
        view.query_generation == self.query
            && view.selected_item().is_some_and(|item| {
                row_key(item) == self.key && item.macos_revision == Some(self.revision)
            })
    }
}

pub struct CeaBoxWindow {
    host: Option<Arc<HostState>>,
    tokens: DesignTokens,
    dark: bool,
    search: Entity<SearchInput>,
    focus: FocusHandle,
    _subscription: Subscription,
    _window_drag_subscription: Subscription,
    #[cfg(target_os = "macos")]
    _activation_subscription: Subscription,
    #[cfg(all(target_os = "macos", feature = "fusion"))]
    return_hint: Option<ReturnHint>,
    window_drag_requests: usize,
    source: CeaBoxSource,
    query: String,
    items: Vec<CeaBoxItem>,
    total: usize,
    has_more: bool,
    selected: Option<String>,
    pressed: Option<(String, u64)>,
    list: ListState,
    scrollbar: ScrollbarState,
    active: bool,
    pinned: bool,
    had_activation: bool,
    native_initial_size: Option<(f64, f64)>,
    hwnd: isize,
    display: u64,
    query_generation: u64,
    loading: bool,
    refresh_pending: bool,
    preserving: bool,
    busy: bool,
    error: Option<String>,
    source_notice: Option<String>,
    feedback: Option<(String, Instant)>,
    load: Option<Task<()>>,
    search_lease: Option<SearchLease>,
    results_generation: Option<u64>,
    search_started: Instant,
    first_results_ms: Option<u128>,
    complete_ms: Option<u128>,
    search_updates: usize,
    operation: u64,
    hovered: HashSet<SharedString>,
    motion: RefCell<Tweens<SharedString>>,
    fixture_items: Vec<CeaBoxItem>,
    fixture_defaults: Vec<String>,
    fixture_search: std::collections::HashMap<String, Vec<String>>,
}

impl CeaBoxWindow {
    #[cfg(target_os = "macos")]
    pub(crate) fn blocks_search(&self, cx: &App) -> bool {
        self.active && (self.busy || self.search.read(cx).is_composing())
    }

    pub fn show(
        existing: &mut Option<WindowHandle<Self>>,
        host: Arc<HostState>,
        tokens: DesignTokens,
        dark: bool,
        cx: &mut App,
    ) -> Result<(), String> {
        if !host.ceabox_native_snapshot().visible {
            return Ok(());
        }
        #[cfg(target_os = "macos")]
        if existing.as_ref().is_some_and(|handle| handle.read(cx).is_err()) {
            *existing = None;
        }
        let incoming = tokens.clone();
        let handle = if let Some(handle) = existing {
            *handle
        } else {
            let build_host = host.clone();
            let p = tokens.ceabox_proposal;
            let minimum = size(px(p.min_width), px(p.min_height));
            let (bounds, display_id) =
                platform::initial_popup_bounds(size(px(p.width), px(p.height)), minimum, cx);
            let handle = cx
                .open_window(
                    WindowOptions {
                        titlebar: None,
                        show: false,
                        focus: false,
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        display_id,
                        window_min_size: Some(minimum),
                        ..Default::default()
                    },
                    move |window, cx| {
                        window.set_window_title("CeaBox");
                        #[cfg(target_os = "macos")]
                        crate::macos_window::prepare_tool_window(window);
                        let view =
                            cx.new(|cx| Self::new(Some(build_host), tokens, dark, window, cx));
                        let weak = view.downgrade();
                        window.on_window_should_close(cx, move |window, cx| {
                            let _ = weak.update(cx, |this, cx| this.dismiss(window, cx));
                            false
                        });
                        view
                    },
                )
                .map_err(|error| error.to_string())?;
            *existing = Some(handle);
            handle
        };
        handle
            .update(cx, |this, window, cx| {
                this.set_design_tokens(incoming, dark, cx);
                this.initialize_native_window(window, None, false)?;
                #[cfg(windows)]
                {
                    this.hwnd = platform::hwnd(window)?.0 as isize;
                }
                #[cfg(target_os = "macos")]
                {
                    this.hwnd = mac_window_id(window.window_handle().window_id().as_u64())?;
                }
                #[cfg(all(target_os = "macos", feature = "fusion"))]
                let before = host.ceabox_native_snapshot();
                host.ceabox_set_hwnd(this.hwnd);
                let snapshot = host.ceabox_native_snapshot();
                #[cfg(target_os = "macos")]
                if !snapshot.visible || snapshot.hwnd != this.hwnd {
                    this.suspend(window, cx);
                    return Ok(());
                }
                #[cfg(target_os = "macos")]
                if snapshot.source != this.source {
                    // A new scope must not briefly paint the previous source
                    // while the first batch arrives from the search worker.
                    this.items.clear();
                    this.list.reset(0);
                }
                this.display = snapshot.generation;
                this.source = snapshot.source;
                this.pinned = snapshot.pinned;
                this.active = true;
                this.had_activation = false;
                this.busy = false;
                this.operation = this.operation.wrapping_add(1);
                this.feedback = None;
                let owner = host.clone();
                let generation = this.display;
                let _guard = platform::guard_condition(move || {
                    let snapshot = owner.ceabox_native_snapshot();
                    snapshot.visible && snapshot.generation == generation
                });
                platform::set_no_activate(window, false)?;
                #[cfg(target_os = "macos")]
                {
                    #[cfg(feature = "fusion")]
                    {
                        this.return_hint = None;
                        crate::macos_return::bind_search(&host, before, window, cx);
                    }
                    cx.activate(true);
                    if let Err(error) = platform::show_ceabox(window) {
                        this.suspend(window, cx);
                        return Err(error);
                    }
                    this.had_activation = window.is_window_active();
                }
                #[cfg(not(target_os = "macos"))]
                platform::show(window, true, true)?;
                this.search.read(cx).focus_handle().focus(window);
                this.reload(cx);
                Ok::<_, String>(())
            })
            .map_err(|error| error.to_string())??;
        Ok(())
    }

    pub fn hide(handle: WindowHandle<Self>, cx: &mut App) {
        let _ = handle.update(cx, |this, window, cx| this.suspend(window, cx));
    }

    /// Shared by production Show and the isolated renderer. Native tool-window
    /// style changes can replace GPUI's initial placement; assert the logical
    /// client size once, then preserve every user resize/move on later Shows.
    /// Only hidden-window configuration bypasses a canceled Show's guards.
    /// Showing/activation remains under the caller's presentation permissions.
    pub fn initialize_native_window(
        &mut self,
        window: &Window,
        requested_size: Option<(f64, f64)>,
        no_activate: bool,
    ) -> Result<(), String> {
        if self.native_initial_size.is_none() {
            let p = self.tokens.ceabox_proposal;
            let client_size = requested_size.unwrap_or((f64::from(p.width), f64::from(p.height)));
            if !client_size.0.is_finite()
                || !client_size.1.is_finite()
                || client_size.0 <= 0.0
                || client_size.1 <= 0.0
            {
                return Err("Invalid CeaBox initial client size.".into());
            }
            {
                // The root also has a ChromeTask guard. Replace it only while
                // queuing self-owned style/geometry jobs, never Show/activate.
                // Thus Hide before dispatch cannot skip size initialization
                // while leaving a permanently initialized view behind.
                let _configuration = platform::guard_condition(|| true);
                platform::configure_host(window)?;
                platform::initialize_ceabox_geometry(window, client_size)?;
            }
            self.native_initial_size = Some(client_size);
        }
        platform::set_no_activate(window, no_activate)
    }

    pub fn maintain(handle: WindowHandle<Self>, host: &HostState, dark: bool, cx: &mut App) {
        let snapshot = host.ceabox_native_snapshot();
        let _ = handle.update(cx, |this, window, cx| {
            if !snapshot.visible || snapshot.generation != this.display || snapshot.hwnd != this.hwnd {
                if this.active {
                    this.suspend(window, cx);
                }
                return;
            }
            this.pinned = snapshot.pinned;
            #[cfg(all(target_os = "macos", feature = "fusion"))]
            if this.busy && this.return_hint.is_some() && this.search.read(cx).is_composing() {
                this.retire_execution();
                cx.notify();
            }
            if window.is_window_active() {
                if !this.had_activation {
                    this.search.read(cx).focus_handle().focus(window);
                }
                this.had_activation = true;
            } else {
                this.search
                    .update(cx, |input, _| input.cancel_window_drag());
                // The UI claims the row before the background worker begins.
                // AppKit can deactivate the window anywhere in that interval.
                if dismiss_after_blur(this.had_activation, this.pinned, snapshot.executing,
                    cfg!(target_os = "macos") && this.busy) {
                    host.ceabox_hide();
                    this.suspend(window, cx);
                    return;
                }
            }
            if this.dark != dark {
                this.set_design_tokens(this.tokens.clone(), dark, cx);
            }
            if this.refresh_pending
                && !this.busy
                && !this.loading
                && !this.search.read(cx).is_composing()
            {
                this.refresh_preserving(cx);
            }
            if let Some(error) = platform::take_error(window).ok().flatten() {
                this.error = Some(visible_error(error));
                cx.notify();
            }
            if this
                .feedback
                .as_ref()
                .is_some_and(|(_, at)| at.elapsed() >= Duration::from_millis(2200))
            {
                this.feedback = None;
                cx.notify();
            }
        });
    }

    pub fn refresh(handle: WindowHandle<Self>, cx: &mut App) {
        let _ = handle.update(cx, |this, _, cx| {
            if this.active {
                if this.busy || this.loading || this.search.read(cx).is_composing() {
                    this.refresh_pending = true;
                } else {
                    this.refresh_preserving(cx);
                }
            }
        });
    }

    fn new(
        host: Option<Arc<HostState>>,
        tokens: DesignTokens,
        dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| SearchInput::new(window, cx));
        search.update(cx, |input, _| {
            // On Mac the field supports drag-to-select. Only the surrounding
            // caption starts an AppKit window drag.
            input.set_window_draggable(!cfg!(target_os = "macos"));
            #[cfg(target_os = "macos")]
            input.set_double_click_clears(false);
        });
        #[cfg(target_os = "macos")]
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if !this.current() {
                return;
            }
            if window.is_window_active() {
                this.had_activation = true;
                this.search.read(cx).focus_handle().focus(window);
            } else {
                this.pressed = None;
                this.search.update(cx, |input, _| input.cancel_window_drag());
            }
            // Dismissal stays in maintain(), where the host execution state
            // and this window's generation are checked together.
            cx.notify();
        });
        let subscription =
            cx.subscribe_in(&search, window, |this, _, event, window, cx| match event {
                SearchEvent::Changed(query) => {
                    this.query = query.clone();
                    this.reload(cx);
                }
                SearchEvent::Submit => this.execute(window, cx),
                SearchEvent::Escape => this.dismiss(window, cx),
            });
        let window_drag_subscription = cx.subscribe_in(
            &search,
            window,
            |this, _, event: &InputWindowDrag, window, cx| {
                this.begin_window_drag(event.0, window, cx);
            },
        );
        let mut this = Self {
            host,
            tokens,
            dark,
            search,
            focus: cx.focus_handle(),
            _subscription: subscription,
            _window_drag_subscription: window_drag_subscription,
            #[cfg(target_os = "macos")]
            _activation_subscription: activation,
            #[cfg(all(target_os = "macos", feature = "fusion"))]
            return_hint: None,
            window_drag_requests: 0,
            source: CeaBoxSource::All,
            query: String::new(),
            items: Vec::new(),
            total: 0,
            has_more: false,
            selected: None,
            pressed: None,
            list: ListState::new(0, ListAlignment::Top, px(100.0)),
            scrollbar: ScrollbarState::default(),
            active: false,
            pinned: false,
            had_activation: false,
            native_initial_size: None,
            hwnd: 0,
            display: 0,
            query_generation: 0,
            loading: false,
            refresh_pending: false,
            preserving: false,
            busy: false,
            error: None,
            source_notice: None,
            feedback: None,
            load: None,
            search_lease: None,
            results_generation: None,
            search_started: Instant::now(),
            first_results_ms: None,
            complete_ms: None,
            search_updates: 0,
            operation: 0,
            hovered: HashSet::new(),
            motion: RefCell::new(Tweens::default()),
            fixture_items: Vec::new(),
            fixture_defaults: Vec::new(),
            fixture_search: Default::default(),
        };
        this.configure_input(cx);
        this
    }

    /// The same renderer with immutable, fictional records and no host services.
    #[cfg(debug_assertions)]
    pub fn new_fixture(
        tokens: DesignTokens,
        dark: bool,
        query: &str,
        source: CeaBoxSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self::new(None, tokens, dark, window, cx);
        let fixture: Value = serde_json::from_str(FIXTURE_JSON).expect("CeaBox fixture JSON");
        this.fixture_defaults = fixture["defaultItemIds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        for value in fixture["items"].as_array().into_iter().flatten() {
            let fields = ["subtitle", "content", "context", "title"]
                .into_iter()
                .map(|key| value[key].as_str().unwrap_or_default().to_string())
                .chain(
                    value["aliases"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned),
                )
                .collect();
            this.fixture_search
                .insert(value["id"].as_str().unwrap_or_default().into(), fields);
        }
        this.fixture_items = fixture["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(fixture_item)
            .collect();
        this.source = source;
        this.query = query.into();
        this.active = true;
        this.search
            .update(cx, |input, cx| input.set_text(query.into(), window, cx));
        this.reload(cx);
        this
    }

    pub fn set_design_tokens(&mut self, tokens: DesignTokens, dark: bool, cx: &mut Context<Self>) {
        self.tokens = tokens;
        self.dark = dark;
        self.configure_input(cx);
        cx.notify();
    }

    fn configure_input(&mut self, cx: &mut Context<Self>) {
        let t = self.tokens.theme(self.dark);
        let p = self.tokens.ceabox_proposal;
        let colors = InputColors {
            background: color(&t.surface),
            foreground: color(&t.text),
            placeholder: color(&t.text_muted),
            border: gpui::transparent_black(),
            selection: color(&t.selected),
            caret: color(&t.accent),
        };
        self.search.update(cx, |input, cx| {
            input.set_colors(colors, cx);
            input.set_metrics(30.0, p.search_font_size, 0.0, cx);
            input.set_placeholder(SEARCH_PLACEHOLDER.get(), cx);
        });
    }

    fn suspend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        { self.return_hint = None; }
        self.search
            .update(cx, |input, _| input.cancel_window_drag());
        self.active = false;
        #[cfg(target_os = "macos")]
        {
            self.had_activation = false;
            self.pressed = None;
            // A hidden window cannot finish an IME candidate. Restore the last
            // committed query and discard results belonging to this showing.
            if self.search.read(cx).is_composing() {
                self.search.update(cx, |input, cx| input.set_text(self.query.clone(), window, cx));
            }
            window.blur();
            self.items.clear();
            self.list.reset(0);
            self.results_generation = None;
            self.selected = None;
            self.feedback = None;
        }
        self.search_lease = None;
        self.load = None;
        self.loading = false;
        self.refresh_pending = false;
        self.preserving = false;
        self.query_generation = self.query_generation.wrapping_add(1);
        self.operation = self.operation.wrapping_add(1);
        self.busy = false;
        self.scrollbar.cancel();
        self.hovered.clear();
        self.motion.borrow_mut().clear();
        #[cfg(target_os = "macos")]
        if let Err(error) = platform::hide_ceabox(window) {
            log::warn!("Could not hide CeaBox: {error}");
        }
        #[cfg(not(target_os = "macos"))]
        let _ = platform::hide(window);
        cx.notify();
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        if !self.current() {
            return;
        }
        if let Some(host) = &self.host {
            host.ceabox_hide();
        }
        self.suspend(window, cx);
    }

    fn begin_window_drag(
        &mut self,
        origin: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.current() || self.search.read(cx).is_composing() {
            return;
        }
        self.window_drag_requests += 1;
        let result = if let Some(host) = &self.host {
            let owner = host.clone();
            let generation = self.display;
            let _permission = platform::guard_condition(move || {
                let snapshot = owner.ceabox_native_snapshot();
                snapshot.visible && snapshot.generation == generation
            });
            platform::begin_host_move_at_client(window, host, "ceabox", origin)
        } else {
            platform::begin_owned_move_at_client(window, origin)
        };
        if let Err(error) = result {
            self.error = Some(visible_error(error));
        }
        cx.notify();
    }

    fn current(&self) -> bool {
        self.active
            && self.host.as_ref().is_none_or(|host| {
                let snapshot = host.ceabox_native_snapshot();
                snapshot.visible
                    && snapshot.generation == self.display
                    && snapshot.hwnd == self.hwnd
            })
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if !self.current() {
            return;
        }
        self.retire_execution();
        self.refresh_pending = false;
        self.preserving = false;
        self.query_generation = self.query_generation.wrapping_add(1);
        self.search_lease = None;
        self.load = None;
        self.loading = false;
        self.pressed = None;
        self.selected = None;
        self.feedback = None;
        self.error = None;
        self.source_notice = None;
        // Keep the previous presentation until the first current snapshot. It
        // is dimmed and cannot execute; no blank flash between fast keystrokes.
        self.results_generation = None;
        self.search_started = Instant::now();
        self.first_results_ms = None;
        self.complete_ms = None;
        self.search_updates = 0;
        self.total = 0;
        self.has_more = false;
        self.scrollbar.cancel();
        self.hovered.clear();
        self.motion.borrow_mut().clear();
        if self.host.is_none() {
            self.items = self.fixture_results();
            self.results_generation = Some(self.query_generation);
            self.total = self.items.len();
            self.selected = self.items.first().map(row_key);
            self.list.reset(self.items.len());
            cx.notify();
            return;
        }
        self.load_page(0, cx);
    }

    /// Store/event refreshes do not retire an accepted execution. They wait for
    /// its completion and keep the current source/query, selection and viewport.
    fn refresh_preserving(&mut self, cx: &mut Context<Self>) {
        if !self.current() {
            return;
        }
        self.refresh_pending = false;
        if self.host.is_none() {
            return;
        }
        self.preserving = true;
        self.query_generation = self.query_generation.wrapping_add(1);
        // Same-query data refresh keeps already accepted targets usable.
        self.results_generation = Some(self.query_generation);
        self.search_lease = None;
        self.load = None;
        self.loading = false;
        self.pressed = None;
        self.has_more = false;
        self.load_page(0, cx);
    }

    fn fixture_results(&self) -> Vec<CeaBoxItem> {
        let query = self.query.trim().to_lowercase();
        let mut rows: Vec<_> = self
            .fixture_items
            .iter()
            .filter(|item| {
                (self.source == CeaBoxSource::All || item.source == self.source)
                    && (query.is_empty()
                        || query.split_whitespace().all(|term| {
                            self.fixture_search.get(&item.id).is_some_and(|fields| {
                                fields
                                    .iter()
                                    .any(|field| field.to_lowercase().contains(term))
                            })
                        }))
            })
            .cloned()
            .collect();
        if query.is_empty() && self.source == CeaBoxSource::All {
            rows.retain(|item| self.fixture_defaults.contains(&item.id));
            rows.sort_by_key(|item| self.fixture_defaults.iter().position(|id| id == &item.id));
        } else {
            rows.sort_by_key(|item| item.source != CeaBoxSource::Favorite);
        }
        rows
    }

    fn load_page(&mut self, skip: usize, cx: &mut Context<Self>) {
        let Some(host) = self.host.clone() else {
            return;
        };
        if !self.current() || self.loading {
            return;
        }
        self.loading = true;
        let preserving = self.preserving;
        let lease = SearchLease::default();
        let cancelled = lease.0.clone();
        self.search_lease = Some(lease);
        let retain_count = if skip == 0 && self.preserving {
            self.items.len().max(PAGE_SIZE)
        } else {
            PAGE_SIZE
        };
        let (display, generation, source, query) = (
            self.display,
            self.query_generation,
            self.source,
            self.query.clone(),
        );
        let (sender, mut receiver) = tokio::sync::watch::channel(SearchDelivery::default());
        cx.background_executor()
            .spawn(async move {
                let check = || cancelled.load(Ordering::Acquire) || sender.is_closed();
                let mut latest = SearchDelivery::default();
                let result =
                    host.ceabox_search_stream(&query, source, skip, PAGE_SIZE, check, |update| {
                        latest.publish_update(&sender, update, preserving, retain_count);
                    });
                // Preserve an already loaded range on a data refresh. These pages
                // use Core's completed query snapshot, rather than rescanning it.
                let result = result.and_then(|page| {
                    let Some(mut page) = page else {
                        return Ok(None);
                    };
                    while skip == 0 && page.has_more && page.items.len() < retain_count && !check()
                    {
                        let next = host.ceabox_search_stream(
                            &query,
                            source,
                            page.items.len(),
                            PAGE_SIZE,
                            check,
                            |_| {},
                        )?;
                        let Some(next) = next else {
                            return Ok(None);
                        };
                        if next.items.is_empty() {
                            page.has_more = false;
                            break;
                        }
                        page.has_more = next.has_more;
                        page.total = next.total;
                        page.items.extend(next.items);
                    }
                    Ok(Some(page))
                });
                if check() {
                    return;
                }
                if let Ok(Some(page)) = &result {
                    // The final delivery also contains any retained extra pages.
                    if retain_count > PAGE_SIZE || latest.update.is_none() {
                        latest.update = Some(Arc::new(CeaBoxSearchUpdate {
                            page: page.clone(),
                            complete: true,
                            elapsed_ms: latest
                                .update
                                .as_ref()
                                .map_or(0, |update| update.elapsed_ms),
                        }));
                    }
                }
                latest.finished = true;
                if preserving && result.is_err() {
                    latest.update = None;
                }
                latest.error = result.err();
                sender.send_replace(latest);
            })
            .detach();
        self.load = Some(cx.spawn(async move |this, cx| {
            let mut previous_update: Option<Arc<CeaBoxSearchUpdate>> = None;
            while receiver.changed().await.is_ok() {
                // Coalesce rapid batches into an 8ms UI tick. This bounds UI
                // work without treating the timer as a measured painted frame.
                Timer::after(Duration::from_millis(8)).await;
                let delivery = receiver.borrow_and_update().clone();
                let accepted = this
                    .update(cx, |this, cx| {
                        if !this.current()
                            || this.display != display
                            || this.query_generation != generation
                        {
                            return false;
                        }
                        if let Some(update) = &delivery.update.as_ref().filter(|update| {
                            previous_update
                                .as_ref()
                                .is_none_or(|previous| !Arc::ptr_eq(previous, update))
                        }) {
                            this.apply_search_page(&update.page, skip, cx);
                        }
                        this.loading = !delivery.finished;
                        if delivery.finished {
                            this.complete_ms = Some(this.search_started.elapsed().as_millis());
                            this.search_lease = None;
                        }
                        if let Some(error) = delivery.error.clone() {
                            this.has_more = false;
                            this.error = Some(visible_error(error));
                        }
                        // A worker can close without a snapshot only when retired.
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                previous_update = delivery.update;
                if !accepted || delivery.finished {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                if this.current()
                    && this.display == display
                    && this.query_generation == generation
                    && this.loading
                {
                    this.loading = false;
                    this.search_lease = None;
                    this.error = Some(tr("搜索任务提前结束，请重新输入。", "Search ended early. Please enter your query again.").into());
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn results_current(&self) -> bool {
        self.results_generation == Some(self.query_generation)
    }

    fn apply_search_page(&mut self, page: &CeaBoxPage, skip: usize, cx: &mut Context<Self>) {
        self.total = page.total;
        self.has_more = page.has_more && !page.items.is_empty();
        self.source_notice = page
            .sources
            .iter()
            .filter(|status| !status.available)
            .find_map(|status| {
                if cfg!(target_os = "macos") {
                    Some(cliphost_core::trf!("{}暂不可用", "{} unavailable", source_label(status.source).get()))
                } else {
                    status.message.clone()
                }
            });
        self.error = None;
        self.search_updates += 1;
        if self.first_results_ms.is_none() && !page.items.is_empty() {
            self.first_results_ms = Some(self.search_started.elapsed().as_millis());
        }
        let first_current = !self.results_current();
        let old_keys: Vec<_> = self.items.iter().map(row_key).collect();
        let previous_index = self
            .selected
            .as_ref()
            .and_then(|key| old_keys.iter().position(|old| old == key))
            .unwrap_or(0);
        let scroll = self.list.logical_scroll_top();
        let anchor = old_keys.get(scroll.item_ix).cloned();
        let mut items = if skip == 0 {
            Vec::new()
        } else {
            self.items.iter().take(skip).cloned().collect()
        };
        let mut keys: HashSet<_> = items.iter().map(row_key).collect();
        items.extend(
            page.items
                .iter()
                .filter(|item| keys.insert(row_key(item)))
                .cloned(),
        );
        let new_keys: Vec<_> = items.iter().map(row_key).collect();
        // The same ID can be edited or moved by an arriving search batch
        // between mouse-down and release. Don't execute the replacement.
        #[cfg(target_os = "macos")]
        if self.pressed.is_some() && self.items.get(previous_index) != items.get(previous_index) {
            self.pressed = None;
        }
        self.selected = retain_selection(self.selected.take(), previous_index, &new_keys);
        let changed = self.items != items;
        self.items = items;
        self.results_generation = Some(self.query_generation);
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        if self.busy && self.return_hint.as_ref().is_some_and(|hint| !hint.matches(self)) {
            // Keep checking during the asynchronous foreground handoff too.
            self.retire_execution();
        }
        if first_current && !self.preserving {
            self.list.reset(self.items.len());
            self.list.scroll_to(gpui::ListOffset {
                item_ix: 0,
                offset_in_item: px(0.0),
            });
        } else {
            crate::list_reconcile::reconcile(&self.list, &old_keys, &new_keys);
            if !self.items.is_empty() {
                let index = anchor
                    .and_then(|key| new_keys.iter().position(|new| *new == key))
                    .unwrap_or(scroll.item_ix.min(self.items.len() - 1));
                self.list.scroll_to(gpui::ListOffset {
                    item_ix: index,
                    offset_in_item: scroll.offset_in_item,
                });
            }
        }
        self.preserving = false;
        if changed {
            self.scrollbar.invalidate_measurements();
        }
        cx.notify();
    }

    fn selected_item(&self) -> Option<&CeaBoxItem> {
        if !self.results_current() {
            return None;
        }
        self.selected
            .as_ref()
            .and_then(|key| self.items.iter().find(|item| row_key(item) == *key))
    }

    fn navigate(&mut self, delta: isize, cx: &mut Context<Self>) {
        if !self.results_current() || self.items.is_empty() {
            return;
        }
        let index = self
            .selected
            .as_ref()
            .and_then(|key| self.items.iter().position(|item| row_key(item) == *key))
            .unwrap_or(0);
        let next = if delta.unsigned_abs() > 1 {
            (index as isize + delta).clamp(0, self.items.len() as isize - 1) as usize
        } else {
            (index as isize + delta).rem_euclid(self.items.len() as isize) as usize
        };
        self.retire_execution();
        self.selected = Some(row_key(&self.items[next]));
        self.list.scroll_to_reveal_item(next);
        cx.notify();
    }

    // GPUI dispatches the editor's Copy action before raw key events. Respect
    // a real query selection, otherwise copy the selected result. In particular
    // Command-C never opens a folder, even though Return can.
    #[cfg(target_os = "macos")]
    fn copy_result(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.current() || !window.is_window_active() || self.search.read(cx).is_composing() {
            cx.stop_propagation();
            return;
        }
        let has_selection = self.search.read(cx).focus_handle().is_focused(window)
            && self.search.update(cx, |input, cx| {
                gpui::EntityInputHandler::selected_text_range(input, false, window, cx)
                    .is_none_or(|selection| !selection.range.is_empty())
            });
        match mac_copy_target(has_selection, self.selected_item().map(mac_result)) {
            MacCopyTarget::Input => return cx.propagate(),
            MacCopyTarget::Result => self.execute(window, cx),
            MacCopyTarget::Ignore => {}
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        {
            if !self.current() || !window.is_window_active() {
                return;
            }
            if let Some(command) = mac_key(
                &event.keystroke.key,
                &event.keystroke.modifiers,
                event.is_held,
                self.search.read(cx).is_composing(),
                self.source,
            ) {
                match command {
                    MacKey::Copy => return self.copy_result(window, cx),
                    MacKey::PasteBack => {
                        #[cfg(feature = "fusion")]
                        if let Some(hint) = self.return_hint.clone() {
                            self.paste_result(&hint, window, cx);
                        }
                    }
                    MacKey::FocusSearch => {
                        self.search.read(cx).focus_handle().focus(window);
                        self.search.update(cx, |input, cx| input.select_all_text(cx));
                    }
                    MacKey::Close => self.dismiss(window, cx),
                    MacKey::Source(source) => self.choose_source(source, window, cx),
                    MacKey::ConsumeRepeat => {}
                }
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
        }
        if self.search.read(cx).is_composing()
            || event.keystroke.modifiers.number_of_modifiers() != 0
        {
            return;
        }
        let focused = self.search.read(cx).focus_handle().is_focused(window);
        match event.keystroke.key.as_str() {
            "down" => self.navigate(1, cx),
            "up" => self.navigate(-1, cx),
            "pagedown" => self.navigate(8, cx),
            "pageup" => self.navigate(-8, cx),
            #[cfg(not(target_os = "macos"))]
            "tab" => {
                if !event.is_held {
                    self.execute(window, cx);
                }
            }
            "enter" if !focused => {
                if !event.is_held {
                    self.execute(window, cx);
                }
            }
            "escape" if !focused => {
                if !event.is_held {
                    self.dismiss(window, cx);
                }
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    #[cfg(all(target_os = "macos", feature = "fusion"))]
    fn return_offer(&self, window: &Window, cx: &App) -> Option<ReturnHint> {
        let input = self.search.read(cx);
        if !self.current() || self.busy || !window.is_window_active()
            || input.is_composing() || input.text() != self.query {
            return None;
        }
        let item = self.selected_item()?;
        if mac_result(item) != MacResult::Copy {
            return None;
        }
        let target = crate::macos_return::search_destination(self.host.as_ref()?)?;
        // A clipped name is not safe for distinguishing two destinations.
        if !mac_name_fits(&target.name, f32::from(window.viewport_size().width)) {
            return None;
        }
        Some(ReturnHint {
            target,
            key: row_key(item),
            revision: item.macos_revision?,
            query: self.query_generation,
        })
    }

    #[cfg(all(target_os = "macos", feature = "fusion"))]
    fn paste_result(&mut self, shown: &ReturnHint, window: &mut Window, cx: &mut Context<Self>) {
        if self.return_hint.as_ref() != Some(shown) || self.return_offer(window, cx).as_ref() != Some(shown) {
            return;
        }
        let Some(host) = self.host.clone() else { return };
        let Some(item) = self.selected_item() else { return };
        let Some(offer) = crate::macos_return::claim_search(&host, &shown.target) else { return };
        let Ok(request) = host.capture_macos_ceabox_execute(item) else {
            self.error = Some(visible_error(String::new()));
            cx.notify();
            return;
        };
        // Keep the accepted revision until the handoff finishes. The button
        // itself disappears while busy and cannot be invoked again.
        self.busy = true;
        self.error = None;
        self.feedback = None;
        self.operation = self.operation.wrapping_add(1);
        let operation = self.operation;
        let display = self.display;
        let accepted = shown.clone();
        let version = offer.version();
        let worker = host.clone();
        cx.spawn(async move |this, cx| {
            let prepared = cx.background_executor()
                .spawn(async move { worker.macos_prepare_search_paste(request, version) })
                .await;
            // A streaming update may have removed the selection while a file
            // was being verified. Never activate the receiver for a new row.
            let current = this.update(cx, |this, cx| {
                this.current() && this.display == display && this.operation == operation
                    && !this.search.read(cx).is_composing()
                    && this.search.read(cx).text() == this.query
                    && accepted.matches(this)
            }).unwrap_or(false);
            let result = match prepared {
                Ok(data) if current => offer.deliver(data, cx).await,
                _ => Err(String::new()),
            };
            let _ = this.update(cx, |this, cx| {
                if !this.current() || this.display != display || this.operation != operation {
                    return;
                }
                this.retire_execution();
                if result.is_ok() {
                    if !host.ceabox_native_snapshot().pinned {
                        host.ceabox_hide();
                    } else {
                        this.feedback = Some((tr("已回贴", "Pasted").into(), Instant::now()));
                    }
                } else {
                    this.error = Some(tr("回贴未完成，请从目标应用重新打开搜索。",
                        "Paste incomplete. Reopen Search from the destination app.").into());
                }
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    fn execute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.current()
            || self.busy
            || !self.results_current()
            || self.search.read(cx).is_composing()
        {
            return;
        }
        let Some(item) = self.selected_item().cloned() else {
            return;
        };
        if execution_disabled(&item) {
            return;
        }
        #[cfg(target_os = "macos")]
        if !window.is_window_active() || self.search.read(cx).text() != self.query {
            return;
        }
        let Some(host) = self.host.clone() else {
            self.feedback = Some((
                if cfg!(target_os = "macos") {
                    action_name(Some(&item)).to_owned()
                } else {
                    format!("{}: {} “{}”", tr("预览", "Preview"), action_name(Some(&item)), item.title)
                },
                Instant::now(),
            ));
            cx.notify();
            return;
        };
        #[cfg(target_os = "macos")]
        let captured = host.capture_macos_ceabox_execute(&item);
        #[cfg(not(target_os = "macos"))]
        let captured = host.capture_native_ceabox_execute();
        let request = match captured {
            Ok(request) => request,
            Err(error) => {
                self.error = Some(visible_error(error));
                cx.notify();
                return;
            }
        };
        self.busy = true;
        #[cfg(target_os = "macos")]
        {
            #[cfg(feature = "fusion")]
            { self.return_hint = None; }
            self.feedback = None;
            self.error = None;
        }
        self.operation = self.operation.wrapping_add(1);
        let operation = self.operation;
        let display = self.display;
        let target = item.target.clone();
        self.search.read(cx).focus_handle().focus(window);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { host.execute_native_ceabox(&request, &target) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.current() || this.display != display || this.operation != operation {
                    return;
                }
                this.busy = false;
                match result {
                    Ok(reply) if reply["ok"].as_bool() != Some(false) => {
                        #[cfg(target_os = "macos")]
                        let message = if mac_result(&item) == MacResult::Folder {
                            tr("已打开收藏夹", "Folder opened").to_owned()
                        } else {
                            tr("已复制，回到目标应用按 ⌘V 粘贴", "Copied. Press ⌘V in the destination app.").to_owned()
                        };
                        #[cfg(not(target_os = "macos"))]
                        let message = format!("{}: {} “{}”", tr("已完成", "Completed"), action_name(Some(&item)), item.title);
                        this.feedback = Some((message, Instant::now()));
                    }
                    Ok(reply) => {
                        this.error = Some(visible_error(reply["error"].as_str().unwrap_or(tr("操作未完成", "Operation did not complete")).into()))
                    }
                    Err(error) => this.error = Some(visible_error(error)),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.read(cx).is_composing() {
            return;
        }
        self.query.clear();
        self.search
            .update(cx, |input, cx| input.set_text(String::new(), window, cx));
        self.search.read(cx).focus_handle().focus(window);
        self.reload(cx);
    }

    fn choose_source(&mut self, source: CeaBoxSource, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.read(cx).is_composing() || !self.current() {
            return;
        }
        self.source = source;
        if let Some(host) = &self.host {
            host.ceabox_set_source(source);
        }
        self.search.read(cx).focus_handle().focus(window);
        self.reload(cx);
    }

    fn retire_execution(&mut self) {
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        { self.return_hint = None; }
        self.operation = self.operation.wrapping_add(1);
        self.busy = false;
        if let Some(host) = &self.host {
            host.ceabox_retire_execution();
        }
    }

    fn background(
        &self,
        key: SharedString,
        normal: Hsla,
        hover: Hsla,
        window: &mut Window,
    ) -> Hsla {
        let now = Instant::now();
        let mut tweens = self.motion.borrow_mut();
        let amount = tweens.value(
            key.clone(),
            if self.hovered.contains(&key) {
                1.0
            } else {
                0.0
            },
            motion::HOVER,
            motion::EASE,
            now,
        );
        if tweens.any_active(now) {
            window.request_animation_frame();
        }
        motion::mix_hsla(normal, hover, amount)
    }

    fn icon_button(
        &self,
        id: &'static str,
        icon: &str,
        tip: &'static str,
        active: bool,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let t = self.tokens.theme(self.dark);
        let key: SharedString = id.into();
        let background = self.background(
            key.clone(),
            if active {
                color(&t.tab_active)
            } else {
                gpui::transparent_black()
            },
            color(&t.secondary),
            window,
        );
        let (tokens, dark) = (self.tokens.clone(), self.dark);
        rsx! { <div id={id} size={px(24.0)} flex_none flex items_center justify_center
        rounded={px(5.0)} cursor_pointer bg={background} /> }
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|_, _, _, cx| cx.stop_propagation()),
        )
        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
            if *hovered {
                this.hovered.insert(key.clone());
            } else {
                this.hovered.remove(&key);
            }
            cx.notify();
        }))
        .child(
            div()
                .size(px(14.0))
                .flex()
                .items_center()
                .justify_center()
                .when(id == "ceabox-clear", |element| {
                    element.rounded_full().bg(color(&t.secondary))
                })
                .child(
                    svg()
                        .path(self.tokens.icons.get(icon).cloned().unwrap_or_default())
                        .size(px(if id == "ceabox-clear" { 10.0 } else { 14.0 }))
                        .text_color(color(if active { &t.accent } else { &t.text_muted })),
                ),
        )
        .tooltip(move |_, cx| {
            cx.new(|_| Tip {
                text: tip.into(),
                tokens: tokens.clone(),
                dark,
            })
            .into()
        })
    }

    fn render_row(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.results_current() && self.has_more && !self.loading && index + 8 >= self.items.len()
        {
            self.load_page(self.items.len(), cx);
        }
        let Some(item) = self.items.get(index).cloned() else {
            return div().into_any_element();
        };
        let key = row_key(&item);
        let selected = self.selected.as_ref() == Some(&key);
        let t = self.tokens.theme(self.dark).clone();
        let p = self.tokens.ceabox_proposal;
        let narrow = f32::from(window.viewport_size().width) <= 440.0;
        let row_id: SharedString = format!("ceabox-row-{key}").into();
        let normal = if selected {
            motion::mix_hsla(color(&t.surface), color(&t.neutral_active), 0.78)
        } else {
            gpui::transparent_black()
        };
        let background = self.background(
            row_id.clone(),
            normal,
            if selected { normal } else { color(&t.hover) },
            window,
        );
        let context = if item.context == source_name(item.source) {
            ""
        } else {
            item.context.as_str()
        };
        let meta = rsx! { <div flex items_center gap={px(6.0)} min_w_0 text_size={px(p.meta_font_size)} text_color={color(&t.text_muted)} /> }
            .child(rsx! { <div flex flex_none items_center gap={px(3.0)} /> }
                .when(item.source == CeaBoxSource::Favorite, |element| element.child(svg()
                    .path(self.tokens.icons.get("star").cloned().unwrap_or_default()).size(px(10.0)).text_color(color(&t.pin))))
            .child(source_label(item.source).get()))
            .when(!context.is_empty(), |element| element.child("·").child(div().min_w_0().truncate().child(context.to_string())));
        let tail = if selected && cfg!(target_os = "macos") && execution_disabled(&item) {
            "—".to_string()
        } else if selected {
            "↵".to_string()
        } else if item.source == CeaBoxSource::Clipboard {
            display_time(&item.time)
        } else if icon_name(&item) == "link" {
            tr("链接", "Link").into()
        } else if icon_name(&item) == "file" {
            tr("文件", "File").into()
        } else {
            String::new()
        };
        let click_key = key.clone();
        let hover_key = row_id.clone();
        let icon = icon_name(&item);
        let icon_color = if icon == "link" {
            color(&t.accent)
        } else {
            color(&t.text_secondary)
        };
        let down_key = key.clone();
        let generation = self.query_generation;
        let tail_width = if item.source == CeaBoxSource::Clipboard {
            if narrow {
                72.0
            } else {
                76.0
            }
        } else if narrow {
            32.0
        } else {
            42.0
        };
        let row = rsx! {
            <div id={row_id} h={px(p.row_height)} flex items_center gap={px(if narrow { 7.0 } else { 10.0 })}
                px={px(if narrow { 7.0 } else { p.row_padding })} rounded={px(p.row_radius)} border_1
                border_color={if selected { color(&t.border).opacity(0.44) } else { gpui::transparent_black() }}
                bg={background} cursor_pointer>
                <div size={px(p.icon_box_size)} flex_none flex items_center justify_center>
                    {svg().path(self.tokens.icons.get(icon).cloned().unwrap_or_default()).size(px(p.icon_size)).text_color(icon_color)}
                </div>
                <div flex_1 min_w_0 flex flex_col justify_center gap={px(4.0)}
                    mask_sensitive_text={cfg!(target_os = "macos")}>
                    <div w_full min_w_0 line_clamp={1} h={px(p.title_font_size * 1.35)} line_height={relative(1.35)}
                        text_size={px(p.title_font_size)} font_weight={FontWeight::MEDIUM} text_color={color(&t.text)}>{title_text(&item.title, &self.query)}</div>
                    {meta}
                </div>
                <div w={px(tail_width)} flex_none text_right whitespace_nowrap overflow_hidden
                    text_size={px(if selected { 15.0 } else { p.meta_font_size })} text_color={color(&t.text_muted)}>{tail}</div>
            </div>
        }
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered { this.hovered.insert(hover_key.clone()); } else { this.hovered.remove(&hover_key); }
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                if !this.results_current() { return; }
                if cfg!(target_os = "macos") {
                    this.pressed = None;
                    if !this.current() || generation != this.query_generation
                        || this.search.read(cx).is_composing() || this.scrollbar.is_dragging()
                        || event.modifiers.modified()
                        || (event.click_count > 1 && this.selected.as_ref() != Some(&down_key))
                    { return; }
                    this.search.read(cx).focus_handle().focus(window);
                    window.prevent_default();
                }
                this.retire_execution();
                this.selected = Some(down_key.clone());
                this.pressed = Some((down_key.clone(), generation));
                cx.notify();
            }))
            .on_click(cx.listener(move |this, click: &gpui::ClickEvent, window, cx| {
                let pressed = this.pressed.take();
                if cfg!(target_os = "macos") && (click.click_count() != 2
                    || generation != this.query_generation || this.items.get(index) != Some(&item))
                { return; }
                if this.results_current() && window.modifiers().number_of_modifiers() == 0
                    && pressed == Some((click_key.clone(), this.query_generation))
                    && this.selected.as_ref() == Some(&click_key)
                { this.execute(window, cx); }
            }));
        rsx! { <div h={px(p.row_height + 2.0)} px={px(p.row_inset)} pb={px(2.0)} opacity={if self.results_current() { 1.0 } else { 0.45 }}>{row}</div> }
            .into_any_element()
    }

    pub fn report(&self, window: &Window, cx: &App) -> Value {
        let native_geometry = platform::geometry(window).ok().map(|geometry| {
            json!({
                "left":geometry.left, "top":geometry.top,
                "clientWidthPhysical":geometry.width, "clientHeightPhysical":geometry.height,
                "scale":geometry.scale,
                "clientWidthLogical":f64::from(geometry.width) / geometry.scale,
                "clientHeightLogical":f64::from(geometry.height) / geometry.scale,
            })
        });
        json!({"mode":if self.host.is_some() {"live"} else {"fixture"}, "productionHostStarted":self.host.is_some(),
            "theme":if self.dark {"dark"} else {"light"}, "width":f32::from(window.viewport_size().width),
            "height":f32::from(window.viewport_size().height), "query":self.query, "source":source_name(self.source),
            "total":self.total, "renderedItems":self.items.len(), "selected":self.selected,
            "loading":self.loading, "busy":self.busy, "error":self.error,
            "resultsCurrent":self.results_current(),
            "searchUpdates":self.search_updates, "firstResultsMs":self.first_results_ms,
            "completeMs":self.complete_ms,
            "topHeight":self.tokens.ceabox_proposal.search_height+self.tokens.ceabox_proposal.filter_height,
            "nativeInitialClientSize":self.native_initial_size,
            "nativeGeometry":native_geometry,
            "windowDragRequests":self.window_drag_requests,
            "input":self.search.read(cx).diagnostics()})
    }
}

impl Render for CeaBoxWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.tokens.theme(self.dark).clone();
        let p = self.tokens.ceabox_proposal;
        let narrow = f32::from(window.viewport_size().width) <= 440.0;
        let mut header = rsx! { <div id={"ceabox-caption"} h={px(p.search_height)} flex_none flex items_center gap={px(8.0)} pl={px(12.0)} pr={px(8.0)} /> }
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                this.search.read(cx).focus_handle().focus(window);
                #[cfg(target_os = "macos")]
                if event.click_count == 1 && !event.modifiers.modified() {
                    this.begin_window_drag(event.position, window, cx);
                }
                #[cfg(not(target_os = "macos"))]
                this.search.update(cx, |input, _| input.arm_window_drag(event));
                cx.stop_propagation();
            }))
            .child(rsx! { <div id={"ceabox-drag"} w={px(20.0)} h_full flex_none flex items_center justify_center cursor_pointer /> }
                .child(svg().path(self.tokens.icons.get("search").cloned().unwrap_or_default()).size(px(16.0)).text_color(color(&t.text_muted))))
            .child(div().flex_1().min_w_0().child(self.search.clone()));
        if !self.query.is_empty() {
            header = header.child(
                self.icon_button("ceabox-clear", "close", tr("清空搜索", "Clear search"), false, window, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.clear(window, cx))),
            );
        }
        header = header.child(rsx! { <div flex flex_none items_center h={px(20.0)} pl={px(6.0)} border_l_1 border_color={color(&t.border)} /> }
            .child(self.icon_button("ceabox-pin", "pin", if self.pinned { tr("取消固定", "Unpin window") } else { tr("固定窗口", "Pin window") }, self.pinned, window, cx)
                .on_click(cx.listener(|this, _, _, cx| {
                    if !this.current() { return; }
                    this.pinned = !this.pinned;
                    if let Some(host) = &this.host { host.ceabox_set_pinned(this.pinned); }
                    cx.notify();
                })))
            .child(self.icon_button("ceabox-close", "close", tr("关闭 CeaBox（Esc）", "Close CeaBox (Esc)"), false, window, cx)
                .on_click(cx.listener(|this, _, window, cx| this.dismiss(window, cx)))));
        let mut tabs = rsx! { <div h={px(p.filter_height)} flex_none px={px(12.0)} flex items_center gap={px(3.0)} border_b_1 border_color={color(&t.border).opacity(0.65)} /> };
        for (index, source) in SEARCH_SOURCES.into_iter().enumerate() {
            let active = self.source == source;
            let label = if cfg!(target_os = "macos") && !narrow {
                format!("{}  ⌘{}", source_label(source).get(), index + 1)
            } else {
                source_label(source).get().to_owned()
            };
            let key: SharedString = format!("ceabox-source-{}", source_name(source)).into();
            let background = self.background(
                key.clone(),
                if active {
                    color(&t.secondary)
                } else {
                    gpui::transparent_black()
                },
                if active {
                    color(&t.secondary)
                } else {
                    color(&t.hover)
                },
                window,
            );
            tabs = tabs.child(rsx! { <div id={key.clone()}
                h={px(24.0)} px={px(8.0)} flex_none flex items_center rounded={px(4.0)}
                bg={background}
                text_size={px(12.0)} text_color={color(if active { &t.text } else { &t.text_muted })} cursor_pointer>{label}</div> }
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered { this.hovered.insert(key.clone()); } else { this.hovered.remove(&key); }
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, window, cx| this.choose_source(source, window, cx))));
        }
        if matches!(self.source, CeaBoxSource::All | CeaBoxSource::Favorite) {
            tabs = tabs
                .child(div().flex_1())
                .child(
                    svg()
                        .path(self.tokens.icons.get("star").cloned().unwrap_or_default())
                        .size(px(11.0))
                        .text_color(color(&t.pin)),
                )
                .when(!narrow, |element| {
                    element.child(
                        div()
                            .text_size(px(11.0))
                            .text_color(color(&t.text_muted))
                            .child(tr("收藏优先", "Favorites first")),
                    )
                });
        }
        let weak = cx.weak_entity();
        let virtual_list = list(self.list.clone(), move |index, window, cx| {
            weak.update(cx, |this, cx| this.render_row(index, window, cx))
                .unwrap_or_else(|_| div().into_any_element())
        })
        .flex_1()
        .min_h_0()
        .w_full();
        let mut results = rsx! { <div relative flex_1 min_h_0 flex flex_col /> };
        if self.query.trim().is_empty() && !self.items.is_empty() {
            results = results.child(
                div()
                    .h(px(28.0))
                    .flex_none()
                    .px(px(20.0))
                    .flex()
                    .items_end()
                    .pb(px(3.0))
                    .text_size(px(11.0))
                    .text_color(color(&t.text_muted))
                    .child(tr("常用与最近", "Frequent & recent")),
            );
        }
        if self.items.is_empty() {
            results = results.child(rsx! { <div flex_1 min_h_0 px={px(24.0)} flex flex_col items_center justify_center gap={px(9.0)} text_color={color(&t.text_muted)}>
                <div text_size={px(13.0)}>{if self.loading { tr("正在搜索…", "Searching…") } else if self.error.is_some() { tr("搜索暂不可用", "Search unavailable") } else if self.query.trim().is_empty() { tr("还没有常用内容", "No common items yet") } else { tr("没有找到匹配内容", "No matches") }}</div>
                <div text_size={px(12.0)}>{if self.loading { String::new() } else { self.error.clone().unwrap_or_else(|| if self.query.trim().is_empty() { EMPTY_SEARCH_HINT.get().into() } else { tr("换个关键词，或试试其他来源", "Try another keyword or source").into() }) }}</div>
            </div> });
        } else {
            let weak = cx.weak_entity();
            let changed = Rc::new(move |_: &mut Window, cx: &mut App| {
                let _ = weak.update(cx, |_, cx| cx.notify());
            });
            results = results.child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .pt(px(5.0))
                    .pb(px(8.0))
                    .child(virtual_list)
                    .child(self.scrollbar.render(
                        "ceabox-scrollbar",
                        ScrollbarTarget::List(self.list.clone()),
                        self.query_generation,
                        ScrollbarStyle {
                            ink: color(&t.text_muted),
                            metrics: self.tokens.scrollbar,
                            always_visible: false,
                        },
                        changed,
                    )),
            );
        }
        if let Some((message, _)) = &self.feedback {
            results = results.child(
                div()
                    .absolute()
                    .right(px(12.0))
                    .bottom(px(10.0))
                    .max_w_full()
                    .mx(px(12.0))
                    .px(px(12.0))
                    .py(px(9.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(color(&t.border))
                    .bg(color(&t.surface))
                    .text_size(px(12.0))
                    .text_color(color(&t.text_secondary))
                    .truncate()
                    .child(message.clone()),
            );
        }
        let footer_label = if let Some(error) = &self.error {
            error.clone()
        } else if self.busy && cfg!(target_os = "macos") {
            tr("处理中…", "Working…").into()
        } else if self.busy {
            tr("正在执行…", "Running…").into()
        } else if self.loading {
            if self.results_current() && !self.items.is_empty() {
                cliphost_core::trf!("已找到 {} 个 · 继续搜索…", "{} found · searching…", self.total)
            } else {
                tr("搜索中…", "Searching…").into()
            }
        } else if let Some(notice) = &self.source_notice {
            notice.clone()
        } else {
            if self.query.trim().is_empty() {
                cliphost_core::trf!("{} 个条目", "{} items", self.total)
            } else {
                cliphost_core::trf!("{} 个结果", "{} results", self.total)
            }
        };
        let execute_label = action_name(self.selected_item());
        let unsupported = self.selected_item().is_some_and(execution_disabled);
        let can_execute = self.selected_item().is_some() && !self.busy && !unsupported;
        let hint = if unsupported { execute_label.to_string() } else { format!("{execute_label}  ↵") };
        #[cfg(target_os = "macos")]
        let hint = if self.selected_item().map(mac_result) == Some(MacResult::Copy) {
            if narrow {
                tr("↵ 复制 · ⌘V 粘贴", "↵ Copy · ⌘V Paste").to_string()
            } else {
                tr("回车或 ⌘C 复制，回到目标应用按 ⌘V", "↵ or ⌘C to copy · ⌘V in the destination app").to_string()
            }
        } else {
            hint
        };
        let execute_button = rsx! { <div id={"ceabox-execute"} flex_none px={px(5.0)} py={px(4.0)} rounded={px(4.0)}
            text_color={color(if can_execute { &t.text_secondary } else { &t.text_muted })}>{hint}</div> }
            .when(!unsupported, |button| button.cursor_pointer()
                .on_click(cx.listener(|this, _, window, cx| this.execute(window, cx))));
        let footer = rsx! { <div h={px(p.footer_height)} flex_none flex items_center gap={px(8.0)} pl={px(19.0)} pr={px(13.0)} border_t_1 border_color={color(&t.border).opacity(0.65)} text_size={px(11.0)} text_color={color(&t.text_muted)}>
            <div flex_1 min_w_0 truncate>{footer_label}</div>
            <div flex_none>{tr("↑ ↓ 选择", "↑ ↓ Select")}</div>
            {execute_button}
        </div> };
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        let footer = {
            let offer = self.return_offer(window, cx);
            if !self.busy {
                self.return_hint = offer.clone();
            }
            if let Some(shown) = offer {
                let caption = cliphost_core::trf!("⌘↩ 粘贴到 {}", "⌘↩ Paste into {}", shown.target.name);
                div().flex().flex_none().items_center().h(px(p.footer_height))
                    .px(px(12.0)).border_t_1().border_color(color(&t.border))
                    .text_size(px(11.0)).text_color(color(&t.text_secondary))
                    .child(div().id("ceabox-paste-back").cursor_pointer().py(px(4.0))
                        .text_color(color(&t.accent)).child(caption)
                        .on_click(cx.listener(move |this, _, window, cx| this.paste_result(&shown, window, cx))))
                    .child(div().flex_1())
                    .child(div().id("ceabox-copy-result").cursor_pointer().py(px(4.0))
                        .child(tr("↵ / ⌘C 复制", "↵ / ⌘C Copy"))
                        .on_click(cx.listener(|this, _, window, cx| this.execute(window, cx))))
                    .into_any_element()
            } else {
                footer.into_any_element()
            }
        };
        let root = div()
            .id("ceabox-root")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .track_focus(&self.focus)
            .font_family(self.tokens.typography.font_family.clone())
            .bg(color(&t.surface))
            .text_color(color(&t.text))
            .capture_key_down(
                cx.listener(|this, event, window, cx| this.key_down(event, window, cx)),
            )
            .child(header)
            .child(tabs)
            .child(results)
            .child(footer);
        #[cfg(target_os = "macos")]
        let root = root.capture_action(cx.listener(|this, _: &crate::input::Copy, window, cx| {
            this.copy_result(window, cx);
        }));
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_ceabox_window_identity_and_deactivation_protect_pending_execution() {
        assert!(mac_window_id(0).is_err());
        assert!(mac_window_id(u64::MAX).is_err());
        assert_eq!(mac_window_id(42).unwrap(), 42);
        #[cfg(target_pointer_width = "64")]
        assert_eq!(mac_window_id(0x1_0000_002a).unwrap(), 0x1_0000_002a);
        assert!(!dismiss_after_blur(false, false, false, false));
        assert!(!dismiss_after_blur(true, false, false, true));
        assert!(!dismiss_after_blur(true, false, true, false));
        assert!(!dismiss_after_blur(true, true, false, false));
        assert!(dismiss_after_blur(true, false, false, false));
    }

    #[test]
    fn macos_ceabox_paste_back_needs_an_unmodified_command_and_visible_target() {
        let cmd = gpui::Modifiers { platform: true, ..Default::default() };
        let shifted = gpui::Modifiers { shift: true, ..cmd };
        let source = CeaBoxSource::Clipboard;
        assert_eq!(mac_key("enter", &cmd, false, true, source), None);
        assert_eq!(mac_key("enter", &shifted, false, false, source), None);
        assert_eq!(mac_key("enter", &cmd, true, false, source), Some(MacKey::ConsumeRepeat));
        assert_eq!(mac_key("enter", &cmd, false, false, source), Some(MacKey::PasteBack));
        assert!(mac_name_fits("备忘录", 320.0));
        assert!(!mac_name_fits("", 620.0));
        assert!(!mac_name_fits(&"字".repeat(25), 420.0));
    }

    #[test]
    fn macos_ceabox_command_and_source_keys_preserve_composing_text() {
        use CeaBoxSource::{All, Clipboard, Favorite};
        use MacKey::{Close, ConsumeRepeat, Copy, FocusSearch, PasteBack, Source};
        let command = gpui::Modifiers { platform: true, ..Default::default() };
        let plain = gpui::Modifiers::default();
        let shift = gpui::Modifiers { shift: true, ..plain };
        for (key, action) in [
            ("1", Source(All)), ("2", Source(Favorite)), ("3", Source(Clipboard)),
            ("c", Copy), ("f", FocusSearch), ("w", Close),
            ("enter", PasteBack),
        ] {
            assert_eq!(mac_key(key, &command, false, false, All), Some(action));
            assert_eq!(mac_key(key, &command, true, false, All), Some(ConsumeRepeat));
            assert_eq!(mac_key(key, &command, false, true, All), None);
            assert_eq!(mac_key(key, &plain, false, false, All), None);
        }
        let other = gpui::Modifiers { shift: true, ..command };
        assert_eq!(mac_key("f", &other, false, false, All), None);
        for (source, next) in [(All, Favorite), (Favorite, Clipboard), (Clipboard, All)] {
            assert_eq!(mac_key("tab", &plain, false, false, source), Some(Source(next)));
            assert_eq!(mac_key("tab", &shift, false, false, next), Some(Source(source)));
            assert_eq!(mac_key("tab", &plain, false, true, source), None);
        }
        for key in ["a", "v", "x", "z", "left", "right"] {
            assert_eq!(mac_key(key, &command, false, false, All), None);
        }
    }

    #[test]
    fn macos_ceabox_copy_respects_text_selection_and_never_opens_folders() {
        use CeaBoxSource::{Clipboard, Favorite};
        let fixture: Value = serde_json::from_str(FIXTURE_JSON).unwrap();
        let mut item = fixture_item(&fixture["items"][0]);
        for source in [Favorite, Clipboard] {
            item.source = source;
            item.target.source = source;
            for kind in ["TextClipItem", "HtmlClipItem", "QQRichTextItem", "ImageClipItem", "FileClipItem", "LinkClipItem"] {
                item.kind = kind.into();
                assert_eq!(mac_result(&item), MacResult::Copy);
                assert_eq!(mac_copy_target(false, Some(mac_result(&item))), MacCopyTarget::Result);
                assert_eq!(mac_copy_target(true, Some(mac_result(&item))), MacCopyTarget::Input);
            }
            for kind in ["CmdClipItem", "ActionClipItem", "StepClipItem", "Unknown"] {
                item.kind = kind.into();
                assert_eq!(mac_result(&item), MacResult::Unsupported);
                assert_eq!(mac_copy_target(false, Some(mac_result(&item))), MacCopyTarget::Ignore);
            }
        }
        item.source = Favorite;
        item.target.source = Favorite;
        item.kind = "FavoriteClipItem".into();
        assert_eq!(mac_result(&item), MacResult::Folder);
        item.kind = "TextClipItem".into();
        item.is_folder = true;
        assert_eq!(mac_result(&item), MacResult::Folder);
        assert_eq!(mac_copy_target(false, Some(mac_result(&item))), MacCopyTarget::Ignore);
        assert_eq!(mac_copy_target(true, Some(mac_result(&item))), MacCopyTarget::Input);
        assert_eq!(mac_copy_target(false, None), MacCopyTarget::Ignore);
        assert_eq!(mac_copy_target(true, None), MacCopyTarget::Input);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_ceabox_display_preserves_private_revision_and_omits_raw_errors() {
        let fixture: Value = serde_json::from_str(FIXTURE_JSON).unwrap();
        let mut item = fixture_item(&fixture["items"][0]);
        item.macos_revision = Some([42; 32]);
        let original = item.clone();
        let _ = title_text(&item.title, "项目");
        let _ = action_label(Some(&item));
        assert_eq!(item, original);
        assert_eq!(item.clone().macos_revision, Some([42; 32]));
        assert!(!visible_error("private-file-name".into()).contains("private-file-name"));
    }
}

#[cfg(test)]
mod localization_tests {
    use super::*;
    use cliphost_core::i18n::{tr_for, LanguageMode};

    #[test]
    fn ceabox_fixture_uses_both_local_sources_and_resolves_default_rows() {
        let fixture: Value = serde_json::from_str(FIXTURE_JSON).unwrap();
        let items: Vec<_> = fixture["items"].as_array().unwrap().iter().map(fixture_item).collect();
        let sources: HashSet<_> = items.iter().map(|item| item.source).collect();
        assert_eq!(sources, HashSet::from([CeaBoxSource::Favorite, CeaBoxSource::Clipboard]));
        for id in fixture["defaultItemIds"].as_array().unwrap() {
            assert!(items.iter().any(|item| item.id == id.as_str().unwrap()));
        }
    }

    #[test]
    fn ceabox_source_and_search_labels_resolve_both_languages() {
        let expected = [("全部", "All"), ("收藏", "Favorites"), ("剪贴板", "Clipboard")];
        for (source, (chinese, english)) in SEARCH_SOURCES.into_iter().zip(expected) {
            let Text(zh, en) = source_label(source);
            assert_eq!(source_name(source), chinese);
            assert_eq!(tr_for(LanguageMode::Chinese, zh, en), chinese);
            assert_eq!(tr_for(LanguageMode::English, zh, en), english);
        }
        let Text(zh, en) = SEARCH_PLACEHOLDER;
        assert_eq!(tr_for(LanguageMode::Chinese, zh, en), "搜索收藏和剪贴板历史…");
        assert_eq!(tr_for(LanguageMode::English, zh, en), "Search favorites and clipboard history…");
        let Text(zh, en) = EMPTY_SEARCH_HINT;
        assert_eq!(tr_for(LanguageMode::Chinese, zh, en), "输入关键词搜索收藏和剪贴板历史");
        assert_eq!(tr_for(LanguageMode::English, zh, en), "Enter a keyword to search favorites and clipboard history");
    }

    #[test]
    fn ceabox_action_labels_translate_without_changing_targets_or_selection_keys() {
        for (source, kind, is_folder, chinese, english) in [
            (CeaBoxSource::Favorite, "FolderClipItem", true, "打开", "Open"),
            #[cfg(windows)]
            (CeaBoxSource::Favorite, "ActionClipItem", false, "运行", "Run"),
            #[cfg(not(windows))]
            (CeaBoxSource::Favorite, "ActionClipItem", false, "仅支持 Windows", "Windows only"),
            (CeaBoxSource::Clipboard, "ActionClipItem", false, "粘贴", "Paste"),
            (CeaBoxSource::Favorite, "LinkClipItem", false, "打开", "Open"),
            (CeaBoxSource::Favorite, "FileClipItem", false, "打开", "Open"),
            (CeaBoxSource::Clipboard, "FileClipItem", false, "粘贴", "Paste"),
        ] {
            let item = CeaBoxItem {
                id: "用户-id".into(), source, kind: kind.into(), title: "用户原文".into(),
                context: "D:\\文档".into(), time: String::new(), is_folder,
                #[cfg(target_os = "macos")]
                macos_revision: None,
                target: cliphost_core::ceabox::CeaBoxExecutionTarget { source, id: "用户-id".into() },
            };
            let key = row_key(&item);
            let Text(zh, en) = action_label(Some(&item));
            let (chinese, english) = if cfg!(target_os = "macos") {
                match kind {
                    "FolderClipItem" => ("打开收藏夹", "Open folder"),
                    "ActionClipItem" => ("不支持", "Unsupported"),
                    _ => ("复制", "Copy"),
                }
            } else {
                (chinese, english)
            };
            assert_eq!(tr_for(LanguageMode::Chinese, zh, en), chinese);
            assert_eq!(tr_for(LanguageMode::English, zh, en), english);
            assert_eq!(row_key(&item), key);
            assert_eq!(key, format!("{}:用户-id", source_name(source)));
            assert_eq!(item.target.id, "用户-id");
            assert_eq!(item.title, "用户原文");
            assert_eq!(item.context, "D:\\文档");
        }
        let Text(zh, en) = action_label(None);
        let expected = if cfg!(target_os = "macos") { ("复制", "Copy") } else { ("粘贴", "Paste") };
        assert_eq!(tr_for(LanguageMode::Chinese, zh, en), expected.0);
        assert_eq!(tr_for(LanguageMode::English, zh, en), expected.1);
    }
}

#[cfg(test)]
mod streaming_tests {
    use super::*;

    #[test]
    fn streaming_is_immediate_but_refresh_does_not_publish_a_truncated_range() {
        let update = |complete| CeaBoxSearchUpdate {
            page: CeaBoxPage {
                items: vec![],
                total: 400,
                skip: 0,
                take: 100,
                has_more: true,
                sources: vec![],
            },
            complete,
            elapsed_ms: 1,
        };
        let (sender, mut receiver) = tokio::sync::watch::channel(SearchDelivery::default());
        let mut delivery = SearchDelivery::default();
        delivery.publish_update(&sender, update(false), false, 100);
        assert!(
            receiver.has_changed().unwrap(),
            "a new query must publish its first batch"
        );
        receiver.borrow_and_update();
        delivery.publish_update(&sender, update(false), true, 300);
        delivery.publish_update(&sender, update(true), true, 300);
        assert!(
            !receiver.has_changed().unwrap(),
            "first-page refresh must keep the loaded viewport"
        );
        delivery.publish_update(&sender, update(true), true, 100);
        assert!(
            receiver.has_changed().unwrap(),
            "a complete one-page refresh can publish"
        );
    }

    #[test]
    fn query_replacement_retires_detached_work_without_cancelling_the_next_query() {
        let first = SearchLease::default();
        let worker = first.0.clone();
        let next = SearchLease::default();
        assert!(!worker.load(Ordering::Acquire));
        drop(first);
        assert!(worker.load(Ordering::Acquire));
        assert!(!next.0.load(Ordering::Acquire));
    }

    #[test]
    fn streaming_reorder_keeps_the_selected_source_and_id() {
        let keys = ["收藏:a", "剪贴板:a", "剪贴板:b"].map(str::to_owned);
        assert_eq!(
            retain_selection(Some("剪贴板:a".into()), 0, &keys),
            Some("剪贴板:a".into())
        );
        let reordered = ["剪贴板:b", "收藏:a", "剪贴板:a"].map(str::to_owned);
        assert_eq!(
            retain_selection(Some("剪贴板:a".into()), 1, &reordered),
            Some("剪贴板:a".into())
        );
    }

    #[test]
    fn removed_selection_uses_its_nearest_row_and_empty_results_clear_it() {
        let keys = ["收藏:a", "剪贴板:b"].map(str::to_owned);
        assert_eq!(
            retain_selection(Some("剪贴板:removed".into()), 90, &keys),
            Some("剪贴板:b".into())
        );
        assert_eq!(
            retain_selection(Some("剪贴板:removed".into()), 1, &[]),
            None
        );
        assert_eq!(retain_selection(None, 0, &keys), Some("收藏:a".into()));
    }
}
