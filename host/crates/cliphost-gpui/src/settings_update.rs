//! An application-owned update session survives closing or changing settings.
//! Network, package verification and helper startup never run in a GPUI render.

use super::*;
use crate::management::{version_info, CHANGELOG_URL, FEEDBACK_URL, PROJECT_URL, SITE_URL};
use crate::markdown::{https_link, MarkdownPalette, MarkdownView};
use crate::panel::css_mix;
use cliphost_updater::{PreparedUpdate, UpdateConfig, UpdatePhase, UpdateService, UpdateSnapshot};
use gpui::{Div, Stateful};
use std::path::PathBuf;
use std::sync::LazyLock;
use tokio::sync::watch;

#[path = "update_schedule.rs"]
mod schedule;

// The current feed serves Windows x64 archives even for checks without installation.
const IN_APP_UPDATES: bool = !cfg!(target_os = "macos");
pub(super) const RELEASE_NOTES_ROUTE: &str = "/main/settings/about/release-notes";

static UPDATE_RUNTIME: OnceLock<Arc<UpdateRuntime>> = OnceLock::new();

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TitlebarUpdate {
    pub version: String,
    pub phase: UpdatePhase,
    pub percent: Option<u8>,
}

impl TitlebarUpdate {
    pub fn busy(&self) -> bool {
        !matches!(self.phase, UpdatePhase::Available | UpdatePhase::Error)
    }

    pub fn tooltip(&self) -> String {
        let hint = match (self.phase, self.percent) {
            (UpdatePhase::Available, _) => tr(
                "查看说明并下载更新，完成后自动重启",
                "View notes, download and restart automatically",
            ),
            (UpdatePhase::Error, _) => tr("更新未完成，点击重试并重启", "Update failed. Retry and restart"),
            (UpdatePhase::Ready, _) => tr("正在准备重启…", "Preparing to restart…"),
            (UpdatePhase::Downloading, Some(percent)) => {
                return format!("{} · {} · {percent}%", self.version, tr("正在下载更新", "Downloading"));
            }
            (phase, _) => phase_label(phase),
        };
        format!("{} · {hint}", self.version)
    }

    fn set_progress(&mut self, phase: UpdatePhase, percent: Option<u8>) -> bool {
        if self.phase == phase && self.percent == percent {
            return false;
        }
        self.phase = phase;
        self.percent = percent;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn opening_about_on_macos_leaves_the_windows_update_service_stopped() {
        let runtime = Arc::new(UpdateRuntime {
            state: Mutex::new(UpdateRuntimeState {
                service: None,
                busy: false,
                error: None,
                prepared: None,
                awaiting_exit: false,
            }),
            executable: PathBuf::new(),
            data_root: PathBuf::new(),
            api_port: 0,
        });
        runtime.start_initialization();
        let state = runtime.state.lock().unwrap();
        assert!(!state.busy && state.service.is_none() && state.error.is_none());
    }

    #[test]
    fn release_notes_only_auto_expand_for_a_new_offer() {
        use UpdatePhase::*;
        let mut notes = NotesDisclosure::default();
        notes.sync(Some("1.2.3"), UpToDate, false);
        assert!(!notes.expanded);
        notes.sync(Some("1.2.4"), Available, false);
        assert!(notes.expanded);
        notes.expanded = false;
        for phase in [Checking, Available, Downloading, Verifying, Error] {
            notes.sync(Some("1.2.4"), phase, false);
            assert!(!notes.expanded);
        }
        notes.sync(Some("1.2.5"), Available, false);
        assert!(notes.expanded);
    }

    #[test]
    fn titlebar_reveals_notes_once_even_if_download_started_before_navigation() {
        use UpdatePhase::*;
        for phase in [Available, Downloading, Verifying, Ready, Installing, Error] {
            let mut notes = NotesDisclosure::default();
            notes.sync(Some("1.2.4"), phase, true);
            assert!(notes.expanded);
            notes.expanded = false;
            notes.sync(Some("1.2.4"), phase, false);
            assert!(!notes.expanded);
            // Reusing an open window, including on retry, reveals the same version again.
            notes.sync(Some("1.2.4"), phase, true);
            assert!(notes.expanded);
        }
    }

    #[test]
    fn update_summary_prioritizes_restart_and_errors_over_an_offer() {
        let mut snapshot = UpdateSnapshot {
            phase: UpdatePhase::Available,
            current_version: "1.0.0".into(),
            latest_version: Some("2.0.0".into()),
            downloaded_bytes: 0,
            total_bytes: None,
            message: String::new(),
            install_allowed: false,
            install_path: PathBuf::new(),
            data_root: PathBuf::new(),
            release_url: None,
            release_notes: None,
        };
        assert!(update_status(Some(&snapshot), false, false).contains("2.0.0"));
        snapshot.phase = UpdatePhase::Downloading;
        let downloading = update_status(Some(&snapshot), false, false);
        assert!(downloading.contains("2.0.0"));
        assert!(downloading.contains(tr("自动重启", "restart automatically")));
        assert_eq!(update_status(Some(&snapshot), false, true), phase_label(UpdatePhase::Installing));
        let failed = update_status(Some(&snapshot), true, false);
        assert!(failed.contains(phase_label(UpdatePhase::Error)));
        assert!(failed.contains("2.0.0"));
        snapshot.phase = UpdatePhase::Idle;
        snapshot.message = "previous installation result".into();
        assert_eq!(update_status(Some(&snapshot), false, false), snapshot.message);
    }

    #[test]
    fn checking_and_unmeasured_downloads_do_not_show_a_fixed_percentage() {
        use UpdatePhase::*;
        for (phase, done, total) in [
            (Checking, 42, Some(100)),
            (Downloading, 0, Some(100)),
            (Downloading, 42, None),
            (Downloading, 42, Some(0)),
        ] {
            let progress = UpdateProgress::new(phase, done, total).unwrap();
            assert_eq!(progress.fraction, None);
            assert!(!progress.label.unwrap_or_default().contains('%'));
        }
        assert!(UpdateProgress::new(Available, 0, Some(100)).is_none());
        assert!(UpdateProgress::new(Error, 42, Some(100)).is_none());
    }

    #[test]
    fn download_progress_uses_bytes_and_completes_at_verification() {
        use UpdatePhase::*;
        let download = UpdateProgress::new(Downloading, 21 << 20, Some(50 << 20)).unwrap();
        assert_eq!(download.fraction, Some(0.42));
        assert_eq!(download.label.as_deref(), Some("42% · 21.0 / 50.0 MB"));
        let almost = UpdateProgress::new(Downloading, 999, Some(1000)).unwrap();
        assert!(almost.label.unwrap().starts_with("99%"));
        assert_eq!(
            UpdateProgress::new(Verifying, 42, None).unwrap().fraction,
            Some(1.0)
        );
    }

    #[test]
    fn titlebar_only_notifies_for_visible_changes_and_clears_stale_percentages() {
        let mut notice = TitlebarUpdate {
            version: "1.2.3".into(),
            phase: UpdatePhase::Available,
            percent: None,
        };
        assert!(!notice.busy());
        assert!(notice.set_progress(UpdatePhase::Downloading, None));
        assert!(notice.busy());
        assert!(!notice.tooltip().contains('%'));
        assert!(notice.set_progress(UpdatePhase::Downloading, Some(42)));
        assert!(notice.tooltip().contains("42%"));
        assert!(!notice.set_progress(UpdatePhase::Downloading, Some(42)));
        assert!(notice.set_progress(UpdatePhase::Downloading, None)); // mirror retry
        assert!(!notice.tooltip().contains('%'));
        assert!(notice.set_progress(UpdatePhase::Downloading, Some(100)));
        for phase in [UpdatePhase::Verifying, UpdatePhase::Ready, UpdatePhase::Installing] {
            assert!(notice.set_progress(phase, None));
            assert!(notice.busy());
            assert!(!notice.tooltip().contains('%'));
        }
        assert!(notice.set_progress(UpdatePhase::Error, None));
        assert!(!notice.busy());
    }
}

// The titlebar can be created before the service, or reopened long after a
// successful check. Keep the latest offer without polling or starting a check.
static TITLEBAR_UPDATE: LazyLock<watch::Sender<Option<TitlebarUpdate>>> =
    LazyLock::new(|| watch::Sender::new(None));

pub(crate) fn subscribe_titlebar_update() -> watch::Receiver<Option<TitlebarUpdate>> {
    TITLEBAR_UPDATE.subscribe()
}

pub(crate) fn apply_titlebar_update(host: Arc<HostState>, version: &str) {
    if let Some(runtime) = UPDATE_RUNTIME.get() {
        runtime.start_action(UpdateAction::Apply, host, false, Some(version));
    }
}

/// Owned by NativeHost's runtime, independent of whether settings is open.
pub(crate) async fn run_automatic_update_checks(host: Arc<HostState>) {
    if !IN_APP_UPDATES {
        return;
    }
    let updater = OnceLock::<Arc<UpdateRuntime>>::new();
    schedule::run(
        host.subscribe_auto_check_updates(),
        || {
            if host.health()["windowRuntimeReady"] != true {
                return false;
            }
            let runtime = updater.get_or_init(|| UpdateRuntime::shared(&host));
            // Initialization is asynchronous. Do not consume the startup check
            // while its service is absent; an existing manual check can coalesce.
            runtime.state.lock().unwrap().service.is_some()
        },
        || {
            if let Some(runtime) = updater.get() {
                runtime.start_automatic_check(host.clone());
            }
        },
        schedule::STARTUP_DELAY,
        schedule::CHECK_INTERVAL,
    )
    .await;
}

struct UpdateRuntime {
    state: Mutex<UpdateRuntimeState>,
    executable: PathBuf,
    data_root: PathBuf,
    api_port: u16,
}

struct UpdateRuntimeState {
    service: Option<Arc<UpdateService>>,
    busy: bool,
    error: Option<String>,
    prepared: Option<Arc<PreparedUpdate>>,
    awaiting_exit: bool,
}

#[derive(Clone, Copy)]
enum UpdateAction {
    Check,
    Apply,
}

impl UpdateRuntimeState {
    fn installable_version(&self) -> Option<String> {
        self.service.as_ref()?.installable_version()
    }

