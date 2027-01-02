//! First-run setup for the native clipboard. Sign-in can start the host long
//! before the user first asks to see the list, so persist that pending intent.
use super::{hotkey_chord, hotkey_display, widgets};
use crate::{
    preview::{DesignTokens, ThemeTokens, TOKENS_JSON},
    view::{color, history_click_action},
};
use cliphost_core::{global_hotkey, i18n::tr, paths::AppPaths, DismissBehavior, HostState};
use gpui::{
    div, prelude::*, px, size, App, Context, Div, FocusHandle, FontWeight, KeyDownEvent, Window,
    WindowOptions,
};
use serde_json::{json, Value};
use std::{fs, io::{self, Read}, path::Path, sync::{Arc, OnceLock}};

#[path = "onboarding_view.rs"]
mod view;

#[cfg(test)]
#[path = "onboarding_tests.rs"]
mod tests;

const PENDING: &str = "first-run.pending";
#[cfg(all(windows, feature = "fusion"))]
const CAPTURE_INTRO_SEEN: &str = "capture-intro.seen";
const TOGGLE: &str = "HotkeyClipToggle";

// Both distributions share an install directory, executable and package name.
// Only the Quicker dependency marks its manifest. Unknown builds keep the tray.
fn quicker_package(manifest: &Path) -> bool {
    #[derive(serde::Deserialize)]
    struct Package {
        distribution: String,
    }
    let Ok(file) = fs::File::open(manifest) else { return false };
    // Match the launcher's manifest size limit and skip unrelated fields.
    serde_json::from_reader::<_, Package>(io::BufReader::new(file.take(4 * 1024 * 1024)))
        .is_ok_and(|package| package.distribution == "quicker")
}

fn quicker_install() -> bool {
    static QUICKER: OnceLock<bool> = OnceLock::new();
    *QUICKER.get_or_init(|| {
        cfg!(windows) && std::env::current_exe()
            .is_ok_and(|exe| quicker_package(&exe.with_file_name("build-info.json")))
    })
}

pub(crate) fn prepare(paths: &AppPaths) -> io::Result<()> {
    prepare_profile(paths, quicker_install)
}

fn prepare_profile(paths: &AppPaths, from_quicker: impl FnOnce() -> bool) -> io::Result<()> {
    // This wizard requires Windows global shortcuts and sign-in startup.
    if cfg!(target_os = "macos") {
        return Ok(());
    }
    // Also leave config-only profiles alone, even when their database was removed.
    if !paths.is_data_fallback() && !paths.db.try_exists()? && fs::read_dir(&paths.configs)?.next().is_none() {
        fs::File::create_new(paths.configs.join(PENDING))?;
        // The tray starts before the first Show. Skipping setup should keep this
        // default, but a later launch while setup is pending must not reset it.
        if from_quicker() {
            HostState::initialize_tray_icon(paths, false)?;
        }
    }
    // A new profile already gets the capture choice in setup. This also covers
    // profiles created by a previous version at sign-in, before the first Show.
    #[cfg(all(windows, feature = "fusion"))]
    if !paths.is_data_fallback() && paths.configs.join(PENDING).is_file() {
        claim_capture_intro(&paths.configs)?;
    }
    Ok(())
}

// One marker per profile, independent of product version and update mechanism.
// Claim on a background thread only after the history window actually appeared.
#[cfg(all(windows, feature = "fusion"))]
fn claim_capture_intro(configs: &Path) -> io::Result<bool> {
    match fs::File::create_new(configs.join(CAPTURE_INTRO_SEEN)) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(all(windows, feature = "fusion"))]
pub(crate) fn show_capture_intro_once(host: &HostState) {
    if host.is_data_fallback() || pending(host) {
        return;
    }
    match claim_capture_intro(&host.data_root().join("Configs")) {
        Ok(true) if host.capture_enabled() => host.show_host_toast(
            tr(
                "点剪贴板底部的齿轮，打开工作台，选择「区域截图」或「录屏」。",
                "Click the gear at the bottom of Clipboard, then choose Capture region or Record in Workspace.",
            ),
            "info",
            Some(tr("EaClip 也能截图和录屏", "Screen capture in EaClip")),
            Some(6000),
            None,
        ),
        Ok(_) => {}
        Err(error) => log::warn!("Could not save capture introduction state: {error}"),
    }
}

pub(crate) fn pending(host: &HostState) -> bool {
    !cfg!(target_os = "macos")
        && !host.is_data_fallback()
        && host.data_root().join("Configs").join(PENDING).is_file()
}

