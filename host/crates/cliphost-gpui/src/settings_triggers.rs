//! Group global bindings separately from gestures and in-window keys.
//! All edits use SettingsForm's existing per-field queue and undo lifecycle.
use super::*;
use cliphost_core::global_hotkey::{self, BindingState, Recording, WIN_V_CHORD};

pub(super) fn moved_to_trigger(page: &str, key: &str) -> bool {
    page == "quickPaste" && matches!(key, "HotkeyQuickPaste" | "MouseWheelTrigger")
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum TriggerTab {
    #[default]
    Keyboard,
    #[cfg(all(windows, feature = "fusion"))]
    Capture,
    Gestures,
    Window,
}

#[cfg(all(windows, feature = "fusion"))]
#[path = "settings_action_rows.rs"]
mod action_rows;
#[cfg(all(windows, feature = "fusion"))]
pub(super) use action_rows::ActionRows;

impl TriggerTab {
    pub(super) fn actions(self) -> bool {
        #[cfg(all(windows, feature = "fusion"))]
        return matches!(self, Self::Capture | Self::Keyboard);
        #[cfg(not(all(windows, feature = "fusion")))]
        false
    }

    pub(super) fn includes(self, anchor: Option<&str>) -> bool {
        self.matches(anchor) || (self.actions() && matches!(anchor, Some("keyboard" | "capture")))
    }

    #[cfg(all(windows, feature = "fusion"))]
    pub(super) fn flow_filter(route: &str) -> Option<bool> {
        Self::for_route(route)
            .filter(|t| t.actions())
            .map(|_| matches!(route, "shot-quick-actions" | "shot-action-keys"))
    }

    const ALL: &'static [Self] = &[
        Self::Keyboard,
        #[cfg(all(windows, feature = "fusion"))]
        Self::Capture,
        Self::Gestures,
        Self::Window,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::Keyboard => "keyboard",
            #[cfg(all(windows, feature = "fusion"))]
            Self::Capture => "capture",
            Self::Gestures => "gestures",
            Self::Window => "window",
        }
    }

    pub(super) fn matches(self, anchor: Option<&str>) -> bool {
        self.id() == anchor.unwrap_or("keyboard")
    }

    pub(super) fn for_route(page: &str) -> Option<Self> {
        #[cfg(all(windows, feature = "fusion"))]
        if matches!(
            page,
            "shot-quick-actions" | "shot-action-keys" | "trigger/actions"
        ) {
            return Some(Self::Keyboard);
        }
        if page == "trigger" {
            return Some(Self::Keyboard);
        }
        let name = page.strip_prefix("trigger/")?;
        Self::ALL.iter().copied().find(|tab| tab.id() == name)
    }

    fn label(self, narrow: bool) -> &'static str {
        if narrow {
            return match self {
                Self::Keyboard => tr("剪贴板", "Clips"),
                #[cfg(all(windows, feature = "fusion"))]
                Self::Capture => tr("截图", "Capture"),
                Self::Gestures => tr("鼠标与输入", "Input"),
                Self::Window => tr("窗口内", "Window"),
            };
        }
        match self {
            Self::Keyboard => tr("剪贴板与菜单", "Clipboard"),
            #[cfg(all(windows, feature = "fusion"))]
            Self::Capture => tr("截图与录屏", "Capture"),
            Self::Gestures => tr("鼠标与输入", "Gestures"),
            Self::Window => tr("窗口内", "In window"),
        }
    }
}

pub(super) struct Capture {
    key: String,
    receipt: Arc<Recording>,
    #[cfg(all(windows, feature = "fusion"))]
    _embedded: Option<rustshot::embedded_triggers::Recording>,
}

impl std::ops::Deref for Capture {
    type Target = str;
    fn deref(&self) -> &str {
        &self.key
    }
}

pub(super) fn hotkey_chord(key: &str, modifiers: &gpui::Modifiers) -> Option<String> {
    let mut parts = Vec::new();
    for (on, name) in [
        (modifiers.control, "Ctrl"),
        (modifiers.alt, "Alt"),
        (modifiers.shift, "Shift"),
        (modifiers.platform, "Win"),
    ] {
        if on {
            parts.push(name);
        }
    }
    parts.push(key);
    let chord = global_hotkey::normalize(&parts.join("+"));
    (!chord.is_empty()).then_some(chord)
}

pub(super) fn hotkey_display(chord: &str) -> String {
    let display = global_hotkey::format_display(chord);
    if display.is_empty() {
        chord.to_string()
    } else {
        display.replace('+', " + ")
    }
}

fn conflict(chord: &str, label: &str) -> String {
    cliphost_core::trf!(
        "{} 已分配给「{}」，请换一个组合键。",
        "{} is assigned to {}. Try another combination.",
        hotkey_display(chord),
        label
    )
}