    fn publish_titlebar(&self, phase: UpdatePhase) {
        let notice = self.installable_version().map(|version| TitlebarUpdate {
            version,
            phase,
            percent: None,
        });
        TITLEBAR_UPDATE.send_replace(notice);
    }
}

impl UpdateRuntime {
    fn shared(host: &HostState) -> Arc<Self> {
        UPDATE_RUNTIME
            .get_or_init(|| {
                let runtime = Arc::new(Self {
                    state: Mutex::new(UpdateRuntimeState {
                        service: None,
                        busy: false,
                        error: None,
                        prepared: None,
                        awaiting_exit: false,
                    }),
                    executable: std::env::current_exe().unwrap_or_default(),
                    data_root: host.data_root(),
                    api_port: host.api_port(),
                });
                runtime.start_initialization();
                runtime
            })
            .clone()
    }

    fn start_initialization(self: &Arc<Self>) {
        if !IN_APP_UPDATES {
            return;
        }
        let mut state = self.state.lock().unwrap();
        if state.busy || state.service.is_some() {
            return;
        }
        state.busy = true;
        state.error = None;
        drop(state);
        let runtime = self.clone();
        std::thread::spawn(move || {
            let result = UpdateService::new(UpdateConfig {
                current_version: env!("CARGO_PKG_VERSION").to_string(),
                executable: runtime.executable.clone(),
                data_root: runtime.data_root.clone(),
                api_port: runtime.api_port,
                allow_install: IN_APP_UPDATES && !cfg!(debug_assertions)
                    && !cliphost_core::NATIVE_ACCEPTANCE_BUILD
                    && !cliphost_core::is_headless()
                    && std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() != Ok("1"),
            });
            let mut state = runtime.state.lock().unwrap();
            state.busy = false;
            match result {
                Ok(service) => state.service = Some(Arc::new(service)),
                Err(error) => state.error = Some(error.to_string()),
            }
        });
    }

    fn snapshot(&self) -> Option<UpdateSnapshot> {
        let service = self.state.lock().unwrap().service.clone();
        service.map(|service| service.snapshot())
    }

    fn start(self: &Arc<Self>, action: UpdateAction, host: Arc<HostState>) {
        self.start_action(action, host, false, None);
    }

    fn start_automatic_check(self: &Arc<Self>, host: Arc<HostState>) {
        self.start_action(UpdateAction::Check, host, true, None);
    }

