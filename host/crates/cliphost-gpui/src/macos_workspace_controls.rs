//! The workspace and the menu bar share one session. Read only registrations
//! and checkmarks here. A click goes through the corresponding menu handler.
use super::*;

#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Control {
    Keys = 1,
    Quick = 2,
    Return = 4,
    Numbers = 8,
    Double = 16,
    Customize = 32,
    Notice = 64,
    Single = 128,
    Enter = 256,
}

// ECWorkspaceState in macos_status.m. Only bindings registered for this
// session are present. Values use the capture action editor's chord encoding.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub(super) struct Session {
    flags: u32,
    chords: [u8; 26],
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn eaclip_workspace_state(out: *mut Session) -> bool;
    fn eaclip_workspace_action(action: u32, expected: u32) -> bool;
    fn eaclip_workspace_customize(action: u32, expected: u32) -> bool;
}

impl Session {
    #[cfg(target_os = "macos")]
    pub(super) fn read() -> Option<Self> {
        if cfg!(test) || cliphost_core::is_headless() || cliphost_core::NATIVE_ACCEPTANCE_BUILD {
            return None;
        }
        let mut state = Self::default();
        // The native implementation checks the main thread and installed menu.
        unsafe { eaclip_workspace_state(&mut state) }.then_some(state)
    }

    fn on(self, control: Control) -> bool {
        self.flags & control as u32 != 0
    }

    fn can_change(self, control: Control) -> bool {
        !matches!(control, Control::Numbers | Control::Double | Control::Single | Control::Enter)
            || self.on(Control::Return)
    }

    pub(super) fn shortcut(self, action: &str) -> Option<String> {
        if !self.on(Control::Keys) {
            return None;
        }
        // Menu tags, not positions in the editor. Quick Copy is AppKit-only.
        let index = match action {
            "quick-copy" => 0,
            "clipboard" if self.chords[19] != 0 => 19,
            "clipboard" => 1,
            "capture" => 2,
            "pin" => 3,
            "edit-clipboard" => 4,
            "shot-pins" => 5,
            "record" => 6,
            "all-screens" => 9,
            "shot-gallery" => 10,
            "quick-save" => 11,
            "favor" => 12,
            "panel" => 25, // ECPanelChordSlot, after the indexed commands
            "clip" => 16,
            "search" => 17,
            "shot-save" => 18,
            "copy-region" => 20,
            "pin-region" => 21,
            "ocr" => 22,
            "copy-save" => 24,
            _ => return None,
        };
        crate::macos_flows::chord(u16::from(self.chords[index]))
    }

    // Resolve the editor target together with the badge. The clipboard tile
    // defaults to Last Tab unless it actually displays the History shortcut.
    pub(super) fn tile_shortcut(self, action: &str) -> (Option<String>, Option<u32>) {
        let badge = self.shortcut(action);
        let command = match action {
            "clipboard" if self.chords[19] == 0 && badge.is_some() => 1,
            "clipboard" => 19,
            "capture" => 2,
            "record" => 6,
            "panel" => 92, // ECPanel uses chord slot 25 but menu command 92.
            _ => return (badge, None),
        };
        (badge, Some(command))
    }

    pub(super) fn label(self, action: &str, title: &str) -> String {
        match self.shortcut(action) {
            Some(keys) => format!("{title}    {keys}"),
            None => title.to_owned(),
        }
    }
}

#[cfg(target_os = "macos")]
impl HomeSettingsPage {
    pub(super) fn refresh_session(&mut self, cx: &mut Context<Self>) {
        let session = Session::read();
        if self.session != session {
            self.session = session;
            cx.notify();
        }
    }

    pub(super) fn change_session(&mut self, control: Control, cx: &mut Context<Self>) {
        self.request_session_change(cx, |session| {
            session.can_change(control)
                && unsafe { eaclip_workspace_action(control as u32, session.flags) }
        });
    }

    pub(super) fn customize_shortcut(&mut self, action: Option<u32>, cx: &mut Context<Self>) {
        self.request_session_change(cx, |session| {
            action.is_some_and(|tag| unsafe { eaclip_workspace_customize(tag, session.flags) })
        });
    }

