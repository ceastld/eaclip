//! Selection belongs to one conversation. Only explicit confirmation submits a write.
use super::*;

#[derive(Clone, Copy)]
enum MessagePopup {
    Menu(gpui::Point<gpui::Pixels>),
    Confirm,
}

#[derive(Default)]
pub(super) struct MessageSelection {
    pub(super) multiple: bool,
    ids: BTreeSet<String>,
    popup: Option<MessagePopup>,
}

impl MessageSelection {
    pub(super) fn active(&self) -> bool {
        self.multiple || self.has_popup()
    }

    pub(super) fn has_popup(&self) -> bool {
        self.popup.is_some()
    }

    pub(super) fn contains(&self, id: &str) -> bool {
        self.ids.contains(id)
    }

    fn toggle(&mut self, id: &str) {
        if !self.ids.remove(id) {
            self.ids.insert(id.to_owned());
        }
    }

    fn select_all(&mut self, messages: &[Value]) {
        self.ids = messages.iter().filter_map(|m| m["id"].as_str().map(str::to_owned)).collect();
    }

    fn back(&mut self) {
        if self.popup.take().is_none() || !self.multiple {
            *self = Self::default();
        }
    }

    pub(super) fn retain(&mut self, visible: &BTreeSet<&str>) {
        let previous = self.ids.len();
        self.ids.retain(|id| visible.contains(id.as_str()));
        if visible.is_empty() {
            *self = Self::default();
        } else if previous != self.ids.len() {
            // A refreshed page must never silently change the set being confirmed.
            self.popup = None;
        }
    }

    fn delete_action(&self, conversation: &str) -> Option<Action> {
        (matches!(self.popup, Some(MessagePopup::Confirm)) && !self.ids.is_empty())
            .then(|| Action::DeleteMessages { conversation: conversation.to_owned(), ids: self.ids.clone() })
    }
}

impl LanManagementPage {
    pub(super) fn open_message_menu(
        &mut self,
        id: &str,
        position: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.exit_pending || self.composing(cx) || self.selection.active() {
            return;
        }
        self.attach_menu = false;
        self.selection.ids.insert(id.to_owned());
        self.selection.popup = Some(MessagePopup::Menu(position));
        self.overlay_focus.focus(window);
        cx.notify();
    }

