//! Focused file browsing in the menu's own HWND. The original menu is hidden
//! while browsing and restored at its initial anchor on explicit return.
use super::*;
use crate::file_browser::{FileBrowserEvent, FileBrowserWindow};

pub(super) struct BrowserPanel {
    pub id: u64,
    pub browser: Entity<FileBrowserWindow>,
    _subscription: Subscription,
    _observer: Subscription,
}

pub(super) const MAX_BROWSER_PANELS: usize = 2;
/// Browsing is a separate view of the same overlay. The pointer only anchors
/// the originating menu, never the size or direction of the browser.
const BACKDROP_INSET: f32 = 24.0;
const HEADER_HEIGHT: f32 = 44.0;
const PANE_INSET: f32 = 6.0;
const PANE_BORDER: f32 = 1.0;
const PANE_GAP: f32 = 6.0;
const PANE_MIN_WIDTH: f32 = 360.0;
const PANE_MIN_HEIGHT: f32 = 280.0;

#[derive(Clone, Copy, Debug)]
struct BrowserLayout {
    frame: Rect,
    pane_width: f32,
    stacked: bool,
    can_split: bool,
}

fn browser_layout(size: (f32, f32), split: bool) -> BrowserLayout {
    let (w, h) = size;
    let available = (w - 2.0 * BACKDROP_INSET).max(1.0);
    let stacked = available < 2.0 * (PANE_MIN_WIDTH + PANE_INSET + 2.0 * PANE_BORDER) + PANE_GAP;
    let horizontal = split && !stacked;
    let width = available.min(if horizontal { 1280.0 } else { 960.0 });
    let height = (h - 2.0 * BACKDROP_INSET).clamp(1.0, 700.0);
    let inner = width - 2.0 * PANE_INSET;
    let pane = if horizontal { (inner - PANE_GAP) / 2.0 } else { inner };
    BrowserLayout {
        frame: Rect { x: (w - width) / 2.0, y: (h - height) / 2.0, width, height },
        pane_width: (pane - 2.0 * PANE_BORDER).max(1.0),
        stacked: split && stacked,
        can_split: !split && pane >= PANE_MIN_WIDTH + 2.0 * PANE_BORDER
            && height >= HEADER_HEIGHT + PANE_INSET + if stacked {
                2.0 * PANE_MIN_HEIGHT + PANE_GAP
            } else { PANE_MIN_HEIGHT },
    }
}

// Strip edge to the target hint when still in the file menu.
const FILE_HINT_HEIGHT: f32 = 26.0;
const FILE_HINT_GAP: f32 = 12.0;
const FILE_HINT_ABOVE_GAP: f32 = 6.0;
pub(super) const FILE_HINT_INSET: f32 = FILE_HINT_HEIGHT + FILE_HINT_ABOVE_GAP;
const FILE_HINT_MIN_WIDTH: f32 = 120.0;

/// A row that can be shown in the docked browser: real directories only.
pub(super) fn browse_path(node: &Value) -> Option<String> {
    let role = node["role"].as_str()?;
    let path = node["payload"]["path"].as_str()?.trim();
    if path.is_empty() || cliphost_core::explorer::is_shell_path(path) {
        return None;
    }
    match role {
        "file" if node["payload"]["isDirectory"].as_bool() == Some(true) => Some(path.to_string()),
        "opened-folder" | "reopen" => Some(path.to_string()),
        _ => None,
    }
}

impl SuperMenuWindow {
    pub(super) fn browsing(&self) -> bool {
        !self.browser_panels.is_empty()
    }

    pub(super) fn browser_composing(&self, cx: &App) -> bool {
        self.browser_panels.iter().any(|p| p.browser.read(cx).is_composing(cx))
    }

    fn can_split(&self, size: (f32, f32)) -> bool {
        browser_layout(size, self.browser_panels.len() == MAX_BROWSER_PANELS).can_split
    }

    // Native preference, context commands and the inline browse button all
    // enter here. In particular the async browsePath route can still have
    // a live submenu and a pending hover card when the reply arrives.
    fn enter_browser(&mut self) {
        self.hints = hint::Hints::default();
        self.cascade.cancel();
        self.cancel_file_preview();
        self.columns.truncate(1);
        self.column_tasks.retain(|index, _| *index == 0);
        self.row_bounds.borrow_mut().clear();
        self.dock_hover = None;
        self.dock_hover_task = None;
        self.settings_open = false;
        self.dirs_open = false;
        self.status.clear();
    }