    fn start_action(
        self: &Arc<Self>,
        action: UpdateAction,
        host: Arc<HostState>,
        automatic: bool,
        expected_version: Option<&str>,
    ) {
        if !IN_APP_UPDATES {
            return;
        }
        let mut state = self.state.lock().unwrap();
        if state.busy || state.awaiting_exit || (automatic && state.prepared.is_some()) {
            return;
        }
        let Some(service) = state.service.clone() else {
            drop(state);
            self.start_initialization();
            return;
        };
        let mut prepared = None;
        if matches!(action, UpdateAction::Apply) {
            let Some(version) = service.installable_version() else {
                return;
            };
            if expected_version.is_some_and(|expected| expected != version) {
                return;
            }
            prepared = state.prepared.clone();
        } else {
            // Release the old stage lock before checking and pruning the cache.
            state.prepared = None;
        }
        state.busy = true;
        state.error = None;
        state.publish_titlebar(match action {
            UpdateAction::Check => UpdatePhase::Checking,
            UpdateAction::Apply if prepared.is_some() => UpdatePhase::Ready,
            UpdateAction::Apply => UpdatePhase::Downloading,
        });
        drop(state);
        // Only a titlebar click supplies an expected version. Navigate after
        // accepting that offer, before the worker starts. The route only shows UI.
        if matches!(action, UpdateAction::Apply) && expected_version.is_some() {
            host.show_web_route(RELEASE_NOTES_ROUTE);
        }
        if automatic {
            tracing::debug!(target: "cliphost_gpui::updates", "Starting automatic update check");
        }
        let runtime = self.clone();
        std::thread::spawn(move || {
            let result = match action {
                UpdateAction::Check => service.check().map(|_| ()),
                UpdateAction::Apply => prepared
                    .map(Ok)
                    .unwrap_or_else(|| {
                        service.download_and_prepare_with_progress(|phase, percent| {
                            // The operation is serialized. Notify the view only when the
                            // visible percentage or phase changes, not for every chunk.
                            TITLEBAR_UPDATE.send_if_modified(|notice| {
                                notice.as_mut().is_some_and(|n| n.set_progress(phase, percent))
                            });
                        }).map(Arc::new)
                    })
                    .and_then(|prepared| {
                        // Keep the verified package for a retry after a failed
                        // helper handshake or a blocked exit.
                        runtime.state.lock().unwrap().prepared = Some(prepared.clone());
                        service.spawn_install_helper(&prepared)
                    }),
            };
            if automatic {
                match &result {
                    Ok(_) => tracing::debug!(target: "cliphost_gpui::updates", "Automatic update check completed"),
                    Err(error) => tracing::warn!(target: "cliphost_gpui::updates", %error, "Automatic update check failed"),
                }
            }
            let mut state = runtime.state.lock().unwrap();
            state.busy = false;
            let restart = result.is_ok() && matches!(action, UpdateAction::Apply);
            state.awaiting_exit = restart;
            state.error = result.err().map(|error| error.to_string());
            state.publish_titlebar(if restart {
                UpdatePhase::Installing
            } else if state.error.is_some() {
                UpdatePhase::Error
            } else {
                UpdatePhase::Available
            });
            drop(state);
            if restart {
                // Only the root may authorize the helper, after all editors
                // and settings queues have passed the save barrier.
                host.chrome_web_action(&json!({"kind":"mainHostCommand","command":"exit"}));
            }
        });
    }
}

/// Called on the background executor after the application's complete save
/// barrier succeeds. A normal exit has no pending helper and is a no-op.
pub(crate) fn authorize_update_exit() -> Result<(), String> {
    let Some(runtime) = UPDATE_RUNTIME.get() else {
        return Ok(());
    };
    let state = runtime.state.lock().unwrap();
    if !state.awaiting_exit {
        return Ok(());
    }
    let service = state
        .service
        .clone()
        .ok_or("Update service is unavailable")?;
    let prepared = state
        .prepared
        .clone()
        .ok_or("Prepared update is unavailable")?;
    drop(state);
    service
        .authorize_install_helper(&prepared)
        .map_err(|error| error.to_string())
}

/// Clears the pending install immediately; file I/O cancellation is performed
/// outside GPUI so a later unrelated exit can never authorize this helper.
pub(crate) fn update_exit_cancelled(error: &str) {
    let Some(runtime) = UPDATE_RUNTIME.get() else {
        return;
    };
    let mut state = runtime.state.lock().unwrap();
    if !state.awaiting_exit {
        return;
    }
    state.awaiting_exit = false;
    state.busy = true;
    state.error = Some(format!(
        "{}\n{error}",
        tr(
            "更新尚未安装，请处理未保存内容后重试。",
            "The update was not installed. Resolve unsaved changes and retry."
        )
    ));
    let pair = state.service.clone().zip(state.prepared.clone());
    drop(state);
    if let Some((service, prepared)) = pair {
        let runtime = runtime.clone();
        std::thread::spawn(move || {
            let result = service.cancel_install_helper(&prepared);
            let mut state = runtime.state.lock().unwrap();
            state.busy = false;
            if let Err(error) = result {
                state.error = Some(format!(
                    "{}\n{error}",
                    state.error.as_deref().unwrap_or_default()
                ));
            }
            state.publish_titlebar(UpdatePhase::Error);
        });
    } else {
        let mut state = runtime.state.lock().unwrap();
        state.busy = false;
        state.publish_titlebar(UpdatePhase::Error);
    }
}

pub(super) fn page_label() -> &'static str {
    tr("关于与更新", "About & updates")
}

pub(super) fn search_schema() -> Value {
    json!({"configLabel":page_label(),"fields":[
        {"key":"product","label":tr("关于 EaClip", "About EaClip"),"description":"官网 官方网站 项目源码 开源 复制版本信息 website source code github copy version info"},
        {"key":"version","label":tr("版本与检查更新", "Version & updates"),"description":"EaClip update 自动检查更新 自动更新 每天 升级 新版本 发行说明 更新记录 更新历史 automatic updates automatically check for updates daily changelog release notes download 下载 重启 restart"},
        {"key":"guide","label":tr("使用引导", "Getting started"),"description":"首次使用引导 欢迎页 onboarding welcome"},
        {"key":"feedback","label":tr("反馈问题与建议", "Feedback"),"description":"问题反馈 建议 issues report bug"},
        {"key":"installPath","label":tr("程序安装位置", "App folder"),"description":"安装目录 路径 exe installation path Program Files"},
        {"key":"dataRoot","label":tr("数据位置", "Data folder"),"description":"历史 收藏 数据目录 data directory history favorites"}
    ]})
}

