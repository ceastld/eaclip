//! History actions shared by the floating toolbar and list-only shortcuts.
use super::*;

#[cfg(all(target_os = "macos", feature = "fusion"))]
#[path = "macos_multi_select.rs"]
mod macos;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct MultiSelection {
    #[cfg(all(target_os = "macos", feature = "fusion"))]
    binding: Rc<macos::Binding>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Output {
    Copy,
    CopyText,
    Paste,
    ClearOnly,
}

impl MultiSelection {
    fn output(&self) -> Output {
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        return self.binding.output();
        #[cfg(not(all(target_os = "macos", feature = "fusion")))]
        Output::Paste
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MultiAction {
    OldestFirst,
    NewestFirst,
    Clear,
}

impl MultiAction {
    fn offered(self, output: Output) -> bool {
        output != Output::ClearOnly || self == Self::Clear
    }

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
    #[cfg(any(test, not(all(target_os = "macos", feature = "fusion"))))]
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
    pub(super) fn multi_select_snapshot(&self, window: &Window, cx: &gpui::App) -> Option<MultiSelection> {
        #[cfg(any(windows, all(target_os = "macos", feature = "fusion")))]
        if self.selected_ids.len() < 2 || !self.history_active() || self.list_hover_blocked(cx) {
            return None;
        }
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        return self.mac_multi_binding(None, window, cx).map(|binding| MultiSelection { binding: Rc::new(binding) });
        #[cfg(not(all(target_os = "macos", feature = "fusion")))]
        {
            let _ = (window, cx);
            cfg!(windows).then_some(MultiSelection {})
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
        shown: Option<&MultiSelection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(action) = MultiAction::shortcut(ch) else { return false };
        // Only a real, unmodified Mac list key may use a displayed destination.
        if cfg!(target_os = "macos") && task.is_some() {
            return false;
        }
        let Some(shown) = shown else { return false };
        if !action.offered(shown.output()) || !self.multi_select_keys_active(window, cx) {
            return false;
        }
        if !repeat {
            self.apply_multi_action(action, task, shown, window, cx);
        }
        true
    }

    fn apply_multi_action(
        &mut self,
        action: MultiAction,
        task: Option<ChromeTask>,
        shown: &MultiSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !action.offered(shown.output()) || self.multi_select_snapshot(window, cx).as_ref() != Some(shown) {
            return;
        }
        self.cancel_native_hover();
        self.history_idle.activity(Instant::now());
        if action == MultiAction::Clear {
            self.selected_id.clear();
            self.selected_ids.clear();
            self.anchor = None;
            cx.notify();
            return;
        }
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        {
            if task.is_none() {
                self.mac_multi_output(action, shown.binding.clone(), window, cx);
            }
        }
        #[cfg(not(all(target_os = "macos", feature = "fusion")))]
        if let Some(order) = action.paste_order() {
            self.execute_selection("paste", order, task, cx);
        }
    }

    pub(super) fn multi_select_toolbar(
        &self,
        shown: Option<MultiSelection>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let shown = shown?;
        let output = shown.output();
        let copy = output == Output::Copy;
        let text = output == Output::CopyText;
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
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        if let Some((texts, total)) = shown.binding.subset_counts() {
            bar = bar.child(
                div().px(px(7.)).py(px(3.)).text_size(px(11.))
                    .text_color(color(&t.text_muted))
                    .child(cliphost_core::trf!(
                        "仅复制文字（{} / {} 项）", "Text only ({} of {})", texts, total,
                    )),
            );
        }
        for (action, key, icon, label, hint) in [
            (
                MultiAction::OldestFirst,
                "A",
                "arrow-down",
                if text { tr("从旧到新复制文字", "Copy text oldest first") }
                else if copy { tr("从旧到新复制", "Copy oldest first") }
                else if cfg!(target_os = "macos") { tr("从旧到新粘贴", "Paste oldest first") }
                else { tr("顺序粘贴", "Oldest first") },
                if text { tr("按复制时间从旧到新复制纯文本，不回贴", "Copy plain text from oldest to newest without pasting") }
                else if copy { tr("按复制时间从旧到新复制", "Copy from oldest to newest") }
                else { tr("按复制时间从旧到新粘贴", "Paste from oldest to newest") },
            ),
            (
                MultiAction::NewestFirst,
                "B",
                "arrow-up",
                if text { tr("从新到旧复制文字", "Copy text newest first") }
                else if copy { tr("从新到旧复制", "Copy newest first") }
                else if cfg!(target_os = "macos") { tr("从新到旧粘贴", "Paste newest first") }
                else { tr("逆序粘贴", "Newest first") },
                if text { tr("按复制时间从新到旧复制纯文本，不回贴", "Copy plain text from newest to oldest without pasting") }
                else if copy { tr("按复制时间从新到旧复制", "Copy from newest to oldest") }
                else { tr("按复制时间从新到旧粘贴", "Paste from newest to oldest") },
            ),
            (
                MultiAction::Clear,
                "C",
                "close",
                tr("取消选择", "Deselect all"),
                tr("取消选择，保留所有记录", "Deselect without removing the items"),
            ),
        ] {
            if !action.offered(output) {
                continue;
            }
            let shown = shown.clone();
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
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.apply_multi_action(action, None, &shown, window, cx);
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
    fn multi_select_chronological_actions_require_a_complete_batch() {
        for output in [Output::Copy, Output::CopyText, Output::Paste, Output::ClearOnly] {
            assert!(MultiAction::Clear.offered(output));
            assert_eq!(MultiAction::OldestFirst.offered(output), output != Output::ClearOnly);
            assert_eq!(MultiAction::NewestFirst.offered(output), output != Output::ClearOnly);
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
