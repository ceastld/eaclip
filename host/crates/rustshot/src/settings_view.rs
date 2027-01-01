//! 独立 GPUI 设置页：常用偏好直接操作，热键变更通知原生托盘即时重新注册。
use crate::{
    preferences::Preferences,
    settings_hotkey_native::NativeHotkeyRecorder,
    settings_widgets::{self as widgets, Surface},
    toolbar_config::ToolbarConfig,
    toolbar_icons::Icon,
    Result,
};
use gpui::{
    div, prelude::*, px, rgb, size, AnyElement, App, AppContext, Bounds, Context, FocusHandle,
    FontWeight, MouseButton, Render, ScrollHandle, Subscription, TitlebarOptions, Window,
    WindowBounds, WindowHandle, WindowOptions,
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

#[path = "settings_instance.rs"]
mod instance;
#[path = "main_help.rs"]
mod main_help;
#[path = "main_history.rs"]
mod main_history;
#[path = "main_media_popup.rs"]
mod main_media_popup;
#[path = "main_page.rs"]
pub(crate) mod main_page;
#[path = "main_pins.rs"]
mod main_pins;
#[path = "main_tool_popup.rs"]
mod main_tool_popup;
#[path = "settings_status.rs"]
mod status;
#[path = "settings_titlebar.rs"]
mod titlebar;
use main_page::MainPage;
#[path = "settings_translation.rs"]
mod translation;
#[path = "settings_update.rs"]
mod update;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SettingsTab {
    #[default]
    General,
    Capture,
    Pin,
    Translation,
    Hotkeys,
    Save,
    Toolbar,
}
impl SettingsTab {
    const ALL: [Self; 7] = [
        Self::General,
        Self::Capture,
        Self::Pin,
        Self::Translation,
        Self::Hotkeys,
        Self::Save,
        Self::Toolbar,
    ];
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::General => "settings-tab-general",
            Self::Capture => "settings-tab-capture",
            Self::Pin => "settings-tab-pin",
            Self::Translation => "settings-tab-translation",
            Self::Hotkeys => "settings-tab-hotkeys",
            Self::Save => "settings-tab-save",
            Self::Toolbar => "settings-tab-toolbar",
        }
    }
    fn title(self) -> &'static str {
        match self {
            Self::General => tr!("常规", "General"),
            Self::Capture => tr!("截图", "Capture"),
            Self::Pin => tr!("贴图", "Pin"),
            Self::Translation => tr!("翻译", "Translation"),
            Self::Hotkeys => tr!("快捷键", "Hotkeys"),
            Self::Save => tr!("保存", "Save"),
            Self::Toolbar => tr!("工具栏", "Toolbar"),
        }
    }
    fn description(self) -> &'static str {
        match self {
            Self::General => tr!("本页设置更改后自动保存", "Changes are saved automatically"),
            Self::Capture => tr!(
                "框选、控件吸附与截图内容",
                "Selection, control snapping and capture content"
            ),
            Self::Pin => tr!(
                "自动识别文字、恢复、缩放与标题",
                "Auto OCR, restore, zoom and titles"
            ),
            Self::Translation => tr!(
                "识别出的文字译成哪种语言",
                "Which language recognized text is translated into"
            ),
            Self::Hotkeys => tr!(
                "配置截图、贴图分组与应用操作的全局快捷键",
                "Global shortcuts for captures, pin groups and app commands"
            ),
            Self::Save => tr!(
                "默认目录、文件命名与图片格式",
                "Default folder, file naming and image format"
            ),
            Self::Toolbar => tr!(
                "截图与贴图共用的工具及排列顺序",
                "Tools and their order, shared by captures and pins"
            ),
        }
    }
    fn icon(self) -> Icon {
        match self {
            Self::General => Icon::Settings,
            Self::Capture => Icon::RegionRect,
            Self::Pin => Icon::Pin,
            Self::Translation => Icon::Translate,
            Self::Hotkeys => Icon::Keyboard,
            Self::Save => Icon::Save,
            Self::Toolbar => Icon::Toolbar,
        }
    }
    pub(crate) fn for_control(id: &str) -> Option<Self> {
        if id.starts_with("settings-theme-")
            || id.starts_with("settings-language-")
            || id.starts_with("settings-autostart")
            || id == "settings-history"
            || id.starts_with("settings-update-")
        {
            Some(Self::General)
        } else if id.starts_with("settings-pin-") {
            Some(Self::Pin)
        } else if id.starts_with("settings-translation-") {
            Some(Self::Translation)
        } else if id.starts_with("hotkey") || id.starts_with("pin-hotkey-") {
            Some(Self::Hotkeys)
        } else if id.starts_with("settings-save-") {
            Some(Self::Save)
        } else if id.starts_with("toolbar-") {
            Some(Self::Toolbar)
        } else if id.starts_with("settings-ocr-profile-")
            || matches!(
                id,
                "settings-magnifier"
                    | "settings-guides"
                    | "settings-auto-adsorb"
                    | "settings-text-copy-only"
                    | "settings-cursor"
            )
        {
            Some(Self::Capture)
        } else {
            None
        }
    }
}
pub struct SettingsView {
    #[cfg(feature = "embedded-host")]
    pub(crate) embedded: Option<crate::embedded_view::Panel>,
    pub(crate) quick_actions: crate::settings_quick_actions::QuickActionSettings,
    pub(crate) tab: SettingsTab,
    pub(crate) preferences: Preferences,
    pub(crate) toolbar_config: ToolbarConfig,
    pub(crate) autostart: std::result::Result<crate::autostart::AutostartState, String>,
    pub(crate) status: String,
    update: update::UpdateSettings,
    general_scroll: ScrollHandle,
    pub(crate) hotkey_focus: FocusHandle,
    pub(crate) recording_hotkey: bool,
    pub(crate) recording_hotkey_target: crate::hotkey::HotkeyTarget,
    pub(crate) hotkey_request: Option<Preferences>,
    pub(crate) hotkey_request_started: u64,
    /// 某个全局快捷键行最近一次校验、冲突或注册失败的说明，就近显示在该行。
    pub(crate) hotkey_error: Option<(crate::hotkey::HotkeyTarget, String)>,
    pub(crate) recording_native: Option<usize>,
    pub(crate) hotkey_native: Option<NativeHotkeyRecorder>,
    /// 全局键盘／鼠标组合录制；首次录制时创建，失败时退回窗口内按键录制。
    pub(crate) trigger_recorder: Option<crate::settings_trigger::TriggerRecorder>,
    /// 录制中当前按住的键，用于实时显示。
    pub(crate) recording_held: Vec<crate::trigger::Button>,
    pub(crate) recording_generation: u64,
    _hotkey_subscriptions: Vec<Subscription>,
    pub(crate) ui_positions: Rc<RefCell<HashMap<String, (f32, f32)>>>,
    pub(crate) save_settings: gpui::Entity<crate::settings_save::SaveSettings>,
    translation_fields: translation::TranslationFields,
    /// 主界面当前页；设置分类仍由 `tab` 记住，切回设置时还原。
    pub(crate) page: MainPage,
    pins: main_pins::PinsPage,
    history: main_history::HistoryPage,
    media_popup: main_media_popup::MediaPopup,
    tool_popup: main_tool_popup::ToolPopup,
    _instance: Option<instance::WindowRegistration>,
    /// 保存结果的浮动提示状态。
    pub(crate) toast: status::StatusToast,
}
impl SettingsView {
    pub(crate) fn notify_update_check() {
        instance::notify_update_check();
    }

