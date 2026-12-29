//! History actions shared by the floating toolbar and list-only shortcuts.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MultiAction {
    OldestFirst,
    NewestFirst,
    Clear,
}

impl MultiAction {
    fn shortcut(ch: char) -> Option<Self> {
        match ch {
            'a' => Some(Self::OldestFirst),
            'b' => Some(Self::NewestFirst),
            'c' => Some(Self::Clear),
            _ => None,
        }
    }

    // Enter keeps selection order. These two actions follow copy time, even
    // when the user selected non-adjacent rows or the list contains pins.
    fn paste_order(self) -> Option<&'static str> {
        match self {
            Self::OldestFirst => Some("ascending"),
            Self::NewestFirst => Some("descending"),
            Self::Clear => None,
        }
    }
}

fn shortcuts_enabled(list_focused: bool, query: &str, composing: bool) -> bool {
    list_focused && query.is_empty() && !composing
}

impl ClipboardPreview {
    fn multi_select_available(&self, cx: &gpui::App) -> bool {
        // The Mac host currently offers copy only, without ordered batch paste.
        #[cfg(windows)]
        {
            self.selected_ids.len() > 1 && !self.favorites_active && !self.list_hover_blocked(cx)
        }
        #[cfg(not(windows))]
        {
            let _ = cx;
            false
        }
    }

    fn multi_select_keys_active(&self, window: &Window, cx: &gpui::App) -> bool {
        shortcuts_enabled(
            self.focus.is_focused(window) && !self.sidebar_has_focus(window, cx),
            &self.query,
            self.search.read(cx).is_composing(),
        )
    }

    pub(super) fn handle_multi_select_key(
        &mut self,
        ch: char,
        repeat: bool,
        task: Option<ChromeTask>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(action) = MultiAction::shortcut(ch) else { return false };
        if !self.multi_select_available(cx) || !self.multi_select_keys_active(window, cx) {
            return false;
        }
        if !repeat {
            self.apply_multi_action(action, task, cx);
        }
        true
    }

    fn apply_multi_action(&mut self, action: MultiAction, task: Option<ChromeTask>, cx: &mut Context<Self>) {
        if !self.multi_select_available(cx) {
            return;
        }
        self.cancel_native_hover();
        self.history_idle.activity(Instant::now());
        if let Some(order) = action.paste_order() {
            self.execute_selection("paste", order, task, cx);
        } else {
            self.selected_id.clear();
            self.selected_ids.clear();
            self.anchor = None;
            cx.notify();
        }
    }

    pub(super) fn multi_select_toolbar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if !self.multi_select_available(cx) {
            return None;
        }
        let t = self.tokens.theme(self.dark);
        let shortcuts = self.multi_select_keys_active(window, cx);
        let mut bar = div()
            .id("history-multi-actions")
            .absolute()
            .top(px(8.))
            .right(px(12.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(4.))
            .rounded(px(8.))
            .border_1()
            .border_color(color(&t.border))
            .bg(self.popover_surface())
            .shadow_md()
            .occlude()
            .on_hover(cx.listener(|this, over, _, _| {
                if *over {
                    this.cancel_native_hover();
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());
        for (action, key, icon, label, hint) in [
            (
                MultiAction::OldestFirst,
                "A",
                "arrow-down",
                tr("顺序粘贴", "Oldest first"),
                tr("按复制时间从旧到新粘贴", "Paste from oldest to newest"),
            ),
            (
                MultiAction::NewestFirst,
                "B",
                "arrow-up",
                tr("逆序粘贴", "Newest first"),
                tr("按复制时间从新到旧粘贴", "Paste from newest to oldest"),
            ),
            (
                MultiAction::Clear,
                "C",
                "close",
                tr("取消选择", "Deselect all"),
                tr("取消选择，保留所有记录", "Deselect without removing the items"),
            ),
        ] {
            let ink = color(if action == MultiAction::Clear { &t.text_muted } else { &t.text });
            let hover = color(&t.hover);
            let pressed = color(&t.neutral_active);
            bar = bar.child(
                div()
                    .id(("multi-action", action as usize))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(7.))
                    .h(px(28.))
                    .rounded(px(5.))
                    .text_size(px(12.))
                    .text_color(ink)
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .active(move |s| s.bg(pressed))
                    .child(self.icon(icon, 14., ink))
                    .child(div().flex_1().child(label))
                    .when(shortcuts, |row| {
                        row.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(px(16.))
                                .bg(color(&t.secondary))
                                .rounded(px(3.))
                                .text_size(px(10.))
                                .text_color(color(&t.text_muted))
                                .child(key),
                        )
                    })
                    .tooltip(preference_tooltip(hint.into(), t.clone()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.apply_multi_action(action, None, cx);
                    })),
            );
        }
        Some(bar.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_select_keys_use_copy_time_and_leave_other_input_alone() {
        assert_eq!(MultiAction::shortcut('a').unwrap().paste_order(), Some("ascending"));
        assert_eq!(MultiAction::shortcut('b').unwrap().paste_order(), Some("descending"));
        assert_eq!(MultiAction::shortcut('c'), Some(MultiAction::Clear));
        assert_eq!(MultiAction::Clear.paste_order(), None);
        for ch in ['A', 'B', 'C', 'd', '中'] {
            assert_eq!(MultiAction::shortcut(ch), None);
        }
    }

    #[test]
    fn multi_select_keys_preserve_search_and_composition() {
        assert!(shortcuts_enabled(true, "", false));
        assert!(!shortcuts_enabled(false, "", false));
        assert!(!shortcuts_enabled(true, "x", false));
        assert!(!shortcuts_enabled(true, "", true));
    }
}
