//! Home page of the unified main window. It replaces the former management
//! window's home: commands and window behavior still go through HostState's
//! `mainHostCommand`; navigation to sibling pages is requested from the parent.

use super::*;
use cliphost_core::alinko::{Account, AccountState, Error as AccountError};
use gpui::{ClipboardItem, Div, EventEmitter};

#[cfg(feature = "fusion")]
#[path = "fusion_home.rs"]
mod fusion_home;

/// Asks SettingsWindow to open another page through its save/leave barrier.
pub(super) enum HomeEvent {
    Open(&'static str),
}

impl EventEmitter<HomeEvent> for HomeSettingsPage {}

pub(super) struct HomeSettingsPage {
    host: Arc<HostState>,
    tokens: DesignTokens,
    dark: bool,
    palette: Option<SettingsPalette>,
    status: Value,
    info: Value,
    message: Option<(bool, String)>,
    leave_locked: bool,
    request: u64,
    account: Option<Account>,
    account_state: AccountState,
    active: bool,
    #[cfg(feature = "fusion")]
    management_expanded: bool,
    cloud_status: Value,
    cloud_confirming: bool,
    cloud_saving: bool,
    cloud_error: Option<String>,
    _account_watch: Option<Task<()>>,
    _watch: Task<()>,
}

#[cfg(not(feature = "fusion"))]
const QUICK_OPEN: [(&str, &str, &str, &str); 8] = [
    ("clipboard", "剪贴板", "Clipboard", "clipboard"),
    ("panel", "超级面板", "Panel", "star"),
    ("super", "超级菜单", "Super menu", "list"),
    ("file", "文件菜单", "Files", "file"),
    ("window", "窗口菜单", "Windows", "desktop"),
    ("bookmarks", "书签", "Bookmarks", "link"),
    ("favor", "收藏", "Favorites", "star"),
    ("clipboardMenu", "剪贴板菜单", "Clipboard menu", "paste"),
];

impl HomeSettingsPage {
    pub(super) fn new(
        host: Arc<HostState>,
        tokens: DesignTokens,
        dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Same 500 ms state watch as the former management home.
        let watch = cx.spawn_in(window, async move |this, cx| loop {
            Timer::after(Duration::from_millis(500)).await;
            if this
                .update_in(cx, |this, window, cx| {
                    if !this.active {
                        return;
                    }
                    if window.is_window_active() {
                        this.refresh_cloud_status(cx);
                    }
                    let status = this.host.main_host_state_dto();
                    if status != this.status {
                        this.status = status;
                        cx.notify();
                    }
                })
                .is_err()
            {
                break;
            }
        });
        let account = host.alinko();
        let mut account_state = AccountState::SignedOut(None);
        let account_watch = account.as_ref().map(|account| {
            let mut changes = account.subscribe();
            account_state = changes.borrow_and_update().clone();
            cx.spawn_in(window, async move |this, cx| {
                while changes.changed().await.is_ok() {
                    let state = changes.borrow_and_update().clone();
                    if this.update_in(cx, |this, _, cx| {
                        this.cloud_confirming = false;
                        this.cloud_error = None;
                        this.cloud_status = Value::Null;
                        this.account_state = state;
                        if this.active {
                            this.refresh_cloud_status(cx);
                        }
                        cx.notify();
                    }).is_err() { break; }
                }
            })
        });
        let mut page = Self {
            account,
            account_state,
            active: true,
            #[cfg(feature = "fusion")]
            management_expanded: false,
            cloud_status: Value::Null,
            cloud_confirming: false,
            cloud_saving: false,
            cloud_error: None,
            _account_watch: account_watch,
            status: host.main_host_state_dto(),
            host,
            tokens,
            dark,
            palette: None,
            info: Value::Null,
            message: None,
            leave_locked: false,
            request: 0,
            _watch: watch,
        };
        page.refresh(window, cx);
        page
    }

