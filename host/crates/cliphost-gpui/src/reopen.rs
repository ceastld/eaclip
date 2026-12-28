//! GPUI Reopen. The quick window and the Explorer management page share the
//! authoritative core snapshot. UI selections always carry record revisions.

use std::{collections::HashSet, rc::Rc, sync::Arc};

use chrono::{DateTime, Local};
use cliphost_core::{
    extra_settings::{
        DEFAULT_REOPEN_HISTORY_LIMIT, DEFAULT_REOPEN_MENU_LIMIT,
        MAX_REOPEN_HISTORY_LIMIT, MAX_REOPEN_MENU_LIMIT,
    },
    host::HostState,
    i18n::tr,
};
use gpui::{
    div, list, prelude::*, px, size, AnyElement, App, Bounds, Context, Entity,
    FocusHandle, KeyDownEvent, ListAlignment, ListState, MouseButton, SharedString,
    Stateful, Subscription, Task, Window, WindowBounds, WindowHandle, WindowOptions,
};
use serde_json::{json, Value};

#[path = "reopen_view.rs"]
mod view;

use crate::{
    crisp_svg::svg,
    input::{InputColors, SearchEvent, SearchInput},
    platform,
    preview::{DesignTokens, ThemeTokens},
    scrollbar::{ScrollbarState, ScrollbarStyle, ScrollbarTarget},
    view::color,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab { History, Exclusions }

const CONTEXT_ACTIONS: [(&str, &str, (&str, &str)); 5] = [
    ("reopen-context-open", "folder-open", ("打开文件夹", "Open folder")),
    ("reopen-context-copy", "copy", ("复制路径", "Copy path")),
    ("reopen-context-add", "plus", ("添加到文件菜单", "Add to File menu")),
    ("reopen-context-exclude", "filter", ("不再记录此文件夹…", "Exclude this folder…")),
    ("reopen-context-remove", "delete", ("从历史记录中移除", "Remove from history")),
];

#[derive(Clone)]
enum Row {
    Label(&'static str),
    History(Value),
    Opened(Value),
    Exclusion(Value),
}

#[derive(Clone)]
enum Confirm {
    Clear { entries: Vec<Value> },
    Exclude { path: String, entries: Vec<Value>, children: bool, remove: bool },
}

fn path_of(value: &Value) -> &str { value["path"].as_str().unwrap_or("") }

fn path_key(path: &str) -> String {
    path.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

fn is_shell(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    path.starts_with("shell:") || path.starts_with("::{")
}

fn matches_path(path: &str, rule: &str, children: bool) -> bool {
    let path = path_key(path);
    let rule = path_key(rule);
    path == rule || (children && !is_shell(&rule) && path.starts_with(&(rule + "\\")))
}

fn title(value: &Value) -> String {
    if let Some(title) = value["title"].as_str().filter(|title| !title.is_empty()) {
        return title.into();
    }
    let path = path_of(value).trim_end_matches(['\\', '/']);
    path.rsplit(['\\', '/']).next().filter(|name| !name.is_empty()).unwrap_or(path).into()
}

fn folder_filter(query: &str) -> impl Fn(&Value) -> bool {
    let query = query.trim().to_lowercase().replace('/', "\\");
    move |value| query.is_empty() || path_of(value).to_lowercase().replace('/', "\\").contains(&query)
        || title(value).to_lowercase().contains(&query)
}

fn history_rows(entries: Vec<Value>, query: &str, oldest_first: bool) -> Vec<Row> {
    // The core returns the newest entry first. Only change presentation order.
    let mut rows = entries.into_iter().filter(folder_filter(query))
        .map(Row::History).collect::<Vec<_>>();
    if oldest_first { rows.reverse(); }
    rows
}

fn entry_key(value: &Value) -> String {
    format!("{}\n{}", path_of(value), value["recordedAt"].as_i64().unwrap_or(0))
}

fn record_time(value: &Value) -> String {
    value["recordedAt"].as_i64()
        .filter(|timestamp| *timestamp > 0)
        .and_then(DateTime::from_timestamp_millis)
        .map(|time| time.with_timezone(&Local).format("%m-%d %H:%M").to_string())
        .unwrap_or_else(|| tr("时间未知", "Unknown time").into())
}

/// This entity is also embedded in SettingsWindow. Loading and mutations run on
/// background workers; a page/show epoch retires their presentation rights.
pub struct ReopenWindow {
    host: Arc<HostState>,
    tokens: DesignTokens,
    dark: bool,
    quick: bool,
    active: bool,
    leave_locked: bool,
    had_activation: bool,
    initialized: bool,
    display: u64,
    target_hwnd: i64,
    focus: FocusHandle,
    search: Entity<SearchInput>,
    limit_input: Entity<SearchInput>,
    menu_input: Entity<SearchInput>,
    _subscriptions: Vec<Subscription>,
    query: String,
    tab: Tab,
    snapshot: Value,
    projection: Vec<Row>,
    selected: HashSet<String>,
    cursor: Option<usize>,
    list: ListState,
    scrollbar: ScrollbarState,
    settings_open: bool,
    oldest_first: bool,
    context_anchor: Option<gpui::Point<gpui::Pixels>>,
    context: Option<Value>,
    confirm: Option<Confirm>,
    dialog_selection: usize,
    context_selection: usize,
    undo: Option<Value>,
    feedback: Option<String>,
    error: Option<String>,
    failed_request: Option<Value>,
    epoch: u64,
    loading: bool,
    refresh_pending: bool,
    busy: bool,
    queued_settings: Option<Value>,
    load: Option<Task<()>>,
    mutation: Option<Task<()>>,
    close_waiters: Vec<tokio::sync::oneshot::Sender<Result<(), String>>>,
}

impl ReopenWindow {
    pub fn new_manager(host: Arc<HostState>, tokens: DesignTokens, dark: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new(host, tokens, dark, false, window, cx)
    }

    fn new(host: Arc<HostState>, tokens: DesignTokens, dark: bool, quick: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| SearchInput::new(window, cx));
        let limit_input = cx.new(|cx| SearchInput::new(window, cx));
        let menu_input = cx.new(|cx| SearchInput::new(window, cx));
        let mut subscriptions = vec![cx.subscribe_in(&search, window, |this: &mut Self, _, event, window, cx| match event {
            SearchEvent::Changed(query) => {
                this.query.clone_from(query);
                this.selected.clear();
                this.context = None;
                this.reproject(false, cx);
            }
            SearchEvent::Submit => this.open_cursor(window, cx),
            SearchEvent::Escape => this.escape(window, cx),
        })];
        for input in [&limit_input, &menu_input] {
            subscriptions.push(cx.subscribe_in(input, window, |this: &mut Self, _, event, window, cx| {
                if matches!(event, SearchEvent::Submit) { this.commit_limit(window, cx); }
            }));
            let focus = input.read(cx).focus_handle();
            subscriptions.push(cx.on_blur(&focus, window, |this: &mut Self, window, cx| this.commit_limit(window, cx)));
        }
        let mut this = Self {
            host, tokens, dark, quick, active: true, leave_locked: false,
            had_activation: false, initialized: false, display: 0, target_hwnd: 0,
            focus: cx.focus_handle(), search, limit_input, menu_input,
            _subscriptions: subscriptions, query: String::new(), tab: Tab::History,
            snapshot: json!({"entries":[],"opened":[],"exclusions":[],"recording":true,"historyLimit":DEFAULT_REOPEN_HISTORY_LIMIT,"menuLimit":DEFAULT_REOPEN_MENU_LIMIT,"showMenu":false}),
            projection: Vec::new(), selected: HashSet::new(), cursor: None,
            list: ListState::new(0, ListAlignment::Top, px(100.0)), scrollbar: ScrollbarState::default(),
            settings_open: false, oldest_first: false, context_anchor: None, context: None, confirm: None, dialog_selection: 0, context_selection: 0, undo: None,
            feedback: None, error: None, failed_request: None,
            epoch: 0, loading: false, refresh_pending: false, busy: false, queued_settings: None, load: None, mutation: None, close_waiters: Vec::new(),
        };
        this.configure_inputs(cx);
        this.reload(cx);
        this
    }

    pub fn show(existing: &mut Option<WindowHandle<Self>>, host: Arc<HostState>, tokens: DesignTokens, dark: bool, cx: &mut App) -> Result<(), String> {
        let state = host.reopen_native_snapshot();
        if state["visible"].as_bool() != Some(true) { return Ok(()); }
        let target = state["targetHwnd"].as_i64().unwrap_or(0);
        let handle = if let Some(handle) = existing { *handle } else {
            let build_host = host.clone();
            let incoming = tokens.clone();
            let bounds = Bounds::centered(None, size(px(420.0), px(560.0)), cx);
            let handle = cx.open_window(WindowOptions {
                titlebar: None, show: false, focus: false,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(320.0), px(380.0))),
                ..Default::default()
            }, move |window, cx| {
                window.set_window_title(tr("重开", "Reopen"));
                let entity = cx.new(|cx| Self::new(build_host, incoming, dark, true, window, cx));
                let weak = entity.downgrade();
                window.on_window_should_close(cx, move |window, cx| {
                    let _ = weak.update(cx, |this, cx| this.dismiss(window, cx));
                    false
                });
                entity
            }).map_err(|error| error.to_string())?;
            *existing = Some(handle);
            handle
        };
        handle.update(cx, |this, window, cx| {
            for waiter in std::mem::take(&mut this.close_waiters) {
                let _ = waiter.send(Err(tr("新的重开显示已取消旧的关闭请求", "A new Reopen display cancelled the previous close request").into()));
            }
            // Every Show owns fresh presentation rights even when a previously
            // accepted database write or external action is still finishing.
            this.epoch = this.epoch.wrapping_add(1);
            this.load = None;
            this.loading = false;
            this.set_design_tokens(tokens, dark, cx);
            this.initialize_native_window(window, None, false)?;
            #[cfg(windows)]
            host.reopen_set_hwnd(platform::hwnd(window)?.0 as isize);
            let generation = host.reopen_native_snapshot()["generation"].as_u64().unwrap_or(0);
            this.display = generation;
            this.target_hwnd = target;
            this.active = true;
            this.leave_locked = false;
            this.had_activation = false;
            this.confirm = None;
            this.context = None;
            let owner = host.clone();
            let _show = platform::guard_condition(move || {
                let state = owner.reopen_native_snapshot();
                state["visible"].as_bool() == Some(true) && state["generation"].as_u64() == Some(generation)
            });
            platform::set_no_activate(window, false)?;
            platform::show(window, true, true)?;
            this.search.read(cx).focus_handle().focus(window);
            this.reload(cx);
            Ok::<_, String>(())
        }).map_err(|error| error.to_string())??;
        Ok(())
    }

    pub fn hide(handle: WindowHandle<Self>, cx: &mut App) {
        let _ = handle.update(cx, |this, window, cx| this.suspend(window, cx));
    }

    pub fn initialize_native_window(&mut self, window: &Window, dimensions: Option<(f64, f64)>, no_activate: bool) -> Result<(), String> {
        if !self.initialized {
            let dimensions = dimensions.unwrap_or((420.0, 560.0));
            if !dimensions.0.is_finite() || !dimensions.1.is_finite() || dimensions.0 <= 0.0 || dimensions.1 <= 0.0 {
                return Err("Invalid Reopen initial client size".into());
            }
            let _configuration = platform::guard_condition(|| true);
            platform::configure_host(window)?;
            platform::initialize_ceabox_geometry(window, dimensions)?;
            self.initialized = true;
        }
        platform::set_no_activate(window, no_activate)
    }

    /// Explicit isolated visual entry only; the caller creates a fresh .tmp
    /// core and keeps process-wide headless mode enabled until process exit.
    #[cfg(debug_assertions)]
    pub fn new_fixture(host: Arc<HostState>, tokens: DesignTokens, dark: bool, quick: bool, query: &str, settings_open: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        assert!(cliphost_core::clipboard::is_headless(), "Reopen visual fixtures require headless core effects");
        if quick { host.reopen_show(); }
        let mut this = Self::new(host.clone(), tokens, dark, quick, window, cx);
        if quick {
            #[cfg(windows)]
            host.reopen_set_hwnd(platform::hwnd(window).map(|hwnd| hwnd.0 as isize).unwrap_or(0));
            this.display = host.reopen_native_snapshot()["generation"].as_u64().unwrap_or(0);
        }
        this.settings_open = settings_open && !quick;
        this.search.update(cx, |input, cx| input.set_text(query.to_string(), window, cx));
        this.load_limit_fields(window, cx);
        this.query = query.into();
        this.reload(cx);
        this
    }

    pub fn save_and_close(handle: WindowHandle<Self>, cx: &mut App) -> crate::settings::SettingsCloseResult {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let mut sender = Some(sender);
        let result = handle.update(cx, |this, window, cx| {
            this.leave_locked = true;
            if this.busy { this.close_waiters.push(sender.take().unwrap()); }
            else if let Some(error) = this.persistence_error() {
                this.leave_locked = false;
                let _ = sender.take().unwrap().send(Err(error));
            } else {
                this.dismiss(window, cx);
                let _ = sender.take().unwrap().send(Ok(()));
            }
        });
        if result.is_err() { if let Some(sender) = sender { let _ = sender.send(Ok(())); } }
        receiver
    }

    fn settle_close_waiters(&mut self, result: Result<(), String>) {
        if self.close_waiters.is_empty() { return; }
        if result.is_ok() { self.host.reopen_hide(); }
        else { self.leave_locked = false; }
        for waiter in std::mem::take(&mut self.close_waiters) { let _ = waiter.send(result.clone()); }
    }

    pub fn pending_writes(&self) -> bool { self.busy || self.queued_settings.is_some() }
    pub fn persistence_error(&self) -> Option<String> { self.failed_request.as_ref().and(self.error.clone()) }

    pub fn prepare_leave(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        if self.is_composing(cx) { return Err(tr("请先完成输入法组合", "Finish composing text first").into()); }
        if let Some(error) = self.persistence_error() { return Err(error); }
        if self.settings_open { self.apply_limits(window, cx)?; }
        Ok(())
    }

    pub fn maintain(handle: WindowHandle<Self>, dark: bool, cx: &mut App) {
        let _ = handle.update(cx, |this, window, cx| {
            let state = this.host.reopen_native_snapshot();
            if state["visible"].as_bool() != Some(true) || state["generation"].as_u64() != Some(this.display) {
                if this.active { this.suspend(window, cx); }
                return;
            }
            if this.dark != dark { this.set_design_tokens(this.tokens.clone(), dark, cx); }
            if window.is_window_active() { this.had_activation = true; }
            else if this.had_activation && !this.busy && this.confirm.is_none() { this.dismiss(window, cx); }
        });
    }

    pub fn refresh(handle: WindowHandle<Self>, cx: &mut App) {
        let _ = handle.update(cx, |this, _, cx| { if this.active { this.reload(cx); } });
    }

    pub fn refresh_page(&mut self, cx: &mut Context<Self>) { self.reload(cx); }

    pub fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.active == active { return; }
        self.active = active;
        self.epoch = self.epoch.wrapping_add(1);
        self.load = None;
        self.loading = false;
        self.context = None;
        self.confirm = None;
        self.selected.clear();
        if active && !self.busy { self.reload(cx); }
        cx.notify();
    }

    pub fn set_leave_locked(&mut self, locked: bool, cx: &mut Context<Self>) {
        self.leave_locked = locked;
        cx.notify();
    }

    pub fn is_composing(&self, cx: &App) -> bool {
        self.search.read(cx).is_composing() || self.limit_input.read(cx).is_composing() || self.menu_input.read(cx).is_composing()
    }

    pub fn focus_handles(&self, cx: &App) -> Vec<FocusHandle> {
        if self.settings_open {
            vec![self.limit_input.read(cx).focus_handle(), self.menu_input.read(cx).focus_handle(), self.focus.clone()]
        } else {
            vec![self.search.read(cx).focus_handle(), self.focus.clone()]
        }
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
            background: color(&t.search_background), foreground: color(&t.text),
            placeholder: color(&t.text_muted), border: gpui::transparent_black(),
            selection: color(&t.selected), caret: color(&t.accent),
        };
        for input in [&self.search, &self.limit_input, &self.menu_input] {
            input.update(cx, |input, cx| { input.set_colors(colors, cx); input.set_metrics(30.0, 13.0, 0.0, cx); });
        }
        self.search.update(cx, |input, cx| input.set_placeholder(tr("搜索文件夹名或路径", "Search name or path"), cx));
    }

    fn current(&self) -> bool {
        if !self.active { return false; }
        if !self.quick { return true; }
        let state = self.host.reopen_native_snapshot();
        state["visible"].as_bool() == Some(true) && state["generation"].as_u64() == Some(self.display)
    }

    fn suspend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_active(false, cx);
        self.scrollbar.cancel();
        let _ = platform::hide(window);
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.host.reopen_hide();
        self.suspend(window, cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if !self.active { return; }
        if self.busy { self.refresh_pending = true; return; }
        self.refresh_pending = false;
        self.epoch = self.epoch.wrapping_add(1);
        let epoch = self.epoch;
        self.loading = true;
        let host = self.host.clone();
        self.load = Some(cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { host.reopen_history_snapshot() }).await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch || !this.current() { return; }
                this.loading = false;
                match result {
                    Ok(snapshot) => { this.snapshot = snapshot; if this.failed_request.is_none() { this.error = None; } this.reproject(true, cx); }
                    Err(error) => this.error = Some(error),
                }
                if this.refresh_pending && this.current() { this.reload(cx); }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn entries(&self) -> Vec<Value> { self.snapshot["entries"].as_array().cloned().unwrap_or_default() }

    fn reproject(&mut self, preserve: bool, cx: &mut Context<Self>) {
        let old = self.projection.iter().map(row_key).collect::<Vec<_>>();
        self.projection = if self.quick {
            let opened = self.snapshot["opened"].as_array().cloned().unwrap_or_default().into_iter()
                .filter(folder_filter(&self.query)).collect::<Vec<_>>();
            let recent = self.entries().into_iter().filter(|row| row["opened"].as_bool() != Some(true)).filter(folder_filter(&self.query))
                .take(self.snapshot["menuLimit"].as_u64().unwrap_or(DEFAULT_REOPEN_MENU_LIMIT as u64).clamp(1, MAX_REOPEN_MENU_LIMIT as u64) as usize).collect::<Vec<_>>();
            let mut projection = Vec::new();
            if !opened.is_empty() { projection.push(Row::Label(tr("当前已打开", "Open now"))); projection.extend(opened.into_iter().map(Row::Opened)); }
            if !recent.is_empty() { projection.push(Row::Label(tr("最近关闭", "Recently closed"))); }
            projection.extend(recent.into_iter().map(Row::History));
            projection
        } else if self.tab == Tab::History {
            history_rows(self.entries(), &self.query, self.oldest_first)
        } else {
            self.snapshot["exclusions"].as_array().cloned().unwrap_or_default().into_iter()
                .filter(folder_filter(&self.query)).map(Row::Exclusion).collect()
        };
        let keys = self.projection.iter().map(row_key).collect::<Vec<_>>();
        if preserve { crate::list_reconcile::reconcile(&self.list, &old, &keys); }
        else { self.list.reset(keys.len()); self.list.scroll_to(gpui::ListOffset { item_ix: 0, offset_in_item: px(0.0) }); }
        let current = keys.iter().cloned().collect::<HashSet<_>>();
        self.selected.retain(|key| current.contains(key));
        self.cursor = if preserve {
            self.cursor.and_then(|index| old.get(index)).and_then(|key| keys.iter().position(|candidate| candidate == key))
        } else { None };
        self.scrollbar.invalidate_measurements();
        cx.notify();
    }

    fn mutate(&mut self, request: Value, cx: &mut Context<Self>) {
        if self.leave_locked || !self.current() { return; }
        if self.busy {
            if request["action"] == "settings" {
                let pending = self.queued_settings.get_or_insert_with(|| json!({"action":"settings"}));
                if let (Some(pending), Some(incoming)) = (pending.as_object_mut(), request.as_object()) {
                    pending.extend(incoming.iter().map(|(key, value)| (key.clone(), value.clone())));
                }
                cx.notify();
            }
            return;
        }
        self.start_mutation(request, cx);
    }

    fn start_mutation(&mut self, request: Value, cx: &mut Context<Self>) {
        self.busy = true;
        self.loading = false;
        self.load = None;
        self.epoch = self.epoch.wrapping_add(1);
        let epoch = self.epoch;
        let host = self.host.clone();
        let retry = request.clone();
        let action = request["action"].as_str().unwrap_or("").to_string();
        if self.failed_request.as_ref().is_none_or(|request| request["action"] == "settings") { self.error = None; }
        self.mutation = Some(cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { host.reopen_history_apply(&request) }).await;
            let _ = this.update(cx, |this, cx| {
                // Mutations are accepted once and may finish after navigation.
                // Their persistence does not depend on presentation ownership.
                this.busy = false;
                if let Err(error) = &result {
                    this.error = Some(error.clone());
                    this.failed_request = Some(retry.clone());
                }
                if let Some(mut next) = this.queued_settings.take() {
                    if result.is_err() && action == "settings" {
                        let mut combined = retry.clone();
                        if let (Some(combined), Some(incoming)) = (combined.as_object_mut(), next.as_object()) {
                            combined.extend(incoming.iter().map(|(key, value)| (key.clone(), value.clone())));
                        }
                        next = combined;
                    }
                    this.start_mutation(next, cx);
                    return;
                }
                let close_result = result.as_ref().map(|_| ()).map_err(Clone::clone).and_then(|_| {
                    if action == "settings" && this.failed_request.as_ref().is_some_and(|request| request["action"] != "settings") {
                        Err(this.error.clone().unwrap_or_else(|| tr("仍有未完成的历史修改", "A history change still needs attention").into()))
                    } else { Ok(()) }
                });
                this.settle_close_waiters(close_result);
                if this.epoch != epoch || !this.current() {
                    if this.active { this.reload(cx); }
                    return;
                }
                match result {
                    Ok(reply) => {
                        let retain_failure = action == "settings" && this.failed_request.as_ref().is_some_and(|request| request["action"] != "settings");
                        this.snapshot = reply["snapshot"].clone();
                        this.undo = reply.get("undo").filter(|undo| !undo.is_null()).cloned();
                        if !retain_failure {
                            this.selected.clear(); this.context = None; this.confirm = None;
                            this.failed_request = None;
                            this.error = None;
                        }
                        let changed = reply["changed"].as_u64().unwrap_or(0);
                        let skipped = reply["skipped"].as_u64().unwrap_or(0);
                        if !retain_failure { this.feedback = Some(if skipped > 0 {
                            cliphost_core::trf!("已处理 {} 项，{} 项已有变化并保留", "Processed {} items; kept {} changed items", changed, skipped)
                        } else if action == "exclude" {
                            tr("已设为不再记录", "Recording exclusion added").into()
                        } else if action == "unexclude" {
                            tr("已解除规则，未来可重新记录", "Exclusion removed; future recording is allowed").into()
                        } else if action == "settings" {
                            tr("记录设置已保存", "Recording settings saved").into()
                        } else if action == "restore" {
                            cliphost_core::trf!("已恢复 {} 条记录", "Restored {} records", changed)
                        } else { cliphost_core::trf!("已移除 {} 条记录", "Removed {} records", changed) }); }
                        this.reproject(true, cx);
                    }
                    Err(error) => { this.error = Some(error); this.failed_request = Some(retry); }
                }
                if this.refresh_pending && this.current() { this.reload(cx); }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn selected_entries(&self) -> Vec<Value> {
        self.projection.iter().filter_map(|row| match row { Row::History(entry) if self.selected.contains(&entry_key(entry)) => Some(entry.clone()), _ => None }).collect()
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.set_text(String::new(), window, cx));
        self.query.clear();
        self.selected.clear();
        self.search.read(cx).focus_handle().focus(window);
        self.reproject(false, cx);
    }

    fn load_limit_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (input, key, default) in [
            (&self.limit_input, "historyLimit", DEFAULT_REOPEN_HISTORY_LIMIT),
            (&self.menu_input, "menuLimit", DEFAULT_REOPEN_MENU_LIMIT),
        ] {
            let value = self.snapshot[key].as_i64().unwrap_or(i64::from(default)).to_string();
            input.update(cx, |input, cx| input.set_text(value, window, cx));
        }
    }

    fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing(cx) { return; }
        if self.settings_open {
            if let Err(error) = self.prepare_leave(window, cx) {
                self.error = Some(error);
                cx.notify();
                return;
            }
        } else {
            if self.loading || self.busy { return; }
            self.load_limit_fields(window, cx);
        }
        self.settings_open = !self.settings_open;
        self.focus.focus(window);
        cx.notify();
    }

    fn commit_limit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.settings_open || self.limit_input.read(cx).is_composing() || self.menu_input.read(cx).is_composing() { return; }
        if let Err(error) = self.apply_limits(window, cx) {
            self.error = Some(error);
            cx.notify();
        }
    }

    fn apply_limits(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let history = self.limit_input.read(cx).text().trim().parse::<u64>()
            .map_err(|_| tr("请输入有效的历史上限", "Enter a valid history limit"))?
            .clamp(1, MAX_REOPEN_HISTORY_LIMIT as u64);
        let menu = self.menu_input.read(cx).text().trim().parse::<u64>()
            .map_err(|_| tr("请输入有效的菜单数量", "Enter a valid menu count"))?
            .clamp(1, history.min(MAX_REOPEN_MENU_LIMIT as u64));
        if self.failed_request.is_none() && self.error.take().is_some() { cx.notify(); }
        if self.snapshot["historyLimit"].as_u64() != Some(history) || self.snapshot["menuLimit"].as_u64() != Some(menu) || self.queued_settings.is_some() {
            self.mutate(json!({"action":"settings","historyLimit":history,"menuLimit":menu}), cx);
        }
        self.limit_input.update(cx, |input, cx| input.set_text(history.to_string(), window, cx));
        self.menu_input.update(cx, |input, cx| input.set_text(menu.to_string(), window, cx));
        Ok(())
    }

    fn open_entry(&mut self, row: Value, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.leave_locked || !self.current() { return; }
        let path = path_of(&row).to_string();
        let folder = row["hwnd"].as_i64().unwrap_or(0);
        self.perform_path(path, "open", folder, window, cx);
    }

    fn perform_path(&mut self, path: String, operation: &'static str, folder_hwnd: i64, _window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || !self.current() { return; }
        let request = if self.quick && operation == "open" {
            let Some(request) = self.host.reopen_accept_open() else { return; }; Some(request)
        } else { None };
        let target = self.target_hwnd;
        self.context = None;
        self.busy = true;
        let host = self.host.clone();
        let epoch = self.epoch;
        let display = self.display;
        self.mutation = Some(cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move {
                match operation {
                    "copy" => host.reopen_copy_path(&path),
                    "add" => host.file_menu_add(&path).map(|_| ()),
                    _ => if let Some(request) = &request { host.reopen_execute_path(&path, request, folder_hwnd) }
                        else if folder_hwnd != 0 { host.reopen_opened_path(&path, folder_hwnd, target) }
                        else { host.reopen_open_path(&path, target) },
                }
            }).await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                if let Some(next) = this.queued_settings.take() { this.start_mutation(next, cx); return; }
                this.settle_close_waiters(result.clone().and_then(|_| this.persistence_error().map_or(Ok(()), Err)));
                if !this.current() || this.epoch != epoch || (this.quick && this.display != display) {
                    if this.active { this.reload(cx); }
                    return;
                }
                match result {
                    Ok(()) => {
                        if this.failed_request.is_none() { this.error = None; }
                        this.feedback = Some(match operation {
                            "copy" => tr("已复制路径", "Path copied"),
                            "add" => tr("已添加到文件菜单", "Added to File menu"),
                            _ => tr("已打开", "Opened"),
                        }.into());
                        if this.quick && operation == "open" { this.host.reopen_hide(); }
                    }
                    Err(error) => this.error = Some(error),
                }
                if this.refresh_pending && this.current() { this.reload(cx); }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn open_cursor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let row = self.cursor.and_then(|index| self.projection.get(index)).or_else(|| self.projection.iter().find(|row| matches!(row, Row::History(_) | Row::Opened(_))));
        if let Some(Row::History(row) | Row::Opened(row)) = row.cloned() { self.open_entry(row, window, cx); }
    }

    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.confirm.take().is_some() || self.context.take().is_some() { cx.notify(); return; }
        if self.settings_open { self.toggle_settings(window, cx); return; }
        if !self.selected.is_empty() { self.selected.clear(); cx.notify(); return; }
        if self.quick { self.dismiss(window, cx); }
        else if !self.query.is_empty() { self.clear_search(window, cx); }
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing(cx) { return; }
        let key = event.keystroke.key.as_str();
        if key == "escape" { self.escape(window, cx); window.prevent_default(); cx.stop_propagation(); return; }
        if self.settings_open { return; }
        if let Some(confirm) = self.confirm.clone() {
            let controls = match &confirm { Confirm::Clear { .. } => 2, Confirm::Exclude { path, .. } if is_shell(path) => 3, _ => 4 };
            if key == "tab" {
                self.dialog_selection = (self.dialog_selection + if event.keystroke.modifiers.shift { controls - 1 } else { 1 }) % controls;
                self.focus.focus(window);
            } else if matches!(key, "enter" | "space") {
                match self.dialog_selection {
                    0 => self.confirm = None,
                    1 => self.confirm_apply(cx),
                    2 => if let Some(Confirm::Exclude { path, children, remove, .. }) = &mut self.confirm { if is_shell(path) { *remove = !*remove; } else { *children = !*children; } },
                    _ => if let Some(Confirm::Exclude { remove, .. }) = &mut self.confirm { *remove = !*remove; },
                }
            }
            window.prevent_default(); cx.stop_propagation(); cx.notify(); return;
        }
        if self.context.is_some() {
            if matches!(key, "up" | "down" | "tab") {
                let backwards = key == "up" || (key == "tab" && event.keystroke.modifiers.shift);
                let count = CONTEXT_ACTIONS.len();
                self.context_selection = (self.context_selection + if backwards { count - 1 } else { 1 }) % count;
            } else if matches!(key, "enter" | "space") {
                self.run_context_action(self.context_selection, window, cx);
            }
            window.prevent_default(); cx.stop_propagation(); cx.notify(); return;
        }
        let text_focused = [&self.search, &self.limit_input, &self.menu_input].iter().any(|input| input.read(cx).focus_handle().is_focused(window));
        if matches!(key, "up" | "down") {
            let selectable = self.projection.iter().enumerate().filter(|(_, row)| !matches!(row, Row::Label(_))).map(|(index, _)| index).collect::<Vec<_>>();
            if let Some(first) = selectable.first().copied() {
                let current = self.cursor.and_then(|cursor| selectable.iter().position(|index| *index == cursor));
                let next = if key == "down" { current.map_or(0, |index| (index + 1).min(selectable.len() - 1)) } else { current.unwrap_or(0).saturating_sub(1) };
                self.cursor = Some(selectable.get(next).copied().unwrap_or(first));
                self.list.scroll_to_reveal_item(self.cursor.unwrap());
                window.prevent_default(); cx.stop_propagation(); cx.notify();
            }
        } else if !text_focused && key == "enter" { self.open_cursor(window, cx); cx.stop_propagation(); }
        else if !text_focused && key == "space" && !self.quick {
            if let Some(Row::History(row)) = self.cursor.and_then(|index| self.projection.get(index)) {
                let key = entry_key(row);
                if !self.selected.remove(&key) { self.selected.insert(key); }
                cx.notify(); cx.stop_propagation();
            }
        } else if key == "f10" && event.keystroke.modifiers.shift {
            if let Some(Row::History(row)) = self.cursor.and_then(|index| self.projection.get(index)) {
                self.context_anchor = None;
                self.context_selection = 0;
                self.context = Some(row.clone()); cx.notify(); cx.stop_propagation();
            }
        }
    }

    fn run_context_action(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.context.take() else { return; };
        let path = path_of(&row).to_string();
        match CONTEXT_ACTIONS[index].0 {
            "reopen-context-open" => self.open_entry(row, window, cx),
            "reopen-context-copy" => self.perform_path(path, "copy", 0, window, cx),
            "reopen-context-add" => self.perform_path(path, "add", 0, window, cx),
            "reopen-context-exclude" => {
                self.dialog_selection = 0;
                self.confirm = Some(Confirm::Exclude { path, entries: self.entries(), children: false, remove: false });
            }
            "reopen-context-remove" => self.mutate(json!({"action":"remove","entries":[row]}), cx),
            _ => unreachable!(),
        }
        cx.notify();
    }

    pub fn has_overlay(&self) -> bool { self.confirm.is_some() || self.context.is_some() }

    pub fn overlay_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) { self.key_down(event, window, cx); }

    fn confirm_apply(&mut self, cx: &mut Context<Self>) {
        let Some(confirm) = self.confirm.clone() else { return; };
        let request = match confirm {
            Confirm::Clear { entries } => json!({"action":"remove","entries":entries}),
            Confirm::Exclude { path, entries, children, remove } => json!({"action":"exclude","path":path,"includeChildren":children,"removeExisting":remove,"entries":entries}),
        };
        self.mutate(request, cx);
    }

    fn icon(&self, name: &str, size: f32) -> crate::crisp_svg::CrispSvg {
        svg().path(self.tokens.icons.get(name).cloned().unwrap_or_default()).size(px(size))
    }

    fn button(&self, id: impl Into<SharedString>, label: impl Into<SharedString>) -> Stateful<gpui::Div> {
        let t = self.tokens.theme(self.dark);
        div().id(id.into()).min_h(px(28.0)).px(px(9.0)).py(px(4.0))
            .flex_none().flex().items_center().justify_center().gap(px(6.0))
            .rounded(px(5.0)).border_1().border_color(color(&t.border))
            .bg(color(&t.surface)).text_size(px(12.0)).text_color(color(&t.text_secondary))
            .cursor_pointer().hover(|style| style.bg(color(&t.hover)))
            .child(label.into())
    }

    fn checkbox(&self, checked: bool, t: &ThemeTokens) -> gpui::Div {
        div().size(px(15.0)).flex_none().rounded(px(4.0)).border_1().border_color(color(if checked { &t.accent } else { &t.border_secondary }))
            .bg(if checked { color(&t.accent) } else { gpui::transparent_black() })
            .flex().items_center().justify_center()
            .when(checked, |element| element.child(self.icon("check", 11.0).text_color(color(&t.background))))
    }


    fn render_confirm(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(confirm) = self.confirm.clone() else { return div().into_any_element(); };
        let t = self.tokens.theme(self.dark).clone();
        let mut body = div().w_full().min_w_0().flex().flex_col().gap(px(12.0));
        match &confirm {
            Confirm::Clear { entries } => {
                body = body.child(div().text_size(px(16.0)).child(tr("清空全部文件夹历史？", "Clear all folder history?")))
                    .child(div().text_size(px(12.0)).child(cliphost_core::trf!("将移除全部 {} 条历史，包括当前搜索结果之外的记录。", "Remove all {} records, including those outside the current search.", entries.len())))
                    .child(div().text_size(px(12.0)).text_color(color(&t.text_muted)).child(tr("不会删除实际文件夹，不影响排除规则，也不会暂停以后记录。", "Folders and exclusions are unchanged. Future recording is not paused.")));
            }
            Confirm::Exclude { path, entries, children, remove } => {
                let count = if *remove { entries.iter().filter(|entry| matches_path(path_of(entry), path, *children)).count() } else { 0 };
                body = body.child(div().text_size(px(16.0)).child(tr("不再记录此文件夹", "Stop recording this folder")))
                    .child(div().p(px(9.0)).rounded(px(5.0)).bg(color(&t.background)).text_size(px(12.0)).child(path.clone()));
                if !is_shell(path) {
                    body = body.child(div().id("reopen-exclude-children").flex().items_center().gap(px(8.0)).cursor_pointer().child(self.checkbox(*children, &t)).child(tr("同时包含所有子目录", "Include subfolders"))
                        .on_click(cx.listener(|this, _, _, cx| { if let Some(Confirm::Exclude { children, .. }) = &mut this.confirm { *children = !*children; } cx.notify(); })));
                }
                body = body.child(div().id("reopen-exclude-existing").flex().items_center().gap(px(8.0)).cursor_pointer().child(self.checkbox(*remove, &t)).child(tr("同时移除现有的匹配历史记录", "Also remove existing matching history"))
                    .on_click(cx.listener(|this, _, _, cx| { if let Some(Confirm::Exclude { remove, .. }) = &mut this.confirm { *remove = !*remove; } cx.notify(); })))
                    .child(div().text_size(px(11.0)).text_color(color(&t.text_muted)).child(cliphost_core::trf!("将移除 {} 条现有记录；实际文件夹不受影响。", "Remove {} existing records; folders are unchanged.", count)));
            }
        }
        body = body.child(div().flex().items_center().justify_end().gap(px(8.0))
            .child(self.button("reopen-confirm-cancel", tr("取消", "Cancel")).border_color(color(if self.dialog_selection == 0 { &t.accent } else { &t.border })).on_click(cx.listener(|this, _, _, cx| { this.confirm = None; cx.notify(); })))
            .child(self.button("reopen-confirm-accept", match confirm { Confirm::Clear { .. } => tr("清空历史", "Clear history"), _ => tr("确定", "Confirm") })
                .bg(color(&t.accent)).text_color(color(&t.background)).on_click(cx.listener(|this, _, _, cx| {
                    this.confirm_apply(cx);
                }))));
        div().absolute().inset_0().occlude().p(px(18.0)).flex().items_center().justify_center().bg(gpui::rgba(0x00000050))
            .child(div().id("reopen-confirm-scroll").w(px(410.0)).max_w_full().max_h_full().overflow_y_scroll().p(px(20.0)).rounded(px(9.0)).border_1().border_color(color(&t.border)).bg(color(&t.surface)).shadow_lg().child(body))
            .into_any_element()
    }

    pub fn diagnostics(&self, cx: &App) -> Value {
        json!({"quick":self.quick,"active":self.active,"busy":self.busy,"loading":self.loading,
            "historyCount":self.entries().len(),"rows":self.projection.len(),"selected":self.selected.len(),
            "query":self.query,"error":self.error,"display":self.display,"input":self.search.read(cx).diagnostics()})
    }
}