pub(super) struct UpdateSettingsPage {
    host: Arc<HostState>,
    runtime: Arc<UpdateRuntime>,
    tokens: DesignTokens,
    dark: bool,
    palette: Option<SettingsPalette>,
    leave_locked: bool,
    release_notes: MarkdownView,
    notes: NotesDisclosure,
    pending_update_anchor: Option<gpui::ScrollAnchor>,
    focus: HashMap<&'static str, FocusHandle>,
    tab_order: Vec<FocusHandle>,
    copied: Option<Task<()>>,
    guide_error: Option<String>,
    saving_auto_check: bool,
    auto_check_error: Option<String>,
    _watch: Task<()>,
}

impl UpdateSettingsPage {
    pub(super) fn new(
        host: Arc<HostState>,
        tokens: DesignTokens,
        dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let runtime = UpdateRuntime::shared(&host);
        let watch = cx.spawn_in(window, async move |this, cx| {
            if !IN_APP_UPDATES {
                return;
            }
            let mut previous = None;
            loop {
                Timer::after(Duration::from_millis(200)).await;
                if this
                    .update_in(cx, |this, _, cx| {
                        let snapshot = this.runtime.snapshot();
                        let state = this.runtime.state.lock().unwrap();
                        let current = (
                            snapshot.as_ref().map(|s| s.phase),
                            snapshot.as_ref().map(|s| (s.downloaded_bytes, s.total_bytes)),
                            snapshot.map(|s| (s.latest_version, s.release_url, s.release_notes)),
                            state.error.clone(),
                            state.busy,
                            state.awaiting_exit,
                        );
                        if previous.as_ref() != Some(&current) {
                            previous = Some(current);
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            host,
            runtime,
            tokens,
            dark,
            palette: None,
            leave_locked: false,
            release_notes: MarkdownView::default(),
            notes: NotesDisclosure::default(),
            pending_update_anchor: None,
            focus: HashMap::new(),
            tab_order: Vec::new(),
            copied: None,
            guide_error: None,
            saving_auto_check: false,
            auto_check_error: None,
            _watch: watch,
        }
    }

    pub(super) fn reveal_release_notes(&mut self, scroll: ScrollHandle, cx: &mut Context<Self>) {
        self.pending_update_anchor = Some(gpui::ScrollAnchor::for_handle(scroll));
        cx.notify();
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
        self.leave_locked = locked;
        cx.notify();
    }
    pub(super) fn focus_handles(&self) -> &[FocusHandle] {
        &self.tab_order
    }
    pub(super) fn diagnostics(&self) -> Value {
        let snapshot = self.runtime.snapshot();
        let state = self.runtime.state.lock().unwrap();
        json!({"phase":snapshot.as_ref().map(|s| format!("{:?}",s.phase)),"busy":state.busy,
            "awaitingExit":state.awaiting_exit,"error":state.error,"installAllowed":snapshot.as_ref().is_some_and(|s| s.install_allowed),
            "autoCheckUpdates":self.host.auto_check_updates(),"autoCheckError":self.auto_check_error,
            "installPath":self.runtime.executable.parent(),"dataRoot":self.runtime.data_root})
    }
    fn activate(&mut self, action: &PageAction, cx: &mut Context<Self>) {
        if self.leave_locked {
            return;
        }
        match action {
            PageAction::Update(action) => self.runtime.start(*action, self.host.clone()),
            PageAction::ToggleAutoCheck => {
                if self.saving_auto_check || !IN_APP_UPDATES {
                    return;
                }
                self.saving_auto_check = true;
                self.auto_check_error = None;
                let host = self.host.clone();
                let enabled = !host.auto_check_updates();
                cx.spawn(async move |this, cx| {
                    let result = cx.background_executor()
                        .spawn(async move { host.set_auto_check_updates(enabled) }).await;
                    let _ = this.update(cx, |page, cx| {
                        page.saving_auto_check = false;
                        page.auto_check_error = result.err();
                        cx.notify();
                    });
                }).detach();
            }
            PageAction::Link(url) => self.open_link(url),
            PageAction::Folder(path) => {
                let host = self.host.clone();
                let path = path.clone();
                std::thread::spawn(move || {
                    let _ = host.shell_open_path(&json!({"path":path}));
                });
            }
            PageAction::Notes => self.notes.expanded = !self.notes.expanded,
            PageAction::Guide => self.guide_error = onboarding::open(self.host.clone(), false, cx).err(),
            PageAction::CopyVersion => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(version_info()));
                self.copied = Some(cx.spawn(async move |this, cx| {
                    Timer::after(Duration::from_secs(2)).await;
                    let _ = this.update(cx, |page, cx| {
                        page.copied = None;
                        cx.notify();
                    });
                }));
            }
        }
        cx.notify();
    }
    fn open_link(&self, uri: &str) {
        if self.leave_locked {
            return;
        }
        let Some(uri) = https_link(uri) else {
            return;
        };
        let host = self.host.clone();
        std::thread::spawn(move || {
            let _ = host.shell_open_uri(&json!({"uri":uri}));
        });
    }

    fn icon(&self, key: &str, size: f32, tint: gpui::Hsla) -> AnyElement {
        svg()
            .path(self.tokens.icons.get(key).cloned().unwrap_or_default())
            .size(px(size))
            .flex_none()
            .text_color(tint)
            .into_any_element()
    }
}

#[derive(Default)]
struct NotesDisclosure {
    version: Option<String>,
    expanded: bool,
}

impl NotesDisclosure {
    fn sync(&mut self, version: Option<&str>, phase: UpdatePhase, reveal: bool) {
        // A recheck or progress tick must not override a user's choice.
        if reveal || self.version.as_deref() != version {
            self.version = version.map(str::to_owned);
            self.expanded = reveal || matches!(phase, UpdatePhase::Available);
        }
    }
}

#[derive(Clone)]
enum PageAction {
    Update(UpdateAction),
    ToggleAutoCheck,
    Link(String),
    Folder(PathBuf),
    Notes,
    Guide,
    CopyVersion,
}

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Primary,
    Outline,
    Link,
}

struct AboutView<'a, 'b> {
    page: &'a mut UpdateSettingsPage,
    t: &'a ThemeTokens,
    p: SettingsPalette,
    inner_width: f32,
    busy: bool,
    cx: &'a Context<'b, UpdateSettingsPage>,
}

impl AboutView<'_, '_> {
    fn accent(&self) -> gpui::Hsla {
        let accent = color(&self.t.accent);
        if self.page.dark {
            accent
        } else {
            css_mix(accent, gpui::black(), 0.18)
        }
    }

    fn control(
        &mut self,
        id: &'static str,
        label: &'static str,
        icon: Option<&str>,
        style: Style,
        action: PageAction,
    ) -> Stateful<Div> {
        let p = self.p;
        let accent = self.accent();
        let ink = match style {
            Style::Link => accent,
            Style::Outline => color(&self.t.text_secondary),
            Style::Primary if self.page.dark => gpui::black(),
            Style::Primary => gpui::white(),
        };
        let (bg, border, hover, pressed) = match style {
            Style::Primary => (accent, accent, css_mix(accent, ink, 0.08), css_mix(accent, ink, 0.16)),
            Style::Outline => (p.control, p.control_border, p.control_hover, p.selected),
            Style::Link => {
                (gpui::transparent_black(), gpui::transparent_black(), p.control_hover, p.selected)
            }
        };
        let primary = style == Style::Primary;
        let link = style == Style::Link;
        let height = if link { 26.0 } else { self.page.tokens.settings.control_height };
        let button = rsx! {
            <div id={id} h={px(height)} flex_none flex items_center justify_center gap={px(6.0)}
                border_1 border_color={border} bg={bg} text_color={ink} text_size={px(12.5)}
                font_weight={FontWeight::MEDIUM} whitespace_nowrap />
        }
        .px(px(if link { 4.0 } else { 12.0 }))
        .rounded(px(if link { 5.0 } else { 8.0 }))
        .when_some(icon, |button, key| button.child(self.page.icon(key, 16.0, ink)))
        .child(label);
        if self.page.leave_locked || (self.busy && matches!(action, PageAction::Update(_))) {
            return button.opacity(0.5);
        }

        let focus_border = if primary { color(&self.t.text) } else { p.focus_border };
        self.bind_action(button, id, action, focus_border)
            .hover(move |s| {
                let s = s.bg(hover);
                if style == Style::Outline {
                    s.border_color(p.control_hover_border)
                } else {
                    s
                }
            })
            .active(move |s| s.bg(pressed))
    }

    // Collect only visible, enabled controls in reading order. Keep their
    // identities stable as the updater adds and removes actions.
    fn bind_action(
        &mut self,
        button: Stateful<Div>,
        id: &'static str,
        action: PageAction,
        focus_border: gpui::Hsla,
    ) -> Stateful<Div> {
        let cx = self.cx;
        let focus = self.page.focus.entry(id).or_insert_with(|| cx.focus_handle());
        self.page.tab_order.push(focus.clone());
        let keyboard = action.clone();
        button
            .track_focus(focus)
            .cursor_pointer()
            .focus(move |s| s.border_color(focus_border))
            .on_click(cx.listener(move |page, _, _, cx| page.activate(&action, cx)))
            .on_key_down(cx.listener(move |page, event: &KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    window.prevent_default();
                    cx.stop_propagation();
                    page.activate(&keyboard, cx);
                }
            }))
    }