    pub(super) fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active = true;
        self.refresh_cloud_status(cx);
        self.request = self.request.wrapping_add(1);
        let request = self.request;
        let host = self.host.clone();
        cx.spawn_in(window, async move |this, cx| {
            let info = cx.background_executor().spawn(async move { host.app_info() }).await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.request == request {
                    this.info = info;
                    this.status = this.host.main_host_state_dto();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.active == active {
            return;
        }
        self.active = active;
        self.cloud_confirming = false;
        if active {
            self.refresh_cloud_status(cx);
            cx.notify();
        }
    }

    fn refresh_cloud_status(&mut self, cx: &mut Context<Self>) {
        if matches!(self.account_state, AccountState::SignedIn(_)) {
            let status = self.host.account_favorites_status();
            if self.cloud_status != status {
                self.cloud_status = status;
                self.cloud_error = None;
                cx.notify();
            }
        }
    }

    pub(super) fn set_design_tokens(
        &mut self,
        tokens: DesignTokens,
        dark: bool,
        palette: Option<SettingsPalette>,
        cx: &mut Context<Self>,
    ) {
        self.tokens = tokens;
        self.dark = dark;
        self.palette = palette;
        cx.notify();
    }

    pub(super) fn set_leave_locked(&mut self, locked: bool, cx: &mut Context<Self>) {
        if self.leave_locked != locked {
            self.leave_locked = locked;
            cx.notify();
        }
    }

    fn command(&mut self, body: Value, window: &mut Window, cx: &mut Context<Self>) {
        if self.leave_locked {
            return;
        }
        let host = self.host.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { host.chrome_web_action(&body) })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.message = (result["ok"] == false).then(|| (true, string(&result, "error")));
                this.status = this.host.main_host_state_dto();
                cx.notify();
            });
        })
        .detach();
    }

    fn host_command(&mut self, command: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.command(json!({"kind": "mainHostCommand", "command": command}), window, cx);
    }

    fn quick_open(&mut self, menu: &str, window: &mut Window, cx: &mut Context<Self>) {
        match menu {
            "clipboard" => self.host_command("openClipboard", window, cx),
            "panel" => self.host_command("openPanel", window, cx),
            _ => {
                let menu = if menu == "clipboardMenu" { "clipboard" } else { menu };
                self.command(json!({"kind": "mainHostCommand", "command": "openMenu", "menu": menu}), window, cx);
            }
        }
    }

    fn copy_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.leave_locked {
            return;
        }
        let host = self.host.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_executor().spawn(async move { host.latest_log() }).await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.message = Some(match result {
                    Ok(log) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(string(&log, "text")));
                        (false, tr("已复制最新日志到剪贴板", "Latest log copied to the clipboard.").into())
                    }
                    Err(error) => (true, error),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn version(&self) -> String {
        let host = &self.info["clipHost"];
        let version = if host["fileVersion"].is_null() { &host["assemblyVersion"] } else { &host["fileVersion"] };
        version.as_str().unwrap_or_default().to_string()
    }

    fn icon(&self, name: &str) -> SharedString {
        self.tokens.icons.get(name).cloned().unwrap_or_default().into()
    }

    fn button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        danger: bool,
        t: &ThemeTokens,
        palette: SettingsPalette,
    ) -> gpui::Stateful<Div> {
        let s = &self.tokens.settings;
        div()
            .id(id.into())
            .h(px(s.control_height))
            .px(px(10.0))
            .flex_none()
            .flex()
            .items_center()
            .rounded(px(8.0))
            .border_1()
            .border_color(palette.control_border)
            .bg(palette.control)
            .text_size(px(12.0))
            .text_color(color(if danger { &t.error } else { &t.text_secondary }))
            .when(!self.leave_locked, |button| {
                button.cursor_pointer().hover(|style| style.bg(palette.control_hover))
            })
            .when(self.leave_locked, |button| button.opacity(0.45))
            .child(label.into())
    }

    #[cfg(not(feature = "fusion"))]
    fn tile(
        &self,
        id: &'static str,
        icon: &str,
        title: &'static str,
        detail: &'static str,
        t: &ThemeTokens,
        palette: SettingsPalette,
    ) -> gpui::Stateful<Div> {
        let s = &self.tokens.settings;
        div()
            .id(SharedString::from(format!("home-tile-{id}")))
            .flex_1()
            .min_w(px(144.0))
            .min_h(px(48.0))
            .px(px(12.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(px(s.card_radius))
            .border_1()
            .border_color(palette.card_border)
            .bg(palette.card)
            .cursor_pointer()
            .hover(|style| style.bg(palette.row_hover).border_color(palette.control_hover_border))
            .child(svg().path(self.icon(icon)).size(px(18.0)).flex_none().text_color(color(&t.accent)))
            .child(div().flex_1().min_w_0().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(title))
            .child(svg().path(self.icon("chevron-right")).size(px(12.)).flex_none().text_color(color(&t.text_muted)))
            .tooltip(settings_help(detail.into(), t.clone()))
    }

    fn account_actions(&self, t: &ThemeTokens, palette: SettingsPalette, cx: &Context<Self>) -> Div {
        let enabled = self.account.is_some() && !self.leave_locked;
        let accent = color(&t.accent);
        let button = |id: &'static str, label: &'static str, action: fn(&Account)| {
            let mut controls = palette;
            if matches!(self.account_state, AccountState::SignedOut(_)) {
                controls.control_hover = accent.opacity(0.9);
            }
            self.button(id, label, false, t, controls)
                .when(!enabled, |button| button.cursor_default())
                .when(enabled, |button| button.on_click(cx.listener(move |this, _, _, _| {
                    if !this.leave_locked {
                        if let Some(account) = &this.account { action(account); }
                    }
                })))
        };
        let mut actions = div().min_w_0().flex().items_center().flex_wrap().gap(px(10.));
        if let AccountState::SignedIn(id) | AccountState::Offline(id) = &self.account_state {
            let hint = tr("在「跨设备」中管理剪贴板同步", "Manage clipboard sync under Devices");
            actions = actions.child(div().id("home-account-name").min_w_0().max_w(px(160.))
                .truncate().text_size(px(13.)).child(id.display_name.clone())
                .tooltip(settings_help(format!("{}\n{hint}", id.display_name), t.clone())));
        }
        match self.account_state {
            AccountState::SignedOut(_) => {
                actions = actions.child(button("alinko-login", tr("登录", "Sign in"), Account::sign_in)
                    .bg(accent).border_color(accent).text_color(gpui::white())
                    .tooltip(settings_help(tr(
                        "可在浏览器中登录或用邮箱注册。登录后自动查找同账号设备，云端收藏和剪贴板同步可分别开启。",
                        "Sign in or register by email in your browser to discover your devices. Favorites and clipboard sync are optional and independent."
                    ).into(), t.clone())));
            }
            AccountState::WaitingForBrowser => {
                actions = actions.child(button("alinko-cancel", tr("取消登录", "Cancel sign-in"), Account::cancel));
            }
            AccountState::SignedIn(_) | AccountState::Offline(_) | AccountState::StorageError => {
                if !matches!(self.account_state, AccountState::SignedIn(_)) {
                    actions = actions.child(button("alinko-retry", tr("重试", "Retry"), Account::retry));
                }
                let label = if matches!(self.account_state, AccountState::StorageError) {
                    tr("清除本机登录", "Clear local session")
                } else {
                    tr("退出登录", "Sign out")
                };
                actions = actions.child(button("alinko-logout", label, Account::sign_out));
            }
            _ => {}
        }
        actions
    }

    fn cloud_editor_button(
        &self,
        t: &ThemeTokens,
        palette: SettingsPalette,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let available = self.active && !self.leave_locked;
        let accent = color(&t.accent);
        let mut controls = palette;
        if !available {
            controls.control_hover = palette.control;
        } else if !self.cloud_confirming {
            controls.control_hover = accent.opacity(0.9);
        }
        let hint = if self.cloud_status["enabled"] == true {
            tr("在浏览器中使用 Alinko 账号。保存的修改会同步到已开启同步的电脑。", "Use your Alinko account in the browser. Saved changes sync to computers with sync enabled.")
        } else {
            tr("在浏览器中使用 Alinko 账号。首次上传本机收藏，请先开启同步。", "Use your Alinko account in the browser. Enable sync to upload local favorites for the first time.")
        };
        let editor = self.button("cloud-favorites-editor",
            tr("打开云端编辑器", "Open cloud editor"),
            false, t, controls).tooltip(settings_help(hint.into(), t.clone()));
        if available {
            editor.when(!self.cloud_confirming, |button| button.bg(accent).border_color(accent).text_color(gpui::white()))
                .on_click(cx.listener(|this, _, _, cx| {
                    crate::favorites::open_cloud_editor(&this.host, cx)
                }))
        } else {
            editor.cursor_default().opacity(0.6)
        }
    }

    fn cloud_card(&self, t: &ThemeTokens, palette: SettingsPalette, cx: &Context<Self>) -> Div {
        let s = &self.tokens.settings;
        let mut actions = None;
        let mut confirmation = None;
        let mut error = None;
        let detail = match &self.account_state {
            AccountState::SignedIn(_) if self.cloud_status["boundToOther"] == true => {
                tr("本机收藏已绑定其他账号，请切回原账号。", "Switch to the account linked to these favorites.").into()
            }
            AccountState::SignedIn(id) => {
                let (sync, review) = self.cloud_actions(&id.subject, t, palette, cx);
                actions = Some(sync.child(self.cloud_editor_button(t, palette, cx)));
                confirmation = review;
                error = self.cloud_error.as_deref().or_else(|| self.cloud_status["error"].as_str());
                cloud_summary(&self.cloud_status, self.cloud_saving)
            }
            AccountState::Loading => tr("正在恢复登录…", "Restoring your session…").into(),
            AccountState::WaitingForBrowser => tr("请在浏览器中登录或注册，5 分钟内有效。", "Sign in or register in your browser within 5 minutes.").into(),
            AccountState::Connecting => tr("正在验证账号…", "Verifying account…").into(),
            AccountState::SigningOut => tr("正在退出…", "Signing out…").into(),
            AccountState::Offline(_) => tr("无法连接 Alinko，已保留本机登录信息。", "Alinko is offline. Your local session is saved.").into(),
            AccountState::StorageError => tr("无法读取或保存登录信息，请重试或清除本机登录。", "Cannot access saved credentials. Retry or clear the local session.").into(),
            AccountState::SignedOut(Some(e)) => account_message(*e).into(),
            AccountState::SignedOut(None) => tr("登录后可同步和在线编辑收藏", "Sign in to sync and edit favorites online").into(),
        };
        let help = div().id("cloud-favorites-help").size(px(16.)).flex_none()
            .flex().items_center().justify_center().rounded_full().border_1()
            .border_color(palette.control_border).text_size(px(11.)).text_color(color(&t.text_muted))
            .cursor_pointer().child("?").tooltip(settings_help(cloud_help(), t.clone()));
        let info = div().flex_1().min_w(px(226.)).flex().items_center().gap(px(10.))
            .child(svg().path(self.icon("cloud")).size(px(20.)).flex_none().text_color(color(&t.accent)))
            .child(widgets::label_column(false)
                .child(widgets::label(false, t)
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(tr("云端收藏", "Cloud favorites")))
                    .child(help))
                .child(widgets::description(palette).child(detail)));
        let row = widgets::row(true, false, s)
            .child(div().w_full().min_w_0().flex().items_center().flex_wrap().gap_x(px(12.)).gap_y(px(8.))
                .child(info).children(actions))
            .children(error.filter(|text| !text.is_empty()).into_iter()
                .map(|text| widgets::description(palette).text_color(color(&t.error)).child(text.to_owned())));
        let rows = std::iter::once(row).chain(confirmation).map(IntoElement::into_any_element);
        widgets::card(rows, s, palette)
    }

    fn save_cloud_command(&mut self, subject: String, command: &'static str, cx: &mut Context<Self>) {
        self.cloud_confirming = false;
        self.cloud_saving = true;
        let host = self.host.clone();
        cx.spawn(async move |this, cx| {
            let expected = subject.clone();
            let result = cx.background_executor()
                .spawn(async move { host.account_favorites_command(&expected, command) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.cloud_saving = false;
                if matches!(&this.account_state, AccountState::SignedIn(id) if id.subject == subject) {
                    this.refresh_cloud_status(cx);
                    this.cloud_error = result.err();
                }
                cx.notify();
            });
        }).detach();
    }

    fn cloud_actions(
        &self,
        subject: &str,
        t: &ThemeTokens,
        palette: SettingsPalette,
        cx: &Context<Self>,
    ) -> (Div, Option<Div>) {
        let status = &self.cloud_status;
        let enabled = status["enabled"] == true;
        let running = status["running"] == true;
        let bound = status["bound"] == true;
        let button = |command: &'static str, label: &'static str| {
            let subject = subject.to_owned();
            let mut controls = palette;
            if command == "enable" {
                controls.control_hover = color(&t.accent).opacity(0.9);
            }
            self.button(format!("cloud-favorites-{command}"), label, false, t, controls)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.leave_locked || !this.active || this.cloud_saving
                        || !matches!(&this.account_state, AccountState::SignedIn(id) if id.subject == subject)
                    {
                        return;
                    }
                    this.cloud_error = None;
                    match command {
                        "review" => this.cloud_confirming = true,
                        "cancel" => this.cloud_confirming = false,
                        "enable" if !this.cloud_confirming => return,
                        _ => this.save_cloud_command(subject.clone(), command, cx),
                    }
                    cx.notify();
                }))
        };
        let mut actions = div().min_w_0().ml_auto().flex().flex_wrap().justify_end().gap(px(6.));
        if self.cloud_saving {
            return (actions, None);
        }
        if enabled {
            if !running {
                actions = actions.child(button("sync", tr("立即同步", "Sync now")));
            }
            actions = actions.child(button("disable", tr("暂停同步", "Pause")));
        } else if self.cloud_confirming {
            let accent = color(&t.accent);
            let buttons = div().flex().flex_wrap().justify_end().gap(px(6.))
                .child(button("cancel", tr("取消", "Cancel")))
                .child(button("enable", tr("确认合并并同步", "Merge and sync"))
                    .bg(accent).border_color(accent).text_color(gpui::white()));
            let review = widgets::row(true, false, &self.tokens.settings)
                .child(widgets::description(palette).child(tr(
                    "首次合并保留两端独有的收藏。同一收藏夹沿用云端名称和归属，合并成员。不同正文保留副本。之后自动双向同步，云端由服务端加密保存。",
                    "First sync keeps items unique to either device. Matching folders use the cloud name and parent and combine their members. Conflicting content is kept as a copy. Two-way sync follows, with server-side encryption."
                )))
                .child(buttons);
            return (actions, Some(review));
        } else {
            let label = if bound { tr("恢复同步", "Resume sync") } else { tr("开启同步", "Enable sync") };
            actions = actions.child(button("review", label));
        }
        (actions, None)
    }
}

