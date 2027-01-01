//! A toolbar and its bare-key shortcuts share one immutable selection and
//! receiver. Never turn an expired Paste action into an unrequested Copy.
use super::{ClipboardPreview, MultiAction, Output};
use crate::macos_return::{self, Destination};
use crate::view::{
    macos_return_ui::{Mode, Selection},
    ActionNotice,
};
use cliphost_core::{
    host::{HostState, MacHistoryOrder, MacHistoryShortcut, MacListPaste},
    i18n::tr,
};
use gpui::{prelude::*, App, Context, Window};
use std::rc::Rc;

enum Batch {
    ByTime(MacHistoryOrder),
    CopyText(Option<MacHistoryOrder>, MacHistoryShortcut),
    Text(MacHistoryShortcut),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Binding {
    generation: u64,
    session: u64,
    presentation: (isize, u64, u64, bool),
    primary: String,
    ids: Vec<String>,
    mode: Option<Mode>,
    copy_texts: Option<usize>,
    target: Option<Destination>,
}

impl Binding {
    pub(super) fn output(&self) -> Output {
        if self.mode.is_none() && MacHistoryOrder::text_copy_count(self.ids.len())
            && self.copy_texts.is_some_and(|count| (1..=self.ids.len()).contains(&count))
        {
            return Output::CopyText;
        }
        if !self.mode.is_some_and(|mode| mode.permits(false)) || !(2..=50).contains(&self.ids.len())
        {
            Output::ClearOnly
        } else if self.target.is_some() {
            Output::Paste
        } else {
            Output::Copy
        }
    }

    pub(super) fn subset_counts(&self) -> Option<(usize, usize)> {
        let texts = self.copy_texts?;
        (self.output() == Output::CopyText && texts < self.ids.len())
            .then_some((texts, self.ids.len()))
    }

    fn allows_text(&self, target: Option<&Destination>) -> bool {
        if self.subset_counts().is_some() {
            return target.is_none();
        }
        (2..=50).contains(&self.ids.len())
            && matches!(self.mode, Some(Mode::Mixed { .. }))
            && target.is_none_or(|requested| self.target.as_ref() == Some(requested))
    }

    fn order(&self, action: MultiAction) -> Option<MacHistoryOrder> {
        if !action.offered(self.output()) {
            return None;
        }
        match action {
            MultiAction::OldestFirst => Some(MacHistoryOrder::OldestFirst),
            MultiAction::NewestFirst => Some(MacHistoryOrder::NewestFirst),
            MultiAction::Clear => None,
        }
    }

    fn current(
        &self,
        view: &ClipboardPreview,
        serial: u64,
        batch: Option<&MacListPaste>,
        window: &Window,
        cx: &App,
    ) -> bool {
        serial == view.action_reply_sequence
            && view.mac_multi_binding(batch, window, cx).as_ref() == Some(self)
    }
}

impl ClipboardPreview {
    pub(super) fn mac_multi_binding(
        &self,
        batch: Option<&MacListPaste>,
        window: &Window,
        cx: &App,
    ) -> Option<Binding> {
        if self.selected_ids.len() < 2
            || self.favorites_active()
            || self.exit_pending
            || self.loading
            || self.page_generation != self.generation
            || !window.is_window_active()
            || !self.macos_history_drag_ready(cx)
            || self.phrases.picking_source
            || self.native_drag_over.is_some()
            || cx.has_active_drag()
            || self.image_ocr_pending.is_some()
            || self.main_transition_pending
            || self.editor_is_open(cx)
            || crate::editor::has_active_input_windows()
            || self.sidebar_has_focus(window, cx)
        {
            return None;
        }
        let host = self.model.host()?;
        if !host.macos_list_action_ready(batch) || macos_return::returning(&host) {
            return None;
        }
        let idle = host.macos_history_output_idle();
        Some(Binding {
            generation: self.generation,
            session: self.native_session,
            presentation: host.native_clipboard_presentation_stamp(),
            primary: self.selected_id.clone(),
            ids: self.selected_ids.clone(),
            mode: idle
                .then(|| self.macos_return_history(cx))
                .flatten()
                .map(|selection| selection.mode),
            copy_texts: idle.then(|| self.macos_history_time_copy_texts(cx)).flatten(),
            target: macos_return::destination(&host),
        })
    }

    pub(super) fn mac_multi_output(
        &mut self,
        action: MultiAction,
        shown: Rc<Binding>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(order) = shown.order(action) else {
            return;
        };
        if shown.output() == Output::CopyText {
            let Some(page) = self.mac_text_page(cx) else { return };
            // Keep the target in the binding for freshness checks. This
            // command has no receiver and cannot reactivate an application.
            self.mac_run_batch(Batch::CopyText(Some(order), page), None, shown, window, cx);
        } else {
            self.mac_run_batch(Batch::ByTime(order), shown.target.clone(), shown, window, cx);
        }
    }