    fn link(&mut self, id: &'static str, label: &'static str, url: &str) -> Stateful<Div> {
        self.control(id, label, None, Style::Link, PageAction::Link(url.into()))
    }

    fn product(&mut self) -> Div {
        let t = self.t;
        let p = self.p;
        let compact = self.inner_width <= 380.0;
        let logo_size = if compact { 50.0 } else { 64.0 };
        let gap = if compact { 14.0 } else { 20.0 };
        // Load the bundled color SVG at full resolution, outside the 56px icon cache.
        #[cfg(feature = "fusion")]
        let logo = gpui::img(gpui::ImageSource::Resource(gpui::Resource::Embedded("fusion.svg".into())))
            .size(px(logo_size))
            .flex_none();
        #[cfg(not(feature = "fusion"))]
        let logo = self.page.icon("clipboard", logo_size, self.accent());
        let description = if self.page.host.capture_enabled() {
            tr("剪贴板管理、截图与录屏工具", "Clipboard, screenshots & recording")
        } else {
            tr("剪贴板管理与跨设备互传工具", "Clipboard manager and device sharing")
        };
        let build = if cfg!(debug_assertions) {
            tr("开发版", "Debug")
        } else if !env!("CARGO_PKG_VERSION_PRE").is_empty() {
            tr("预览版", "Preview")
        } else {
            tr("正式版", "Release")
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "ARM64",
            arch => arch,
        };
        let version = format!("{} {} · {build} · {arch}", tr("版本", "Version"), env!("CARGO_PKG_VERSION"));
        let copied = self.page.copied.is_some();
        let copy = self
            .control(
                "settings-about-copy-version",
                if copied {
                    tr("已复制", "Copied")
                } else if compact {
                    tr("复制版本信息", "Copy version")
                } else {
                    tr("复制版本信息", "Copy version info")
                },
                Some(if copied { "check" } else { "copy" }),
                Style::Outline,
                PageAction::CopyVersion,
            )
            .min_w(px(if compact {
                128.
            } else if displayed_language() == LanguageMode::English {
                154.
            } else {
                125.
            }));
        let actions = div()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(if compact { 6. } else { 10. }))
            .child(copy)
            .child(self.link("settings-about-site", tr("官方网站", "Website"), SITE_URL))
            .child(self.link("settings-about-source", tr("项目源码", "Source code"), PROJECT_URL));
        let info = rsx! {
            <div min_w_0 flex flex_col gap={px(4.)}>
                <div text_size={px(20.)} line_height={px(28.)} font_weight={FontWeight::SEMIBOLD}>{"EaClip"}</div>
                <div text_size={px(13.)} line_height={px(20.)} text_color={color(&t.text_secondary)}>{description}</div>
                {widgets::description(p).text_size(px(13.)).child(version)}
            </div>
        };
        let header = div().w_full().min_w_0().flex().items_center().gap(px(gap)).child(logo);
        if compact {
            let width = self.inner_width + 2.0 * (self.page.tokens.settings.row_padding_x + 1.0);
            // All three lines fit at the minimum window width. A definite height
            // avoids measuring the English text at min-content width in a scroll view.
            let info = info.flex_none().w(px(width - logo_size - gap)).whitespace_nowrap();
            let header = header.flex_none().h(px(28. + 20. + 18. + 2. * 4.));
            div()
                .w(px(width))
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(header.child(info))
                .child(actions)
        } else {
            header.child(info.flex_1().child(actions.mt(px(6.))))
        }
    }

    fn row(
        &self,
        icon: &str,
        title: &'static str,
        detail: impl IntoElement,
        actions: impl IntoElement,
        stacked: bool,
    ) -> Div {
        let label = widgets::label_column(stacked)
            .gap(px(3.))
            .child(widgets::label(false, self.t).font_weight(FontWeight::MEDIUM).child(title))
            .child(detail);
        let content = div()
            .flex_1()
            .min_w_0()
            .flex()
            .when(stacked, |row| row.flex_col().items_start().gap(px(8.)))
            .when(!stacked, |row| row.items_center().gap(px(12.)))
            .child(label)
            .child(actions);
        widgets::row(false, false, &self.page.tokens.settings)
            .py(px(12.))
            .gap(px(12.))
            .when(stacked, |row| row.items_start())
            .child(self.page.icon(icon, 18., self.p.description))
            .child(content)
    }

    fn path_row(&mut self, id: &'static str, icon: &str, label: &'static str, path: PathBuf) -> AnyElement {
        let value = display_path(&path);
        let button =
            self.control(id, tr("打开文件夹", "Open folder"), None, Style::Outline, PageAction::Folder(path));
        self.row(
            icon,
            label,
            widgets::description(self.p).w_full().child(value),
            button,
            self.inner_width < 360.,
        )
        .into_any_element()
    }

    fn guide(&mut self) -> AnyElement {
        let button = self.control(
            "settings-about-guide",
            tr("重新打开", "Reopen"),
            None,
            Style::Outline,
            PageAction::Guide,
        );
        let detail = div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(
                widgets::description(self.p)
                    .child(tr("设置快捷键、隐藏和粘贴方式", "Set shortcuts, hiding and paste behavior")),
            )
            .children(self.page.guide_error.as_ref().map(|error| {
                widgets::description(self.p).text_color(color(&self.t.error)).child(error.clone())
            }));
        self.row("layout-sidebar", tr("使用引导", "Getting started"), detail, button, self.inner_width < 320.)
            .into_any_element()
    }

    fn feedback(&mut self) -> AnyElement {
        let button = self.control(
            "settings-about-feedback",
            tr("前往反馈", "Give feedback"),
            Some("open-panel"),
            Style::Outline,
            PageAction::Link(FEEDBACK_URL.into()),
        );
        self.row(
            "feedback",
            tr("反馈问题与建议", "Feedback"),
            widgets::description(self.p)
                .child(tr("在 GitHub 上报告问题或提出建议", "Report a bug or request a feature on GitHub")),
            button,
            self.inner_width < 320.,
        )
        .into_any_element()
    }
}