    fn start_multi_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.composing(cx) {
            return;
        }
        self.attach_menu = false;
        self.selection.multiple = true;
        self.selection.popup = None;
        if let Some(focus) = self.focus_handles.get("lan-multi") {
            focus.focus(window);
        }
        cx.notify();
    }

    pub(super) fn dismiss_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selection.back();
        if self.selection.multiple {
            if let Some(focus) = self.focus_handles.get("lan-delete-selected") {
                focus.focus(window);
            }
        } else {
            self.focus_composer(window, cx);
        }
        cx.notify();
    }

    fn confirm_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.busy && !self.selection.ids.is_empty() {
            self.selection.popup = Some(MessagePopup::Confirm);
            self.overlay_focus.focus(window);
            cx.notify();
        }
    }

    pub(super) fn selection_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.selection.active() {
            return false;
        }
        let key = &event.keystroke;
        match key.key.as_str() {
            "escape" => {
                if !self.busy {
                    self.dismiss_selection(window, cx);
                }
            }
            _ if self.selection.has_popup() || self.busy => return false,
            "delete" if key.modifiers == gpui::Modifiers::default() => self.confirm_selection(window, cx),
            "a" if (key.modifiers.control || key.modifiers.platform) && !key.modifiers.alt && !key.modifiers.shift => {
                self.selection.select_all(&self.messages);
                cx.notify();
            }
            _ => return false,
        }
        true
    }

    pub(super) fn multi_select_button(
        &mut self,
        t: &ThemeTokens,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let all = self.selection.ids.len() == self.messages.len();
        let label = if !self.selection.multiple {
            tr("多选", "Select")
        } else if all {
            tr("取消全选", "Deselect all")
        } else {
            tr("全选", "Select all")
        };
        self.control("lan-multi", label, !self.busy, t, window, cx, |this, window, cx| {
            if !this.selection.multiple {
                this.start_multi_select(window, cx);
            } else {
                if this.selection.ids.len() == this.messages.len() {
                    this.selection.ids.clear();
                } else {
                    this.selection.select_all(&this.messages);
                }
                cx.notify();
            }
        })
        .flex_none()
        .tooltip(tooltip(
            if self.selection.multiple {
                tr("全选或取消全选当前列表", "Select or deselect the loaded messages")
            } else {
                tr("选择要删除的互传记录", "Select messages to delete")
            }
            .into(),
            self.tokens.clone(),
            self.dark,
        ))
    }

    pub(super) fn selection_hitbox(
        &mut self,
        id: String,
        t: &ThemeTokens,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let checked = self.selection.contains(&id);
        let check = div()
            .size(px(18.))
            .rounded_full()
            .border_1()
            .flex()
            .items_center()
            .justify_center()
            .border_color(color(if checked { &t.accent } else { &t.text_muted }))
            .bg(color(if checked { &t.accent } else { &t.surface }))
            .when(checked, |v| v.child(self.icon_with_color("check", 13., gpui::white())));
        // Keep the original bubbles in place, but let the entire row handle selection,
        // including the text, image and file buttons. Scroll still goes to the list.
        self.control(format!("lan-select:{id}"), "", !self.busy, t, window, cx, move |this, _, cx| {
            this.selection.toggle(&id);
            cx.notify();
        })
        .absolute()
        .inset_0()
        .min_h_0()
        .p(px(0.))
        .pl(px(3.))
        .block_mouse_except_scroll()
        .flex()
        .items_center()
        .border_0()
        .bg(color(&t.accent).opacity(if checked { 0.12 } else { 0. }))
        .hover(|style| style.bg(color(&t.accent).opacity(if checked { 0.17 } else { 0.06 })))
        .child(check)
        .into_any_element()
    }

    pub(super) fn selection_bar(&mut self, t: &ThemeTokens, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let count = self.selection.ids.len();
        let cancel = self.control(
            "lan-cancel-selection",
            tr("取消", "Cancel"),
            !self.busy,
            t,
            window,
            cx,
            Self::dismiss_selection,
        );
        let delete = self.control(
            "lan-delete-selected",
            tr("删除", "Delete"),
            !self.busy && count > 0,
            t,
            window,
            cx,
            Self::confirm_selection,
        );
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(14.))
            .py(px(14.))
            .border_t_1()
            .border_color(color(&t.border))
            .bg(color(&t.surface))
            .child(div().flex_1().text_size(px(12.)).child(cliphost_core::trf!("已选 {} 条", "{} selected", count)))
            .child(cancel)
            .child(delete)
            .into_any_element()
    }

    pub(super) fn selection_popup(&mut self, t: &ThemeTokens, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let backdrop = div().absolute().inset_0().occlude().on_any_mouse_down(cx.listener(|this, _, window, cx| {
            cx.stop_propagation();
            if !this.busy {
                this.dismiss_selection(window, cx);
            }
        }));
        let panel = div()
            .track_focus(&self.overlay_focus)
            .occlude()
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .rounded(px(9.))
            .bg(color(&t.surface))
            .border_1()
            .border_color(color(&t.border))
            .shadow_md()
            .flex()
            .flex_col();
        if let Some(MessagePopup::Menu(position)) = self.selection.popup {
            let multi = self
                .control("overlay:message-multi", "", true, t, window, cx, Self::start_multi_select)
                .flex()
                .items_center()
                .gap(px(8.))
                .min_h(px(30.))
                .child(self.icon_with_color("check", 15., color(&t.text_secondary)))
                .child(tr("多选", "Select messages"));
            let delete = self
                .control("overlay:message-delete", "", true, t, window, cx, Self::confirm_selection)
                .flex()
                .items_center()
                .gap(px(8.))
                .min_h(px(30.))
                .text_color(color(&t.error))
                .child(self.icon_with_color("delete", 15., color(&t.error)))
                .child(tr("删除", "Delete"));
            return backdrop
                .child(
                    gpui::anchored()
                        .position(position)
                        .snap_to_window_with_margin(px(6.))
                        .child(panel.w(px(146.)).p(px(4.)).child(multi).child(delete)),
                )
                .into_any_element();
        }

        let count = self.selection.ids.len();
        let pending = self.messages.iter().any(|message| {
            message["id"].as_str().is_some_and(|id| self.selection.contains(id))
                && message["direction"] == "outgoing"
                && matches!(message["status"].as_str(), Some("queued" | "sending" | "partial" | "failed"))
        });
        let cancel = self.control(
            "overlay:delete-cancel",
            tr("取消", "Cancel"),
            !self.busy,
            t,
            window,
            cx,
            Self::dismiss_selection,
        );
        let delete = self.control(
            "overlay:delete-confirm",
            tr("删除", "Delete"),
            !self.busy,
            t,
            window,
            cx,
            |this, window, cx| {
                if let Some(action) = this.selection.delete_action(&this.selected) {
                    this.run(action, window, cx);
                }
            },
        );
        let title = if count == 1 {
            tr("删除这条互传记录？", "Delete this message?").to_owned()
        } else {
            cliphost_core::trf!("删除 {} 条互传记录？", "Delete {} messages?", count)
        };
        backdrop.flex().items_center().justify_center().p(px(16.)).bg(gpui::rgba(0x00000055))
            .child(panel.w(px(336.)).max_w_full().p(px(16.)).gap(px(9.))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(div().text_size(px(12.)).line_height(px(18.)).text_color(color(&t.text_secondary))
                    .child(tr("只删除本机记录，保留文件和剪贴板历史。已送达的内容不会撤回。",
                        "Only messages on this device will be deleted. Files, clipboard history and delivered copies will stay.")))
                .when(pending, |panel| panel.child(div().text_size(px(12.)).line_height(px(18.)).text_color(color(&t.error))
                    .child(tr("将停止排队和重试，并尝试取消正在发送的内容。",
                        "Queued sends and retries will stop. Transfers in progress may still finish."))))
                .child(div().mt(px(4.)).flex().justify_end().gap(px(8.)).child(cancel).child(delete)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn right_click_requires_confirmation_and_cancels_without_multi_select() {
        let mut selection = MessageSelection {
            ids: BTreeSet::from(["one".to_string()]),
            popup: Some(MessagePopup::Menu(Default::default())),
            ..Default::default()
        };
        assert!(selection.delete_action("dm:peer").is_none());
        selection.popup = Some(MessagePopup::Confirm);
        assert!(matches!(selection.delete_action("dm:peer"),
            Some(Action::DeleteMessages { conversation, ids })
                if conversation == "dm:peer" && ids == selection.ids));
        selection.back();
        assert!(!selection.active());
        assert!(selection.ids.is_empty());
    }

    #[test]
    fn multi_select_tracks_message_ids_and_does_not_expand_on_refresh() {
        let mut selection = MessageSelection { multiple: true, ..Default::default() };
        selection.select_all(&[json!({"id":"one"}), json!({"id":"two"}), json!({"id":"three"})]);
        selection.toggle("two");
        selection.popup = Some(MessagePopup::Confirm);
        selection.retain(&BTreeSet::from(["one", "two", "three", "new"]));
        assert!(matches!(selection.delete_action("all"),
            Some(Action::DeleteMessages { conversation, ids })
                if conversation == "all" && ids == BTreeSet::from(["one".to_string(), "three".to_string()])));
        selection.back();
        assert!(selection.multiple && selection.ids.len() == 2);
        selection.popup = Some(MessagePopup::Confirm);
        selection.retain(&BTreeSet::from(["two", "three", "new"]));
        assert!(selection.delete_action("all").is_none());
        assert!(selection.multiple && selection.contains("three"));
        selection.back();
        assert!(!selection.active());
    }
}