    pub(crate) fn activate_existing(page: Option<MainPage>) -> Result<bool> {
        instance::activate_existing(page)
    }
    pub fn open(cx: &mut App) -> Result<()> {
        Self::open_page(cx, None)
    }
    /// `page` 为 None 时新窗口进设置、已有窗口保持当前页。
    pub(crate) fn open_page(cx: &mut App, page: Option<MainPage>) -> Result<()> {
        Self::open_unique(cx, page)?;
        Ok(())
    }
    pub(crate) fn open_window(cx: &mut App) -> Result<WindowHandle<Self>> {
        Self::open_unique(cx, None)?.ok_or_else(|| {
            tr!(
                "设置已在另一个进程中打开。",
                "Settings are already open in another process."
            )
            .into()
        })
    }
    fn open_unique(cx: &mut App, page: Option<MainPage>) -> Result<Option<WindowHandle<Self>>> {
        // 枚举与新建共用短期跨进程锁，连点或两个入口同时打开也只建一窗。
        let _creation = instance::CreationLock::acquire()?;
        for window in cx.windows() {
            if let Some(settings) = window.downcast::<Self>() {
                settings.update(cx, |view, window, cx| {
                    if let Some(page) = page {
                        view.show_page(page, cx);
                    }
                    instance::activate(crate::gpui_capture::hwnd(window));
                })?;
                return Ok(Some(settings));
            }
        }
        if instance::activate_existing(page)? {
            return Ok(None);
        }
        let dimensions = cx
            .primary_display()
            .map_or(size(px(1120.), px(740.)), |display| {
                let bounds = display.bounds();
                size(
                    px(1120_f32.min((f32::from(bounds.size.width) - 48.).max(200.))),
                    px(740_f32.min((f32::from(bounds.size.height) - 80.).max(220.))),
                )
            });
        let initial_bounds = Bounds::centered(None, dimensions, cx);
        let settings = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(initial_bounds)),
                titlebar: Some(TitlebarOptions {
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_min_size: Some(size(
                    px(600_f32.min(f32::from(dimensions.width))),
                    px(400_f32.min(f32::from(dimensions.height))),
                )),
                ..Default::default()
            },
            |window, cx| {
                window.set_window_title(crate::brand::NAME);
                instance::activate(crate::gpui_capture::hwnd(window));
                cx.new(|cx| Self::new_content(window, page, cx))
            },
        )?;
        let registration = settings.update(cx, |view, window, cx| -> Result<()> {
            let weak = cx.weak_entity();
            window.on_window_should_close(cx, move |_, cx| {
                weak.update(cx, |view, _| !view.update.handing_off())
                    .unwrap_or(true)
            });
            view._instance = Some(instance::WindowRegistration::new(
                crate::gpui_capture::hwnd(window),
            )?);
            // 注册前完成的检查不会投递窗口通知。
            view.update.refresh();
            Ok(())
        })?;
        if let Err(error) = registration {
            let _ = settings.update(cx, |_, window, _| window.remove_window());
            return Err(error);
        }
        Ok(Some(settings))
    }
    #[cfg(feature = "embedded-host")]
    pub(crate) fn new_panel(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut view = Self::new_content(window, None, cx);
        view.embedded = Some(Default::default());
        view
    }

    #[cfg(feature = "embedded-host")]
    pub(crate) fn panel_editing(&self, cx: &App) -> bool {
        let save = self.save_settings.read(cx);
        self.recording_hotkey
            || self.hotkey_request.is_some()
            || self.quick_actions.has_changes(cx)
            || self.pins.is_renaming()
            || self.pins.is_composing(cx)
            || self.history.is_composing(cx)
            || self.translation_has_changes(cx)
            || save.has_changes()
            || save.is_composing(cx)
    }

    #[cfg(feature = "embedded-host")]
    pub(crate) fn panel_overlay(&self) -> bool {
        self.tool_popup.is_open() || self.media_popup.is_open()
    }

    #[cfg(feature = "embedded-host")]
    pub(crate) fn panel_can_leave(&self, cx: &App) -> bool {
        !self.panel_editing(cx) && !self.tool_popup.is_open()
    }

    #[cfg(feature = "embedded-host")]
    pub(crate) fn show_panel(
        &mut self,
        route: crate::embedded_view::Route,
        width: f32,
        navigate: Option<crate::embedded_view::Navigate>,
        entering: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.embedded = Some(crate::embedded_view::Panel {
            route: route.key,
            active: true,
            width,
            navigate,
        });
        if entering {
            if self.recording_hotkey {
                self.stop_recording_hotkey();
            }
            self.status.clear();
            self.quick_actions.extra_target = None;
            self.history.dismiss_transients();
            if matches!(route.page, MainPage::Settings | MainPage::Help) {
                // 宿主切页时标题和分类栏会重新排版，首帧布局后将新页正文对齐页首。
                self.general_scroll = ScrollHandle::new();
                let scroll = self.general_scroll.clone();
                window.on_next_frame(move |window, _| {
                    if scroll.offset().y != px(0.) {
                        scroll.set_offset(gpui::point(px(0.), px(0.)));
                        window.refresh();
                    }
                });
            }
            if route.tab == Some(SettingsTab::Hotkeys) {
                self.quick_actions.enter_shortcuts(cx);
                self.quick_actions.rows.enter(route.key);
            }
            if let Some(tab) = route.tab {
                self.switch_tab(tab, window, cx);
            } else {
                let unchanged = self.page == route.page;
                self.show_page(route.page, cx);
                if unchanged {
                    self.refresh_content(cx);
                }
            }
            if route.key == "tools" {
                self.history_open_tools();
            }
            // 挂载后才聚焦列表。在缩放、切换外观或异步重绘时保留输入框的焦点。
            cx.defer_in(window, move |view, window, _cx| {
                if !view.panel_route(route.key) || !view.panel_active() {
                    return;
                }
                match route.page {
                    MainPage::History => window.focus(&view.history_focus_handle()),
                    MainPage::Pins => window.focus(&view.pins.focus_handle()),
                    _ => {}
                }
            });
        }
        cx.notify();
    }

    #[cfg(feature = "embedded-host")]
    pub(crate) fn suspend_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = &mut self.embedded {
            panel.active = false;
        }
        self.quick_actions.extra_target = None;
        if self.recording_hotkey {
            self.stop_recording_hotkey();
        }
        self.history.dismiss_transients();
        if self.media_popup.is_open() {
            self.close_media_popup(window, cx);
        }
        self.history_clear_video_preview(cx);
    }

    fn new_content(window: &mut Window, page: Option<MainPage>, cx: &mut Context<Self>) -> Self {
        let (hotkey_native, native_status) =
            match NativeHotkeyRecorder::install(crate::gpui_capture::hwnd(window)) {
                Ok(recorder) => (Some(recorder), String::new()),
                Err(error) => (
                    None,
                    trf!(
                        "原生热键录制不可用：{error}",
                        "Native hotkey recording unavailable: {error}"
                    ),
                ),
            };
        let hotkey_focus = cx.focus_handle();
        let blur = cx.on_blur(&hotkey_focus, window, |v: &mut Self, _, cx| {
            if v.recording_hotkey {
                v.stop_recording_hotkey();
                v.status = tr!(
                    "已取消录制，保留原有快捷键。",
                    "Recording canceled; the previous hotkey is kept."
                )
                .into();
                cx.notify();
            }
        });
        let activation = cx.observe_window_activation(window, |v: &mut Self, window, cx| {
            if window.is_window_active() && v.panel_active() {
                // 托盘等入口经窗口属性请求切页，激活时取走。
                if let Some(page) = (!v.is_panel())
                    .then(|| instance::take_requested_page(crate::gpui_capture::hwnd(window)))
                    .flatten()
                {
                    if v.page == MainPage::History && page != MainPage::History {
                        v.history.hide_recovery();
                        v.history_clear_video_preview(cx);
                    }
                    v.show_page(page, cx);
                }
                v.refresh_content(cx);
                v.refresh_save_settings(v.tab, cx);
                let latest = Preferences::load();
                v.preferences.history = latest.history;
                v.preferences.pin_zoom_anchor = latest.pin_zoom_anchor;
                v.preferences.theme = latest.theme;
                v.preferences.language = latest.language;
                v.preferences.ocr_profile = latest.ocr_profile;
                if !v.is_panel() {
                    crate::theme::set_mode(latest.theme, cx);
                    crate::i18n::apply(latest.language);
                    v.refresh_autostart();
                    v.update.refresh();
                }
                cx.notify();
            }
            if !window.is_window_active() && v.recording_hotkey {
                v.stop_recording_hotkey();
                v.status = tr!(
                    "已取消录制，保留原有快捷键。",
                    "Recording canceled; the previous hotkey is kept."
                )
                .into();
                cx.notify();
            }
        });
        Self::watch_content(window, cx);
        let ui_positions = Rc::new(RefCell::new(HashMap::new()));
        let save_settings =
            cx.new(|cx| crate::settings_save::SaveSettings::new(window, ui_positions.clone(), cx));
        // 快速保存目录也可以在截图和动作页修改，这两页使用工作区的提示条。
        let save_changes = cx.observe(&save_settings, |view: &mut Self, save, cx| {
            if matches!(view.tab, SettingsTab::Capture | SettingsTab::Hotkeys)
                && !save.read(cx).status.is_empty()
            {
                view.status = save.update(cx, |save, _| std::mem::take(&mut save.status));
            }
            cx.notify();
        });
        let preferences = Preferences::load();
        let translation_fields = translation::TranslationFields::new(&preferences, window, cx);
        Self {
            #[cfg(feature = "embedded-host")]
            embedded: None,
            quick_actions: crate::settings_quick_actions::QuickActionSettings::new(window, cx),
            tab: SettingsTab::default(),
            preferences,
            toolbar_config: ToolbarConfig::load(),
            autostart: if cfg!(feature = "embedded-host") {
                Ok(crate::autostart::AutostartState::Off)
            } else {
                crate::autostart::state().map_err(|error| error.to_string())
            },
            status: native_status,
            update: update::UpdateSettings::default(),
            general_scroll: ScrollHandle::new(),
            hotkey_focus,
            recording_hotkey: false,
            recording_hotkey_target: crate::hotkey::HotkeyTarget::Capture,
            hotkey_request: None,
            hotkey_request_started: 0,
            hotkey_error: None,
            recording_native: None,
            hotkey_native,
            trigger_recorder: None,
            recording_held: Vec::new(),
            recording_generation: 0,
            _hotkey_subscriptions: vec![blur, activation, save_changes],
            ui_positions,
            save_settings,
            translation_fields,
            page: page.unwrap_or_default(),
            pins: main_pins::PinsPage::new(window, cx),
            history: main_history::HistoryPage::new(window, cx),
            media_popup: main_media_popup::MediaPopup::default(),
            tool_popup: main_tool_popup::ToolPopup::default(),
            _instance: None,
            toast: Default::default(),
        }
    }

    pub(crate) fn is_panel(&self) -> bool {
        #[cfg(feature = "embedded-host")]
        {
            self.embedded.is_some()
        }
        #[cfg(not(feature = "embedded-host"))]
        {
            false
        }
    }
    fn panel_active(&self) -> bool {
        #[cfg(feature = "embedded-host")]
        if let Some(panel) = &self.embedded {
            return panel.active;
        }
        true
    }
    fn panel_width(&self, window: &Window) -> f32 {
        #[cfg(feature = "embedded-host")]
        if let Some(panel) = &self.embedded {
            return panel.width;
        }
        f32::from(window.viewport_size().width) - sidebar_width(window)
    }
    fn host_inset(&self, available: f32) -> f32 {
        let padding = if available <= 540. {
            14.
        } else {
            crate::ui_palette::metrics().padding
        };
        if matches!(self.page, MainPage::History | MainPage::Pins) {
            padding
        } else {
            padding.max(((available - 856.) / 2.).floor())
        }
    }
    pub(crate) fn panel_route(&self, route: &str) -> bool {
        #[cfg(feature = "embedded-host")]
        if let Some(panel) = &self.embedded {
            return panel.route == route
                || (route == "quick-actions" && panel.route == "action-keys");
        }
        let _ = route;
        false
    }
    fn watch_content(window: &mut Window, cx: &mut Context<Self>) {
        let hwnd = crate::gpui_capture::hwnd(window);
        // 其它进程的切页请求不一定能激活本窗口（前台授权），打开期间轻量轮询。
        cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(250))
                .await;
            let alive = this.update_in(cx, |view: &mut Self, window, cx| {
                if !view.panel_active() {
                    return;
                }
                if !view.is_panel() && instance::take_update_changed(hwnd) {
                    view.update.refresh();
                    cx.notify();
                }
                if !view.is_panel() {
                    if let Some(page) = instance::take_requested_page(hwnd) {
                        view.show_page(page, cx);
                    }
                }
                if view.page == MainPage::Pins {
                    view.pins_tick(cx);
                }
                let visible = unsafe {
                    windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd).as_bool()
                        && !windows::Win32::UI::WindowsAndMessaging::IsIconic(hwnd).as_bool()
                };
                if !visible && view.media_popup.is_open() {
                    view.close_media_popup(window, cx);
                }
                view.update_progress_tick(cx);
                view.history_preview_tick(visible, cx);
            });
            if alive.is_err() {
                break;
            }
        })
        .detach();
    }
    pub(crate) fn save(&mut self) -> bool {
        // 设置窗可长期打开；独立入口更新的字段不能被旧快照覆盖。
        let latest = Preferences::load();
        // 非快捷键设置保存时，保留其它入口已录制的新绑定。
        for target in crate::hotkey::HotkeyTarget::ALL {
            self.preferences.restore_hotkey_from(target, &latest);
        }
        self.preferences.unknown_command_hotkeys = latest.unknown_command_hotkeys.clone();
        self.preferences.pin_zoom_anchor = latest.pin_zoom_anchor;
        self.preferences.theme = latest.theme;
        self.preferences.language = latest.language;
        self.preferences.ocr_profile = latest.ocr_profile;
        // 译文页原文开关在截图面板里切换，设置窗旧快照不能覆盖。
        self.preferences.translation_show_source = latest.translation_show_source;
        translation::preserve_latest(&mut self.preferences, &latest);
        self.save_preferences()
    }
    fn save_ocr_profile(&mut self, profile: crate::ppocr::OcrProfile) -> bool {
        let latest = Preferences::load();
        self.preferences = latest.with_ocr_profile_change(profile);
        if self.save_preferences() {
            let model = match profile {
                crate::ppocr::OcrProfile::Tiny => "Tiny",
                crate::ppocr::OcrProfile::Small => "Small",
            };
            self.status = trf!(
                "OCR 模型已切换为 {model}，下一次识别时生效。",
                "OCR model set to {model} for the next recognition."
            );
            true
        } else {
            self.preferences = latest;
            false
        }
    }
    fn save_ocr_warmup(&mut self, mode: crate::ppocr::WarmupMode) -> bool {
        // 只改预热一项；截图时读取最新设置，已经加载的模型随所在进程退出释放。
        let latest = Preferences::load();
        self.preferences = latest.clone();
        self.preferences.ocr_warmup = mode;
        if self.save_preferences() {
            true
        } else {
            self.preferences = latest;
            false
        }
    }
    fn save_language(&mut self, mode: crate::i18n::LanguageMode, cx: &mut Context<Self>) -> bool {
        // 与主题相同，只改语言一项；切换后立即重绘本进程所有窗口。
        let latest = Preferences::load();
        self.preferences = latest.clone();
        self.preferences.language = mode;
        if self.save_preferences() {
            if self.is_panel() {
                return true;
            }
            crate::i18n::apply(mode);
            cx.refresh_windows();
            self.status = tr!("语言已保存并立即应用。", "Language saved and applied.").into();
            true
        } else {
            self.preferences = latest;
            false
        }
    }
    fn save_theme(&mut self, mode: crate::theme::ThemeMode, cx: &mut Context<Self>) -> bool {
        // 显式主题单选只改这一项，不能回写这个窗口长期持有的其它字段。
        let latest = Preferences::load();
        self.preferences = latest.clone();
        self.preferences.theme = mode;
        if self.save_preferences() {
            if self.is_panel() {
                return true;
            }
            crate::theme::set_mode(mode, cx);
            self.status = tr!("主题已保存并立即应用。", "Theme saved and applied.").into();
            true
        } else {
            self.preferences = latest;
            false
        }
    }
    pub(crate) fn save_pin_anchor(&mut self, next: crate::pin_zoom::ZoomAnchor) -> bool {
        // 单选按钮只改这一项；不能把长期打开设置窗的其它旧字段写回磁盘。
        let latest = Preferences::load();
        self.preferences = latest.clone();
        self.preferences.pin_zoom_anchor = next;
        let saved = self.save_preferences();
        if !saved {
            self.preferences = latest;
        }
        saved
    }
    pub(crate) fn save_pin_title_position(
        &mut self,
        next: crate::pin_title::TitlePosition,
    ) -> bool {
        let latest = Preferences::load();
        self.preferences = latest.clone();
        self.preferences.pin_title_position = next;
        let saved = self.save_preferences();
        if !saved {
            self.preferences = latest;
        }
        saved
    }
    fn save_preferences(&mut self) -> bool {
        let mut saved = false;
        self.status = match self.preferences.save() {
            Ok(()) => {
                saved = true;
                unsafe {
                    use windows::Win32::{Foundation::*, UI::WindowsAndMessaging::*};
                    if std::env::var_os("RUSTSHOT_QA_NO_RESIDENT_NOTIFY").is_none() {
                        if let Ok(h) = FindWindowW(crate::brand::RESIDENT_WINDOW_CLASS, None) {
                            let _ = PostMessageW(
                                Some(h),
                                crate::ui::RELOAD_MESSAGE,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                }
                tr!(
                    "已保存。新的截图会话使用这些设置。",
                    "Saved. New capture sessions use these settings."
                )
                .into()
            }
            Err(e) => e.to_string(),
        };
        saved
    }
    pub(crate) fn settings_probe(&self, id: impl Into<String>) -> impl IntoElement {
        let id = id.into();
        let positions = self.ui_positions.clone();
        gpui::canvas(
            |_, _, _| (),
            move |bounds, _, _, _| {
                positions.borrow_mut().insert(
                    id.clone(),
                    (
                        f32::from(bounds.origin.x) + f32::from(bounds.size.width) / 2.,
                        f32::from(bounds.origin.y) + f32::from(bounds.size.height) / 2.,
                    ),
                );
            },
        )
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .size_full()
    }
    fn theme_row(&self, stacked: bool, cx: &mut Context<Self>) -> AnyElement {
        use crate::theme::ThemeMode;
        let palette = widgets::palette(cx);
        let mut choices = div().flex().gap_3();
        for (mode, id) in [
            (ThemeMode::System, "settings-theme-system"),
            (ThemeMode::Light, "settings-theme-light"),
            (ThemeMode::Dark, "settings-theme-dark"),
        ] {
            choices = choices.child(
                widgets::theme_choice(
                    id,
                    mode,
                    if self.is_panel() {
                        self.preferences.theme == mode
                    } else {
                        crate::theme::mode(cx) == mode
                    },
                    palette,
                )
                .child(self.settings_probe(id))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.save_theme(mode, cx);
                    cx.notify();
                })),
            );
        }
        appearance_row(
            Icon::Theme,
            if self.is_panel() {
                tr!("截图与贴图主题", "Capture and pin theme")
            } else {
                tr!("界面主题", "Theme")
            },
            tr!(
                "跟随 Windows 外观，或固定使用浅色或深色。",
                "Match Windows or always use light or dark mode."
            ),
            choices,
            stacked,
            palette,
        )
    }
    fn language_row(&self, stacked: bool, cx: &mut Context<Self>) -> AnyElement {
        use crate::i18n::LanguageMode;
        let palette = widgets::palette(cx);
        let surface = widgets::surface(cx);
        let mut choices = widgets::segmented(surface);
        // 语言名称保持各自原文，误切换后仍能认出要选的项。
        for (mode, id, label) in [
            (
                LanguageMode::System,
                "settings-language-system",
                tr!("跟随系统", "System"),
            ),
            (LanguageMode::Chinese, "settings-language-zh", "中文"),
            (LanguageMode::English, "settings-language-en", "English"),
        ] {
            choices = choices.child(
                widgets::segment(
                    id,
                    label,
                    self.preferences.language == mode,
                    palette,
                    surface,
                )
                .flex_1()
                .px_1()
                .child(self.settings_probe(id))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.save_language(mode, cx);
                    cx.notify();
                })),
            );
        }
        appearance_row(
            Icon::Globe,
            if self.is_panel() {
                tr!("截图与贴图语言", "Capture and pin language")
            } else {
                tr!("显示语言", "Display language")
            },
            if self.is_panel() {
                tr!(
                    "主窗口沿用应用的语言。",
                    "The main window follows the application language."
                )
            } else {
                tr!(
                    "更改后，已打开的窗口会立即切换语言。",
                    "Open windows switch languages immediately."
                )
            },
            choices,
            stacked,
            palette,
        )
    }
    fn ocr_profile_row(&self, cx: &mut Context<Self>) -> AnyElement {
        use crate::ppocr::OcrProfile;
        let palette = widgets::palette(cx);
        let surface = widgets::surface(cx);
        let mut choices = widgets::segmented(surface);
        for (profile, id, label) in [
            (
                OcrProfile::Tiny,
                "settings-ocr-profile-tiny",
                tr!("Tiny · 轻量", "Tiny"),
            ),
            (
                OcrProfile::Small,
                "settings-ocr-profile-small",
                tr!("Small · 标准", "Small"),
            ),
        ] {
            choices = choices.child(
                widgets::segment(
                    id,
                    label,
                    self.preferences.ocr_profile == profile,
                    palette,
                    surface,
                )
                .child(self.settings_probe(id))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.save_ocr_profile(profile);
                    cx.notify();
                })),
            );
        }
        widgets::row(
            tr!("模型", "Model"),
            Some(
                tr!(
                    "Tiny 更轻量；识别不理想时可尝试 Small。",
                    "Tiny is lighter; try Small if recognition is poor."
                )
                .into(),
            ),
            palette,
        )
        .child(choices)
        .into_any_element()
    }
    fn ocr_warmup_row(&self, cx: &mut Context<Self>) -> AnyElement {
        use crate::ppocr::WarmupMode;
        let palette = widgets::palette(cx);
        let surface = widgets::surface(cx);
        let mut choices = widgets::segmented(surface);
        for (mode, id, label) in [
            (
                WarmupMode::Off,
                "settings-ocr-warmup-off",
                tr!("关闭", "Off"),
            ),
            (
                WarmupMode::Standby,
                "settings-ocr-warmup-standby",
                tr!("截图时", "Capture"),
            ),
            (
                WarmupMode::Always,
                "settings-ocr-warmup-always",
                tr!("始终", "Always"),
            ),
        ] {
            choices = choices.child(
                widgets::segment(
                    id,
                    label,
                    self.preferences.ocr_warmup == mode,
                    palette,
                    surface,
                )
                .child(self.settings_probe(id))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.save_ocr_warmup(mode);
                    cx.notify();
                })),
            );
        }
        widgets::row(
            tr!("预热", "Preload"),
            Some(
                tr!(
                    "选“截图时”会在截图界面就绪后加载模型。选“始终”会在截图待命和贴图时提前加载，占用更多内存。选“关闭”会在首次识别时加载，稍慢一些。",
                    "Capture loads the model when the capture window is ready. Always preloads it in standby and for pins, using more memory. Off loads it on first use, which may take longer."
                )
                .into(),
            ),
            palette,
        )
        .child(choices)
        .into_any_element()
    }
    pub(crate) fn show_page(&mut self, page: MainPage, cx: &mut Context<Self>) {
        if self.page != page {
            #[cfg(feature = "embedded-host")]
            if page == MainPage::History {
                if let Some(panel) = &self.embedded {
                    if !matches!(panel.route, "gallery" | "tools") {
                        if let Some(navigate) = &panel.navigate {
                            navigate("gallery");
                        }
                    }
                }
            }
            self.media_popup.dismiss_requested = true;
            if self.tool_popup.is_open() {
                self.tool_popup.dismiss_requested = true;
            }
            if self.page == MainPage::History {
                self.history.hide_recovery();
                self.history_clear_video_preview(cx);
            }
            self.page = page;
            self.refresh_content(cx);
            cx.notify();
        }
    }
    fn refresh_save_settings(&self, tab: SettingsTab, cx: &mut Context<Self>) {
        if self.page == MainPage::Settings
            && matches!(
                tab,
                SettingsTab::Save | SettingsTab::Capture | SettingsTab::Hotkeys
            )
        {
            self.save_settings.update(cx, |save, cx| save.refresh(cx));
        }
    }
    fn switch_tab(&mut self, tab: SettingsTab, window: &mut Window, cx: &mut Context<Self>) {
        // 上一页的保存结果不带到新页面；下面取消录制等提示会重新写入。
        if self.page != MainPage::Settings || self.tab != tab {
            self.status.clear();
        }
        if self.page != MainPage::Settings {
            self.show_page(MainPage::Settings, cx);
        }
        self.refresh_save_settings(tab, cx);
        if self.tab == tab {
            return;
        }
        if self.save_settings.read(cx).is_composing(cx) || self.translation_fields.is_composing(cx)
        {
            self.status = tr!(
                "请先确认或取消输入法候选，再切换设置分类。",
                "Confirm or cancel the IME candidate before switching tabs."
            )
            .into();
            cx.notify();
            return;
        }
        if self.recording_hotkey {
            self.stop_recording_hotkey();
            self.status = tr!(
                "已取消录制，保留原有快捷键。",
                "Recording canceled; the previous hotkey is kept."
            )
            .into();
        }
        // 隐藏输入区域前释放其焦点，保存规则的 Entity 和未应用草稿继续保留。
        if matches!(
            self.tab,
            SettingsTab::Save | SettingsTab::Hotkeys | SettingsTab::Translation
        ) {
            window.blur();
        }
        self.tab = tab;
        if tab == SettingsTab::General && !self.is_panel() {
            self.update.refresh();
        }
        cx.notify();
    }
    fn sidebar(&self, width: f32, band: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = widgets::palette(cx);
        let surface = widgets::surface(cx);
        let mut tabs = div()
            .id("settings-tabs-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .pt_2()
            .pb_3();
        for page in MainPage::CONTENT {
            let selected = self.page == page;
            tabs = tabs.child(
                nav_item(
                    page.id(),
                    page.icon(),
                    page.title(),
                    selected,
                    palette,
                    surface,
                )
                .child(self.settings_probe(page.id()))
                .on_click(cx.listener(move |view, _, _, cx| {
                    if view.page != page {
                        view.status.clear();
                    }
                    view.show_page(page, cx)
                })),
            );
        }
        tabs = tabs.child(
            div()
                .flex_shrink_0()
                .mx_3()
                .mt_4()
                .pt_4()
                .pb_1()
                .border_t_1()
                .border_color(rgb(surface.line))
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(palette.muted))
                .child(MainPage::Settings.title()),
        );
        for tab in SettingsTab::ALL {
            if cfg!(feature = "embedded-host") && tab == SettingsTab::Hotkeys {
                continue;
            }
            let selected = self.page == MainPage::Settings && self.tab == tab;
            tabs = tabs.child(
                nav_item(
                    tab.id(),
                    tab.icon(),
                    tab.title(),
                    selected,
                    palette,
                    surface,
                )
                .child(self.settings_probe(tab.id()))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.switch_tab(tab, window, cx);
                })),
            );
        }
        div()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(rgb(surface.sidebar))
            .border_r_1()
            .border_color(rgb(surface.line))
            .child(titlebar::brand(band))
            .child(tabs)
            .child(
                div()
                    .flex_shrink_0()
                    .mx_3()
                    .py_3()
                    .border_t_1()
                    .border_color(rgb(surface.line))
                    .child(
                        nav_item(
                            MainPage::Help.id(),
                            MainPage::Help.icon(),
                            tr!("帮助", "Help"),
                            self.page == MainPage::Help,
                            palette,
                            surface,
                        )
                        .when(width >= 184., |help| {
                            help.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(rgb(palette.muted))
                                    .child(concat!("v", env!("CARGO_PKG_VERSION"))),
                            )
                        })
                        .child(self.settings_probe(MainPage::Help.id()))
                        .on_click(cx.listener(|view, _, _, cx| {
                            if view.page != MainPage::Help {
                                view.status.clear();
                            }
                            view.show_page(MainPage::Help, cx)
                        })),
                    ),
            )
    }
    pub(crate) fn toggle_row(
        &self,
        id: &'static str,
        title: &'static str,
        description: &'static str,
        value: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = widgets::palette(cx);
        let surface = widgets::surface(cx);
        let row = if id == "settings-history" {
            widgets::general_row(Icon::History, title, Some(description.into()), palette)
        } else {
            widgets::row(title, Some(description.into()), palette)
        };
        row.id(id)
            .cursor_pointer()
            .hover(move |style| style.bg(rgb(palette.hover)))
            .active(|style| style.opacity(0.8))
            .child(widgets::switch(value, palette, surface))
            .child(self.settings_probe(id))
            .on_click(cx.listener(move |view, _, _, cx| {
                // 只在最新配置上切换这一项，避免长期打开的窗口覆盖其它入口的设置。
                let previous = Preferences::load();
                view.preferences = previous.clone();
                let field = match id {
                    "settings-pin-restore" => &mut view.preferences.pin_restore,
                    "settings-pin-auto-ocr" => &mut view.preferences.pin_auto_ocr,
                    "settings-magnifier" => &mut view.preferences.magnifier,
                    "settings-guides" => &mut view.preferences.guides,
                    "settings-auto-adsorb" => &mut view.preferences.auto_adsorb,
                    "settings-text-copy-only" => &mut view.preferences.text_capture_copy_only,
                    "settings-cursor" => &mut view.preferences.include_cursor,
                    _ => &mut view.preferences.history,
                };
                *field = !*field;
                if !view.save() {
                    view.preferences = previous;
                }
                cx.notify();
            }))
            .into_any_element()
    }
    fn content_probe(&self) -> impl IntoElement {
        let positions = self.ui_positions.clone();
        gpui::canvas(
            |_, _, _| (),
            move |bounds, _, _, _| {
                let (x, y) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let mut positions = positions.borrow_mut();
                positions.insert("settings-content".into(), (x + width / 2., y + height / 2.));
                positions.insert("settings-content-top-left".into(), (x, y));
                positions.insert(
                    "settings-content-bottom-right".into(),
                    (x + width, y + height),
                );
            },
        )
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .size_full()
    }
}
impl SettingsView {
    fn tab_content(&self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let palette = widgets::palette(cx);
        let surface = widgets::surface(cx);
        let column = div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(20.));
        match self.tab {
            SettingsTab::General => {
                let stacked = width < 640.;
                let theme = self.theme_row(stacked, cx);
                let language = self.language_row(stacked, cx);
                let embedded = cfg!(feature = "embedded-host");
                let history = self.toggle_row(
                    "settings-history",
                    tr!("保留截图历史", "Keep capture history"),
                    tr!("仅保存在本机，最多 50 张，合计不超过 256 MiB，最长保留 30 天。", "Keep finished images on this PC for up to 30 days, limited to 50 images and 256 MiB in total."),
                    self.preferences.history,
                    cx,
                );
                column
                    .child(
                        widgets::section(tr!("外观", "Appearance"), palette)
                            .child(widgets::card(surface, [theme, language])),
                    )
                    .child(if embedded {
                        widgets::section(tr!("截图历史", "Capture history"), palette)
                            .child(widgets::card(surface, [history]))
                    } else {
                        widgets::section(tr!("启动与历史", "Startup and history"), palette)
                            .child(widgets::card(surface, [self.autostart_row(cx), history]))
                    })
                    .when(!embedded, |column| column.child(self.update_settings(cx)))
            }
            SettingsTab::Capture => {
                let preferences = &self.preferences;
                let selection = [
                    (
                        "settings-magnifier",
                        tr!("框选放大镜", "Selection magnifier"),
                        tr!("框选时在光标旁显示放大像素与颜色值。", "Shows magnified pixels and the color value next to the cursor while selecting."),
                        preferences.magnifier,
                    ),
                    (
                        "settings-guides",
                        tr!("始终显示辅助线", "Always show guides"),
                        tr!("框选时显示跟随光标的十字辅助线；关闭时可按 Alt 临时显示。", "Shows crosshair guides that follow the cursor while selecting; when off, hold Alt to show them."),
                        preferences.guides,
                    ),
                    (
                        "settings-auto-adsorb",
                        tr!("自动吸附界面控件", "Snap to UI controls"),
                        tr!("悬停时识别窗口与控件边界，单击即可选中。", "Detects window and control bounds on hover; click to select."),
                        preferences.auto_adsorb,
                    ),
                ]
                .map(|(id, title, description, value)| {
                    self.toggle_row(id, title, description, value, cx)
                });
                let content = [
                    (
                        "settings-cursor",
                        tr!("包含鼠标指针", "Include mouse pointer"),
                        tr!("截图保留开始截图时的鼠标指针。", "Captures keep the mouse pointer as it was when the capture started."),
                        preferences.include_cursor,
                    ),
                    (
                        "settings-text-copy-only",
                        tr!("识别文字后直接复制", "Copy recognized text directly"),
                        tr!("按 R 或 Shift+C 捕获文字后直接复制，不打开结果面板。", "Copies text captured with R or Shift+C without opening the result panel."),
                        preferences.text_capture_copy_only,
                    ),
                ]
                .map(|(id, title, description, value)| {
                    self.toggle_row(id, title, description, value, cx)
                });
                // 最常改的“完成动作”放最前；低频的远程桌面兼容放最后。
                column
                    .child(self.quick_finish_settings(width, cx))
                    .child(
                        widgets::section(tr!("框选", "Selection"), palette)
                            .child(widgets::card(surface, selection)),
                    )
                    .child(
                        widgets::section(tr!("截图内容", "Capture content"), palette)
                            .child(widgets::card(surface, content)),
                    )
                    .child(
                        widgets::section(tr!("文字识别", "Text recognition"), palette)
                            .child(widgets::card(
                                surface,
                                [self.ocr_profile_row(cx), self.ocr_warmup_row(cx)],
                            ))
                            .child(widgets::note(
                                tr!(
                                    "首次使用时下载所选模型及运行依赖；OCR 与二维码识别在本机完成。",
                                    "The selected model and runtime download on first use. OCR and QR recognition run locally."
                                ),
                                palette,
                            )),
                    )
                    .child(
                        widgets::section(tr!("远程桌面", "Remote desktop"), palette)
                            .child(widgets::card(surface, [self.remote_display_settings(cx)])),
                    )
            }
            SettingsTab::Pin => {
                let auto_ocr = self.toggle_row(
                    "settings-pin-auto-ocr",
                    tr!("贴图时自动识别文字", "Auto OCR on new pins"),
                    tr!(
                        "识别后可直接拖选文字。大图和长图会自动跳过，仍可按 O 手动识别。",
                        "Drag to select recognized text. Large or long images are skipped. Press O to run OCR manually."
                    ),
                    self.preferences.pin_auto_ocr,
                    cx,
                );
                let restore = self.toggle_row(
                    "settings-pin-restore",
                    tr!("保留最近关闭的贴图", "Keep recently closed pins"),
                    tr!("保留最近 20 张、7 天内关闭的贴图，可从托盘菜单或主界面贴图页恢复；贴图记录共用 256 MiB 空间。", "Keeps up to 20 pins closed in the last 7 days, restorable from the tray menu or the Pins page; pin records share 256 MiB."),
                    self.preferences.pin_restore,
                    cx,
                );
                let anchor = self.pin_settings(cx);
                let title = self.pin_title_settings(cx);
                column
                    .child(
                        widgets::section(tr!("文字识别", "OCR"), palette)
                            .child(widgets::card(surface, [auto_ocr])),
                    )
                    .child(
                        widgets::section(tr!("关闭与恢复", "Close and restore"), palette)
                            .child(widgets::card(surface, [restore])),
                    )
                    .child(
                        widgets::section(tr!("滚轮缩放", "Wheel zoom"), palette)
                            .child(widgets::card(surface, [anchor])),
                    )
                    .child(
                        widgets::section(tr!("贴图标题", "Pin title"), palette)
                            .child(widgets::card(surface, [title])),
                    )
            }
            SettingsTab::Translation => column.child(self.translation_settings(cx)),
            SettingsTab::Hotkeys if self.panel_route("quick-actions") => {
                #[cfg(feature = "embedded-host")]
                {
                    column.child(self.embedded_action_rows(width, window, cx))
                }
                #[cfg(not(feature = "embedded-host"))]
                {
                    column.child(self.quick_action_settings(cx))
                }
            }
            SettingsTab::Hotkeys => column.child(self.hotkey_settings(cx)),
            SettingsTab::Save => column.child(self.save_settings.clone()),
            SettingsTab::Toolbar => column.child(self.toolbar_settings(width, window, cx)),
        }
    }
}
/// 主题和语言共用一列；窄窗口移到说明下方，保留三个等宽点击区域。
fn appearance_row(
    icon: Icon,
    title: &'static str,
    description: &'static str,
    choices: gpui::Div,
    stacked: bool,
    palette: crate::capture_toolbar::Palette,
) -> AnyElement {
    widgets::general_row(icon, title, Some(description.into()), palette)
        .when(stacked, |row| row.flex_col().items_start().gap_3())
        .child(choices.flex_shrink_0().w(px(336.)).max_w_full())
        .into_any_element()
}