struct UpdateProgress {
    fraction: Option<f32>,
    label: Option<String>,
}

impl UpdateProgress {
    fn new(phase: UpdatePhase, downloaded: u64, total: Option<u64>) -> Option<Self> {
        let mb = downloaded as f64 / 1_048_576.0;
        let (fraction, label) = match phase {
            UpdatePhase::Checking => (None, None),
            UpdatePhase::Downloading if downloaded == 0 => (
                None,
                Some(tr("正在连接下载源…", "Connecting to the download server…").to_string()),
            ),
            UpdatePhase::Downloading => match total.filter(|&size| size > 0) {
                Some(size) => {
                    let fraction = downloaded.min(size) as f32 / size as f32;
                    let percent = u128::from(downloaded.min(size)) * 100 / u128::from(size);
                    let total_mb = size as f64 / 1_048_576.0;
                    (
                        Some(fraction),
                        Some(format!("{percent}% · {mb:.1} / {total_mb:.1} MB")),
                    )
                }
                None => (
                    None,
                    Some(format!("{} {mb:.1} MB", tr("已下载", "Downloaded"))),
                ),
            },
            UpdatePhase::Verifying => (
                Some(1.0),
                Some(format!(
                    "{} · {mb:.1} MB",
                    tr("下载完成", "Download complete")
                )),
            ),
            _ => return None,
        };
        Some(Self { fraction, label })
    }

    fn render(self, width: f32, t: &ThemeTokens, p: SettingsPalette) -> gpui::Div {
        use gpui::{Animation, AnimationExt};

        let height = 6.0;
        let track = rsx! {
            <div relative flex_none w={px(width)} h={px(height)} rounded_full bg={p.control_border} />
        };
        let fill = rsx! {
            <div absolute left={px(0.0)} top={px(0.0)} h={px(height)} rounded_full bg={color(&t.accent)} />
        };
        let track = if let Some(fraction) = self.fraction {
            // Even the first small chunk should paint a visible dot.
            let filled = (width * fraction).max(height).min(width);
            track.child(fill.w(px(filled)))
        } else {
            let segment = width * 0.25;
            let travel = width - segment;
            let fill = fill.w(px(segment));
            if motion::reduced_motion() {
                track.child(fill.left(px(travel / 2.0)))
            } else {
                track.child(fill.with_animation(
                    "settings-update-pending",
                    Animation::new(Duration::from_millis(1800))
                        .repeat()
                        .with_easing(gpui::bounce(gpui::ease_in_out)),
                    move |fill, delta| fill.left(px(travel * delta)),
                ))
            }
        };
        rsx! {
            <div flex flex_col flex_none gap={px(6.0)} text_size={px(12.0)} text_color={p.description}>
                {track}
            </div>
        }.children(self.label)
    }
}

