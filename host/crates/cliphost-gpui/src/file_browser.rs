//! Small persistent file window. The UI never enumerates a drive or invokes
//! Shell on the render thread. Every delivery is scoped to both the native
//! display generation and the current navigation epoch.

use std::{
    collections::{HashSet, VecDeque},
    rc::Rc,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};

use chrono::{DateTime, Local};
use cliphost_core::{
    file_browser::{self, BrowserDrive, BrowserEntry, BrowserHome, BrowserPlace},
    host::{HostState, NativeFileBrowserPanelLease, NativeSuperMenuPasteRequest},
    i18n::tr,
};
use gpui::{
    div, list, prelude::*, px, relative, size, AnyElement, App, Bounds, Context, Entity,
    EventEmitter, FocusHandle, KeyDownEvent, ListAlignment, ListState, MouseButton, SharedString,
    Stateful, Subscription, Task, Window, WindowBounds, WindowHandle, WindowOptions,
};
mod listing;
mod preview;
mod workspace;
use listing::{next_cursor, Field, Layout, Popup, View, Workspace};
use serde_json::{json, Value};

use crate::{
    crisp_svg::svg,
    input::{InputColors, SearchEvent, SearchInput},
    platform,
    preview::DesignTokens,
    scrollbar::{ScrollbarState, ScrollbarStyle, ScrollbarTarget},
    view::color,
};

const DIRECTORY_WORKERS: usize = 2;
const DRIVE_WORKERS: usize = 4;
const GLOBAL_DIRECTORY_WORKERS: usize = 8;
const GLOBAL_DRIVE_WORKERS: usize = 8;
static DIRECTORY_IO: AtomicUsize = AtomicUsize::new(0);
static DRIVE_IO: AtomicUsize = AtomicUsize::new(0);

/// Lives inside the actual blocking operation, independently of any GPUI
/// entity/task handle. Closing and recreating panels cannot retire its slot.
struct BrowserIoPermit(&'static AtomicUsize);

impl BrowserIoPermit {
    fn try_acquire(counter: &'static AtomicUsize, limit: usize) -> Option<Self> {
        counter
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                (active < limit).then_some(active + 1)
            })
            .ok()
            .map(|_| Self(counter))
    }
}

impl Drop for BrowserIoPermit {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// The parent menu owns its HWND, panel chrome and dismissal. Content never
/// hides the shared overlay or borrows the independent window's lifetime.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileBrowserEvent {
    Close,
    OpenPanel(String),
    Dismiss,
    /// Send this folder to the menu's accepted target (footer button).
    Go(String),
    CopyPath(String),
    /// Add or remove the folder from the file menu's custom list.
    ToggleFileMenu(String),
}

/// Docked panes keep their own navigation and view state. The parent owns
/// split geometry, the target window and file-menu commands.
struct EmbeddedBrowser {
    lease: Option<NativeFileBrowserPanelLease>,
    width: f32,
    reload_on_resume: bool,
    can_split: bool,
    split: bool,
    go_label: String,
    in_file_menu: bool,
}

impl EmbeddedBrowser {
    fn new(width: f32) -> Self {
        Self {
            lease: None,
            width,
            reload_on_resume: false,
            can_split: false,
            split: false,
            go_label: String::new(),
            in_file_menu: false,
        }
    }
}

impl Drop for EmbeddedBrowser {
    fn drop(&mut self) {
        if let Some(lease) = &self.lease {
            lease.retire();
        }
    }
}

#[derive(Clone)]
enum Row {
    Label(&'static str, usize),
    Places(Vec<BrowserPlace>),
    Drives(Vec<BrowserDrive>),
    Entries(std::ops::Range<usize>),
}

fn path_title(path: &str) -> String {
    if path.is_empty() {
        return tr("主页", "Home").into();
    }
    let trimmed = path.trim_end_matches(['\\', '/']);
    trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed)
        .to_string()
}

fn parent_path(path: &str) -> String {
    let trimmed = path.trim_end_matches(['\\', '/']);
    if trimmed.len() == 2 && trimmed.as_bytes().get(1) == Some(&b':') {
        return String::new();
    }
    let Some(index) = trimmed.rfind(['\\', '/']) else {
        return String::new();
    };
    if index == 2 && trimmed.as_bytes().get(1) == Some(&b':') {
        return format!("{}\\", &trimmed[..2]);
    }
    // The server/share boundary is the root of a UNC location.
    if trimmed.starts_with("\\\\") && trimmed[2..].matches('\\').count() <= 1 {
        return String::new();
    }
    trimmed[..index].to_string()
}

fn display_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else if size >= 100.0 {
        format!("{size:.0} {}", UNITS[unit])
    } else if size >= 10.0 {
        format!("{size:.1} {}", UNITS[unit])
    } else {
        format!("{size:.2} {}", UNITS[unit])
    }
}

fn display_time(timestamp: Option<i64>) -> String {
    timestamp
        .and_then(DateTime::from_timestamp_millis)
        .map(|value| {
            value
                .with_timezone(&Local)
                .format("%Y/%m/%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| "—".into())
}

fn place_icon(kind: &str) -> &'static str {
    match kind {
        "desktop" => "desktop",
        "downloads" | "download" => "arrow-down",
        "pictures" | "picture" => "image",
        "documents" | "document" => "text",
        _ => "folder-closed",
    }
}

fn entry_icon(entry: &BrowserEntry) -> &'static str {
    if entry.is_dir {
        return "folder-closed";
    }
    match entry.kind.as_str() {
        "image" | "video" => "image",
        "code" => "code",
        "pdf" => "text",
        "link" => "link",
        _ => "file",
    }
}

fn kind_label(entry: &BrowserEntry) -> &'static str {
    if entry.is_dir {
        return tr("文件夹", "Folder");
    }
    match entry.kind.as_str() {
        "image" => tr("图像", "Image"),
        "video" => tr("视频", "Video"),
        "audio" => tr("音频", "Audio"),
        "archive" => tr("压缩文件", "Archive"),
        "code" => tr("代码文件", "Code"),
        "pdf" => "PDF",
        "link" => tr("快捷方式", "Shortcut"),
        _ => tr("文件", "File"),
    }
}