fn check_edit(
    config_id: &str,
    fields: &[Value],
    capture_enabled: bool,
    key: &str,
    value: &Value,
) -> Result<(), String> {
    let chord = if key == "UseWinVShortcut" {
        if value != true {
            return Ok(());
        }
        WIN_V_CHORD.to_string()
    } else {
        let raw = value.as_str().unwrap_or_default();
        if raw.is_empty() {
            return Ok(());
        }
        let chord = global_hotkey::normalize(raw);
        let Some((mods, vk)) = global_hotkey::try_to_native(&chord) else {
            return Err(tr("无法识别这个按键。", "This key is unsupported.").into());
        };
        if chord == WIN_V_CHORD && key != "HotkeyQuickPaste" {
            return Err(tr(
                "请在「系统快捷键」中单独启用 Win + V。",
                "Enable Win + V under Windows shortcut.",
            )
            .into());
        }
        // A bare letter would make ordinary typing impossible across all applications.
        if mods.native_flags() == 0 && !matches!(vk, 0x70..=0x87 | 0x2C) {
            return Err(tr(
                "请搭配修饰键，或单独使用功能键。",
                "Include a modifier or use a function key.",
            )
            .into());
        }
        chord
    };
    for field in fields {
        let other = field["key"].as_str().unwrap_or_default();
        if chord == WIN_V_CHORD && key != "UseWinVShortcut" && other == "UseWinVShortcut" && field["value"] == true {
            return Err(conflict(&chord, field["label"].as_str().unwrap_or(other)));
        }
        if !capture_enabled && super::capture_field(config_id, other) {
            continue;
        }
        if other != key
            && kind(field) == Kind::Hotkey
            && global_hotkey::normalize(&text_value(field)) == chord
        {
            return Err(conflict(&chord, field["label"].as_str().unwrap_or(other)));
        }
    }
    Ok(())
}

fn icon_for(key: &str) -> &'static str {
    match key {
        "HotkeyClipToggle" => "clipboard",
        "HotkeyFavorToggle" => "star",
        "HotkeyQuickPaste" => "paste",
        "HotkeySuperMenu" => "list",
        "HotkeyCapture" => "capture",
        "HotkeyCaptureFullscreen" => "desktop",
        "HotkeyCaptureAllScreens" => "multi-screen",
        "HotkeyCaptureRecord" => "record",
        "HotkeyCaptureOcr" => "ocr",
        "HotkeyCapturePin" => "pin",
        "HotkeyCapturePins" => "pins",
        "HotkeyCaptureHistory" => "history",
        _ => "keyboard",
    }
}

/// Keep the same tab strip mounted while switching between the settings form
/// and the embedded recorders. The first tab hosts the shared action list.
#[cfg(all(windows, feature = "fusion"))]
mod navigation {
    use super::*;

