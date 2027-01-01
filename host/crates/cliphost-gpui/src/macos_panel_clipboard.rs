//! The detached panel owns a separate presentation and folder. Do not borrow
//! the main clipboard window's navigation state to authorize its imports.
use super::*;
use crate::favorites::macos_favorites::{
    changed, confirm_clipboard_media, read_clipboard_draft, same_version,
};
use cliphost_core::host::MacClipboardFavorite;

pub(super) fn is_text_import(key: &str) -> Option<bool> {
    match key {
        "add-clipboard-text" => Some(true),
        "add-clipboard-media" => Some(false),
        _ => None,
    }
}

enum Import {
    Draft(MacClipboardFavorite, String),
    Confirmed(MacClipboardFavorite),
}

impl PanelWindow {
    pub(super) fn import_panel_clipboard(
        &mut self,
        text_only: bool,
        version: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = text(&self.page, "currentFavorId");
        let revision = text(&self.tree, "dragRevision");
        if !interactive() || !self.menu_available(window, cx) || self.picker_guard
            || self.menu_lease.is_some() || folder.is_empty() || revision.is_empty()
            || !same_version(version, HostState::macos_quick_version())
        {
            self.error = Some(changed());
            cx.notify();
            return;
        }
        // An explicit focus handoff changes the window input epoch. Finish it
        // before binding the draft. The subsequent dialog keeps this owner.
        if text_only {
            if let Err(error) = self.request_focus(window) {
                self.error = Some(error);
                cx.notify();
                return;
            }
        }
        let Ok(ticket) = self.host.capture_native_picker_window(self.hwnd) else {
            self.error = Some(changed());
            cx.notify();
            return;
        };
        self.busy = true;
        self.copied = false;
        self.error = None;
        self.picker_guard = true;
        self.host.apply_window_action_for("setSpaOverlayOpen", true, "panel");
        self.operation_generation = self.operation_generation.wrapping_add(1);
        let operation = self.operation_generation;
        let lifetime = self.lifetime();
        let host = self.host.clone();
        let owner = self.window;
        cx.spawn(async move |view, cx| {
            let owns = |panel: &PanelWindow| {
                panel.operation_generation == operation && panel.picker_guard && panel.busy
            };
            let current = |panel: &PanelWindow| {
                owns(panel)
                    && panel.accepts(&lifetime)
                    && !panel.loading
                    && !panel.refresh_needed
                    && panel.dialog.is_none()
                    && panel.settings_forms.is_none()
                    && panel.menu_lease.is_none()
                    && panel.page["currentFavorId"].as_str() == Some(folder.as_str())
                    && panel.tree["dragRevision"].as_str() == Some(revision.as_str())
                    && host.native_picker_window_is_current(&ticket)
                    && same_version(version, HostState::macos_quick_version())
            };
            let live = |cx: &mut gpui::AsyncApp| {
                view.update(cx, |panel, _| current(panel)).unwrap_or(false)
            };
            let result = async {
                if !owner.update(cx, |_, window, _| window.is_window_active()).unwrap_or(false)
                    || !live(cx)
                {
                    return Err(changed());
                }
                // Reading AppKit can display a system prompt. Keep all GPUI
                // window/entity borrows outside the pasteboard access.
                let plan = host.macos_prepare_panel_clipboard(
                    ticket.clone(), &folder, &revision, version, text_only,
                )?;
                if text_only {
                    let body = read_clipboard_draft(version, cx).await.map_err(str::to_owned)?;
                    return Ok(Some(Import::Draft(plan, body)));
                }
                let worker = host.clone();
                let checked = cx.background_executor()
                    .spawn(async move { worker.macos_check_clipboard_favorite(plan) })
                    .await?;
                confirm_clipboard_media(checked, owner, folder == ORPHANS, live, cx)
                    .await
                    .map(|selected| selected.map(Import::Confirmed))
            }.await;

            let _ = owner.update(cx, |_, window, cx| {
                let _ = view.update(cx, |panel, cx| {
                    if !owns(panel) {
                        return;
                    }
                    let valid = window.is_window_active() && current(panel);
                    panel.busy = false;
                    let snapshot = host.panel_native_snapshot();
                    if snapshot_presentation(&snapshot) != lifetime.presentation
                        || snapshot["hwnd"].as_i64() != Some(panel.hwnd as i64)
                    {
                        panel.picker_guard = false;
                        cx.notify();
                        return;
                    }
                    let result = if valid { result } else { Err(changed()) };
                    match result {
                        Ok(Some(Import::Draft(plan, body))) if host.macos_panel_clipboard_current(&plan) => {
                            // Transfer the existing overlay directly to the text
                            // dialog. A fresh overlay would retire this ticket.
                            panel.picker_guard = false;
                            panel.open_dialog(
                                Dialog::AddText {
                                    parent: folder.clone(),
                                    batch: false,
                                    clipboard: Some(Arc::new(plan)),
                                },
                                String::new(),
                                window,
                                cx,
                            );
                            panel.body.update(cx, |input, cx| input.set_text(body, window, cx));
                            return;
                        }
                        Ok(Some(Import::Confirmed(plan))) if host.macos_panel_clipboard_current(&plan) => {
                            panel.run(true, cx, move |host| host.macos_commit_clipboard_favorite(plan));
                            if panel.busy {
                                return;
                            }
                            panel.error = Some(changed());
                        }
                        Ok(Some(_)) => panel.error = Some(changed()),
                        Ok(None) => {}
                        Err(error) => panel.error = Some(error),
                    }
                    panel.picker_guard = false;
                    host.apply_window_action_for("setSpaOverlayOpen", false, "panel");
                    cx.notify();
                });
            });
        }).detach();
        cx.notify();
    }
}