fn drive_kind(kind: &str) -> &'static str {
    match kind {
        "fixed" => tr("本地磁盘", "Local drive"),
        "removable" => tr("可移动磁盘", "Removable drive"),
        "network" => tr("网络磁盘", "Network drive"),
        "cdrom" => tr("光盘驱动器", "Disc drive"),
        "ramdisk" => tr("内存磁盘", "RAM drive"),
        _ => tr("磁盘", "Drive"),
    }
}

pub struct FileBrowserWindow {
    host: Arc<HostState>,
    tokens: DesignTokens,
    dark: bool,
    focus: FocusHandle,
    address: Entity<SearchInput>,
    filter: Entity<SearchInput>,
    _subscriptions: Vec<Subscription>,
    initialized: bool,
    active: bool,
    display: u64,
    epoch: u64,
    history: Vec<String>,
    history_index: usize,
    path: String,
    address_editing: bool,
    query: String,
    home: BrowserHome,
    entries: Vec<BrowserEntry>,
    rows: Vec<Row>,
    cursor: Option<usize>,
    columns: usize,
    list: ListState,
    scrollbar: ScrollbarState,
    loading: bool,
    error: Option<String>,
    feedback: Option<String>,
    opening: bool,
    next_work: u64,
    directory_tasks: Vec<(u64, Task<()>)>,
    pending_directory: Option<(u64, String)>,
    drive_tasks: Vec<(u64, String, Task<()>)>,
    drive_queue: VecDeque<(u64, BrowserDrive)>,
    action_task: Option<Task<()>>,
    home_task: Option<Task<()>>,
    home_loaded: bool,
    fixture: bool,
    embedded: Option<EmbeddedBrowser>,
    // Cursor positions index the filtered entries, independent of wrapping.
    order: Vec<usize>,
    visible: Vec<usize>,
    workspace: Workspace,
    preview: preview::FilePreview,
}

impl EventEmitter<FileBrowserEvent> for FileBrowserWindow {}

impl Drop for FileBrowserWindow {
    fn drop(&mut self) {
        // Retire execution rights before dropping task handles; OS calls can
        // outlive the entity but cannot borrow a replacement panel's lease.
        if let Some(lease) = self
            .embedded
            .as_ref()
            .and_then(|embedded| embedded.lease.as_ref())
        {
            lease.retire();
        }
    }
}

impl FileBrowserWindow {
    fn new(
        host: Arc<HostState>,
        tokens: DesignTokens,
        dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let address = cx.new(|cx| SearchInput::new(window, cx));
        let filter = cx.new(|cx| SearchInput::new(window, cx));
        let subscriptions =
            vec![
                cx.subscribe_in(
                    &filter,
                    window,
                    |this: &mut Self, _, event, window, cx| match event {
                        SearchEvent::Changed(query) => {
                            this.query.clone_from(query);
                            this.cursor = None;
                            this.reproject(cx);
                        }
                        SearchEvent::Submit => {
                            if this.cursor.is_some() {
                                this.open_cursor(window, cx);
                            } else if !this.visible.is_empty() {
                                this.cursor = Some(0);
                                this.reveal_cursor();
                                this.focus.focus(window);
                                cx.notify();
                            }
                        }
                        SearchEvent::Escape => {
                            this.clear_filter(window, cx);
                        }
                    },
                ),
                cx.subscribe_in(&address, window, |this: &mut Self, _, event, window, cx| {
                    match event {
                        SearchEvent::Submit => {
                            let path = this.address.read(cx).text().trim().to_string();
                            this.navigate(path, true, window, cx);
                        }
                        SearchEvent::Escape => {
                            this.address_editing = false;
                            this.focus.focus(window);
                            cx.notify();
                        }
                        SearchEvent::Changed(_) => {}
                    }
                }),
            ];
        let mut this = Self {
            host,
            tokens,
            dark,
            focus: cx.focus_handle(),
            address,
            filter,
            _subscriptions: subscriptions,
            initialized: false,
            active: false,
            display: 0,
            epoch: 0,
            history: vec![String::new()],
            history_index: 0,
            path: String::new(),
            address_editing: false,
            query: String::new(),
            home: BrowserHome {
                places: Vec::new(),
                drives: Vec::new(),
            },
            entries: Vec::new(),
            rows: Vec::new(),
            cursor: None,
            columns: 2,
            list: ListState::new(0, ListAlignment::Top, px(200.0)),
            scrollbar: ScrollbarState::default(),
            loading: false,
            error: None,
            feedback: None,
            opening: false,
            next_work: 0,
            directory_tasks: Vec::new(),
            pending_directory: None,
            drive_tasks: Vec::new(),
            drive_queue: VecDeque::new(),
            action_task: None,
            home_task: None,
            home_loaded: false,
            fixture: false,
            embedded: None,
            order: Vec::new(),
            visible: Vec::new(),
            workspace: Workspace::default(),
            preview: preview::FilePreview::default(),
        };
        this.configure_inputs(cx);
        this
    }

    pub fn new_embedded(
        host: Arc<HostState>,
        tokens: DesignTokens,
        dark: bool,
        parent_request: NativeSuperMenuPasteRequest,
        initial_path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let width = tokens.file_browser_proposal.width;
        let mut this = Self::new(host, tokens, dark, window, cx);
        this.embedded = Some(EmbeddedBrowser::new(width));
        if this.bind_embedded_lease(parent_request, cx) {
            this.navigate(initial_path.to_string(), true, window, cx);
            this.ensure_sidebar_home(false, cx);
        }
        this
    }