fn cloud_summary(status: &Value, saving: bool) -> String {
    if saving {
        return tr("正在更新同步设置…", "Updating sync settings…").into();
    }
    let enabled = status["enabled"] == true;
    if enabled && status["running"] == true {
        return tr("正在同步…", "Syncing…").into();
    }
    if !enabled && status["bound"] != true {
        return tr("未开启同步", "Sync off").into();
    }
    let paused = tr("已暂停", "Paused");
    let Some(last_sync) = status["lastSync"].as_str().filter(|s| !s.is_empty()) else {
        return if enabled { tr("自动同步已开启", "Auto-sync on") } else { paused }.into();
    };
    let count = status["count"].as_u64().unwrap_or_default();
    let last = cliphost_core::trf!("上次同步 {last_sync} · {count} 项", "Last synced {last_sync} · {count} items");
    if enabled { last } else { format!("{paused} · {last}") }
}

fn cloud_help() -> String {
    let limits = cliphost_core::webdav_favorites::Limits::account();
    let max_items = limits.max_items;
    let max_total = limits.max_total_bytes / (1024 * 1024);
    let max_file = limits.max_file_bytes / (1024 * 1024);
    cliphost_core::trf!(
        "同步收藏、目录、图片和富文本内嵌资源，普通文件仅同步路径。本机收藏只绑定一个账号，暂停或退出登录后仍保留。\n最多 {max_items} 项 · 附件上限 {max_total} MiB · 单个上限 {max_file} MiB",
        "Sync favorites, folders, images and embedded resources. Other files sync as paths. The local library stays linked to one account and is kept when you pause or sign out.\nUp to {max_items} items · {max_total} MiB of attachments · {max_file} MiB per file"
    )
}