fn nav_item(
    id: &'static str,
    icon: Icon,
    title: &'static str,
    selected: bool,
    palette: crate::capture_toolbar::Palette,
    surface: Surface,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .relative()
        .flex_shrink_0()
        .h(px(40.))
        .pl_3()
        .pr_3()
        .flex()
        .items_center()
        .gap_3()
        .rounded_lg()
        .cursor_pointer()
        .text_size(px(14.))
        .text_color(rgb(palette.foreground))
        .when(selected, |item| {
            item.bg(rgb(surface.nav_selected))
                .text_color(rgb(palette.accent))
                .font_weight(FontWeight::SEMIBOLD)
        })
        .when(!selected, |item| {
            item.hover(move |style| style.bg(rgb(surface.nav_hover)))
        })
        .active(|style| style.opacity(0.8))
        .child(
            crate::toolbar_icons::action(
                icon,
                if selected {
                    palette.accent
                } else {
                    palette.muted
                },
            )
            .size(px(19.)),
        )
        .child(div().flex_1().min_w(px(0.)).text_ellipsis().child(title))
}
/// 给长译名和品牌留出下限，宽窗利用额外空间拉开侧栏与正文。
fn sidebar_width(window: &Window) -> f32 {
    // 页签：内外边距各 12×2、图标 19、间距 12、侧栏分隔线 1。
    let tabs = SettingsTab::ALL
        .iter()
        .map(|tab| tab.title())
        .chain(MainPage::CONTENT.iter().map(|page| page.title()))
        .chain([tr!("帮助", "Help")])
        .map(|title| widgets::text_width(window, title, 14., FontWeight::SEMIBOLD) + 80.)
        .fold(0., f32::max);
    let brand = widgets::text_width(window, crate::brand::NAME, 18., FontWeight::SEMIBOLD) + 81.;
    let viewport = f32::from(window.viewport_size().width);
    tabs.max(brand)
        .max((viewport * 0.18).round().min(208.))
        .min((viewport * 0.3).max(120.))
}