fn row_key(row: &Row) -> String {
    match row { Row::Label(label) => format!("label:{label}"), Row::History(row) => entry_key(row), Row::Opened(row) => format!("opened:{}:{}", path_of(row), row["hwnd"]), Row::Exclusion(row) => format!("excluded:{}:{}", path_of(row), row["revision"]) }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_search_keeps_revisions_and_sorts_only_matching_rows() {
        let records = vec![
            json!({"path":r"C:\Docs\Alpha","recordedAt":300}),
            json!({"path":r"C:\Downloads","recordedAt":200}),
            json!({"path":r"Z:\Docs\Beta","recordedAt":100}),
        ];
        let newest = history_rows(records.clone(), " docs/ ", false);
        let oldest = history_rows(records.clone(), "DOCS", true);
        assert_eq!(newest.len(), 2);
        assert_eq!(row_key(&newest[0]), entry_key(&records[0]));
        assert_eq!(row_key(&oldest[0]), entry_key(&records[2]));
        assert!(folder_filter("主文件夹")(&json!({"path":"shell:home","title":"主文件夹"})));
        assert!(history_rows(records, "not found", false).is_empty());
    }

    #[test]
    fn folder_exclusion_preview_respects_boundaries_and_virtual_positions() {
        assert!(matches_path(r"C:\Work\Docs", r"c:\work", true));
        assert!(!matches_path(r"C:\Work-other", r"c:\work", true));
        assert!(!matches_path(r"C:\Work\Docs", r"c:\work", false));
        assert!(matches_path(r"C:\Work\", r"c:\work", false));
        assert!(!matches_path("shell:::a\\b", "shell:::a", true));
    }
}