fn account_message(error: AccountError) -> &'static str {
    match error {
        AccountError::Browser => tr("无法打开浏览器或接收登录结果，请重试。", "Cannot open the browser or receive the sign-in result. Try again."),
        AccountError::Timeout => tr("登录已超时，请重新登录。", "Sign-in timed out. Try again."),
        AccountError::Denied => tr("未获得登录授权。", "Authorization was declined."),
        AccountError::Network => tr("无法连接账号中心，请检查网络后重试。", "Cannot reach Alinko. Check your network and retry."),
        AccountError::Expired => tr("登录已过期，请重新登录。", "Session expired. Sign in again."),
        AccountError::LocalLogoutOnly => tr("已在本机退出，未能在账号中心撤销会话。", "Signed out locally. Could not revoke the session on Alinko."),
        _ => tr("账号验证失败，请检查系统时间后重新登录。", "Account verification failed. Check the system clock and retry."),
    }
}

impl Render for HomeSettingsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.tokens.theme(self.dark).clone();
        let s = self.tokens.settings.clone();
        let palette = self.palette.unwrap_or_else(|| SettingsPalette::new(&t));
        let version = self.version();
        #[cfg(feature = "fusion")]
        let badge = tr("融合版", "Fusion");
        #[cfg(not(feature = "fusion"))]
        let badge = tr("剪贴板监听中", "Capturing");
        let header = rsx! {
            <div w_full flex_none flex flex_wrap items_center justify_between gap={px(8.0)}>
                <div flex items_center flex_wrap gap={px(10.0)}>
                    <div text_size={px(18.0)} font_weight={FontWeight::SEMIBOLD}>{if cfg!(feature = "fusion") {tr("工作台", "Workspace")}else{"EaClip"}}</div>
                    {widgets::description(palette).child(version)}
                    <div h={px(20.0)} px={px(8.0)} flex items_center gap={px(5.0)} rounded_full
                        bg={color(&t.accent).opacity(0.12)} text_size={px(11.0)}
                        text_color={color(&t.accent)}>
                        <div size={px(6.0)} rounded_full bg={color(&t.accent)} />
                        {badge}
                    </div>
                </div>
                {self.account_actions(&t, palette, cx)}
            </div>
        };
        #[cfg(not(feature = "fusion"))]
        let tiles = rsx! { <div w_full flex flex_wrap gap={px(8.0)} /> }
            .child(self.tile("clipboard", "clipboard", tr("剪贴板设置", "Clipboard settings"),
                tr("调整粘贴方式、历史上限和列表显示", "Adjust pasting, history and list display"), &t, palette)
                .on_click(cx.listener(|this, _, _, cx| if !this.leave_locked { cx.emit(HomeEvent::Open("clip")) })))
            .child(self.tile("devices", "laptop", tr("跨设备", "Devices"),
                tr("连接设备与同步剪贴板", "Connect devices and sync clipboard"), &t, palette)
                .on_click(cx.listener(|this, _, _, cx| if !this.leave_locked { cx.emit(HomeEvent::Open(DEVICES_PAGE)) })))
            .child(self.tile("update", "refresh", tr("软件更新", "Updates"),
                tr("检查与安装新版本", "Check and install updates"), &t, palette)
                .on_click(cx.listener(|this, _, _, cx| if !this.leave_locked { cx.emit(HomeEvent::Open(UPDATE_PAGE)) })));

        // Wrap in groups of four so the last shortcut never occupies a row by itself.
        #[cfg(not(feature = "fusion"))]
        let launch = rsx! { <div w_full flex flex_wrap gap={px(2.0)} p={px(4.0)} /> }
            .children(QUICK_OPEN.chunks(4).map(|group| {
                let shortcuts = group.iter().map(|&(menu, zh, en, icon)| {
                    div()
                        .id(SharedString::from(format!("home-open-{menu}")))
                        .flex_1()
                        .min_w_0()
                        .h(px(64.0))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(6.0))
                        .rounded(px(8.0))
                        .text_center()
                        .text_size(px(12.0))
                        .text_color(color(&t.text_secondary))
                        .cursor_pointer()
                        .hover(|style| style.bg(palette.control_hover))
                        .child(svg().path(self.icon(icon)).size(px(18.0)).text_color(color(&t.text_secondary)))
                        .child(tr(zh, en))
                        .on_click(cx.listener(move |this, _, window, cx| this.quick_open(menu, window, cx)))
                });
                div().flex_1().min_w_0().flex_basis(px(300.)).flex().gap(px(2.)).children(shortcuts)
            }));

        let show_tray = self.status["showTrayIcon"] != false;
        let background = self.status["closeBehavior"] != "ExitApplication";
        let knob = (s.switch_height - 6.0).max(1.0);
        let travel = (s.switch_width - 6.0 - knob).max(0.0);
        let tray_switch = div()
            .id("home-tray-switch")
            .flex_none()
            .w(px(s.switch_width))
            .h(px(s.switch_height))
            .rounded_full()
            .border_1()
            .border_color(if show_tray { color(&t.accent) } else { palette.control_border })
            .p(px(2.0))
            .flex()
            .bg(color(if show_tray { &t.accent } else { &t.tertiary }))
            .child(div().relative().left(px(if show_tray { travel } else { 0.0 })).flex_none().size(px(knob))
                .rounded_full().bg(if show_tray { gpui::white() } else { color(&t.text_muted) }))
            .when(!self.leave_locked, |switch| switch.cursor_pointer())
            .on_click(cx.listener(move |this, _, window, cx| this.command(
                json!({"kind": "mainHostCommand", "command": "setShowTrayIcon", "show": !show_tray}), window, cx)));
        let close_choice = widgets::segmented(palette).flex_none().children([
            ("minimizeToTray", if show_tray { tr("缩小到托盘", "Minimize to tray") } else { tr("在后台运行", "Keep running") }),
            ("exitApplication", tr("退出程序", "Quit")),
        ].into_iter().map(|(behavior, label)| {
            let active = background == (behavior == "minimizeToTray");
            div()
                .id(SharedString::from(format!("home-close-{behavior}")))
                .min_h(px(s.chip_height))
                .px(px(s.chip_padding_x))
                .py(px(3.0))
                .flex()
                .items_center()
                .rounded(px(5.0))
                .text_size(px(13.0))
                .text_color(color(if active { &t.text } else { &t.text_secondary }))
                .when(active, |chip| chip.bg(palette.control_hover).font_weight(FontWeight::SEMIBOLD))
                .when(!active && !self.leave_locked, |chip| chip.cursor_pointer().hover(|style| style.bg(palette.control_hover)))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| this.command(
                    json!({"kind": "mainHostCommand", "command": "setCloseBehavior", "behavior": behavior}), window, cx)))
        }));
        let row = |label: &'static str, control: AnyElement| {
            widgets::row(false, false, &s)
                .child(widgets::label_column(false).child(widgets::label(false, &t).child(label)))
                .child(control)
                .into_any_element()
        };
        let behavior = widgets::card([
            row(tr("显示托盘图标", "Tray icon"), tray_switch.into_any_element()),
            row(tr("关闭主界面时", "On close"), close_choice.into_any_element()),
        ], &s, palette);

        let runtime = widgets::card([
            row(tr("首次使用引导", "Getting started"),
                self.button("home-onboarding", tr("打开引导", "Open setup"), false, &t, palette)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.leave_locked {
                            if let Err(error) = onboarding::open(this.host.clone(), false, cx) {
                                this.message = Some((true, error));
                                cx.notify();
                            }
                        }
                    })).into_any_element()),
            row(tr("本地命令接口", "Local command interface"),
                widgets::description(palette).child(crate::management::local_command_status(&self.status)).into_any_element()),
            row(tr("遇到问题时查看日志", "View logs to investigate a problem"), rsx! { <div flex flex_wrap justify_end gap={px(6.0)} /> }
                .child(self.button("home-log", tr("查看日志", "View log"), false, &t, palette)
                    .on_click(cx.listener(|this, _, window, cx| this.host_command("openLog", window, cx))))
                .child(self.button("home-copy-log", tr("复制日志", "Copy log"), false, &t, palette)
                    .on_click(cx.listener(|this, _, window, cx| this.copy_log(window, cx))))
                .into_any_element()),
            row(tr("重启或退出 EaClip", "Restart or quit EaClip"), rsx! { <div flex flex_wrap justify_end gap={px(6.0)} /> }
                .child(self.button("home-restart", tr("重启", "Restart"), false, &t, palette)
                    .on_click(cx.listener(|this, _, window, cx| this.host_command("restart", window, cx))))
                .child(self.button("home-exit", tr("退出", "Exit"), true, &t, palette)
                    .on_click(cx.listener(|this, _, window, cx| this.host_command("exit", window, cx))))
                .into_any_element()),
        ], &s, palette);

        let top = div().w_full().min_w_0().flex_none().flex().flex_col().gap(px(12.)).child(header);
        #[cfg(feature = "fusion")]
        let top = top.child(self.workspace(&t, palette, cx));
        let page = rsx! { <div w_full min_w_0 flex_none flex flex_col gap={px(20.0)} text_color={color(&t.text)} /> }
            .child(top.child(self.cloud_card(&t, palette, cx)))
            .children(self.message.as_ref().map(|(error, message)| {
                widgets::note(message.clone(), palette).text_color(color(if *error { &t.error } else { &t.accent }))
            }));
        #[cfg(not(feature = "fusion"))]
        let page = page
            .child(tiles)
            .child(widgets::section(tr("快捷打开", "Quick open"), &s, &t)
                .child(widgets::card([launch.into_any_element()], &s, palette)));
        #[cfg(feature = "fusion")]
        let (page, expanded) = (page.child(self.workspace_footer(&t, palette, cx)), self.management_expanded);
        #[cfg(not(feature = "fusion"))]
        let expanded = true;
        page.when(expanded,|page|page
            .child(widgets::section(tr("托盘与关闭", "Tray & close"), &s, &t).child(behavior))
            .child(widgets::section(tr("程序管理", "App"), &s, &t).child(runtime)))
    }
}

fn string(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_summary_prioritizes_current_state_over_previous_sync() {
        let mut status = json!({"bound": true, "enabled": true, "lastSync": "12-13 03:01:27", "count": 39});
        let synced = cloud_summary(&status, false);
        assert!(synced.contains("12-13 03:01:27") && synced.contains("39"));

        status["running"] = json!(true);
        assert_eq!(cloud_summary(&status, false), tr("正在同步…", "Syncing…"));
        assert_eq!(cloud_summary(&status, true), tr("正在更新同步设置…", "Updating sync settings…"));

        status["enabled"] = json!(false);
        let paused = cloud_summary(&status, false);
        assert!(paused.starts_with(tr("已暂停", "Paused")) && paused.contains(&synced));
        status["bound"] = json!(false);
        assert_eq!(cloud_summary(&status, false), tr("未开启同步", "Sync off"));
    }
}