    pub(in crate::view) fn mac_history_text_output(
        &mut self,
        target: Option<Destination>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(shown) = self
            .mac_multi_binding(None, window, cx)
            .filter(|binding| binding.allows_text(target.as_ref()))
        else {
            self.show_notice(
                tr(
                    "列表或回贴目标不可用，请重新选择。",
                    "History or the paste destination is unavailable. Select the items again.",
                )
                .into(),
                cx,
            );
            return;
        };
        let Some(page) = self.mac_text_page(cx) else { return };
        self.cancel_native_hover();
        let batch = if shown.subset_counts().is_some() {
            Batch::CopyText(None, page)
        } else {
            Batch::Text(page)
        };
        self.mac_run_batch(batch, target, Rc::new(shown), window, cx);
    }

    fn mac_text_page(&mut self, cx: &mut Context<Self>) -> Option<MacHistoryShortcut> {
        let page = self
            .history_shortcut_stamp
            .clone()
            .filter(|stamp| self.model.host().is_some_and(|host| stamp.current(&host)));
        if page.is_none() {
            self.refresh_with_delay(std::time::Duration::ZERO, cx);
            self.show_notice(
                tr(
                    "历史已变化，请重新选择。",
                    "History changed. Select the items again.",
                )
                .into(),
                cx,
            );
        }
        page
    }