/// 页眉与表单共用左右留白和可用宽度。图库、贴图页自行计算网格和布局图。
fn page_inset(page: MainPage, available: f32) -> f32 {
    let max_width = match page {
        MainPage::Settings => 840.,
        MainPage::Help => 960.,
        MainPage::History | MainPage::Pins => return 32.,
    };
    let padding = (available * 0.04).round().clamp(16., 40.);
    padding.max(((available - max_width) / 2.).floor())
}
impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let recovery_notices = crate::config_recovery::take_notices();
        if !recovery_notices.is_empty() {
            self.status = recovery_notices.join("；");
        }
        let embedded = self.is_panel();
        if !embedded {
            crate::theme::sync_window(window, cx);
        }
        self.reconcile_media_popup(window, cx);
        self.reconcile_tool_popup(window, cx);
        self.ui_positions.borrow_mut().clear();
        let palette = widgets::palette(cx);
        let surface: Surface = widgets::surface(cx);
        if self.update.handing_off() {
            return div()
                .size_full()
                .bg(rgb(surface.page))
                .text_color(rgb(palette.foreground))
                .flex()
                .items_center()
                .justify_center()
                .child(tr!(
                    "正在更新，完成后将自动重启…",
                    "Updating and restarting…"
                ));
        }
        let available = self.panel_width(window);
        let inset = if embedded {
            self.host_inset(available)
        } else {
            page_inset(self.page, available)
        };
        let width = available - 2. * inset;
        let body_content = match self.page {
            MainPage::Settings => self.tab_content(width, window, cx),
            MainPage::Help => self.help_content(width, cx),
            MainPage::Pins | MainPage::History => div(),
        };
        let scroll_key = match self.page {
            MainPage::Settings if self.panel_route("quick-actions") => {
                if self.quick_actions.editing() {
                    91
                } else {
                    90
                }
            }
            MainPage::Settings => self.tab as usize,
            page => 100 + page.wire(),
        };
        // 贴图页与历史页自带布局和滚动区，不套设置页的整页滚动。
        let content = if self.page == MainPage::History {
            self.history_body(window, cx)
        } else if self.page == MainPage::Pins {
            self.pins_body(window, cx)
        } else {
            div()
                .id(("settings-scroll", scroll_key))
                .size_full()
                .overflow_y_scroll()
                .when(
                    (embedded && !self.panel_route("quick-actions"))
                        || (self.page == MainPage::Settings && self.tab == SettingsTab::General),
                    |body| body.track_scroll(&self.general_scroll),
                )
                .map(|body| {
                    #[cfg(feature = "embedded-host")]
                    if self.panel_route("quick-actions") {
                        return body.track_scroll(
                            self.quick_actions.rows.scroll(self.quick_actions.editing()),
                        );
                    }
                    body
                })
                .px(px(inset))
                .pt_1()
                .pb_8()
                .flex()
                .flex_col()
                .min_w(px(0.))
                .child(body_content)
                .into_any_element()
        };
        let toast = self.status_toast(cx);
        let apply_bar = self.save_apply_bar(cx);
        let (page_title, page_description) = if self.panel_route("quick-actions") {
            (tr!("动作与触发", "Actions & triggers"), "")
        } else if self.panel_route("hotkeys") {
            (tr!("更多组合", "Extra triggers"), "")
        } else if self.panel_route("tools") {
            (
                tr!("图片工具", "Image tools"),
                tr!(
                    "选择工具后，从图库选取素材，也可直接拖入图片。",
                    "Choose a tool and pick files from the library or drag images here."
                ),
            )
        } else if self.panel_route("general") {
            (
                tr!("截图偏好", "Capture preferences"),
                tr!(
                    "调整截图与贴图窗口的外观、语言和本机历史。",
                    "Appearance, language and local history for capture and pin windows."
                ),
            )
        } else if self.page == MainPage::Settings {
            (self.tab.title(), self.tab.description())
        } else {
            (self.page.title(), self.page.description())
        };
        // 页面级操作放在标题右侧，不必滚到底部寻找。
        // 标题行整体是原生拖动区，操作按钮所在宽度要从拖动层里让出，否则点击会变成拖窗口。
        let (header_action, header_action_width) = match (self.page, self.tab) {
            (MainPage::Settings, SettingsTab::Toolbar) => {
                let width = Self::toolbar_reset_width(window);
                (Some(self.toolbar_reset_button(width, cx)), width)
            }
            (MainPage::Settings, SettingsTab::Save) => {
                let width = Self::save_reset_width(window);
                (Some(self.save_reset_button(width, cx)), width)
            }
            _ => (None, 0.),
        };
        let update_button = (!cfg!(feature = "embedded-host"))
            .then(|| self.update_title_button(cx))
            .flatten();
        let header_action_width = match (&header_action, &update_button) {
            (_, None) => header_action_width,
            (None, Some(_)) => 32.,
            (Some(_), Some(_)) => header_action_width + 12. + 32.,
        };
        let header_right = if embedded {
            inset
        } else {
            inset.max(titlebar::CAPTION_WIDTH + 16.)
        };
        let band = titlebar::resize_band(window);
        // 表单 IME/快捷键录制守卫挂在正文上；标题行的拖动与窗口按钮走原生
        // 非客户区命中，不产生客户区按下，因此始终可用。
        let body = div()
            .size_full()
            .min_h(px(0.))
            .flex()
            .overflow_hidden()
            // 外部图片拖进主窗口任意位置：加入图库的“外部文件”组并选中。
            .on_drop(
                cx.listener(|view, paths: &gpui::ExternalPaths, window, cx| {
                    #[cfg(feature = "embedded-host")]
                    if view.is_panel() && !view.panel_can_leave(cx) {
                        view.status = tr!(
                            "请先结束当前编辑，再添加图片。",
                            "Finish editing before adding images."
                        )
                        .into();
                        cx.notify();
                        return;
                    }
                    view.history_add_files(paths.paths().to_vec(), cx);
                    window.focus(&view.history_focus_handle());
                }),
            )
            .capture_any_mouse_down(cx.listener(|view, _, _, cx| {
                if view.save_settings.read(cx).is_composing(cx)
                    || view.translation_fields.is_composing(cx)
                {
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, _, _, cx| {
                    if view.recording_hotkey {
                        view.stop_recording_hotkey();
                        view.status = tr!(
                            "已取消录制，保留原有快捷键。",
                            "Recording canceled; the previous hotkey is kept."
                        )
                        .into();
                        cx.notify();
                    }
                }),
            )
            .when(!embedded, |body| {
                body.child(self.sidebar(sidebar_width(window), band, cx))
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .min_h(px(0.))
                    .h_full()
                    .flex()
                    .flex_col()
                    // 图库与已带宿主导航的触发页直接从操作区开始。
                    .when(
                        !(embedded
                            && (self.page == MainPage::History
                                || self.panel_route("hotkeys")
                                || self.panel_route("quick-actions"))),
                        |body| {
                            body.child(
                                div()
                                    .relative()
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .pl(px(inset))
                                            .pr(px(header_right))
                                            .pt(px(if embedded {
                                                14.
                                            } else {
                                                (titlebar::BRAND_HEIGHT - 32.) / 2.
                                            }))
                                            .pb_4()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .h(px(32.))
                                                    .flex()
                                                    .items_center()
                                                    .gap_3()
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w(px(0.))
                                                            .text_size(px(
                                                                crate::ui_palette::metrics().title,
                                                            ))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_ellipsis()
                                                            .child(page_title),
                                                    )
                                                    .children(header_action)
                                                    .children(update_button),
                                            )
                                            .child(
                                                div()
                                                    .mt_1()
                                                    .text_size(px(13.))
                                                    .text_color(rgb(palette.muted))
                                                    .child(page_description),
                                            ),
                                    )
                                    .when(!embedded, |header| {
                                        header
                                            .child(titlebar::drag_layer(
                                                if header_action_width > 0. {
                                                    header_right + header_action_width + 8.
                                                } else {
                                                    titlebar::CAPTION_WIDTH
                                                },
                                                band,
                                            ))
                                            .child(titlebar::caption_buttons(band, window, cx))
                                    }),
                            )
                        },
                    )
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_hidden()
                            .child(content)
                            .child(self.content_probe())
                            .children(toast),
                    )
                    .children(apply_bar),
            );
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            // 嵌入面板底色与壁纸由宿主提供，卡片和弹出菜单仍然不透明。
            .when(!embedded, |root| root.bg(rgb(surface.page)))
            .text_color(rgb(palette.foreground))
            .font_family("Microsoft YaHei UI")
            .text_size(px(14.))
            .child(body)
            .children(self.media_popup_element(window, cx))
            .children(self.tool_popup_element(window, cx))
    }
}