    fn routes(capture_enabled: bool) -> &'static [&'static str] {
        if capture_enabled {
            &[
                "trigger/actions",
                "shot-hotkeys",
                "trigger/gestures",
                "trigger/window",
            ]
        } else {
            &["trigger/actions", "trigger/gestures", "trigger/window"]
        }
    }

    fn active_index(routes: &[&str], page: &str, form_tab: TriggerTab) -> Option<usize> {
        routes.iter().position(|&route| {
            if page == "trigger" {
                TriggerTab::for_route(route) == Some(form_tab)
                    || (form_tab.actions() && route == "trigger/actions")
            } else {
                page == route
            }
        })
    }

    fn label(route: &str, compact: bool) -> &'static str {
        match route {
            "shot-hotkeys" if compact => tr("组合", "Extra"),
            "trigger/actions" => tr("动作列表", "Actions"),
            "trigger/gestures" if compact => tr("输入", "Input"),
            "trigger/window" if compact => tr("窗口", "Local"),
            _ => TriggerTab::for_route(route)
                .map(|tab| tab.label(compact))
                .unwrap_or_else(|| {
                    fusion_pages::find(route)
                        .expect("trigger destination")
                        .title()
                }),
        }
    }

    fn next(index: usize, key: &str, count: usize) -> Option<usize> {
        match key {
            "left" => Some((index + count - 1) % count),
            "right" => Some((index + 1) % count),
            _ => None,
        }
    }

    impl SettingsWindow {
        fn switch_trigger_page(
            &mut self,
            route: &str,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if self.leave.is_some() || self.closed {
                return;
            }
            self.navigate(route, window, cx);
            // request_leave blurs the window on an accepted transition. Restore
            // the persistent strip afterwards without stealing a failed editor's focus.
            if self.leave.is_some() || self.active == settings_page_id(route) {
                self.trigger_strip_focus.focus(window);
                if self.active == "trigger" && self.leave.is_none() {
                    self.scroll.set_offset(point(px(0.), px(0.)));
                }
            }
        }

        pub(in super::super) fn trigger_navigation(
            &self,
            width: f32,
            cx: &Context<Self>,
        ) -> Option<AnyElement> {
            if self.search_query.is_active() || settings_navigation_id(&self.active) != "trigger" {
                return None;
            }
            let routes = routes(self.host.capture_enabled());
            let active = active_index(routes, &self.active, self.form.read(cx).trigger_tab)?;
            let t = self.tokens.theme(self.dark);
            let palette = self.palette(t);
            let compact = width < 650.;
            let narrow = width < 420.;
            let border = palette.focus_border;
            let text = color(&t.text);
            let muted = color(&t.text_secondary);
            Some(
                div()
                    .id("trigger-tabs")
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(if narrow { 1. } else { 3. }))
                    .px(px(if narrow { 8. } else { 16. }))
                    .py(px(9.))
                    .border_b_1()
                    .border_color(palette.row_border)
                    .track_focus(&self.trigger_strip_focus)
                    .focus(move |s| s.border_color(border))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                        let Some(index) = next(active, &event.keystroke.key, routes.len()) else {
                            return;
                        };
                        window.prevent_default();
                        cx.stop_propagation();
                        this.switch_trigger_page(routes[index], window, cx);
                    }))
                    .children(routes.iter().enumerate().map(|(index, &route)| {
                        let name = label(route, compact);
                        div()
                            .id(SharedString::from(format!(
                                "trigger-tab-{}",
                                route.trim_start_matches("trigger/")
                            )))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(px(31.))
                            .px(px(if narrow {
                                4.
                            } else if compact {
                                7.
                            } else {
                                10.
                            }))
                            .text_size(px(if narrow { 12. } else { 13. }))
                            .whitespace_nowrap()
                            .rounded(px(7.))
                            .text_color(muted)
                            .when(index == active, |s| {
                                s.bg(palette.selected)
                                    .text_color(text)
                                    .font_weight(FontWeight::SEMIBOLD)
                            })
                            .when(index != active, |s| {
                                s.cursor_pointer()
                                    .hover(move |s| s.bg(palette.control_hover))
                            })
                            .when(compact, |s| {
                                s.tooltip(settings_help(label(route, false).into(), t.clone()))
                            })
                            .child(name)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.switch_trigger_page(route, window, cx)
                            }))
                    }))
                    .into_any_element(),
            )
        }
    }

    #[cfg(test)]
    #[test]
    fn fusion_trigger_strip_roundtrips_routes_and_wraps_at_both_ends() {
        assert_eq!(TriggerTab::flow_filter("trigger/capture"), Some(false));
        assert_eq!(TriggerTab::flow_filter("trigger/gestures"), None);
        assert_eq!(
            routes(false),
            &["trigger/actions", "trigger/gestures", "trigger/window"]
        );
        for capture_enabled in [true, false] {
            let routes = routes(capture_enabled);
            assert_eq!(routes.contains(&"shot-hotkeys"), capture_enabled);
            assert_eq!(next(0, "left", routes.len()), Some(routes.len() - 1));
            assert_eq!(next(routes.len() - 1, "right", routes.len()), Some(0));
            assert_eq!(next(0, "tab", routes.len()), None);
            assert_eq!(
                active_index(routes, "shot-quick-actions", TriggerTab::Keyboard),
                None
            );
            assert_eq!(
                active_index(routes, "trigger", TriggerTab::Capture),
                Some(0)
            );
            for (i, &route) in routes.iter().enumerate() {
                let parsed = settings_page_from_route(&format!("/main/settings/{route}")).unwrap();
                assert_eq!(parsed, route);
                let tab = TriggerTab::for_route(route).unwrap_or_default();
                assert_eq!(active_index(routes, settings_page_id(route), tab), Some(i));
                assert_eq!(settings_navigation_id(route), "trigger");
                assert!(!label(route, true).is_empty());
            }
        }
    }
}

impl SettingsForm {
    pub(super) fn show_trigger_tabs(&self) -> bool {
        self.config_id == "trigger"
            && self.standalone_window
            && !self.compact
            && self.search_keys.is_none()
    }

    pub(super) fn select_trigger_tab(&mut self, tab: TriggerTab, cx: &mut Context<Self>) {
        if self.leave_locked {
            return;
        }
        self.capture = None;
        self.trigger_issue = None;
        self.choice_popup = None;
        #[cfg(all(windows, feature = "fusion"))]
        self.action_rows.close();
        self.trigger_tab = tab;
        self.sync_slider_visibility(cx);
        cx.notify();
    }