fn complete(configs: &Path) -> io::Result<()> {
    match fs::remove_file(configs.join(PENDING)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Welcome,
    Shortcut,
    Paste,
}

// Practice has no access to the host clipboard. Keep the item as well as the
// action so a copied example can be pasted later, including via Ctrl+V.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sample {
    Meeting,
    Room,
    Screenshot,
}

impl Sample {
    fn entries(capture: bool) -> [Self; 2] {
        [Self::Meeting, if capture { Self::Screenshot } else { Self::Room }]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trial {
    Selected(Sample),
    Copied(Sample),
    Pasted(Sample),
}

impl Trial {
    fn click(sample: Sample, mode: i64, clicks: usize) -> Option<Self> {
        match history_click_action(mode, clicks) {
            Some("paste") => Some(Self::Pasted(sample)),
            Some("copy") => Some(Self::Copied(sample)),
            None if clicks == 1 => Some(Self::Selected(sample)),
            _ => None,
        }
    }

    fn sample(self) -> Sample {
        match self {
            Self::Selected(s) | Self::Copied(s) | Self::Pasted(s) => s,
        }
    }

    fn paste(self) -> Option<Self> {
        match self {
            Self::Copied(s) => Some(Self::Pasted(s)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Choices {
    theme: String,
    launch: bool,
    show_tray_icon: bool,
    capture: bool,
    shortcut: String,
    dismiss: DismissBehavior,
    mode: i64,
}

fn binding(statuses: &Value) -> Option<&Value> {
    statuses.as_array()?.iter().find(|s| s["configKey"] == TOGGLE)
}

fn validate_shortcut(chord: &str, statuses: &Value) -> Result<String, &'static str> {
    let chord = global_hotkey::normalize(chord);
    if !global_hotkey::try_to_native(&chord).is_some_and(|(m, _)| m.ctrl || m.alt || m.win) {
        return Err(tr("请搭配 Ctrl、Alt 或 Win 键。", "Include Ctrl, Alt or Win."));
    }
    if chord == global_hotkey::WIN_V_CHORD {
        return Err(tr("请在「设置 → 动作与触发」中单独开启 Win + V。", "Enable Win + V in Settings → Shortcuts."));
    }
    if statuses
        .as_array()
        .is_some_and(|items| items.iter().any(|s| s["configKey"] != TOGGLE && s["chord"] == chord))
    {
        return Err(tr(
            "这个组合键已分配给其他功能，请换一个。",
            "Another command uses this shortcut. Try a different one.",
        ));
    }
    Ok(chord)
}

impl Choices {
    fn read(host: &HostState) -> Result<Self, String> {
        let config = host.config_get();
        let global = host.settings_form_get(&json!({"configId":"homeGlobal"}))?;
        let launch = global["fields"]
            .as_array()
            .and_then(|fields| fields.iter().find(|f| f["key"] == "LaunchAtStartup"))
            .and_then(|field| field["value"].as_bool())
            .ok_or_else(|| tr("无法读取开机自启设置。", "Could not read the startup setting.").to_string())?;
        let statuses = host.hotkey_binding_statuses();
        Ok(Self {
            theme: config["uiThemeMode"].as_str().unwrap_or("auto").to_lowercase(),
            launch,
            show_tray_icon: host.show_tray_icon(),
            capture: host.capture_enabled(),
            shortcut: binding(&statuses).and_then(|s| s["chord"].as_str()).unwrap_or_default().into(),
            dismiss: DismissBehavior::parse(config["dismissBehavior"].as_str().unwrap_or_default()),
            mode: config["clipListExecuteMode"].as_i64().unwrap_or(1),
        })
    }

    // Send only edited fields. A separate settings window may have made
    // unrelated changes while this user was previewing the guide.
    fn save(&self, original: &Self, host: &HostState) -> Result<(), (Step, String)> {
        #[cfg(all(windows, feature = "fusion"))]
        if self.capture != original.capture && self.capture != host.capture_enabled() {
            // Release the old shortcuts before registering a newly selected clipboard key.
            host.set_capture_enabled(self.capture).map_err(|e| (Step::Welcome, e))?;
            let result = self.save_clipboard(original, host);
            if result.is_err() {
                host.set_capture_enabled(original.capture).map_err(|e| (Step::Welcome, e))?;
            }
            return result;
        }
        self.save_clipboard(original, host)
    }

    fn save_clipboard(&self, original: &Self, host: &HostState) -> Result<(), (Step, String)> {
        if self.shortcut != original.shortcut {
            let statuses = host.hotkey_binding_statuses();
            validate_shortcut(&self.shortcut, &statuses).map_err(|e| (Step::Shortcut, e.into()))?;
            let update = |key: &str| {
                host.settings_form_update(&json!({
                    "configId":"trigger","values":{(TOGGLE):key}
                }))
                .map_err(|e| (Step::Shortcut, e))
            };
            update(&self.shortcut)?;
            if !binding(&host.hotkey_binding_statuses()).is_some_and(|s| s["state"] == "Registered") {
                // RegisterHotKey can fail after the settings form is persisted.
                let previous = binding(&statuses).and_then(|s| s["chord"].as_str()).unwrap_or_default();
                update(previous)?;
                return Err((
                    Step::Shortcut,
                    tr(
                        "无法注册这个快捷键，可能已被占用。请更换或恢复原设置。",
                        "Shortcut unavailable. Choose another or restore your previous shortcut.",
                    )
                    .into(),
                ));
            }
        }
        let mut patch = serde_json::Map::new();
        if self.theme != original.theme {
            patch.insert("UiThemeMode".into(), json!(self.theme));
        }
        if self.launch != original.launch {
            patch.insert("LaunchAtStartup".into(), json!(self.launch));
        }
        if !patch.is_empty() {
            host.settings_form_update(&json!({"configId":"global","values":patch}))
                .map_err(|e| (Step::Welcome, e))?;
        }
        let mut clip = serde_json::Map::new();
        let changed_dismiss = self.dismiss != original.dismiss;
        if changed_dismiss {
            clip.insert("DismissBehavior".into(), json!(self.dismiss.as_str()));
        }
        if self.mode != original.mode {
            clip.insert("ClipListExecuteMode".into(), json!(self.mode));
        }
        if !clip.is_empty() {
            let step = if changed_dismiss { Step::Shortcut } else { Step::Paste };
            host.settings_form_update(&json!({"configId":"clip","values":clip}))
                .map_err(|e| (step, e))?;
        }
        if self.show_tray_icon != original.show_tray_icon {
            host.set_show_tray_icon(self.show_tray_icon).map_err(|e| (Step::Shortcut, e))?;
        }
        Ok(())
    }
}

struct Setup {
    host: Arc<HostState>,
    first_run: bool,
    quicker: bool,
    tokens: DesignTokens,
    custom_theme: Option<ThemeTokens>,
    focus: FocusHandle,
    step: Step,
    original: Choices,
    draft: Choices,
    recording: bool,
    trial: Option<Trial>,
    saving: bool,
    error: Option<String>,
}

pub(crate) fn open(host: Arc<HostState>, first_run: bool, cx: &mut App) -> Result<(), String> {
    if let Some(handle) = cx.windows().iter().find_map(|h| h.downcast::<Setup>()) {
        return handle
            .update(cx, |setup, window, cx| {
                setup.first_run |= first_run;
                cx.notify();
                crate::platform::present_setup(window)
            })
            .map_err(|e| e.to_string())?;
    }
    let original = Choices::read(&host)?;
    let mut config = host.config_get();
    let base = DesignTokens::from_json(TOKENS_JSON)?;
    let custom_theme = (original.theme == "custom")
        .then(|| crate::custom_theme::resolved_tokens(&base, &config).themes.light);
    config["uiThemeMode"] = "auto".into();
    let tokens = crate::custom_theme::resolved_tokens(&base, &config);
    let options = crate::platform::tool_popup_options(
        size(px(704.), px(524.)), size(px(520.), px(360.)), false, cx,
    );
    let handle = cx
        .open_window(
            WindowOptions {
                show: !(cfg!(debug_assertions) && cliphost_core::is_headless()),
                ..options
            },
            move |window, cx| {
                window.set_window_title(tr("EaClip · 使用引导", "EaClip · Getting started"));
                if let Err(error) = crate::platform::register_probe_window(window) {
                    log::warn!("Setup window registration failed: {error}");
                }
                let view = cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(window);
                    Setup {
                        host,
                        first_run,
                        quicker: quicker_install(),
                        tokens,
                        custom_theme,
                        focus,
                        step: Step::Welcome,
                        draft: original.clone(),
                        original,
                        recording: false,
                        trial: None,
                        saving: false,
                        error: None,
                    }
                });
                let weak = view.downgrade();
                window.on_window_should_close(cx, move |window, cx| {
                    let _ = weak.update(cx, |this, _| this.dismiss(window));
                    false
                });
                view
            },
        )
        .map_err(|e| e.to_string())?;
    handle
        .update(cx, |_, window, _| {
            let result = if cfg!(debug_assertions) && cliphost_core::is_headless() {
                crate::platform::set_no_activate(window, true)
                    .and_then(|_| crate::platform::show_no_activate(window))
            } else {
                crate::platform::present_setup(window)
            };
            if result.is_err() {
                window.remove_window();
            }
            result
        })
        .map_err(|e| e.to_string())?
}

#[cfg(debug_assertions)]
pub fn show_onboarding_visual(host: Arc<HostState>, cx: &mut App) -> gpui::AnyWindowHandle {
    assert!(cliphost_core::is_headless());
    open(host, true, cx).expect("create disposable setup window");
    cx.windows().into_iter().find(|h| h.downcast::<Setup>().is_some()).expect("setup window")
}

impl Setup {
    fn dismiss(&self, window: &mut Window) {
        if self.saving {
            return;
        }
        if let Err(error) = complete(&self.host.data_root().join("Configs")) {
            log::warn!("Could not dismiss first-run marker: {error}");
        }
        window.remove_window();
        if self.first_run {
            self.host.request_show();
        }
    }

    fn go(&mut self, step: Step, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.recording = false;
        self.error = None;
        self.step = step;
        cx.notify();
    }

    fn choose_shortcut(&mut self, chord: &str, cx: &mut Context<Self>) {
        let mut statuses = self.host.hotkey_binding_statuses();
        if self.original.capture && !self.draft.capture {
            if let Some(items) = statuses.as_array_mut() {
                items.retain(|s| !super::capture_field("trigger", s["configKey"].as_str().unwrap_or_default()));
            }
        }
        match validate_shortcut(chord, &statuses) {
            Ok(key) => {
                self.draft.shortcut = key;
                self.recording = false;
                self.error = None;
            }
            Err(message) => self.error = Some(message.into()),
        }
        cx.notify();
    }

    fn advance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.recording || self.saving {
            return;
        }
        match self.step {
            Step::Welcome => return self.go(Step::Shortcut, cx),
            Step::Shortcut => return self.go(Step::Paste, cx),
            Step::Paste => {}
        }
        // The guide can be reopened alongside an unsaved capture or action editor.
        #[cfg(all(windows, feature = "fusion"))]
        if self.original.capture && !self.draft.capture && cx.windows().into_iter()
            .filter_map(|window| window.downcast::<super::SettingsWindow>())
            .any(|window| window.read(cx).is_ok_and(|settings| settings.capture_edit_pending(cx)))
        {
            self.error = Some(tr(
                "请先在工作台保存或取消编辑，并关闭图片工具，再关闭截图与录屏。",
                "Finish editing in Workspace and close any image tools before turning off screen capture.",
            ).into());
            cx.notify();
            return;
        }
        self.saving = true;
        self.error = None;
        cx.notify();
        let host = self.host.clone();
        let draft = self.draft.clone();
        let original = self.original.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_executor().spawn(async move { draft.save(&original, &host) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving = false;
                match result {
                    Ok(()) => {
                        cx.refresh_windows();
                        this.dismiss(window);
                    }
                    Err((step, error)) => {
                        this.go(step, cx);
                        if let Ok(current) = Choices::read(&this.host) {
                            this.original = current;
                        }
                        this.error = Some(error);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.is_held || self.saving {
            return;
        }
        let stroke = cx.keyboard_mapper().map_key_equivalent(event.keystroke.clone(), false);
        let key = stroke.key();
        let modifiers = stroke.modifiers();
        if self.recording {
            cx.stop_propagation();
            if key == "escape" {
                self.go(Step::Shortcut, cx);
            } else if let Some(chord) = hotkey_chord(key, modifiers) {
                self.choose_shortcut(&chord, cx);
            } else if !matches!(key, "shift" | "control" | "alt" | "platform" | "function" | "capslock") {
                self.error =
                    Some(tr("暂不支持这个键，请换一个。", "This key is unsupported. Try another.").into());
                cx.notify();
            }
        } else if self.step == Step::Paste && key == "v" && modifiers.control
            && !(modifiers.shift || modifiers.alt || modifiers.platform || modifiers.function)
        {
            if let Some(result) = self.trial.and_then(Trial::paste) {
                self.trial = Some(result);
                cx.stop_propagation();
                cx.notify();
            }
        } else if !modifiers.modified() {
            match key {
                "escape" => self.dismiss(window),
                "enter" => self.advance(window, cx),
                "left" if self.step == Step::Paste => self.go(Step::Shortcut, cx),
                "left" if self.step == Step::Shortcut => self.go(Step::Welcome, cx),
                "right" if self.step != Step::Paste => self.advance(window, cx),
                _ => return,
            }
            cx.stop_propagation();
        }
    }
}