    fn request_session_change(&mut self, cx: &mut Context<Self>, request: impl FnOnce(Session) -> bool) {
        if self.leave_locked || !self.active {
            return;
        }
        let requested = self.session.is_some_and(request);
        self.message = (!requested).then(|| (true, tr(
            "菜单栏状态已改变或不可用，请检查本次快捷键设置。",
            "The menu bar changed or is unavailable. Check your session shortcuts.",
        ).to_owned()));
        self.refresh_session(cx);
        cx.notify();
    }

    pub(super) fn home_actions(&self, t: &ThemeTokens, p: SettingsPalette, cx: &Context<Self>) -> Div {
        // With capture disabled these become the three large clipboard tools.
        if !self.host.capture_enabled() {
            return div();
        }
        div().flex().items_center().gap(px(8.)).flex_wrap()
            .children([
                ("capture-flows", tr("截图动作流程", "Capture actions")),
                (TEXT_ACTIONS_PAGE, tr("文本操作", "Text actions")),
                ("quickPaste", tr("便捷粘贴设置", "Quick paste settings")),
                (DEVICES_PAGE, tr("跨设备", "Devices")),
            ].map(|(id, label)| {
                self.button(SharedString::from(format!("home-page-{id}")), label, t, p)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.active && !this.leave_locked {
                            if id == "capture-flows" {
                                this.open_flows();
                                cx.notify();
                                return;
                            }
                            cx.emit(HomeEvent::Open(id));
                        }
                    }))
            }))
    }

    pub(super) fn session_controls(&self, t: &ThemeTokens, p: SettingsPalette, cx: &Context<Self>) -> Div {
        let s = &self.tokens.settings;
        let available = self.session.is_some() && !self.leave_locked && self.active;
        let state = self.session.unwrap_or_default();
        let toggle = |id: &'static str, label: &'static str, control: Control| {
            let enabled = available && state.can_change(control);
            div().id(id).flex().min_w_0().items_center().gap(px(8.)).py(px(6.))
                .text_size(px(13.)).text_color(color(&t.text))
                .child(div().min_w_0().truncate().child(label))
                .child(widgets::switch(state.on(control), s, t, p))
                .when(!enabled, |d| d.opacity(0.5))
                .when(enabled, |d| d.cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.change_session(control, cx))))
        };
        let row = || widgets::row(false, false, s).flex_wrap().justify_between().gap_y(px(4.));
        let shortcuts = row()
            .child(toggle("home-session-keys", tr("全局快捷键", "Global shortcuts"), Control::Keys))
            .child(self.button("home-session-customize", tr("自定义快捷键…", "Customize shortcuts…"), t, p)
                .when(!available, |d| d.opacity(0.5).cursor_default())
                .when(available, |d| d.on_click(cx.listener(|this, _, _, cx| {
                    this.change_session(Control::Customize, cx);
                }))));
        let lists = row()
            .child(toggle("home-session-quick", tr("便捷粘贴  ⌥`", "Quick paste  ⌥`"), Control::Quick))
            .child(toggle("home-session-return", tr("列表回贴  ⌘↩", "Paste back  ⌘↩"), Control::Return));
        let mut rows = vec![shortcuts.into_any_element(), lists.into_any_element()];
        if state.on(Control::Return) {
            rows.push(row()
                .child(toggle("home-session-number", tr("按数字键回贴", "Paste with number keys"), Control::Numbers))
                .child(toggle("home-session-enter", tr("回车回贴", "Paste with Return"), Control::Enter))
                .into_any_element());
            rows.push(row()
                .child(toggle("home-session-single", tr("单击回贴", "Single-click to paste"), Control::Single))
                .child(toggle("home-session-double", tr("双击回贴", "Double-click to paste"), Control::Double))
                .into_any_element());
        }
        rows.push(row()
            .child(toggle("home-session-notice", tr("在新复制提示上显示粘贴按钮", "Show Paste on new copy notices"), Control::Notice))
            .into_any_element());
        widgets::section(tr("本次快捷键与回贴", "Session shortcuts and paste back"), s, t)
            .child(widgets::card(rows, s, p))
            .child(widgets::note(tr(
                "本组开关退出后重置。单击和双击回贴只能选一种。便捷粘贴、列表回贴和复制提示粘贴需要辅助功能权限，请先在目标应用中定位光标。",
                "These switches reset on quit. Choose either single-click or double-click paste. Quick paste, paste back and pasting from notices require Accessibility access. Place the cursor in the destination app first.",
            ), p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_workspace_shortcuts_need_a_registration_and_paste_back_opt_in() {
        assert_eq!(std::mem::size_of::<Session>(), 32);
        let mut s = Session::default();
        s.chords[2] = 19; // ⌥⌘S
        assert_eq!(s.shortcut("capture"), None);
        assert!(s.can_change(Control::Customize));
        assert!(s.can_change(Control::Quick));
        assert!(s.can_change(Control::Notice));
        assert!(!s.on(Control::Notice));
        s.flags = Control::Notice as u32;
        assert!(s.on(Control::Notice) && !s.on(Control::Quick) && !s.on(Control::Return));
        assert!(!s.can_change(Control::Numbers));
        assert!(!s.can_change(Control::Double));
        assert!(!s.can_change(Control::Single));
        assert!(!s.can_change(Control::Enter));
        s.flags = Control::Keys as u32 | Control::Return as u32;
        assert!(s.can_change(Control::Numbers));
        assert!(s.can_change(Control::Double));
        assert!(s.can_change(Control::Single));
        assert!(s.can_change(Control::Enter));
        assert!(!s.on(Control::Single) && !s.on(Control::Enter));
        assert_eq!(s.shortcut("capture").as_deref(), Some("⌥⌘S"));
        assert_eq!(s.shortcut("clipboard"), None);
        s.chords[1] = 12;
        assert_eq!(s.shortcut("clipboard").as_deref(), Some("⌥⌘L"));
        s.chords[19] = 22;
        assert_eq!(s.shortcut("clipboard").as_deref(), Some("⌥⌘V"));
        s.chords[19] = 217;
        assert_eq!(s.shortcut("clipboard"), None);
    }

    #[test]
    fn macos_workspace_shortcuts_edit_the_displayed_menu_action() {
        let mut session = Session::default();
        for (id, slot, command) in [
            ("clipboard", 19, 19), ("capture", 2, 2), ("record", 6, 6), ("panel", 25, 92),
        ] {
            assert_eq!(session.tile_shortcut(id), (None, Some(command)));
            session.chords[slot] = 22;
            session.flags = Control::Keys as u32;
            assert_eq!(session.tile_shortcut(id), (Some("⌥⌘V".into()), Some(command)));
            session = Session::default();
        }
        session.chords[1] = 12;
        assert_eq!(session.tile_shortcut("clipboard"), (None, Some(19)));
        session.flags = Control::Keys as u32;
        assert_eq!(session.tile_shortcut("clipboard"), (Some("⌥⌘L".into()), Some(1)));
        session.chords[1] = 217;
        assert_eq!(session.tile_shortcut("clipboard"), (None, Some(19)));
        session.chords[1] = 12;
        session.chords[19] = 22;
        assert_eq!(session.tile_shortcut("clipboard"), (Some("⌥⌘V".into()), Some(19)));
        assert_eq!(session.tile_shortcut("unknown"), (None, None));
    }

    #[test]
    fn macos_workspace_shortcuts_tooltips_use_only_live_action_chords() {
        let mut session = Session::default();
        for (id, slot) in [
            ("quick-copy", 0), ("favor", 12), ("panel", 25), ("search", 17),
            ("pin", 3), ("edit-clipboard", 4), ("shot-pins", 5),
            ("record", 6), ("all-screens", 9), ("shot-gallery", 10),
            ("quick-save", 11), ("clip", 16), ("shot-save", 18),
            ("copy-region", 20), ("pin-region", 21), ("ocr", 22), ("copy-save", 24),
        ] {
            session.chords[slot] = 216;
            assert_eq!(session.label(id, "Tool"), "Tool");
            session.flags = Control::Keys as u32;
            assert_eq!(session.label(id, "Tool"), "Tool    ⌃⌥⇧⌘9");
            assert_eq!(session.label("unknown", "Tool"), "Tool");
            session.chords[slot] = 0;
            assert_eq!(session.label(id, "Tool"), "Tool");
            session.flags = 0;
        }
    }
}