    pub(super) fn trigger_tabs(
        &self,
        t: &ThemeTokens,
        window: &Window,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let palette = self.palette(t);
        let help = match self.trigger_tab {
            TriggerTab::Keyboard => tr("点按组合键即可修改。Esc 取消，Backspace 清除。", "Select a shortcut to change it. Esc cancels, Backspace clears."),
            #[cfg(all(windows, feature = "fusion"))]
            TriggerTab::Capture => tr("点按录入，Backspace 清除。前缀键和鼠标组合可在「更多组合」中设置。", "Select to record, Backspace to clear. Use Extra bindings for prefix keys and mouse combinations."),
            TriggerTab::Gestures => tr("选择如何用鼠标或输入文字唤起工具。", "Choose how mouse gestures and typed text open tools."),
            TriggerTab::Window => tr("这些设置只影响剪贴板窗口。", "These options apply to the clipboard window."),
        };
        if cfg!(all(windows, feature = "fusion")) {
            return widgets::description(palette).child(help);
        }
        let narrow = widgets::row_width(
            f32::from(window.viewport_size().width),
            &self.tokens.settings,
        ) < 440.;
        let tabs = widgets::segmented(palette)
            .id("trigger-tabs")
            .track_focus(&self.trigger_tab_focus)
            .focus(move |s| s.border_color(palette.focus_border))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let all = TriggerTab::ALL;
                let index = all
                    .iter()
                    .position(|&tab| tab == this.trigger_tab)
                    .unwrap_or(0);
                let next = match event.keystroke.key.as_str() {
                    "left" => (index + all.len() - 1) % all.len(),
                    "right" => (index + 1) % all.len(),
                    _ => return,
                };
                window.prevent_default();
                cx.stop_propagation();
                this.select_trigger_tab(all[next], cx);
            }))
            .children(TriggerTab::ALL.iter().copied().map(|tab| {
                self.chip(
                    format!("trigger-tab-{}", tab.id()).into(),
                    tab.label(narrow).into(),
                    self.trigger_tab == tab,
                    true,
                    t,
                    cx,
                )
                .justify_center()
                .when(narrow, |chip| chip.px(px(3.)).flex_basis(px(72.)))
                .when(tab == self.trigger_tab, |chip| {
                    chip.bg(palette.selected)
                        .border_color(palette.selected_border)
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.trigger_tab_focus.focus(window);
                    this.select_trigger_tab(tab, cx);
                }))
            }));
        div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(tabs)
            .child(widgets::description(palette).child(help))
    }

    pub(super) fn local_shortcuts(&self, t: &ThemeTokens) -> gpui::Div {
        let s = &self.tokens.settings;
        let palette = self.palette(t);
        let rows = [
            ("Ctrl + F", tr("搜索", "Search")),
            (
                "↑ / ↓",
                tr("选择上一条或下一条", "Select previous or next item"),
            ),
            ("← / →", tr("切换分类", "Switch category")),
            (
                "Tab",
                tr("切换剪贴板与收藏", "Switch between Clipboard and Favorites"),
            ),
            ("Enter", tr("粘贴选中项", "Paste selection")),
            ("Ctrl + C", tr("复制选中项", "Copy selection")),
            ("Ctrl + P", tr("置顶或取消置顶", "Toggle pin")),
            ("Esc", tr("关闭窗口", "Close window")),
        ]
        .into_iter()
        .map(|(key, action)| {
            div()
                .w_full()
                .px(px(12.))
                .py(px(8.))
                .flex()
                .gap(px(12.))
                .items_center()
                .text_size(px(13.))
                .text_color(color(&t.text))
                .child(div().flex_1().min_w_0().child(action))
                .child(div().text_color(palette.description).child(key))
                .into_any_element()
        });
        widgets::section(tr("列表快捷键 · 固定", "List shortcuts · fixed"), s, t)
            .child(widgets::card(rows, s, palette))
    }

    fn start_recording(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.leave_locked || !self.field_visible(key) {
            return;
        }
        #[cfg(windows)]
        let hwnd = crate::platform::hwnd(window)
            .map(|hwnd| hwnd.0 as isize)
            .unwrap_or_default();
        #[cfg(not(windows))]
        let hwnd = 0;
        self.trigger_issue = None;
        // Drop previous subscriptions before arming the new recording on the same HWND.
        self.capture = None;
        self.capture = Some(Capture {
            key: key.to_owned(),
            receipt: self.host.begin_shortcut_recording(hwnd),
            #[cfg(all(windows, feature = "fusion"))]
            _embedded: if self.host.capture_enabled() {
                rustshot::embedded_triggers::Recording::begin(hwnd)
            } else {
                None
            },
        });
        window.focus(&self.capture_focus);
        cx.notify();
    }

    fn stop_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(capture) = self.capture.take() {
            if let Some(focus) = self.choice_focus.get(&capture.key) {
                focus.focus(window);
            }
            self.trigger_issue = None;
            cx.notify();
        }
    }

    pub(super) fn poll_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(capture) = self.capture.as_ref() else {
            return;
        };
        let Some(command) = capture.receipt.take_pressed() else {
            return;
        };
        if command.key == capture.key {
            self.stop_recording(window, cx);
        } else if let Some(status) = self.host.shortcut_status(command.key) {
            self.trigger_issue = Some((
                capture.key.clone(),
                conflict(&status.chord, command.label.get()),
            ));
            cx.notify();
        }
    }

    #[cfg(all(windows, feature = "fusion"))]
    fn check_embedded_binding(&self, key: &str, value: &Value) -> Result<(), String> {
        if self.host.capture_enabled() {
            crate::host_fusion_triggers::validate(key, value)?;
        }
        Ok(())
    }

    // Undo bypasses the editor. Re-check the whole plan before enqueuing
    // any changes, including a key reassigned on the advanced page.
    #[cfg(all(windows, feature = "fusion"))]
    pub(super) fn check_embedded_undo(&self, plan: &[(String, Value, bool)]) -> Result<(), String> {
        if matches!(
            self.config_id.as_str(),
            "trigger" | "quickPaste" | "hotkeys"
        ) {
            for (key, value, write) in plan {
                if *write {
                    self.check_embedded_binding(key, value)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn validate_shortcut_edit(
        &mut self,
        key: &str,
        value: &Value,
        cx: &mut Context<Self>,
    ) -> bool {
        if cliphost_core::quick_paste::QUICK_PASTE_KEY_FIELDS.contains(&key) || key == "ResetQuickPasteKeys" {
            // Validate the entire local map against the current draft (not just
            // the last disk receipt) so duplicate keys never enter the queue.
            #[cfg(target_os = "macos")]
            let Some((mut config, trigger)) = self.host.macos_quick_key_draft() else {
                self.trigger_issue = Some((key.to_string(), tr(
                    "设置正忙，请稍后重试。", "Settings are busy. Try again shortly.",
                ).into()));
                cx.notify();
                return false;
            };
            #[cfg(not(target_os = "macos"))]
            let mut config = cliphost_core::settings_form::QuickPasteConfig::default();
            #[cfg(not(target_os = "macos"))]
            let mut trigger = cliphost_core::global_hotkey::DEFAULT_QUICK_PASTE.to_string();
            for field in &self.fields {
                let field_key = field["key"].as_str().unwrap_or_default();
                #[cfg(not(target_os = "macos"))]
                if field_key == "HotkeyQuickPaste" {
                    trigger = text_value(field);
                }
                config.action_keys.set_field(field_key, &text_value(field));
            }
            #[cfg(not(target_os = "macos"))]
            let result = cliphost_core::settings_form::apply_quick_paste_keys(
                &mut config, &json!({(key): value}), &trigger, false,
            );
            #[cfg(target_os = "macos")]
            let result = cliphost_core::settings_form::macos_quick_keys::apply_edit(
                &mut config, &json!({(key): value}), &trigger,
            );
            #[cfg(all(target_os = "macos", feature = "fusion"))]
            let result = result.and_then(|_| crate::macos_quick::check_action_keys(&config, key));
            if let Err(error) = result {
                self.trigger_issue = Some((key.to_string(), error));
                cx.notify();
                return false;
            }
            self.trigger_issue = None;
            return true;
        }
        #[cfg(all(windows, feature = "fusion"))]
        if let Err(message) = self.check_embedded_binding(key, value) {
            if key == "MouseWheelTrigger" {
                self.host
                    .show_host_toast(&message, "warning", None, Some(4200), None);
            } else {
                self.trigger_issue = Some((key.to_owned(), message));
            }
            cx.notify();
            return false;
        }
        if global_hotkey::shortcut(key).is_none() {
            return true;
        }
        if let Err(error) = check_edit(
            &self.config_id,
            &self.fields,
            self.host.capture_enabled(),
            key,
            value,
        ) {
            self.trigger_issue = Some((key.to_owned(), error));
            cx.notify();
            return false;
        }
        self.trigger_issue = None;
        true
    }

    fn capture_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.leave_locked {
            return;
        }
        let Some(key) = self.capture.as_ref().map(|c| c.key.clone()) else {
            return;
        };
        window.prevent_default();
        cx.stop_propagation();
        if event.is_held {
            return;
        }
        // GPUI folds Shift into punctuation on Windows. The layout mapper
        // recovers the original key and modifier before WPF normalization.
        let stroke = cx
            .keyboard_mapper()
            .map_key_equivalent(event.keystroke.clone(), false);
        let name = stroke.key();
        let mods = stroke.modifiers();
        let plain = !(mods.control || mods.alt || mods.shift || mods.platform);
        if plain && name == "escape" {
            self.stop_recording(window, cx);
            return;
        }
        let chord = if plain && matches!(name, "backspace" | "delete") {
            String::new()
        } else if let Some(chord) = hotkey_chord(name, mods) {
            chord
        } else {
            if !matches!(
                name,
                "shift" | "control" | "alt" | "platform" | "function" | "capslock"
            ) {
                self.trigger_issue = Some((
                    key,
                    tr(
                        "无法识别这个按键，请换一个。",
                        "Unsupported key. Try another.",
                    )
                    .into(),
                ));
                cx.notify();
            }
            return;
        };
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        let chord = if plain && chord.len() == 1 && chord.as_bytes()[0].is_ascii_alphabetic()
            && cliphost_core::settings_form::macos_quick_keys::FIELDS.contains(&key.as_str())
            && !cliphost_core::is_headless()
        {
            let Some(physical) = crate::macos_quick::recorded_letter() else {
                self.trigger_issue = Some((key, tr(
                    "请按美式布局的 A–Z 键位或功能键 F1–F20。",
                    "Use a US A–Z key position or F1–F20.",
                ).into()));
                cx.notify();
                return;
            };
            physical
        } else { chord };
        let value = json!(chord);
        if self.validate_shortcut_edit(&key, &value, cx) {
            self.stop_recording(window, cx);
            self.enqueue_save(&key, value, window, cx);
        }
    }

    pub(super) fn shortcut_issue(&self, field: &Value) -> Option<String> {
        let key = field["key"].as_str()?;
        if let Some((other, message)) = &self.trigger_issue {
            if other == key {
                return Some(message.clone());
            }
        }
        // Isolated visual previews deliberately have no Windows listener.
        if cfg!(debug_assertions) && cliphost_core::is_headless() {
            return None;
        }
        let status = self.host.shortcut_status(key)?;
        let current = if key == "UseWinVShortcut" && field["value"] == true {
            WIN_V_CHORD.to_string()
        } else {
            global_hotkey::normalize(&text_value(field))
        };
        if status.state == BindingState::Failed && status.chord == current {
            return Some(
                tr(
                    &status.message,
                    "Unavailable. Try a different shortcut or close the app using it.",
                )
                .into(),
            );
        }
        None
    }

    pub(super) fn shortcut_row(
        &self,
        field: &Value,
        t: &ThemeTokens,
        window: &Window,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        #[cfg(all(windows, feature = "fusion"))]
        if self.config_id == "trigger" {
            let width = widgets::row_width(
                f32::from(window.viewport_size().width),
                &self.tokens.settings,
            );
            return self.unified_action_row(field, t, width, cx);
        }
        let key = field["key"].as_str().unwrap_or_default();
        let palette = self.palette(t);
        let narrow = widgets::row_width(
            f32::from(window.viewport_size().width),
            &self.tokens.settings,
        ) < 420.;
        let capturing = self.capture.as_deref() == Some(key);
        let label = field["label"].as_str().unwrap_or_default().to_string();
        let hint = field["description"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let error = self.shortcut_issue(field);
        let id = SharedString::from(format!("trigger-row-{key}"));
        let hover = self.hover_progress(&id, motion::HOVER);
        let title = div()
            .id(SharedString::from(format!("trigger-label-{key}")))
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(10.))
            .when(!narrow, |d| d.flex_1())
            .child(
                svg()
                    .path(
                        self.tokens
                            .icons
                            .get(icon_for(key))
                            .cloned()
                            .unwrap_or_default(),
                    )
                    .size(px(16.))
                    .flex_none()
                    .text_color(if capturing {
                        color(&t.accent)
                    } else {
                        color(&t.text_secondary)
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(color(&t.text))
                    .child(label),
            )
            .tooltip(settings_help(hint, t.clone()));
        let line = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_none()
            .gap(px(8.))
            .when(narrow, |d| d.flex_col())
            .when(!narrow, |d| d.items_center())
            .child(title)
            .child(
                div()
                    .min_w_0()
                    .flex_none()
                    .when(narrow, |d| d.w_full())
                    .when(!narrow, |d| d.w(px(238.)))
                    .child(self.shortcut_control(field, t, cx)),
            );
        div()
            .id(id.clone())
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(4.))
            .rounded(px(6.))
            .px(px(12.))
            .py(px(6.))
            .bg(if capturing {
                palette.selected
            } else {
                mix_hsla(gpui::transparent_black(), palette.row_hover, hover)
            })
            .on_hover(Self::hover_listener(id, cx))
            .child(line)
            .when_some(error, |d, error| {
                d.child(
                    widgets::description(palette)
                        .text_color(color(&t.error))
                        .child(error),
                )
            })
    }

    fn shortcut_box(
        &self,
        id: SharedString,
        value: &str,
        capturing: bool,
        t: &ThemeTokens,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        #[cfg(all(windows, feature = "fusion"))]
        if self.config_id == "trigger" {
            let keys = (!capturing && !value.is_empty()).then(|| vec![hotkey_display(value)]);
            return rustshot::embedded_view::ActionList::shortcut_field(id, keys, capturing, cx)
                .min_w_0()
                .flex_1();
        }
        let palette = self.palette(t);
        let hover = self.hover_progress(&id, motion::HOVER);
        div()
            .id(id.clone())
            .min_w_0()
            .flex_1()
            .min_h(px(32.))
            .flex()
            .flex_wrap()
            .justify_center()
            .items_center()
            .gap(px(4.))
            .px(px(6.))
            .py(px(4.))
            .rounded(px(6.))
            .border_1()
            .border_color(if capturing {
                palette.focus_border
            } else {
                mix_hsla(palette.control_border, palette.control_hover_border, hover)
            })
            .bg(mix_hsla(palette.control, palette.control_hover, hover))
            .text_size(px(12.))
            .line_height(px(18.))
            .cursor_pointer()
            .on_hover(Self::hover_listener(id, cx))
            .when(capturing, |d| {
                d.text_color(color(&t.accent))
                    .child(tr("请按下组合键…", "Press shortcut…"))
            })
            .when(!capturing && value.is_empty(), |d| {
                d.text_color(palette.description)
                    .child(tr("点击设置", "Set shortcut"))
            })
            .when(!capturing && !value.is_empty(), |d| {
                d.text_color(color(&t.text))
                    .font_weight(FontWeight::MEDIUM)
                    .child(hotkey_display(value))
            })
    }

    pub(super) fn shortcut_control(
        &self,
        field: &Value,
        t: &ThemeTokens,
        cx: &Context<Self>,
    ) -> AnyElement {
        let key = field["key"].as_str().unwrap_or_default().to_string();
        let capturing = self.capture.as_deref() == Some(&key);
        let value = text_value(field);
        let default = global_hotkey::shortcut(&key)
            .map(|s| s.default_chord())
            .or_else(|| {
                #[cfg(target_os = "macos")]
                if let Some(default) = cliphost_core::settings_form::macos_quick_keys::default_for_field(&key) {
                    return Some(default);
                }
                cliphost_core::quick_paste::QuickPasteKeys::default_for_field(&key)
            })
            .unwrap_or_default();
        let palette = self.palette(t);
        let id = SharedString::from(format!("hotkey-{key}"));
        let click = key.clone();
        let keyboard = key.clone();
        let recorder = self
            .shortcut_box(id, &value, capturing, t, cx)
            .when(capturing, |d| {
                d.track_focus(&self.capture_focus)
                    .on_key_down(cx.listener(Self::capture_key))
            })
            .when(!capturing, |d| {
                d.when_some(self.choice_focus.get(&key), |d, focus| {
                    d.track_focus(focus)
                        .focus(move |s| s.border_color(palette.focus_border))
                        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                            if event.is_held || event.keystroke.modifiers.modified() {
                                return;
                            }
                            match event.keystroke.key.as_str() {
                                "enter" | "space" => this.start_recording(&keyboard, window, cx),
                                "backspace" | "delete" => {
                                    this.save(&keyboard, json!(""), window, cx)
                                }
                                _ => return,
                            }
                            window.prevent_default();
                            cx.stop_propagation();
                        }))
                })
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.capture.as_deref() == Some(&click) {
                    this.stop_recording(window, cx);
                } else {
                    this.start_recording(&click, window, cx);
                }
            }));
        #[cfg(all(windows, feature = "fusion"))]
        if self.config_id == "trigger" {
            let recorder = recorder.when(capturing, |d| {
                d.on_mouse_down_out(cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                    this.capture = None;
                    this.trigger_issue = None;
                    cx.notify();
                }))
            });
            return div()
                .w_full()
                .min_w_0()
                .flex()
                .child(recorder)
                .into_any_element();
        }
        let mut row = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(recorder);
        let clear = !value.is_empty();
        let reset = !default.is_empty() && default != value;
        for (enabled, icon, label, chord) in [
            (reset, "refresh", tr("恢复默认", "Restore default"), default),
            (clear, "close", tr("清除快捷键", "Clear shortcut"), ""),
        ] {
            let mut slot = div().size(px(28.)).flex_none();
            if enabled {
                let key = key.clone();
                let id = SharedString::from(format!("shortcut-{icon}-{key}"));
                let hover = self.hover_progress(&id, motion::HOVER);
                slot = slot.child(
                    div()
                        .id(id.clone())
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .bg(mix_hsla(
                            gpui::transparent_black(),
                            palette.control_hover,
                            hover,
                        ))
                        .on_hover(Self::hover_listener(id, cx))
                        .child(
                            svg()
                                .path(self.tokens.icons.get(icon).cloned().unwrap_or_default())
                                .size(px(14.))
                                .text_color(color(&t.text_secondary)),
                        )
                        .tooltip(settings_help(label.into(), t.clone()))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.stop_recording(window, cx);
                            this.save(&key, json!(chord), window, cx);
                        })),
                );
            }
            row = row.child(slot);
        }
        row.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema(page: &str) -> Value {
        cliphost_core::settings_form::build_form(
            page,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            "",
            &Default::default(),
            &[],
        )
    }

    #[test]
    fn shortcut_editor_rejects_conflicts_and_protects_normal_typing() {
        let form = schema("trigger");
        let fields = form["fields"].as_array().unwrap();
        let check = |key, value| check_edit("trigger", fields, true, key, &value);
        for duplicate in ["Alt+Oem3", "Win+Oem3", "Ctrl+Shift+Oem3", "Win+V"] {
            assert!(check("HotkeyClipToggle", json!(duplicate)).is_err());
        }
        for invalid in ["Q", "2", "Tab", "Unknown", "Ctrl+Invalid"] {
            assert!(check("HotkeyClipToggle", json!(invalid)).is_err());
        }
        for valid in ["", "Ctrl+Oem3", "Ctrl+Shift+X", "F12", "PrintScreen"] {
            assert!(check("HotkeyClipToggle", json!(valid)).is_ok());
        }
        assert!(check("UseWinVShortcut", json!(true)).is_ok());
        let mut fields = fields.clone();
        for f in &mut fields {
            if f["key"] == "UseWinVShortcut" { f["value"] = json!(false); }
        }
        assert!(check_edit("trigger", &fields, true, "HotkeyQuickPaste", &json!("Win+V")).is_ok());
        for f in &mut fields {
            if f["key"] == "UseWinVShortcut" { f["value"] = json!(true); }
        }
        assert!(check_edit("trigger", &fields, true, "HotkeyQuickPaste", &json!("Win+V")).is_err());
        assert_eq!(
            hotkey_chord("left", &Default::default()).as_deref(),
            Some("Left")
        );
        assert_eq!(hotkey_display("Ctrl+OemMinus"), "Ctrl + -");
    }

    #[cfg(all(windows, feature = "fusion"))]
    #[test]
    fn disabled_capture_bindings_do_not_reserve_keys_in_the_editor() {
        let mut form = schema("trigger");
        let fields = form["fields"].as_array_mut().unwrap();
        let capture = fields
            .iter_mut()
            .find(|f| f["key"] == "HotkeyCapture")
            .unwrap();
        capture["value"] = json!("Ctrl+F12");
        let check = |enabled, chord| {
            check_edit(
                "trigger",
                fields,
                enabled,
                "HotkeyClipToggle",
                &json!(chord),
            )
        };
        assert!(check(true, "Ctrl+F12").is_err());
        assert!(check(false, "Ctrl+F12").is_ok());
        assert!(check(false, "Alt+Oem3").is_err());
    }

    #[test]
    fn shortcut_tabs_cover_all_global_bindings_and_leave_search_results_accessible() {
        let form = schema("trigger");
        for field in form["fields"].as_array().unwrap() {
            let key = field["key"].as_str().unwrap();
            let section = settings_layout::section("trigger", key).unwrap();
            let count = TriggerTab::ALL
                .iter()
                .filter(|tab| tab.matches(section.anchor.as_deref()))
                .count();
            assert_eq!(count, 1, "{key}");
            assert_eq!(
                TriggerTab::for_route(&format!("trigger/{}", section.anchor.as_deref().unwrap()))
                    .unwrap()
                    .id(),
                section.anchor.as_deref().unwrap()
            );
        }
        let mut index = SettingsSearchIndex::default();
        index.upsert("trigger", "", &form);
        index.upsert("quickPaste", "", &schema("quickPaste"));
        let ids = ["trigger".to_string(), "quickPaste".to_string()];
        let matches = index.matches("MouseWheelTrigger", &ids);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].config_id, "trigger");
        assert_eq!(
            !index.matches("HotkeyCaptureOcr", &ids).is_empty(),
            cfg!(all(windows, feature = "fusion"))
        );
        #[cfg(all(windows, feature = "fusion"))]
        for query in [
            tr("截图+识别+复制", "Capture and copy text"),
            "截图识别复制",
            "框选识别并复制文字",
        ] {
            assert!(
                index.matches(query, &ids).iter().any(|hit| {
                    hit.config_id == "trigger" && hit.field_keys.contains("HotkeyCaptureOcr")
                }),
                "{query}"
            );
        }
    }
}
