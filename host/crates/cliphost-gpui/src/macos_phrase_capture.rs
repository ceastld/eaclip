//! A phrase tab belongs to the History page, independently of the folder
//! last visited on the full Favorites page. Keep that distinction through save.
use super::*;
use crate::favorites::macos_favorites::{capture_to_favorites, interactive, CaptureTarget};
use crate::macos_capture_feature as feature;
use std::sync::Weak;

struct Projection {
    column: Weak<()>,
    history: u64,
    epoch: u64,
}

impl Projection {
    fn current(&self, pane: &PhraseState, history: u64, epoch: u64) -> bool {
        self.history == history
            && self.epoch == epoch
            && self.column.ptr_eq(&Arc::downgrade(&pane.capture_session))
            && pane.ready
            && !pane.loading
            && !pane.dirty
            && !pane.picking_source
            && pane.draft.is_none()
            && pane.error.is_none()
            && pane.search_task.is_none()
            && pane.search_error.is_none()
            && !pane.tree.revision.is_empty()
            && pane.tree.folder_exists(&pane.source)
            && (pane.group.is_empty()
                || pane.tabs.iter().any(|(id, _)| id == &pane.group)
                    && pane.tree.folder_exists(&pane.group))
    }
}

impl ClipboardPreview {
    fn phrase_capture_ready(&self, shown: &Projection, lease: Option<u64>, cx: &gpui::App) -> bool {
        matches!(&self.model, UiModel::Live(service) if !service.isolated())
            && self.history_active()
            && self.phrase_enabled()
            && !self.exit_pending
            && !self.main_transition_pending
            && !self.snapshot
            && !self.loading
            && self.page_generation == self.generation
            && self.menu_lease.as_ref().map(|(id, _)| *id) == lease
            && self.favorite_lease.is_none()
            && !self.favorite_root_saving
            && !self.list_overlay_open()
            && !self.native_dragging
            && !cx.has_active_drag()
            && !self.scrollbar_drag_active(cx)
            && !self.search.read(cx).is_composing()
            && !self.favorite_navigation_busy(cx)
            && self
                .favorites
                .as_ref()
                .is_some_and(|view| !view.read(cx).sidebar_menu_open())
            && self.query.trim() == self.phrases.query
            && self.configuration["clipListPhraseFolderId"].as_str()
                == Some(self.phrases.source.as_str())
            && shown.current(&self.phrases, self.native_session, feature::epoch())
    }

    pub(super) fn macos_phrase_capture_button(
        &self,
        t: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !interactive() || !feature::enabled() || !self.model.host()?.capture_enabled() {
            return None;
        }
        let shown = Projection {
            column: Arc::downgrade(&self.phrases.capture_session),
            history: self.native_session,
            epoch: feature::epoch(),
        };
        let enabled = self.phrase_capture_ready(&shown, None, cx);
        let label = if self.phrases.group.is_empty() && self.phrases.source.is_empty() {
            tr("截图收藏到总目录", "Capture to Favorites root")
        } else if self.phrases.group.is_empty() {
            tr("截图收藏到来源收藏夹", "Capture to the source folder")
        } else {
            tr("截图收藏到当前分类", "Capture to the current group")
        };
        Some(
            self.tool_button("phrase-capture", "capture", color(&t.text_muted), false, t)
                .tooltip(preference_tooltip(label.into(), t.clone()))
                .when(enabled, |button| {
                    button.on_click(cx.listener(move |this, _, window, cx| {
                        if window.is_window_active() && this.phrase_capture_ready(&shown, None, cx)
                        {
                            this.capture_phrase(shown.history, shown.epoch, cx);
                        }
                    }))
                })
                .when(!enabled, |button| button.opacity(0.45))
                .into_any_element(),
        )
    }

    fn capture_phrase(&mut self, history: u64, epoch: u64, cx: &mut Context<Self>) {
        let Some(host) = self.model.host() else {
            return;
        };
        if !interactive() || !feature::current(epoch) || !host.capture_enabled() {
            return;
        }
        let lease = crate::menu::next_lease();
        self.cancel_favorite_hover();
        if !host.acquire_native_context_menu(lease, "clipboard") {
            return;
        }
        let Ok(ticket) = host.capture_native_clipboard_action(None) else {
            host.release_native_context_menu(lease);
            return;
        };
        self.cancel_native_hover();
        self.menu_lease = Some((lease, Vec::new()));
        let shown = Projection {
            column: Arc::downgrade(&self.phrases.capture_session),
            history,
            epoch,
        };
        let target = CaptureTarget::Sidebar {
            source: self.phrases.source.clone(),
            group: self.phrases.group.clone(),
            session: shown.column.clone(),
        };
        let revision = self.phrases.tree.revision.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result =
                capture_to_favorites(&host, target, revision, lease, &ticket, epoch, cx, |cx| {
                    this.update(cx, |v, cx| v.phrase_capture_ready(&shown, Some(lease), cx))
                        .unwrap_or(false)
                })
                .await;
            let released = host.release_native_context_menu(lease);
            let _ = this.update(cx, |view, cx| {
                if view.menu_lease.take_if(|(id, _)| *id == lease).is_none() {
                    return;
                }
                cx.notify();
                if !released
                    || !view.history_active()
                    || !view.phrase_enabled()
                    || view.exit_pending
                {
                    return;
                }
                match result {
                    Ok(Some(saved)) => {
                        if shown.current(&view.phrases, view.native_session, feature::epoch()) {
                            view.phrases.reveal =
                                saved["createdIds"][0].as_str().map(str::to_owned);
                        }
                        host.show_host_toast(
                            tr("已添加截图到收藏夹", "Screenshot added to favorites"),
                            "success",
                            None,
                            Some(2300),
                            None,
                        );
                        view.invalidate_phrases(cx);
                    }
                    Err(error)
                        if host.is_native_clipboard_action_current(&ticket)
                            && view.phrase_capture_ready(&shown, None, cx) =>
                    {
                        host.show_host_toast(&error, "error", None, Some(4000), None);
                    }
                    _ => {}
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_favorite_capture_sidebar_rejects_reopened_tabs_and_stale_history() {
        let mut pane = PhraseState::default();
        pane.ready = true;
        pane.dirty = false;
        Arc::get_mut(&mut pane.tree).unwrap().revision = "revision".to_owned();
        let projection = |pane: &PhraseState| Projection {
            column: Arc::downgrade(&pane.capture_session),
            history: 9,
            epoch: 13,
        };
        let shown = projection(&pane);
        assert!(shown.current(&pane, 9, 13));
        assert!(!shown.current(&pane, 10, 13));
        assert!(!shown.current(&pane, 9, 21));
        pane.loading = true;
        assert!(!shown.current(&pane, 9, 13));
        pane.loading = false;
        pane.dirty = true;
        assert!(!shown.current(&pane, 9, 13));
        pane.dirty = false;
        pane.source = "deleted".to_owned();
        assert!(!shown.current(&pane, 9, 13));
        pane.source.clear();
        pane.group = "unlisted".to_owned();
        assert!(!shown.current(&pane, 9, 13));
        pane.group.clear();
        pane.retire_capture();
        assert_eq!(shown.column.strong_count(), 0);
        assert!(!shown.current(&pane, 9, 13));
        assert!(projection(&pane).current(&pane, 9, 13));
    }
}