fn phase_label(phase: UpdatePhase) -> &'static str {
    match phase {
        UpdatePhase::Idle => tr("手动检查可用的新版本。", "Check for a new version."),
        UpdatePhase::Checking => tr("正在检查更新…", "Checking…"),
        UpdatePhase::Available => tr("发现新版本", "Update available"),
        UpdatePhase::UpToDate => tr("已是最新版本", "You're up to date"),
        UpdatePhase::Downloading => tr("正在下载更新…", "Downloading…"),
        UpdatePhase::Verifying => tr("正在校验更新包…", "Verifying…"),
        UpdatePhase::Ready => tr("更新已就绪", "Update ready"),
        UpdatePhase::Installing => tr("正在保存并重启更新…", "Saving and restarting to update…"),
        UpdatePhase::Error => tr(
            "更新未完成，可以重试。",
            "The update did not finish. You can retry.",
        ),
    }
}

fn display_path(path: &std::path::Path) -> String {
    let path = path.to_string_lossy();
    if let Some(path) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{path}")
    } else {
        path.strip_prefix(r"\\?\").unwrap_or(&path).to_string()
    }
}

fn service_message(message: &str) -> String {
    match message {
        "当前为开发或隔离实例，可检查版本；请在正式安装版中更新。" => tr(
            "当前实例只能检查版本，请在正式安装版中更新。",
            "This build can check for updates. Use the installed release to update.",
        ).to_string(),
        _ => message.to_string(),
    }
}

fn update_status(snapshot: Option<&UpdateSnapshot>, error: bool, awaiting_exit: bool) -> String {
    if awaiting_exit {
        return phase_label(UpdatePhase::Installing).into();
    }
    if error {
        let status = phase_label(UpdatePhase::Error);
        return match snapshot.and_then(|s| s.latest_version.as_deref().filter(|v| *v != s.current_version)) {
            Some(version) => format!("{status} · {} {version}", tr("目标版本", "Target version")),
            None => status.to_owned(),
        };
    }
    let Some(snapshot) = snapshot else {
        return tr("正在准备更新服务…", "Preparing update service…").into();
    };
    if snapshot.phase == UpdatePhase::Idle {
        if !snapshot.message.is_empty() && snapshot.message != "点击检查更新。" {
            return service_message(&snapshot.message);
        }
        return phase_label(UpdatePhase::Idle).into();
    }
    let status = phase_label(snapshot.phase);
    match (&snapshot.latest_version, snapshot.phase) {
        (Some(version), UpdatePhase::Available) => format!("{status} {version}"),
        (Some(version), UpdatePhase::Downloading) => format!(
            "{} {version}{}",
            tr("正在下载", "Downloading"),
            tr("，完成后自动重启", ". EaClip will restart automatically."),
        ),
        (Some(version), UpdatePhase::Verifying | UpdatePhase::Ready) => {
            format!("{status} · {version}")
        }
        _ => status.to_owned(),
    }
}

impl AboutView<'_, '_> {
    fn auto_check(&mut self, awaiting_exit: bool) -> AnyElement {
        let id = "settings-update-automatic";
        let enabled = self.page.host.auto_check_updates();
        let p = self.p;
        let message = if enabled {
            tr(
                "启动约 1 分钟后检查，之后每 24 小时检查一次。",
                "Checks about a minute after startup and every 24 hours after that.",
            )
        } else {
            tr("已关闭自动检查。仍可手动检查更新。", "Only checks when you click Check for updates.")
        };
        let detail = div().flex().flex_col().min_w_0()
            .child(widgets::description(p).child(message))
            .children(self.page.auto_check_error.as_ref().map(|error| {
                let label = tr("未能保存自动检查设置。", "Could not save the update preference.");
                widgets::description(p).text_color(color(&self.t.error)).child(format!("{label} {error}"))
            }));
        let row = self.row(
            "clock",
            tr("自动检查更新", "Automatically check for updates"),
            detail,
            widgets::switch(enabled, &self.page.tokens.settings, self.t, p),
            false,
        ).id(id).border_1().border_color(gpui::transparent_black());
        if self.page.leave_locked || awaiting_exit || self.page.saving_auto_check {
            return row.opacity(0.6).into_any_element();
        }
        self.bind_action(row, id, PageAction::ToggleAutoCheck, p.focus_border)
            .hover(move |style| style.bg(p.row_hover))
            .into_any_element()
    }