    /// Rebind a retained panel to the current menu presentation. Navigation and
    /// input drafts remain local to the panel; old OS reads keep their slots.
    pub fn resume_embedded(
        &mut self,
        parent_request: NativeSuperMenuPasteRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.bind_embedded_lease(parent_request, cx) {
            let reload = self.embedded.as_mut().is_some_and(|embedded| {
                let reload = embedded.reload_on_resume;
                embedded.reload_on_resume = false;
                reload
            });
            if reload {
                self.reload(cx);
            }
            self.ensure_sidebar_home(false, cx);
            self.queue_drive_details(cx);
            self.focus_embedded(window, cx);
            cx.notify();
        }
    }

    fn bind_embedded_lease(
        &mut self,
        parent_request: NativeSuperMenuPasteRequest,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(embedded) = self.embedded.as_mut() else {
            return false;
        };
        if let Some(old) = embedded.lease.take() {
            old.retire();
        }
        self.display = self.display.wrapping_add(1);
        self.epoch = self.epoch.wrapping_add(1);
        match self.host.file_browser_create_panel_lease(&parent_request) {
            Ok(lease) => {
                embedded.lease = Some(lease);
                self.active = true;
                true
            }
            Err(error) => {
                self.active = false;
                self.feedback = Some(error);
                cx.notify();
                false
            }
        }
    }

    pub fn suspend_embedded(&mut self, cx: &mut Context<Self>) {
        if self.embedded.is_none() {
            return;
        }
        self.suspend_content(cx);
    }