    fn mac_run_batch(
        &mut self,
        batch: Batch,
        target: Option<Destination>,
        shown: Rc<Binding>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.model.host() else { return };
        let subset = shown.subset_counts();
        if matches!(batch, Batch::CopyText(..)) {
            if target.is_some() || shown.output() != Output::CopyText {
                return;
            }
        } else if shown.mode.is_none() {
            return;
        }
        let plain = matches!(batch, Batch::Text(_));
        let Some(version) = HostState::macos_quick_version() else {
            self.show_notice(
                tr("剪贴板暂不可用。", "The clipboard is unavailable.").into(),
                cx,
            );
            return;
        };
        let ticket = match host.capture_native_clipboard_action(None) {
            Ok(ticket) => ticket,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        self.action_reply_sequence = self.action_reply_sequence.wrapping_add(1);
        let serial = self.action_reply_sequence;
        let worker = host.clone();
        let ids = shown.ids.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    match batch {
                        Batch::ByTime(order) => {
                            worker.macos_prepare_history_batch(&ids, order, version, &ticket)
                        }
                        Batch::CopyText(order, page) => {
                            if let Some((texts, _)) = subset {
                                worker.macos_prepare_history_subset_copy(
                                    &ids, page, texts, order, version, &ticket,
                                )
                            } else if let Some(order) = order {
                                worker.macos_prepare_history_time_copy(
                                    &ids, page, order, version, &ticket,
                                )
                            } else {
                                Err(tr("请选择文字内容。", "Select text items.").into())
                            }
                        }
                        Batch::Text(page) => {
                            worker.macos_prepare_history_text(&ids, page, version, &ticket)
                        }
                    }
                })
                .await;
            // Disk reads and image decoding can outlive a selection, even
            // when the underlying history page itself hasn't been replaced.
            let copy = this.update_in(cx, |view, window, cx| {
                if !shown.current(view, serial, result.as_ref().ok(), window, cx) {
                    cx.notify();
                    return None;
                }
                let prepared = match result {
                    Ok(data) => data,
                    Err(error) => {
                        view.error = Some(error);
                        cx.notify();
                        return None;
                    }
                };
                // The explicit Copy command stays copy-only even if a return
                // target was available when the menu opened.
                let Some(target) = target else {
                    return Some(prepared);
                };
                let selection = Selection {
                    ids: shown.ids.clone(),
                    favorite: false,
                    mode: shown.mode?,
                };
                if let Err(error) =
                    selection.paste_with_batch(host.clone(), target, plain, Some(prepared), cx)
                {
                    view.error = Some(error);
                }
                cx.notify();
                None
            });
            let Ok(Some(copy)) = copy else { return };
            let copied = cx
                .background_executor()
                .spawn(async move { host.macos_commit_history_copy(copy) })
                .await;
            let _ = this.update_in(cx, |view, window, cx| {
                if !shown.current(view, serial, None, window, cx) {
                    cx.notify();
                    return;
                }
                match copied {
                    Ok(()) => {
                        view.error = None;
                        view.show_notice(ActionNotice::MacCopy.text(), cx);
                    }
                    Err(error) => view.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Binding {
        Binding {
            generation: 11,
            session: 23,
            presentation: (7, 2, 17, true),
            primary: "a".into(),
            ids: vec!["b".into(), "a".into()],
            mode: Some(Mode::WithPlainText),
            copy_texts: None,
            target: None,
        }
    }

    #[test]
    fn macos_history_text_multi_selection_requires_the_original_return_target() {
        let mut shown = sample();
        let target = Destination::test_destination(14);
        assert!(!shown.allows_text(None));
        shown.mode = Some(Mode::Mixed { original: false });
        assert_eq!(shown.output(), Output::ClearOnly);
        assert!(shown.allows_text(None));
        assert!(!shown.allows_text(Some(&target)));
        shown.target = Some(target.clone());
        assert!(shown.allows_text(Some(&target)));
        assert!(shown.allows_text(None));
        assert!(!shown.allows_text(Some(&Destination::test_destination(15))));
        shown.mode = Some(Mode::Mixed { original: true });
        assert_eq!(shown.output(), Output::Paste);
        shown.ids.pop();
        assert!(!shown.allows_text(Some(&target)));
    }

    #[test]
    fn macos_history_subset_copy_toolbar_counts_text_without_authorizing_a_return() {
        let mut shown = sample();
        shown.mode = None;
        shown.ids = (0..51).map(|id| id.to_string()).collect();
        shown.copy_texts = Some(49);
        let target = Destination::test_destination(14);
        shown.target = Some(target.clone());
        assert_eq!(shown.output(), Output::CopyText);
        assert_eq!(shown.subset_counts(), Some((49, 51)));
        assert!(shown.allows_text(None));
        assert!(!shown.allows_text(Some(&target)));
        assert_eq!(shown.order(MultiAction::OldestFirst), Some(MacHistoryOrder::OldestFirst));
        assert_eq!(shown.order(MultiAction::NewestFirst), Some(MacHistoryOrder::NewestFirst));
        for count in [None, Some(0), Some(52)] {
            shown.copy_texts = count;
            assert_eq!(shown.output(), Output::ClearOnly);
            assert!(!shown.allows_text(None));
        }
        shown.copy_texts = Some(51);
        assert_eq!(shown.output(), Output::CopyText);
        assert_eq!(shown.subset_counts(), None);
        assert!(!shown.allows_text(None));
        shown.copy_texts = Some(49);
        shown.ids.pop();
        assert_eq!(shown.output(), Output::ClearOnly);
        assert!(!shown.allows_text(None));
    }

    #[test]
    fn macos_multi_select_large_text_is_copy_only_even_with_a_return_target() {
        let mut live = sample();
        live.mode = None;
        live.copy_texts = Some(51);
        live.ids = (0..51).map(|id| id.to_string()).collect();
        assert_eq!(live.output(), Output::CopyText);
        let target = Destination::test_destination(14);
        live.target = Some(target.clone());
        assert_eq!(live.output(), Output::CopyText);
        assert_eq!(live.order(MultiAction::OldestFirst), Some(MacHistoryOrder::OldestFirst));
        assert_eq!(live.order(MultiAction::NewestFirst), Some(MacHistoryOrder::NewestFirst));
        assert!(!live.allows_text(Some(&target)));
        live.copy_texts = None;
        assert_eq!(live.output(), Output::ClearOnly);
        live.copy_texts = Some(501);
        live.ids = (0..501).map(|id| id.to_string()).collect();
        assert_eq!(live.output(), Output::CopyText);
        live.ids.truncate(50);
        assert_eq!(live.output(), Output::ClearOnly);
    }

    #[test]
    fn macos_multi_select_commands_preserve_selection_and_destination() {
        let mut live = sample();
        assert_eq!(live.output(), Output::Copy);
        assert_eq!(
            live.order(MultiAction::OldestFirst),
            Some(MacHistoryOrder::OldestFirst)
        );
        assert_eq!(
            live.order(MultiAction::NewestFirst),
            Some(MacHistoryOrder::NewestFirst)
        );
        assert_eq!(live.order(MultiAction::Clear), None);
        live.target = Some(Destination::test_destination(14));
        assert_eq!(live.output(), Output::Paste);
        let mut changed = sample();
        assert_ne!(live, changed);
        changed.target = Some(Destination::test_destination(15));
        assert_ne!(live, changed);
        changed.target = live.target.clone();
        assert_eq!(live, changed);
        changed.ids.reverse();
        assert_ne!(live, changed);
        changed.ids.reverse();
        changed.presentation.2 += 1;
        assert_ne!(live, changed);
        live.mode = None;
        assert_eq!(live.output(), Output::ClearOnly);
        assert_eq!(live.order(MultiAction::OldestFirst), None);
        live.mode = Some(Mode::Original);
        live.ids = (0..51).map(|i| i.to_string()).collect();
        assert_eq!(live.output(), Output::ClearOnly);
        live.ids.pop();
        assert_eq!(live.output(), Output::Paste);
    }
}