    fn updates(
        &mut self,
        snapshot: Option<&UpdateSnapshot>,
        installable: bool,
        awaiting_exit: bool,
        error: Option<String>,
        window: &Window,
    ) -> AnyElement {
        let p = self.p;
        let t = self.t;
        if !IN_APP_UPDATES {
            // Only rendered controls register a tab stop. Keep the changelog
            // accessible without exposing a Windows check or install action.
            let history = self.link("settings-update-history", tr("更新记录", "Update history"), CHANGELOG_URL);
            return self.row(
                "cloud-download",
                tr("软件更新", "Software updates"),
                widgets::description(p).child(tr(
                    "macOS 版暂不支持应用内更新。",
                    "In-app updates are not yet available on macOS.",
                )),
                history,
                self.inner_width < 390.,
            ).into_any_element();
        }
        let phase = snapshot.map_or(UpdatePhase::Idle, |s| s.phase);
        let failed = error.is_some() || phase == UpdatePhase::Error;
        let status = update_status(snapshot, failed, awaiting_exit);
        let status_color = if failed { color(&t.error) } else { p.description };
        let detail = widgets::description(p)
            .w_full()
            .flex()
            .items_center()
            .gap(px(5.))
            .text_color(status_color)
            .when(!failed && !awaiting_exit && phase == UpdatePhase::UpToDate, |row| {
                row.child(self.page.icon("check", 16., self.accent()))
            })
            .child(div().flex_1().min_w_0().child(status));
        let check = self.control(
            "settings-update-check",
            if failed { tr("重试检查", "Retry check") } else { tr("检查更新", "Check for updates") },
            Some("refresh"),
            if installable { Style::Outline } else { Style::Primary },
            PageAction::Update(UpdateAction::Check),
        );
        let mut actions = div().min_w_0().flex().flex_wrap().items_center().gap(px(8.)).child(check);
        if installable {
            actions = actions.child(self.control(
                "settings-update-apply",
                tr("更新并重启", "Update & restart"),
                Some("cloud-download"),
                Style::Primary,
                PageAction::Update(UpdateAction::Apply),
            ));
        }
        let stacked = self.inner_width < if installable { 570. } else { 390. };
        let summary =
            self.row("cloud-download", tr("软件更新", "Software updates"), detail, actions, stacked);
        let mut extra = div().w_full().min_w_0().flex().flex_col().gap(px(8.));
        if let Some(progress) =
            snapshot.and_then(|s| UpdateProgress::new(s.phase, s.downloaded_bytes, s.total_bytes))
        {
            extra = extra.child(progress.render(self.inner_width, t, p));
        }
        if let Some(error) = error {
            extra = extra.child(widgets::description(p).w_full().text_color(color(&t.error)).child(error));
        }
        if snapshot.is_some_and(|s| !s.install_allowed && s.phase != UpdatePhase::Idle) {
            extra = extra.child(widgets::description(p).child(tr(
                "当前实例只能检查版本，请在正式安装版中更新。",
                "This instance can only check for updates. Use the installed release to update.",
            )));
        }

        let mut links = div().min_w_0().flex().flex_wrap().items_center().gap(px(8.)).child(self.link(
            "settings-update-history",
            tr("更新记录", "Update history"),
            CHANGELOG_URL,
        ));
        if let Some(url) = snapshot.and_then(|s| s.release_url.as_deref()).and_then(https_link) {
            links =
                links.child(self.link("settings-update-release-notes", tr("查看原文", "View release"), &url));
        }
        if !self.page.release_notes.is_empty() {
            let expanded = self.page.notes.expanded;
            let toggle = self.control(
                "settings-update-toggle-notes",
                if expanded {
                    tr("收起更新说明", "Hide release notes")
                } else {
                    tr("展开更新说明", "Show release notes")
                },
                Some(if expanded { "chevron-down" } else { "chevron-right" }),
                Style::Link,
                PageAction::Notes,
            );
            links = links.child(toggle);
        }
        // Align links with the labels, while giving long notes the full card width.
        extra = extra.child(links.ml(px(25.)));
        if !self.page.release_notes.is_empty() && self.page.notes.expanded {
            if !self.page.leave_locked {
                self.page.tab_order.extend_from_slice(self.page.release_notes.focus_handles());
            }
            let page = self.cx.weak_entity();
            let notes = self.page.release_notes.render(
                "settings-update-markdown",
                MarkdownPalette {
                    text: color(&t.text_secondary),
                    heading: color(&t.text),
                    link: self.accent(),
                    border: p.row_border,
                    code_background: p.control,
                    focus_background: p.control_hover,
                },
                window,
                (!self.page.leave_locked).then_some(move |url: &str, cx: &mut App| {
                    let _ = page.update(cx, |this, _| this.open_link(url));
                }),
            );
            // A definite width keeps Markdown wrapping stable during intrinsic layout.
            extra = extra.child(
                div()
                    .w(px(self.inner_width))
                    .min_w_0()
                    .border_t_1()
                    .border_color(p.row_border)
                    .py(px(10.))
                    .child(notes),
            );
        }
        let rows = div().w_full().min_w_0().flex().flex_col().child(summary.pb(px(4.))).child(
            widgets::row(true, false, &self.page.tokens.settings)
                .min_h(px(0.))
                .pt(px(0.))
                .pb(px(10.))
                .child(extra),
        );
        rows.into_any_element()
    }
}

impl Render for UpdateSettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens.clone();
        let t = tokens.theme(self.dark);
        let s = &tokens.settings;
        let p = self.palette.unwrap_or_else(|| SettingsPalette::new(t));
        let snapshot = self.runtime.snapshot();
        let state = self.runtime.state.lock().unwrap();
        let busy = state.busy || state.awaiting_exit;
        let error = state.error.clone();
        let installable =
            state.installable_version().is_some() && snapshot.as_ref().is_some_and(|s| s.install_allowed);
        let awaiting_exit = state.awaiting_exit;
        drop(state);

        self.release_notes
            .set_source(snapshot.as_ref().and_then(|s| s.release_notes.as_deref()).unwrap_or_default(), cx);
        let anchor = self.pending_update_anchor.take();
        if let Some(snapshot) = &snapshot {
            self.notes.sync(snapshot.latest_version.as_deref(), snapshot.phase, anchor.is_some());
        }
        if let Some(anchor) = &anchor {
            // Measure the card with the notes expanded before positioning it.
            anchor.scroll_to(window, cx);
            window.request_animation_frame();
        }
        let install_path = snapshot.as_ref().map(|s| s.install_path.clone()).unwrap_or_else(|| {
            self.runtime.executable.parent().unwrap_or(&self.runtime.executable).to_path_buf()
        });
        let data_root = self.runtime.data_root.clone();
        let viewport = f32::from(window.viewport_size().width);
        // Text and progress stay bounded even on a wide workspace. The containing
        // column is also used in search, where results are limited to this width.
        let inner_width = widgets::row_width(viewport, s);
        self.tab_order.clear();
        let mut view = AboutView { page: self, t, p, inner_width, busy, cx };
        let product = view.product();
        let updates = view.updates(snapshot.as_ref(), installable, awaiting_exit, error, window);
        let mut support_rows = vec![updates];
        if IN_APP_UPDATES {
            support_rows.push(view.auto_check(awaiting_exit));
        }
        support_rows.extend([view.guide(), view.feedback()]);
        let support = widgets::card(support_rows, s, p)
            .id("settings-update-card")
            .anchor_scroll(anchor);
        let note = if IN_APP_UPDATES {
            tr(
                "更新不会更改历史、收藏和设置的存放位置。",
                "Your history, favorites and settings stay in the same folder after updates.",
            )
        } else {
            tr("历史、收藏与设置保存在数据文件夹中。", "History, favorites and settings are stored in the data folder.")
        };
        let paths = widgets::card(
            [
                view.path_row(
                    "settings-update-install-folder",
                    "desktop",
                    tr("程序安装位置", "App folder"),
                    install_path,
                ),
                view.path_row(
                    "settings-update-data-folder",
                    "folder-open",
                    tr("数据位置", "Data folder"),
                    data_root,
                ),
            ],
            s,
            p,
        );
        rsx! {
            <div w_full min_w_0 flex_none flex flex_col gap={px(20.)} text_color={color(&t.text)}>
                <div text_size={px(s.page_title_font_size)} line_height={px(32.)} font_weight={FontWeight::SEMIBOLD}>
                    {page_label()}
                </div>
                {product}
                {support}
                {widgets::section(tr("文件位置", "File locations"), s, t)
                    .child(paths)
                    .child(widgets::note(note, p).w_full())}
            </div>
        }
    }
}