    pub fn set_embedded_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if !width.is_finite() || width <= 0.0 {
            return;
        }
        if let Some(embedded) = &mut self.embedded {
            if (embedded.width - width).abs() > 0.5 {
                embedded.width = width;
                cx.notify();
            }
        }
    }

    pub fn current_path(&self) -> &str {
        &self.path
    }

    /// Parent-owned chrome: whether a second panel fits, the footer verb for
    /// the accepted target, and the current folder's file-menu membership.
    pub fn set_embedded_chrome(
        &mut self,
        can_split: bool,
        split: bool,
        go_label: &str,
        in_file_menu: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(embedded) = &mut self.embedded {
            if embedded.can_split != can_split
                || embedded.split != split
                || embedded.go_label != go_label
                || embedded.in_file_menu != in_file_menu
            {
                embedded.can_split = can_split;
                embedded.split = split;
                embedded.go_label = go_label.to_string();
                embedded.in_file_menu = in_file_menu;
                cx.notify();
            }
        }
    }

    /// The selected folder, else the current folder: what the footer sends.
    fn go_target(&self) -> Option<String> {
        if self.loading || self.error.is_some() {
            return None;
        }
        if let Some(entry) = self.selected_entry().filter(|entry| entry.is_dir) {
            return Some(entry.path.clone());
        }
        (!self.path.is_empty()).then(|| self.path.clone())
    }

    fn open_filter(&mut self, text: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.workspace.popup = None;
        self.address_editing = false;
        if let Some(text) = text {
            let next = format!("{}{text}", self.query);
            self.filter
                .update(cx, |input, cx| input.set_text(next.clone(), window, cx));
            self.query = next;
            self.cursor = None;
            self.reproject(cx);
        }
        self.filter.read(cx).focus_handle().focus(window);
        cx.notify();
    }

    pub fn navigate_embedded(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.embedded.is_some() && self.current() {
            self.navigate(path.to_string(), true, window, cx);
        }
    }

    pub fn contains_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    pub fn focus_embedded(&self, window: &mut Window, cx: &App) {
        if !self.current() {
            return;
        }
        if self.address_editing || self.address.read(cx).is_composing() {
            self.address.read(cx).focus_handle().focus(window);
        } else if self.filter.read(cx).is_composing() {
            self.filter.read(cx).focus_handle().focus(window);
        } else {
            self.focus.focus(window);
        }
    }

    fn content_width(&self, window: &Window) -> f32 {
        self.embedded.as_ref().map_or_else(
            || f32::from(window.viewport_size().width),
            |embedded| embedded.width,
        )
    }

    pub fn show(
        existing: &mut Option<WindowHandle<Self>>,
        host: Arc<HostState>,
        tokens: DesignTokens,
        dark: bool,
        cx: &mut App,
    ) -> Result<(), String> {
        let state = host.file_browser_snapshot();
        if !state.visible {
            return Ok(());
        }
        let incoming = tokens.clone();
        let handle = if let Some(handle) = existing {
            *handle
        } else {
            let build_host = host.clone();
            let p = tokens.file_browser_proposal;
            let bounds = Bounds::centered(None, size(px(p.width), px(p.height)), cx);
            let handle = cx
                .open_window(
                    WindowOptions {
                        titlebar: None,
                        show: false,
                        focus: false,
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        window_min_size: Some(size(px(p.min_width), px(p.min_height))),
                        ..Default::default()
                    },
                    move |window, cx| {
                        window.set_window_title(tr("文件", "Files"));
                        let entity = cx.new(|cx| Self::new(build_host, tokens, dark, window, cx));
                        let weak = entity.downgrade();
                        window.on_window_should_close(cx, move |window, cx| {
                            let _ = weak.update(cx, |this, cx| this.dismiss(window, cx));
                            false
                        });
                        entity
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
                host.file_browser_set_hwnd(platform::hwnd(window)?.0 as isize);
                let current = host.file_browser_snapshot();
                this.display = current.generation;
                this.active = true;
                this.navigate(current.path, true, window, cx);
                this.ensure_sidebar_home(false, cx);
                let owner = host.clone();
                let generation = this.display;
                let _guard = platform::guard_condition(move || {
                    let state = owner.file_browser_snapshot();
                    state.visible && state.generation == generation
                });
                platform::set_no_activate(window, false)?;
                platform::show(window, true, true)?;
                this.focus.focus(window);
                Ok::<_, String>(())
            })
            .map_err(|error| error.to_string())??;
        Ok(())
    }

    pub fn hide(handle: WindowHandle<Self>, cx: &mut App) {
        let _ = handle.update(cx, |this, window, cx| this.suspend(window, cx));
    }

    pub fn maintain(handle: WindowHandle<Self>, host: &HostState, dark: bool, cx: &mut App) {
        let state = host.file_browser_snapshot();
        let _ = handle.update(cx, |this, window, cx| {
            if !state.visible || state.generation != this.display {
                if this.active {
                    this.suspend(window, cx);
                }
                return;
            }
            // File browsing intentionally survives focus changes.
            if this.dark != dark {
                this.set_design_tokens(this.tokens.clone(), dark, cx);
            }
            if let Some(error) = platform::take_error(window).ok().flatten() {
                this.feedback = Some(error);
                cx.notify();
            }
        });
    }

    pub fn initialize_native_window(
        &mut self,
        window: &Window,
        dimensions: Option<(f64, f64)>,
        no_activate: bool,
    ) -> Result<(), String> {
        if !self.initialized {
            let p = self.tokens.file_browser_proposal;
            let dimensions = dimensions.unwrap_or((f64::from(p.width), f64::from(p.height)));
            if !dimensions.0.is_finite()
                || !dimensions.1.is_finite()
                || dimensions.0 <= 0.0
                || dimensions.1 <= 0.0
            {
                return Err("Invalid file browser initial dimensions".into());
            }
            let _configuration = platform::guard_condition(|| true);
            platform::configure_host(window)?;
            platform::initialize_ceabox_geometry(window, dimensions)?;
            self.initialized = true;
        }
        platform::set_no_activate(window, no_activate)
    }

    pub fn set_design_tokens(&mut self, tokens: DesignTokens, dark: bool, cx: &mut Context<Self>) {
        self.tokens = tokens;
        self.dark = dark;
        self.configure_inputs(cx);
        cx.notify();
    }

    fn configure_inputs(&mut self, cx: &mut Context<Self>) {
        let t = self.tokens.theme(self.dark);
        let colors = InputColors {
            background: color(&t.search_background),
            foreground: color(&t.text),
            placeholder: color(&t.text_muted),
            border: gpui::transparent_black(),
            selection: color(&t.selected),
            caret: color(&t.accent),
        };
        for input in [&self.address, &self.filter] {
            input.update(cx, |input, cx| {
                input.set_colors(colors, cx);
                input.set_metrics(28.0, 12.0, 0.0, cx);
                input.set_double_click_clears(false);
            });
        }
        self.filter.update(cx, |input, cx| {
            input.set_placeholder(tr("筛选当前目录  (Ctrl+F)", "Filter folder  (Ctrl+F)"), cx)
        });
        self.address.update(cx, |input, cx| {
            input.set_placeholder(tr("输入文件夹路径", "Enter a folder path"), cx)
        });
    }

    fn current(&self) -> bool {
        if !self.active {
            return false;
        }
        if let Some(embedded) = &self.embedded {
            return embedded
                .lease
                .as_ref()
                .is_some_and(|lease| self.host.file_browser_panel_lease_is_current(lease));
        }
        if self.fixture {
            return true;
        }
        let state = self.host.file_browser_snapshot();
        state.visible && state.generation == self.display
    }

    fn suspend_content(&mut self, cx: &mut Context<Self>) {
        if let Some(embedded) = &mut self.embedded {
            embedded.reload_on_resume |= self.loading;
        }
        self.workspace.popup = None;
        self.preview = Default::default();
        self.active = false;
        self.epoch = self.epoch.wrapping_add(1);
        self.pending_directory = None;
        self.drive_queue.clear();
        self.loading = false;
        if self.embedded.is_none() {
            self.address_editing = false;
        }
        self.scrollbar.cancel();
        if let Some(embedded) = &mut self.embedded {
            if let Some(lease) = embedded.lease.take() {
                lease.retire();
            }
        }
        // Keep bounded worker handles until completion; dropping a future cannot
        // interrupt a synchronous OS read and must not enable another spawn.
        cx.notify();
    }

    fn suspend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.suspend_content(cx);
        let _ = platform::hide(window);
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.embedded.is_some() {
            cx.emit(FileBrowserEvent::Dismiss);
            return;
        }
        self.host.file_browser_hide();
        self.suspend(window, cx);
    }

    fn navigate(&mut self, path: String, push: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing(cx) {
            return;
        }
        let path = if path.trim().is_empty() || matches!(path.trim(), "主页" | "Home") {
            String::new()
        } else {
            match file_browser::browser_normalize_path(&path) {
                Ok(path) => path,
                Err(error) => {
                    self.feedback = Some(error);
                    cx.notify();
                    return;
                }
            }
        };
        if push && self.path != path {
            self.history.truncate(self.history_index + 1);
            self.history.push(path.clone());
            self.history_index = self.history.len() - 1;
        }
        self.path = path;
        self.address_editing = false;
        self.workspace.popup = None;
        self.query.clear();
        self.cursor = None;
        self.error = None;
        self.feedback = None;
        self.address.update(cx, |input, cx| {
            input.set_text(self.path.clone(), window, cx)
        });
        self.filter.update(cx, |input, cx| {
            input.set_text(String::new(), window, cx);
            input.set_placeholder(
                if self.path.is_empty() {
                    tr("筛选主页位置  (Ctrl+F)", "Filter places  (Ctrl+F)")
                } else {
                    tr("筛选当前目录  (Ctrl+F)", "Filter folder  (Ctrl+F)")
                },
                cx,
            );
        });
        self.focus.focus(window);
        self.reload(cx);
    }

    fn history_move(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing(cx) {
            return;
        }
        let next = if backwards {
            self.history_index.saturating_sub(1)
        } else {
            (self.history_index + 1).min(self.history.len().saturating_sub(1))
        };
        if next != self.history_index {
            self.history_index = next;
            self.navigate(self.history[next].clone(), false, window, cx);
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.preview = Default::default();
        self.epoch = self.epoch.wrapping_add(1);
        self.loading = true;
        self.entries.clear();
        self.order.clear();
        self.visible.clear();
        self.cursor = None;
        self.rows.clear();
        self.list.reset(0);
        self.error = None;
        self.drive_queue.clear();
        self.pending_directory = Some((self.epoch, self.path.clone()));
        if self.fixture {
            self.load_fixture(cx);
            return;
        }
        if self.path.is_empty() {
            self.pending_directory = None;
            self.loading = !self.home_loaded;
            self.reproject(cx);
            self.ensure_sidebar_home(true, cx);
            return;
        }
        self.queue_drive_details(cx);
        self.pump_directory(cx);
        cx.notify();
    }

    fn ensure_sidebar_home(&mut self, refresh: bool, cx: &mut Context<Self>) {
        if self.fixture || (!refresh && self.home_loaded) || self.home_task.is_some() {
            return;
        }
        self.home_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { file_browser::browser_home() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.home_task = None;
                // Home is shared location metadata, independent of a selected
                // directory. Cache it while hidden, but never revive a window
                // or replace directory rows. It owns a dedicated bounded slot
                // so two unavailable network folders cannot block Home.
                match result {
                    Ok(home) => {
                        if !this.home_loaded || (this.current() && this.path.is_empty()) {
                            this.home = home;
                            this.home_loaded = true;
                            if this.current() {
                                this.queue_drive_details(cx);
                                if this.path.is_empty() {
                                    this.loading = false;
                                    this.error = None;
                                    this.reproject_preserving(cx);
                                } else {
                                    cx.notify();
                                }
                            }
                        }
                    }
                    Err(error) => {
                        if this.current() && this.path.is_empty() && !this.home_loaded {
                            this.loading = false;
                            this.error = Some(error);
                            this.reproject(cx);
                        }
                    }
                }
            });
        }));
    }

    fn pump_directory(&mut self, cx: &mut Context<Self>) {
        if !self.current() || self.directory_tasks.len() >= DIRECTORY_WORKERS {
            return;
        }
        let Some((epoch, path)) = self.pending_directory.take() else {
            return;
        };
        self.next_work = self.next_work.wrapping_add(1);
        let id = self.next_work;
        let display = self.display;
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let _permit =
                        BrowserIoPermit::try_acquire(&DIRECTORY_IO, GLOBAL_DIRECTORY_WORKERS)
                            .ok_or_else(|| {
                                tr(
                                    "其他目录仍在读取，请稍后重试。",
                                    "Other folders are still being read. Retry shortly.",
                                )
                                .to_string()
                            })?;
                    file_browser::browser_read_directory(&path)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.directory_tasks.retain(|(work, _)| *work != id);
                if this.current() && this.epoch == epoch && this.display == display {
                    this.loading = false;
                    match result {
                        Ok(directory) => {
                            this.path = directory.path;
                            this.entries = directory.entries;
                            this.order = this.workspace.sort.order(&this.entries);
                        }
                        Err(error) => this.error = Some(error),
                    }
                    this.reproject(cx);
                }
                this.pump_directory(cx);
                cx.notify();
            });
        });
        self.directory_tasks.push((id, task));
    }

    fn queue_drive_details(&mut self, cx: &mut Context<Self>) {
        if self.fixture || !self.home_loaded {
            return;
        }
        self.drive_queue = self
            .home
            .drives
            .iter()
            .filter(|drive| drive.kind == "fixed" && drive.capacity.is_none())
            .cloned()
            .map(|drive| (self.epoch, drive))
            .collect();
        self.pump_drives(cx);
    }

    fn pump_drives(&mut self, cx: &mut Context<Self>) {
        if !self.current() {
            return;
        }
        let in_flight = self
            .drive_tasks
            .iter()
            .map(|(_, path, _)| path.clone())
            .collect::<HashSet<_>>();
        let mut available = DRIVE_WORKERS.saturating_sub(self.drive_tasks.len());
        let mut delayed = VecDeque::new();
        while let Some((epoch, drive)) = self.drive_queue.pop_front() {
            if epoch != self.epoch {
                continue;
            }
            if available == 0 || in_flight.contains(&drive.path) {
                delayed.push_back((epoch, drive));
                continue;
            }
            available -= 1;
            self.next_work = self.next_work.wrapping_add(1);
            let id = self.next_work;
            let path = drive.path.clone();
            let display = self.display;
            let task = cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let _permit = BrowserIoPermit::try_acquire(&DRIVE_IO, GLOBAL_DRIVE_WORKERS)
                            .ok_or_else(|| {
                                tr(
                                    "其他磁盘仍在读取，请稍后重试。",
                                    "Other drives are still being read. Retry shortly.",
                                )
                                .to_string()
                            })?;
                        file_browser::browser_drive_details(&drive)
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.drive_tasks.retain(|(work, _, _)| *work != id);
                    if this.current() && this.display == display && this.epoch == epoch {
                        if let Ok(drive) = result {
                            if let Some(current) = this
                                .home
                                .drives
                                .iter_mut()
                                .find(|item| item.path == drive.path)
                            {
                                *current = drive;
                            }
                        }
                        if this.path.is_empty() {
                            this.reproject_preserving(cx);
                        } else {
                            // Volume metadata belongs to the sidebar. Never
                            // reset a directory's scroll position or selection.
                            cx.notify();
                        }
                    }
                    this.pump_drives(cx);
                });
            });
            self.drive_tasks.push((id, path, task));
        }
        self.drive_queue = delayed;
    }

    fn reproject(&mut self, cx: &mut Context<Self>) {
        let query = self.query.trim().to_lowercase();
        self.rows.clear();
        self.visible.clear();
        if !self.loading && self.error.is_none() {
            if self.path.is_empty() {
                let places = self
                    .home
                    .places
                    .iter()
                    .filter(|item| item.name.to_lowercase().contains(&query))
                    .cloned()
                    .collect::<Vec<_>>();
                let drives = self
                    .home
                    .drives
                    .iter()
                    .filter(|item| item.name.to_lowercase().contains(&query))
                    .cloned()
                    .collect::<Vec<_>>();
                if !places.is_empty() {
                    self.rows
                        .push(Row::Label(tr("常用位置", "Places"), places.len()));
                    self.rows
                        .extend(places.chunks(2).map(|items| Row::Places(items.to_vec())));
                }
                if !drives.is_empty() {
                    self.rows
                        .push(Row::Label(tr("设备和驱动器", "Drives"), drives.len()));
                    self.rows.extend(
                        drives
                            .chunks(self.columns)
                            .map(|items| Row::Drives(items.to_vec())),
                    );
                }
            } else {
                self.visible
                    .extend(self.order.iter().copied().filter(|&index| {
                        query.is_empty() || self.entries[index].name.to_lowercase().contains(&query)
                    }));
                self.wrap_entries();
            }
        }
        self.list.reset(self.rows.len());
        self.cursor = self.cursor.filter(|index| *index < self.visible.len());
        cx.notify();
    }

    fn wrap_entries(&mut self) {
        self.rows.clear();
        let len = self.visible.len();
        self.rows.extend(
            (0..len)
                .step_by(self.columns)
                .map(|i| Row::Entries(i..(i + self.columns).min(len))),
        );
    }

    fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter
            .update(cx, |input, cx| input.set_text(String::new(), window, cx));
        self.query.clear();
        self.cursor = None;
        self.reproject(cx);
        self.focus.focus(window);
    }

    fn selected_entry(&self) -> Option<&BrowserEntry> {
        self.entries.get(*self.visible.get(self.cursor?)?)
    }

    fn reveal_cursor(&self) {
        if let Some(position) = self.cursor {
            self.list.scroll_to_reveal_item(position / self.columns);
        }
    }

    fn change_sort(&mut self, field: Field, cx: &mut Context<Self>) {
        self.workspace.popup = None;
        let selected = self.cursor.and_then(|pos| self.visible.get(pos).copied());
        self.workspace.sort.change(field);
        self.order = self.workspace.sort.order(&self.entries);
        self.reproject(cx);
        self.cursor = selected.and_then(|entry| self.visible.iter().position(|&i| i == entry));
        self.reveal_cursor();
    }

    fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.workspace.view = view;
        self.workspace.popup = None;
        self.list.reset(self.rows.len());
        self.reveal_cursor();
        cx.notify();
    }

    fn reproject_preserving(&mut self, cx: &mut Context<Self>) {
        let mut top = self.list.logical_scroll_top();
        self.reproject(cx);
        top.item_ix = top.item_ix.min(self.rows.len().saturating_sub(1));
        self.list.scroll_to(top);
    }

    fn edit_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing(cx) {
            return;
        }
        self.workspace.popup = None;
        self.address_editing = true;
        self.address.update(cx, |input, cx| {
            input.set_text(self.path.clone(), window, cx);
            input.select_all_text(cx);
        });
        self.address.read(cx).focus_handle().focus(window);
        cx.notify();
    }

    pub fn is_composing(&self, cx: &App) -> bool {
        self.address.read(cx).is_composing() || self.filter.read(cx).is_composing()
    }

    fn open_cursor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(entry) = self.selected_entry().cloned() {
            self.open_entry(entry, window, cx);
        }
    }

    fn open_entry(&mut self, entry: BrowserEntry, window: &mut Window, cx: &mut Context<Self>) {
        if !self.current() || self.loading || self.is_composing(cx) {
            return;
        }
        if entry.is_dir {
            self.navigate(entry.path, true, window, cx);
            return;
        }
        if self.opening {
            return;
        }
        if self.fixture {
            self.feedback = Some(format!(
                "{} {}",
                tr(
                    "演示：使用默认应用打开",
                    "Demo: open with default application"
                ),
                entry.name
            ));
            cx.notify();
            return;
        }
        let captured = if let Some(embedded) = &self.embedded {
            embedded
                .lease
                .as_ref()
                .ok_or_else(|| tr("文件面板已关闭。", "The file panel is closed.").to_string())
                .and_then(|lease| self.host.file_browser_capture_panel_open(lease))
        } else {
            self.host.file_browser_capture_open()
        };
        let ticket = match captured {
            Ok(ticket) => ticket,
            Err(error) => {
                self.feedback = Some(error);
                cx.notify();
                return;
            }
        };
        let host = self.host.clone();
        let epoch = self.epoch;
        let display = self.display;
        self.opening = true;
        self.action_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { host.file_browser_open_file(&entry.path, &ticket) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.opening = false;
                if this.current() && this.epoch == epoch && this.display == display {
                    if let Err(error) = result {
                        this.feedback = Some(error);
                    }
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.current() || self.is_composing(cx) {
            return;
        }
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if self.embedded.is_some()
            && modifiers.control
            && modifiers.number_of_modifiers() == 1
            && key == "w"
        {
            if !event.is_held {
                cx.emit(FileBrowserEvent::Close);
            }
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if self.preview.expanded {
            if matches!(key, "escape" | "space" | "enter") {
                self.preview.expanded = false;
                cx.notify();
            }
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        let text_focused = self.address.read(cx).focus_handle().is_focused(window)
            || self.filter.read(cx).focus_handle().is_focused(window);
        let typed = event.keystroke.key_char.as_deref().filter(|text| {
            let mut chars = text.chars();
            chars
                .next()
                .is_some_and(|ch| !ch.is_whitespace() && !ch.is_control())
                && chars.next().is_none()
        });
        if modifiers.control && !modifiers.alt && !modifiers.shift && key == "l" {
            self.edit_address(window, cx);
        } else if modifiers.control && !modifiers.alt && !modifiers.shift && key == "f" {
            self.open_filter(None, window, cx);
        } else if modifiers.control
            && modifiers.shift
            && !modifiers.alt
            && !text_focused
            && matches!(key, "2" | "5" | "6")
            && !self.path.is_empty()
        {
            self.set_view(
                match key {
                    "2" => View::Grid,
                    "5" => View::List,
                    _ => View::Details,
                },
                cx,
            );
        } else if !text_focused
            && !modifiers.control
            && !modifiers.alt
            && !modifiers.platform
            && typed.is_some()
        {
            // Composition stays inside the filter input.
            self.open_filter(typed.map(str::to_string), window, cx);
        } else if modifiers.alt
            && !modifiers.control
            && !modifiers.shift
            && matches!(key, "left" | "right" | "up")
        {
            if key == "left" {
                self.history_move(true, window, cx);
            } else if key == "right" {
                self.history_move(false, window, cx);
            } else if !self.path.is_empty() {
                self.navigate(parent_path(&self.path), true, window, cx);
            }
        } else if modifiers.number_of_modifiers() == 0 {
            if matches!(key, "escape" | "tab") && self.workspace.popup.is_some() {
                self.workspace.popup = None;
                cx.notify();
            } else if key == "escape"
                && self.embedded.is_some()
                && (!text_focused || (!self.address_editing && self.query.is_empty()))
            {
                // A persistent preview/filter is part of the browser, not
                // another modal layer requiring an extra Escape.
                self.dismiss(window, cx);
            } else if key == "escape" && !text_focused && !self.query.is_empty() {
                self.clear_filter(window, cx);
            } else if !text_focused
                && (key == "space" || (key == "escape" && self.workspace.info))
                && !self.path.is_empty()
            {
                self.workspace.info = !self.workspace.info;
                cx.notify();
            } else if key == "escape" && !text_focused {
                self.dismiss(window, cx);
            } else if key == "backspace" && !text_focused && !self.path.is_empty() {
                self.navigate(parent_path(&self.path), true, window, cx);
            } else if key == "f5" {
                self.reload(cx);
            } else if (!text_focused || self.filter.read(cx).focus_handle().is_focused(window))
                && (matches!(key, "up" | "down")
                    || (!text_focused
                        && (matches!(key, "home" | "end")
                            || (self.workspace.view == View::Grid
                                && matches!(key, "left" | "right")))))
                && !self.visible.is_empty()
            {
                self.cursor = next_cursor(self.cursor, self.visible.len(), self.columns, key);
                self.reveal_cursor();
                cx.notify();
            } else if key == "enter" && !text_focused {
                self.open_cursor(window, cx);
            } else {
                return;
            }
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn icon(&self, name: &str, size: f32) -> crate::crisp_svg::CrispSvg {
        svg()
            .path(self.tokens.icons.get(name).cloned().unwrap_or_default())
            .size(px(size))
            .flex_none()
            .text_color(color(&self.tokens.theme(self.dark).text_secondary))
    }

    fn icon_button(
        &self,
        id: impl Into<SharedString>,
        icon: &str,
        enabled: bool,
    ) -> Stateful<gpui::Div> {
        let t = self.tokens.theme(self.dark);
        div()
            .id(id.into())
            .w(px(28.0))
            .h(px(30.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.0))
            .text_color(color(&t.text_secondary).opacity(if enabled { 1.0 } else { 0.28 }))
            .when(enabled, |element| {
                element
                    .cursor_pointer()
                    .hover(|style| style.bg(color(&t.hover)))
            })
            .child(
                self.icon(icon, 16.0)
                    .text_color(color(&t.text_secondary).opacity(if enabled { 1.0 } else { 0.28 })),
            )
    }

    fn button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
    ) -> Stateful<gpui::Div> {
        let t = self.tokens.theme(self.dark);
        div()
            .id(id.into())
            .min_h(px(29.0))
            .px(px(11.0))
            .py(px(4.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .rounded(px(5.0))
            .border_1()
            .border_color(color(&t.border))
            .text_size(px(11.0))
            .text_color(color(&t.text_secondary))
            .cursor_pointer()
            .hover(|style| style.bg(color(&t.hover)))
            .child(label.into())
    }

    fn drive_icon(&self, drive: &BrowserDrive, small: bool) -> gpui::Div {
        let t = self.tokens.theme(self.dark);
        let size = if small { 18.0 } else { 43.0 };
        if drive.kind == "network" {
            return div()
                .w(px(size))
                .h(px(size))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(self.icon("cloud", size).text_color(color(&t.accent)));
        }
        let body = div()
            .relative()
            .w(px(size))
            .h(px(size * 0.78))
            .flex_none()
            .border_1()
            .border_color(color(&t.text_muted).opacity(0.7))
            .rounded(px(if small { 2.0 } else { 4.0 }))
            .bg(color(&t.secondary))
            .child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .right(px(0.0))
                    .bottom(px(0.0))
                    .h(px(size * 0.27))
                    .border_t_1()
                    .border_color(color(&t.text_muted).opacity(0.55))
                    .bg(color(&t.surface))
                    .rounded_b(px(3.0))
                    .child(
                        div()
                            .absolute()
                            .right(px(size * 0.12))
                            .top(px(size * 0.09))
                            .size(px(if small { 2.0 } else { 3.0 }))
                            .rounded_full()
                            .bg(color(&t.accent)),
                    ),
            );
        let body = body.when(drive.system && !small, |element| {
            element.child(
                div()
                    .absolute()
                    .top(px(6.0))
                    .left(px(14.0))
                    .size(px(13.0))
                    .flex()
                    .flex_wrap()
                    .gap(px(1.0))
                    .children((0..4).map(|_| div().size(px(5.0)).bg(color(&t.accent)))),
            )
        });
        div()
            .w(px(size))
            .h(px(size))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(body)
    }

    fn item_count(&self) -> usize {
        if !self.path.is_empty() {
            return self.visible.len();
        }
        self.rows
            .iter()
            .map(|row| match row {
                Row::Places(items) => items.len(),
                Row::Drives(items) => items.len(),
                _ => 0,
            })
            .sum()
    }

    pub fn diagnostics(&self, cx: &App) -> Value {
        json!({"active":self.active,"path":self.path,"loading":self.loading,"error":self.error,"feedback":self.feedback,"display":self.display,"epoch":self.epoch,"historyIndex":self.history_index,"history":self.history,"rows":self.rows.len(),"scrollItem":self.list.logical_scroll_top().item_ix,"scrollOffset":f32::from(self.list.logical_scroll_top().offset_in_item),"items":self.item_count(),"selected":self.cursor,"selectedPath":self.selected_entry().map(|entry| &entry.path),"view":format!("{:?}",self.workspace.view),"columns":self.columns,"sort":format!("{:?}",self.workspace.sort.field),"descending":self.workspace.sort.descending,"info":self.workspace.info,"previewLabel":self.preview_label(),"previewExpanded":self.preview.expanded,"query":self.query,"addressEditing":self.address_editing,"directoryWorkers":self.directory_tasks.len(),"driveWorkers":self.drive_tasks.len(),"opening":self.opening,"fixture":self.fixture,"embedded":self.embedded.is_some(),"embeddedWidth":self.embedded.as_ref().map(|embedded|embedded.width),"panelLeaseCurrent":self.embedded.as_ref().and_then(|embedded|embedded.lease.as_ref()).is_some_and(|lease|self.host.file_browser_panel_lease_is_current(lease)),"address":self.address.read(cx).diagnostics(),"filter":self.filter.read(cx).diagnostics()})
    }

    #[cfg(debug_assertions)]
    pub fn new_fixture(
        host: Arc<HostState>,
        tokens: DesignTokens,
        dark: bool,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        assert!(
            cliphost_core::clipboard::is_headless(),
            "File browser visual fixtures require headless effects"
        );
        let mut this = Self::new(host, tokens, dark, window, cx);
        this.fixture = true;
        this.active = true;
        this.navigate(path.into(), true, window, cx);
        this
    }

    /// The shared synthetic content inside a real menu-owned panel. No home,
    /// drive or directory worker is created, and file opens remain feedback.
    #[cfg(debug_assertions)]
    pub fn new_embedded_fixture(
        host: Arc<HostState>,
        tokens: DesignTokens,
        dark: bool,
        parent_request: NativeSuperMenuPasteRequest,
        initial_path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let width = tokens.file_browser_proposal.width;
        let mut this = Self::new_fixture(host, tokens, dark, initial_path, window, cx);
        this.embedded = Some(EmbeddedBrowser::new(width));
        this.bind_embedded_lease(parent_request, cx);
        this
    }

    fn load_fixture(&mut self, cx: &mut Context<Self>) {
        #[derive(serde::Deserialize)]
        struct Fixture {
            home: BrowserHome,
            directories: std::collections::HashMap<String, Vec<BrowserEntry>>,
            errors: std::collections::HashMap<String, String>,
        }
        let fixture: Fixture = serde_json::from_str(include_str!(
            "../../../../ui-design/file-browser.fixture.json"
        ))
        .expect("valid shared file browser fixture");
        self.loading = false;
        self.home = fixture.home;
        self.home_loaded = true;
        self.error = fixture.errors.get(&self.path).cloned();
        self.entries = fixture
            .directories
            .get(&self.path)
            .cloned()
            .unwrap_or_default();
        if !self.path.is_empty()
            && self.error.is_none()
            && !fixture.directories.contains_key(&self.path)
        {
            self.error = Some(
                tr(
                    "这个路径不在演示目录中。",
                    "This path is not part of the design fixture.",
                )
                .into(),
            );
        }
        self.pending_directory = None;
        // Mirror the name ordering supplied by browser_read_directory.
        self.entries.sort_by_cached_key(|entry| {
            (!entry.is_dir, entry.name.to_lowercase(), entry.name.clone())
        });
        self.order = self.workspace.sort.order(&self.entries);
        self.reproject(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_browser_global_io_slot_stays_claimed_until_blocking_worker_exits() {
        static TEST_IO: AtomicUsize = AtomicUsize::new(0);
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let _permit = BrowserIoPermit::try_acquire(&TEST_IO, 1).unwrap();
            started_tx.send(()).unwrap();
            release_rx
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap();
        });
        started_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        // A replacement panel cannot start another actual OS read while its
        // predecessor's detached/blocking operation still owns this slot.
        assert!(BrowserIoPermit::try_acquire(&TEST_IO, 1).is_none());
        release_tx.send(()).unwrap();
        worker.join().unwrap();
        assert!(BrowserIoPermit::try_acquire(&TEST_IO, 1).is_some());
        assert_eq!(TEST_IO.load(Ordering::Acquire), 0);
    }

    #[test]
    fn file_browser_up_respects_drive_and_unc_roots() {
        assert_eq!(parent_path(r"C:\Users\demo\文档"), r"C:\Users\demo");
        assert_eq!(parent_path(r"C:\Users"), "C:\\");
        assert_eq!(parent_path("C:\\"), "");
        assert_eq!(parent_path(r"\\server\share\资料"), r"\\server\share");
        assert_eq!(parent_path(r"\\server\share"), "");
        assert_eq!(parent_path(""), "");
    }

    #[test]
    fn file_browser_capacity_handles_zero_and_large_units() {
        assert_eq!(display_size(0), "0 B");
        assert_eq!(display_size(199 * 1024_u64.pow(3)), "199 GB");
        assert_eq!(display_size((1.81 * 1024_f64.powi(4)) as u64), "1.81 TB");
        assert_eq!(path_title("C:\\"), "C:");
        assert_eq!(path_title(r"D:\项目\设计资料"), "设计资料");
    }
}