    pub(super) fn discard_browsers(&mut self, cx: &mut Context<Self>) {
        self.suspend_browsers(cx);
        self.browser_panels.clear();
        self.browser_active = None;
        self.browser_pending_path = None;
        self.browser_pending_split = false;
    }

    fn return_to_file_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.discard_browsers(cx);
        self.status.clear();
        self.prepared_category = None;
        if let Err(error) = self.prepare_category_input(window, cx) {
            self.status = error;
        }
        cx.notify();
    }

    /// Target kind and title for the accepted menu, cached per session.
    pub(super) fn folder_target(&self) -> (&'static str, String) {
        let Some(request) = &self.keyboard_request else {
            return ("other", String::new());
        };
        let session = self.session.as_ref().map(|key| key.id.clone()).unwrap_or_default();
        if let Some((cached, kind, title)) = self.folder_target_cache.borrow().as_ref() {
            if *cached == session {
                return (kind, title.clone());
            }
        }
        let (kind, title) = self.host.super_menu_folder_target(request);
        *self.folder_target_cache.borrow_mut() = Some((session, kind, title.clone()));
        (kind, title)
    }

    pub(super) fn folder_verb(kind: &str) -> &'static str {
        match kind {
            "dialog" => tr("在对话框中定位", "Locate in the dialog"),
            "explorer" => tr("在资源管理器中转到", "Go there in Explorer"),
            _ => tr("用资源管理器打开", "Open in Explorer"),
        }
    }

    pub(super) fn suspend_browsers(&mut self, cx: &mut Context<Self>) {
        for panel in &self.browser_panels {
            panel
                .browser
                .update(cx, |browser, cx| browser.suspend_embedded(cx));
        }
    }

    pub(super) fn prepare_browsers(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let request = self
            .keyboard_request
            .clone()
            .ok_or("Menu session has ended.")?;
        for panel in &self.browser_panels {
            panel.browser.update(cx, |browser, cx| {
                browser.resume_embedded(request.clone(), window, cx)
            });
        }
        if let Some(path) = self.browser_pending_path.take() {
            let split = std::mem::take(&mut self.browser_pending_split);
            self.open_in_browser(&path, split, window, cx);
        }
        Ok(())
    }

    pub(super) fn focus_active_browser(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = self
            .browser_panels
            .iter()
            .find(|p| Some(p.id) == self.browser_active)
        {
            panel
                .browser
                .update(cx, |browser, cx| browser.focus_embedded(window, cx));
        } else {
            window.focus(&self.focus);
        }
    }

    /// Keep each panel's parent-owned chrome current: width, split room, the
    /// footer verb for the accepted target and file-menu membership.
    pub(super) fn maintain_browser_geometry(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.category != Category::File || !self.browsing() {
            return;
        }
        let size = (
            f32::from(window.viewport_size().width),
            f32::from(window.viewport_size().height),
        );
        let split = self.browser_panels.len() > 1;
        let layout = browser_layout(size, split);
        let verb = Self::folder_verb(self.folder_target().0);
        for panel in &self.browser_panels {
            let in_menu = self.host.file_menu_contains(panel.browser.read(cx).current_path());
            panel.browser.update(cx, |browser, cx| {
                browser.set_embedded_width(layout.pane_width, cx);
                browser.set_embedded_chrome(layout.can_split, split, verb, in_menu, cx);
            });
        }
    }

    /// Open a folder from the menu. The first panel switches the menu into
    /// focused browsing input; later requests reuse or split the panels.
    pub(super) fn browse_from_menu(&mut self, path: String, split: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_file_preview();
        if self.browsing() {
            self.open_in_browser(&path, split, window, cx);
            self.focus_active_browser(window, cx);
            cx.notify();
            return;
        }
        self.browser_pending_path = Some(path);
        self.browser_pending_split = split;
        self.prepared_category = None;
        if let Err(error) = self.prepare_category_input(window, cx) {
            self.status = error;
        }
        cx.notify();
    }

    fn open_in_browser(&mut self, path: &str, split: bool, window: &mut Window, cx: &mut Context<Self>) {
        let size = (
            f32::from(window.viewport_size().width),
            f32::from(window.viewport_size().height),
        );
        self.enter_browser();
        if self.browser_panels.is_empty() || (split && self.can_split(size)) {
            self.add_browser(path, window, cx);
        } else if split && self.browser_panels.len() == 1 {
            self.status = tr("当前屏幕空间不足，无法并排浏览", "Not enough space to split").to_string();
        } else {
            // In a split, Ctrl+click loads the opposite pane without replacing
            // the directory the user clicked in.
            let target = self.browser_panels.iter()
                .find(|panel| (Some(panel.id) == self.browser_active) != split)
                .unwrap_or(&self.browser_panels[0]);
            self.browser_active = Some(target.id);
            target.browser.update(cx, |browser, cx| browser.navigate_embedded(path, window, cx));
        }
        self.maintain_browser_geometry(window, cx);
    }

    fn add_browser(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(request) = self
            .keyboard_request
            .clone()
            .filter(|r| self.host.native_super_menu_request_is_current(r))
        else {
            return;
        };
        self.browser_next_id = self.browser_next_id.wrapping_add(1);
        let id = self.browser_next_id;
        let browser = cx.new(|cx| {
            #[cfg(debug_assertions)]
            if self.browser_fixture {
                return FileBrowserWindow::new_embedded_fixture(
                    self.host.clone(),
                    self.tokens.clone(),
                    self.dark,
                    request,
                    path,
                    window,
                    cx,
                );
            }
            FileBrowserWindow::new_embedded(
                self.host.clone(),
                self.tokens.clone(),
                self.dark,
                request,
                path,
                window,
                cx,
            )
        });
        let subscription = cx.subscribe_in(&browser, window, move |menu, _, event, window, cx| {
            if menu.category != Category::File
                || !menu.session.as_ref().is_some_and(|key| menu.current(key))
            {
                return;
            }
            match event {
                FileBrowserEvent::Dismiss => menu.dismiss(cx),
                FileBrowserEvent::Close => menu.close_browser(id, window, cx),
                FileBrowserEvent::OpenPanel(path) => {
                    menu.browser_active = Some(id);
                    menu.open_in_browser(path, true, window, cx);
                    menu.focus_active_browser(window, cx);
                }
                FileBrowserEvent::Go(path) => menu.send_folder_to_target(path.clone(), cx),
                FileBrowserEvent::CopyPath(path) => menu.browser_copy_path(path.clone(), cx),
                FileBrowserEvent::ToggleFileMenu(path) => menu.browser_toggle_file_menu(path.clone(), window, cx),
            }
        });
        let observer = cx.observe(&browser, |_, _, cx| cx.notify());
        self.browser_panels.push(BrowserPanel {
            id,
            browser,
            _subscription: subscription,
            _observer: observer,
        });
        self.browser_active = Some(id);
        self.focus_active_browser(window, cx);
        cx.notify();
    }

    fn close_browser(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.browser_panels.iter().position(|p| p.id == id) else { return; };
        if self.browser_panels.len() == 1 {
            self.return_to_file_menu(window, cx);
            return;
        }
        let closed = self.browser_panels.remove(index);
        closed.browser.update(cx, |b, cx| b.suspend_embedded(cx));
        self.browser_active = self.browser_panels.first().map(|p| p.id);
        self.maintain_browser_geometry(window, cx);
        self.focus_active_browser(window, cx);
        cx.notify();
    }

    fn activate_browser(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.browser_panels.iter().find(|panel| panel.id == id) else { return; };
        if !panel.browser.read(cx).contains_focus(window, cx) {
            panel.browser.read(cx).focus_embedded(window, cx);
        }
        if self.browser_active != Some(id) {
            self.browser_active = Some(id);
            cx.notify();
        }
    }

    fn browser_request(&mut self, cx: &mut Context<Self>) -> Option<(SessionKey, NativeSuperMenuPasteRequest)> {
        let key = self.session.clone().filter(|key| self.current(key))?;
        if self.busy {
            return None;
        }
        match self.accepted_action_request(&key) {
            Ok(request) => Some((key, request)),
            Err(error) => {
                self.status = error;
                cx.notify();
                None
            }
        }
    }

    /// Footer button: the same routed destination as a folder row's click.
    fn send_folder_to_target(&mut self, path: String, cx: &mut Context<Self>) {
        let Some((key, request)) = self.browser_request(cx) else { return };
        let host = self.host.clone();
        self.busy = true;
        self.action_task = Some(cx.spawn(async move |this, cx| {
            let reply_request = request.clone();
            let result = crate::native_dialog::run(move || host.menu_go_to_folder_native(&path, &request)).await;
            let _ = this.update(cx, |menu, cx| {
                if !menu.current(&key) {
                    return;
                }
                menu.busy = false;
                menu.action_task = None;
                match result {
                    Ok(_) if menu.host.native_super_menu_close_reply_is_current(&reply_request) => menu.dismiss(cx),
                    Ok(_) => {}
                    Err(error) => menu.status = error,
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn browser_copy_path(&mut self, path: String, cx: &mut Context<Self>) {
        let Some((key, request)) = self.browser_request(cx) else { return };
        let host = self.host.clone();
        cx.spawn(async move |this, cx| {
            let result = crate::native_dialog::run(move || host.menu_copy_path_native(&path, &request)).await;
            let _ = this.update(cx, |menu, cx| {
                if menu.current(&key) {
                    menu.status = match result {
                        Ok(()) => tr("已复制路径", "Path copied").to_string(),
                        Err(error) => error,
                    };
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Add/remove keeps the menu open and reloads the root column, like the
    /// file menu's own context commands.
    fn browser_toggle_file_menu(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.browser_request(cx).is_none() {
            return;
        }
        let result = if self.host.file_menu_contains(&path) {
            self.host.file_menu_remove(&path)
        } else {
            self.host.file_menu_add(&path)
        };
        if let Err(error) = result {
            self.status = error;
        }
        self.reload_column(0, cx);
        self.maintain_browser_geometry(window, cx);
        cx.notify();
    }

    pub(super) fn browser_workspace(&self, size: (f32, f32), cx: &mut Context<Self>) -> AnyElement {
        let two = self.browser_panels.len() > 1;
        let layout = browser_layout(size, two);
        let frame = layout.frame;
        let t = self.tokens.theme(self.dark);
        let (kind, title) = self.folder_target();
        let target = match kind {
            "dialog" => tr("文件对话框", "File dialog"),
            "explorer" => tr("资源管理器", "Explorer"),
            _ => tr("文件浏览", "Files"),
        };
        let back = div()
            .id("file-workspace-back")
            .h(px(30.0)).flex_none().px(px(9.0)).rounded(px(6.0))
            .flex().items_center().gap(px(6.0)).cursor_pointer()
            .text_color(color(&t.text)).hover(|s| s.bg(color(&t.tertiary)))
            .children(self.icon("chevron-left", 15.0))
            .child(tr("返回文件菜单", "Back to file menu"))
            .on_click(cx.listener(|menu, _, window, cx| {
                menu.return_to_file_menu(window, cx);
            }));
        let exit = div()
            .id("file-workspace-exit")
            .h(px(30.0)).px(px(10.0)).rounded(px(6.0)).flex_none()
            .flex().items_center().gap(px(8.0)).cursor_pointer()
            .bg(color(&t.surface)).hover(|s| s.bg(color(&t.error).opacity(0.18)))
            .child(tr("关闭", "Close"))
            .when(frame.width > 420.0, |el| el.child(
                div().text_size(px(10.5)).text_color(color(&t.text_muted)).child("Esc")
            ))
            .children(self.icon("close", 14.0))
            .on_click(cx.listener(|menu, _, _, cx| menu.dismiss(cx)));
        let header = div().h(px(HEADER_HEIGHT)).flex_none().px(px(9.0))
            .flex().items_center().gap(px(10.0)).text_size(px(12.0))
            .child(back)
            .child(div().w(px(1.0)).h(px(14.0)).flex_none().bg(color(&t.border)))
            .child(div().flex_1().min_w_0().truncate().text_color(color(&t.text_secondary))
                .child(if !self.status.is_empty() {
                    self.status.clone()
                } else if title.is_empty() || kind == "other" {
                    target.to_string()
                } else { format!("{target} · {title}") }))
            .when(frame.width > 690.0 && (two || layout.can_split), |el| el.child(
                div().text_color(color(&t.text_muted)).text_size(px(11.0))
                    .child(if two { tr("Ctrl+W 关闭当前栏", "Ctrl+W Close pane") }
                        else { tr("Ctrl+单击文件夹并排浏览", "Ctrl+click a folder to split") })
            ))
            .child(exit);
        let mut panes = div().flex_1().min_h_0().min_w_0().w_full().flex()
            .when(layout.stacked, |row| row.flex_col())
            .px(px(PANE_INSET)).pb(px(PANE_INSET)).gap(px(PANE_GAP));
        for panel in &self.browser_panels {
            let id = panel.id;
            let active = two && Some(id) == self.browser_active;
            panes = panes.child(
                div()
                    .id(SharedString::from(format!("file-panel-{id}")))
                    .relative().flex_1().min_w_0().min_h_0().overflow_hidden()
                    .rounded(px(12.0)).border_1()
                    .border_color(if active { color(&t.accent) } else { color(&t.border) })
                    .on_mouse_down(MouseButton::Left, cx.listener(move |menu, _, window, cx| {
                        menu.activate_browser(id, window, cx);
                    }))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |menu, _, window, cx| {
                        menu.activate_browser(id, window, cx);
                    }))
                    .child(panel.browser.clone()),
            );
        }
        self.panel("file-workspace")
            .absolute().occlude().overflow_hidden()
            .left(px(frame.x)).top(px(frame.y)).w(px(frame.width)).h(px(frame.height))
            .border_0().rounded(px(14.0)).bg(color(&t.background))
            .on_mouse_down(MouseButton::Left, cx.listener(|menu, _, _, cx| {
                menu.content_pointer();
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(|menu, _, _, cx| {
                menu.content_pointer();
                cx.stop_propagation();
            }))
            .child(header).child(panes).into_any_element()
    }

    /// The accepted target and what a click does, floating just above the strip
    /// (2026-10-30: lined up beside the strip it read as one cluttered bar). It
    /// overlays instead of taking layout, so the file menu stays where the other
    /// categories open. Only a strip against the top edge falls back to its row.
    /// Hidden while settings fly out beside the strip or when there is no room.
    pub(super) fn file_hint(&self, strip: Rect, size: (f32, f32)) -> Option<AnyElement> {
        if self.settings_open {
            return None;
        }
        let above = strip.y - FILE_HINT_ABOVE_GAP - FILE_HINT_HEIGHT >= EDGE;
        if !above && strip.height == 0.0 {
            return None;
        }
        let room_right = size.0 - EDGE - (strip.x + strip.width + FILE_HINT_GAP);
        let room_left = strip.x - FILE_HINT_GAP - EDGE;
        let right = room_right >= 360.0 || room_right >= room_left;
        if !above && room_right.max(room_left) < FILE_HINT_MIN_WIDTH {
            return None;
        }
        let t = self.tokens.theme(self.dark);
        let (kind, title) = self.folder_target();
        let verb = Self::folder_verb(kind);
        let target = if title.trim().is_empty() {
            match kind {
                "dialog" => tr("文件对话框", "File dialog").to_string(),
                "explorer" => tr("资源管理器", "Explorer").to_string(),
                _ => tr("当前窗口", "Current window").to_string(),
            }
        } else {
            title
        };
        // (gesture key-cap, what it does); the capsule clips trailing segments first.
        let open_here = tr("在浏览栏打开", "opens here");
        let hover = (tr("悬停", "Hover"), tr("展开", "expands"));
        let segments: Vec<(&str, &str)> = if kind != "dialog" && self.host.file_menu_prefers_internal_browser() {
            vec![(tr("单击", "Click"), open_here), hover]
        } else {
            vec![(tr("单击", "Click"), verb), hover, ("⇢", open_here)]
        };
        let icon = match kind {
            "dialog" => "file",
            "explorer" => "folder-open",
            _ => "all",
        };
        // Shift left near the right edge so the primary action stays readable.
        let hint = if above {
            let x = strip.x.min((size.0 - EDGE - 480.0).max(EDGE));
            div()
                .absolute()
                .top(px(strip.y - FILE_HINT_ABOVE_GAP - FILE_HINT_HEIGHT))
                .left(px(x))
                .max_w(px((size.0 - EDGE - x).max(1.0)))
        } else {
            let hint = div().absolute().top(px(strip.y + (strip.height - FILE_HINT_HEIGHT) * 0.5));
            if right {
                hint.left(px(strip.x + strip.width + FILE_HINT_GAP)).max_w(px(room_right.max(1.0)))
            } else {
                hint.right(px(size.0 - strip.x + FILE_HINT_GAP))
                    .max_w(px(room_left.max(1.0)))
                    .justify_end()
            }
        };
        // A solid capsule: bare muted text over the see-through backdrop read poorly.
        let segment = |key: &str, action: &str| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(5.0))
                .child(
                    div()
                        .h(px(17.0))
                        .px(px(5.0))
                        .flex()
                        .items_center()
                        .rounded(px(4.0))
                        .bg(color(&t.secondary))
                        .text_size(px(10.5))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(color(&t.text))
                        .child(key.to_string()),
                )
                .child(action.to_string())
        };
        let capsule = div()
            .h(px(FILE_HINT_HEIGHT))
            .min_w_0()
            .pl(px(9.0))
            .pr(px(5.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .overflow_hidden()
            .whitespace_nowrap()
            .rounded_full()
            .border_1()
            .border_color(color(&t.border))
            .bg(color(&t.surface))
            .shadow_md()
            .text_size(px(11.0))
            .text_color(color(&t.text_secondary))
            .child(
                div()
                    .max_w(px(200.0))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(5.0))
                    .text_color(color(&t.text))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .children(self.icon(icon, 12.0).map(|i| i.text_color(color(&t.accent))))
                    .child(div().min_w_0().truncate().child(target)),
            )
            .child(div().w(px(1.0)).h(px(12.0)).flex_none().bg(color(&t.border)))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .overflow_hidden()
                    .children(segments.into_iter().map(|(key, action)| segment(key, action))),
            );
        let hint = hint.h(px(FILE_HINT_HEIGHT)).flex().items_center().child(capsule).into_any_element();
        Some(hint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_stays_centered_and_clear_of_work_area_edges() {
        for (w, h) in [(640., 440.), (800., 600.), (1160., 700.), (1536., 864.), (2560., 1440.)] {
            for split in [false, true] {
                let layout = browser_layout((w, h), split);
                let frame = layout.frame;
                assert!(frame.x >= BACKDROP_INSET && frame.y >= BACKDROP_INSET);
                assert_eq!(frame.x * 2. + frame.width, w);
                assert_eq!(frame.y * 2. + frame.height, h);
                assert!(layout.pane_width >= PANE_MIN_WIDTH);
                assert_eq!(frame.height, (h - BACKDROP_INSET * 2.).min(700.));
            }
        }
    }

    #[test]
    fn split_uses_the_entire_viewport_and_measures_the_inner_pane() {
        let normal = browser_layout((1160., 700.), false);
        assert!(normal.can_split);
        let split = browser_layout((1160., 700.), true);
        assert!(!split.stacked && !split.can_split);
        assert_eq!(2. * (split.pane_width + 2. * PANE_BORDER + PANE_INSET) + PANE_GAP, split.frame.width);
        assert_eq!(normal.frame.y, split.frame.y);
        assert!(browser_layout((660., 900.), false).can_split);
        assert!(browser_layout((660., 900.), true).stacked);
        assert!(!browser_layout((640., 440.), false).can_split);
    }

    #[test]
    fn only_real_directories_open_in_the_docked_browser() {
        assert_eq!(browse_path(&json!({"role":"file","payload":{"path":"D:\\项目","isDirectory":true}})).as_deref(), Some("D:\\项目"));
        assert_eq!(browse_path(&json!({"role":"file","payload":{"path":"D:\\a.txt","isDirectory":false}})), None);
        assert_eq!(browse_path(&json!({"role":"file","payload":{"path":"D:\\unknown"}})), None);
        assert_eq!(browse_path(&json!({"role":"opened-folder","payload":{"path":"C:\\Users","windowHandle":42}})).as_deref(), Some("C:\\Users"));
        assert_eq!(browse_path(&json!({"role":"opened-folder","payload":{"path":"shell:::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"}})), None);
        assert_eq!(browse_path(&json!({"role":"recent-files","payload":{"path":"D:\\"}})), None);
    }
}

/// A disposable native workspace using the same fixed data as the design stage.
#[cfg(all(windows, debug_assertions))]
pub fn run_visual_fixture() -> anyhow::Result<()> {
    use anyhow::{anyhow, Context as _};
    use gpui::{size, Timer, WindowBounds};
    use std::{fs, path::PathBuf};
    let args = std::env::args().collect::<Vec<_>>();
    let argument = |name: &str| args.windows(2).find(|a| a[0] == name).map(|a| a[1].clone());
    let output = PathBuf::from(
        argument("--output").context("--output must name a new directory in clip/.tmp")?,
    );
    let run = super::style_fixture::output_directory(&output)?;
    let dark = argument("--theme").as_deref() != Some("light");
    let width = argument("--width")
        .and_then(|v| v.parse::<f32>().ok())
        .unwrap_or(1180.0)
        .clamp(640.0, 1800.0);
    let height = argument("--height")
        .and_then(|v| v.parse::<f32>().ok())
        .unwrap_or(784.0)
        .clamp(604.0, 1100.0);
    let duration = argument("--exit-after-ms")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(12000)
        .clamp(3000, 180000);
    let interactive = args.iter().any(|v| v == "--interactive");
    let smoke = args.iter().any(|v| v == "--smoke");
    let split = args.iter().any(|v| v == "--split");
    let menu_only = args.iter().any(|v| v == "--menu-only");
    cliphost_core::force_headless(true);
    cliphost_core::i18n::set_language(cliphost_core::i18n::LanguageMode::Chinese);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let _guard = runtime.enter();
    let host = Arc::new(
        HostState::open_isolated_visual(
            cliphost_core::AppPaths::from_data_root(run.join("data")),
            29065,
        )
        .map_err(|e| anyhow!(e))?,
    );
    let tokens = DesignTokens::from_json(crate::preview::TOKENS_JSON).map_err(|e| anyhow!(e))?;
    gpui::Application::new().with_assets(crate::DesignAssets).run(move |cx| {
        let build_host = host.clone();
        let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
        let handle = cx.open_window(WindowOptions { titlebar: None, focus: false, show: false,
            window_bounds: Some(WindowBounds::Windowed(bounds)), window_background: gpui::WindowBackgroundAppearance::Opaque,
            ..Default::default() }, move |window, cx| {
                window.set_window_title("File menu dock · isolated native fixture");
                cx.new(|cx| SuperMenuWindow::new(build_host, tokens, dark, cx))
            }).expect("create isolated workspace");
        handle.update(cx, |menu, window, cx| {
            let hwnd = platform::hwnd(window).expect("fixture HWND").0 as isize;
            menu.host.set_super_menu_hwnd(hwnd);
            menu.source_hwnd = hwnd as i64;
            menu.host.menu_create_session_ex("file", "", hwnd as i64, 0);
            menu.sync(menu.host.super_menu_state_detail(), cx);
            menu.browser_fixture = true;
            menu.change_category(Category::File, cx);
            platform::set_geometry(window, None, Some((f64::from(width), f64::from(height)))).expect("fixture geometry");
            platform::set_no_activate(window, !interactive).expect("fixture input style");
            platform::show_no_activate(window).expect("show fixture");
        }).expect("configure workspace fixture");
        let began = Instant::now();
        cx.spawn(async move |cx| {
            let mut opened = false;
            let mut captured = false;
            let capture_path = run.join("dock.png");
            let mut tested = false;
            let mut smoke_result = Value::Null;
            loop {
                Timer::after(Duration::from_millis(120)).await;
                let done = began.elapsed() >= Duration::from_millis(duration);
                let Ok(report) = handle.update(cx, |menu, window, cx| {
                    // Open after the root column has painted, as a ⇢ click would.
                    if !opened && menu_only && began.elapsed() >= Duration::from_millis(900) {
                        opened = true;
                    } else if !opened && began.elapsed() >= Duration::from_millis(900) {
                        opened = true;
                        // Exercise the delayed native browsePath route with
                        // a cascade already painted over the destination.
                        if smoke {
                            menu.columns.push(Column::from_page("fixture".into(), "children", 0., &Value::Null));
                            menu.browser_pending_path = Some("D:\\项目".into());
                            menu.prepared_category = None;
                            menu.prepare_category_input(window, cx).expect("open pending browser");
                        } else {
                            menu.browse_from_menu("D:\\项目".into(), false, window, cx);
                        }
                        if split {
                            menu.browse_from_menu("C:\\Users\\demo\\Documents".into(), true, window, cx);
                        }
                        // Browsing makes the real menu activatable; the fixture stays passive.
                        let _ = platform::set_no_activate(window, !interactive);
                    }
                    if opened && !captured && !smoke && began.elapsed() >= Duration::from_millis(2600) {
                        captured = true;
                        if let Ok(hwnd) = platform::hwnd(window) {
                            if let Err(error) = super::style_fixture::capture(hwnd.0 as isize, &capture_path) {
                                eprintln!("capture failed: {error}");
                            }
                        }
                    }
                    if smoke && opened && !tested && menu.browser_panels.len() == if split { 2 } else { 1 } {
                        tested = true;
                        let first = menu.browser_panels[0].browser.clone();
                        let clean_entry = menu.columns.len() == 1 && menu.browser_pending_path.is_none();
                        menu.browse_from_menu("C:\\Users\\demo\\Documents".into(), true, window, cx);
                        let second = menu.browser_panels.last().unwrap().browser.clone();
                        let first_path = first.read(cx).current_path().to_string();
                        let second_path = second.read(cx).current_path().to_string();
                        let capped = { menu.browse_from_menu("D:\\素材".into(), true, window, cx); menu.browser_panels.len() };
                        let source_preserved = second.read(cx).current_path() == second_path
                            && first.read(cx).current_path() == "D:\\素材";
                        let before_suspend = first.read(cx).current_path().to_owned();
                        menu.suspend_browsers(cx);
                        menu.prepare_browsers(window, cx).expect("resume fixture");
                        let preserved = first.read(cx).current_path() == before_suspend;
                        let last = menu.browser_panels.last().unwrap().id;
                        menu.close_browser(last, window, cx);
                        let one_left = menu.browser_panels.len() == 1;
                        let only = menu.browser_panels[0].id;
                        menu.close_browser(only, window, cx);
                        smoke_result = json!({"independentPaths": first_path != second_path, "atMostTwoPanels": capped == MAX_BROWSER_PANELS,
                            "retainedAfterSuspend": preserved, "closeOneKeepsOther": one_left, "closingAllReturnsToMenu": !menu.browsing(),
                            "rootColumnKept": !menu.columns.is_empty(), "cleanEntry": clean_entry,
                            "returnedToLiveMenu": menu.session.as_ref().is_some_and(|key| menu.current(key)) && menu.text_focus_task.is_none(),
                            "otherPaneKeepsSource": source_preserved});
                        menu.browse_from_menu("D:\\项目".into(), false, window, cx);
                    }
                    menu.maintain_browser_geometry(window, cx);
                    json!({"pid":std::process::id(),"hwnd":platform::hwnd(window).ok().map(|h| h.0 as isize),
                        "clientWidth":f32::from(window.viewport_size().width),"clientHeight":f32::from(window.viewport_size().height),
                        "sessionCurrent":menu.session.as_ref().is_some_and(|key| menu.current(key)),
                        "root":menu.column_rects.borrow().get(&0).map(|r| json!([r.x, r.y, r.width, r.height])),
                        "workspace":menu.browsing().then(|| {
                            let layout = browser_layout((f32::from(window.viewport_size().width), f32::from(window.viewport_size().height)), menu.browser_panels.len() == 2);
                            let r = layout.frame;
                            json!({"frame":[r.x,r.y,r.width,r.height], "stacked":layout.stacked, "paneWidth":layout.pane_width})
                        }),
                        "active":menu.browser_active,"panels":menu.browser_panels.iter().map(|p| json!({"id":p.id,
                            "browser":p.browser.read(cx).diagnostics(cx)})).collect::<Vec<_>>(),
                        "nativeError":platform::take_error(window).ok().flatten(),"smoke":smoke_result,"syntheticFilesystem":true,"isolatedCore":true})
                }) else { break; };
                let _ = fs::write(run.join("report.json"), serde_json::to_vec_pretty(&report).unwrap());
                if done { let _ = cx.update(|cx| cx.quit()); break; }
            }
        }).detach();
    });
    Ok(())
}
