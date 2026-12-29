//! A toolbar and its bare-key shortcuts share one immutable selection and
//! receiver. Never turn an expired Paste action into an unrequested Copy.
use super::{ClipboardPreview, MultiAction, Output};
use crate::macos_return::{self, Destination};
use crate::view::{
    macos_return_ui::{Mode, Selection},
    ActionNotice,
};
use cliphost_core::{
    host::{HostState, MacHistoryOrder, MacListPaste},
    i18n::tr,
};
use gpui::{prelude::*, App, Context, Window};
use std::rc::Rc;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Binding {
    generation: u64,
    session: u64,
    presentation: (isize, u64, u64, bool),
    primary: String,
    ids: Vec<String>,
    mode: Option<Mode>,
    target: Option<Destination>,
}

impl Binding {
    pub(super) fn output(&self) -> Output {
        if self.mode.is_none() || !(2..=50).contains(&self.ids.len()) {
            Output::ClearOnly
        } else if self.target.is_some() {
            Output::Paste
        } else {
            Output::Copy
        }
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
            || self.favorites_active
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
        Some(Binding {
            generation: self.generation,
            session: self.native_session,
            presentation: host.native_clipboard_presentation_stamp(),
            primary: self.selected_id.clone(),
            ids: self.selected_ids.clone(),
            mode: host
                .macos_history_output_idle()
                .then(|| self.macos_return_history(cx))
                .flatten()
                .map(|selection| selection.mode),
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
        let (Some(order), Some(mode), Some(host)) =
            (shown.order(action), shown.mode, self.model.host())
        else {
            return;
        };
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
            let result =
                cx.background_executor()
                    .spawn(async move {
                        worker.macos_prepare_history_batch(&ids, order, version, &ticket)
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
                let Some(target) = shown.target.clone() else {
                    return Some(prepared);
                };
                let selection = Selection {
                    ids: shown.ids.clone(),
                    favorite: false,
                    mode,
                };
                if let Err(error) =
                    selection.paste_with_batch(host.clone(), target, false, Some(prepared), cx)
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
            target: None,
        }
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
