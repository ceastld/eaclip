//! Native Mac actions for the current history or favorites row. The selection
//! and core window ticket must both survive asynchronous loading.
use super::{json, tr, ActionNotice, ClipboardPreview, Context, HashSet, UiModel};
use gpui::prelude::*;
use rustshot::{
    macos_editor,
    macos_pin::{self, ItemAction},
};

#[derive(Clone, PartialEq, Eq)]
struct Selected {
    id: String,
    ids: Vec<String>,
    favorite: bool,
    folder: String,
    actions: Vec<ItemAction>,
    generation: u64,
    session: u64,
}

fn image_kind(kind: &str) -> Option<bool> {
    match kind {
        "ImageClipItem" | "Image" => Some(true),
        "TextClipItem" | "HtmlClipItem" | "LinkClipItem" | "QQRichTextItem" | "Text" | "Html"
        | "Link" | "QQRichText" => Some(false),
        _ => None,
    }
}

fn menu_actions(rows: &[(&str, bool)], favorite: bool) -> Vec<ItemAction> {
    use ItemAction::*;
    let mut actions = Vec::new();
    let Some(&(kind, _)) = rows.first() else {
        return actions;
    };
    let single = rows.len() == 1;
    let visual = image_kind(kind);
    if favorite && (!single || visual.is_none()) {
        return actions;
    }
    let copyable = rows
        .iter()
        .all(|&(kind, _)| image_kind(kind).is_some() || matches!(kind, "FileClipItem" | "File"));
    if copyable {
        actions.push(Copy);
        if !favorite
            && rows
                .iter()
                .all(|&(kind, _)| image_kind(kind) == Some(false))
        {
            actions.push(CopyPlain);
        }
        if !single {
            actions.push(CopyReversed);
        }
    }
    if single && visual.is_some() {
        actions.push(Pin);
        if visual == Some(true) {
            actions.push(Annotate);
            actions.push(Recognize);
        }
    }
    if !favorite {
        if single {
            actions.push(Edit);
        }
        actions.push(Favorite);
        actions.push(if rows.iter().all(|row| row.1) {
            Unpin
        } else if rows.iter().any(|row| row.1) {
            ToggleTop
        } else {
            MoveToTop
        });
        actions.push(Delete);
    }
    actions
}

impl ClipboardPreview {
    fn macos_selection(&self, cx: &gpui::App) -> Option<Selected> {
        if !matches!(&self.model, UiModel::Live(service) if !service.isolated())
            || cliphost_core::is_headless()
            || cliphost_core::NATIVE_ACCEPTANCE_BUILD
            || self.exit_pending
            || self.list_dialog_open()
            || self.process_open_pending
            || self.process_editor.is_some()
            || self.list_settings.is_some()
            || self.tag_editor.is_some()
            || self.filter_panel.is_some()
            || self.fifo_panel.is_some()
            || self.menu_lease.is_some()
            || self.favorite_lease.is_some()
            || self.more_menu
        {
            return None;
        }
        let (id, ids, actions, generation, folder) = if self.favorites_active {
            let (item, generation) = self.favorites.as_ref()?.read(cx).macos_selected(cx)?;
            let actions = menu_actions(&[(&item.kind, false)], true);
            (
                &item.id,
                vec![item.id.clone()],
                actions,
                generation,
                item.parent_id.clone(),
            )
        } else {
            if self.loading
                || self.page_generation != self.generation
                || self.search.read(cx).is_composing()
            {
                return None;
            }
            let ids = self.selection();
            let selected: HashSet<_> = ids.iter().collect();
            if !selected.contains(&self.selected_id)
                || selected.len() != ids.len()
                || ids
                    .iter()
                    .any(|id| id.is_empty() || self.history_delete_pending.contains(id))
            {
                return None;
            }
            let rows: Vec<_> = self
                .page
                .rows
                .iter()
                .filter(|row| selected.contains(&row.item.id))
                .map(|row| (row.item.kind.as_str(), row.item.is_top))
                .collect();
            if rows.len() != ids.len() {
                return None;
            }
            (
                &self.selected_id,
                ids,
                menu_actions(&rows, false),
                self.generation,
                String::new(),
            )
        };
        if id.is_empty() || actions.is_empty() {
            return None;
        }
        Some(Selected {
            id: id.clone(),
            ids,
            favorite: self.favorites_active,
            folder,
            actions,
            generation,
            session: self.native_session,
        })
    }

    pub(super) fn macos_ocr_selection(
        &self,
        id: &str,
        favorite: bool,
        cx: &gpui::App,
    ) -> Option<(u64, String)> {
        let item = self.macos_selection(cx)?;
        if item.favorite != favorite
            || item.id != id
            || !item.actions.contains(&ItemAction::Recognize)
        {
            return None;
        }
        Some((item.generation, item.folder))
    }

    pub(super) fn open_macos_item_menu(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(item) = self
            .macos_selection(cx)
            .filter(|item| item.ids.iter().any(|row| row == id))
        else {
            return false;
        };
        let Some(host) = self.model.host() else {
            return false;
        };
        let lease = crate::menu::next_lease();
        if !host.acquire_native_context_menu(lease, "clipboard") {
            return false;
        }
        let Ok(request) = host.capture_native_clipboard_action(None) else {
            host.release_native_context_menu(lease);
            return false;
        };
        self.cancel_native_hover();
        let (tx, rx) = tokio::sync::oneshot::channel();
        macos_pin::item_menu(&item.actions, move |action| {
            let _ = tx.send(action);
        });
        cx.spawn(async move |this, cx| {
            let choice = rx.await.ok().flatten();
            if !host.release_native_context_menu(lease)
                || !host.is_native_clipboard_action_current(&request)
            {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                if this.macos_selection(cx).as_ref() != Some(&item) {
                    return;
                }
                let Some(action) = choice else {
                    return;
                };
                match action {
                    ItemAction::Copy if item.favorite => {
                        if let Some(view) = &this.favorites {
                            view.update(cx, |view, cx| view.macos_copy_selected(cx));
                        }
                    }
                    ItemAction::Copy | ItemAction::CopyPlain | ItemAction::CopyReversed => {
                        let mut ids = item.ids;
                        if action == ItemAction::CopyReversed {
                            ids.reverse();
                        }
                        this.run_host(false, Some(ActionNotice::MacCopy), cx, move |host| {
                            host.copy_items_native(
                                &json!({
                                    "ids": ids,
                                    "macosPlainText": action == ItemAction::CopyPlain
                                }),
                                &request,
                            )
                        });
                    }
                    ItemAction::Pin => this.macos_edit_selected(true, cx),
                    ItemAction::Annotate => this.macos_edit_selected(false, cx),
                    ItemAction::Recognize => {
                        if this.image_ocr_pending.is_some() {
                            return;
                        }
                        this.action_reply_sequence = this.action_reply_sequence.wrapping_add(1);
                        this.recognize_image(item.id, item.favorite, request, cx)
                    }
                    ItemAction::Edit => this.run_menu_action("edit", item.ids, cx),
                    ItemAction::Favorite => this.favorite_save_invoked(item.id, None, None, cx),
                    ItemAction::MoveToTop | ItemAction::Unpin | ItemAction::ToggleTop => {
                        this.run_menu_action("pin-toggle", item.ids, cx)
                    }
                    ItemAction::Delete => this.run_menu_action("delete", item.ids, cx),
                }
            });
        })
        .detach();
        true
    }

    /// The native app menu and row menus share this entry point. Only an
    /// explicit Copy action may publish a result to the system pasteboard.
    pub fn macos_edit_selected(&mut self, pin: bool, cx: &mut Context<Self>) {
        let action = if pin {
            ItemAction::Pin
        } else {
            ItemAction::Annotate
        };
        let Some(item) = self
            .macos_selection(cx)
            .filter(|item| item.actions.contains(&action))
        else {
            self.show_notice(
                if pin {
                    tr("请先选择单条文字或图片。", "Select one text or image item.")
                } else {
                    tr("请先选择一张图片。", "Select one image.")
                }
                .into(),
                cx,
            );
            return;
        };
        let Some(host) = self.model.host() else {
            return;
        };
        let request = match host.capture_native_clipboard_action(None) {
            Ok(request) => request,
            Err(error) => {
                self.show_notice(error, cx);
                return;
            }
        };
        self.action_reply_sequence = self.action_reply_sequence.wrapping_add(1);
        let sequence = self.action_reply_sequence;
        let worker = host.clone();
        let ticket = request.clone();
        let id = item.id.clone();
        let favorite = item.favorite;
        let image = item.actions.contains(&ItemAction::Annotate);
        cx.spawn(async move |this, cx| {
            let data = cx
                .background_executor()
                .spawn(async move { worker.macos_rustshot_item(&id, favorite, image, &ticket) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.action_reply_sequence != sequence
                    || this.macos_selection(cx).as_ref() != Some(&item)
                    || !host.is_native_clipboard_action_current(&request)
                {
                    return;
                }
                let result = data.and_then(|bytes| {
                    if !pin {
                        macos_editor::edit(&bytes, None).map_err(|error| error.to_string())
                    } else if image {
                        macos_pin::pin_image(&bytes).map_err(|error| error.to_string())
                    } else {
                        let text =
                            std::str::from_utf8(&bytes).map_err(|error| error.to_string())?;
                        macos_pin::pin_text(text).map_err(|error| error.to_string())
                    }
                });
                if let Err(error) = result {
                    this.show_notice(error, cx);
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
    fn history_menu_actions_follow_the_entire_selection() {
        use ItemAction::*;
        let text = ("HtmlClipItem", false);
        let image = ("ImageClipItem", true);
        let files = ("FileClipItem", false);
        assert_eq!(
            menu_actions(&[text], false),
            [Copy, CopyPlain, Pin, Edit, Favorite, MoveToTop, Delete]
        );
        assert_eq!(
            menu_actions(&[image], false),
            [Copy, Pin, Annotate, Recognize, Edit, Favorite, Unpin, Delete]
        );
        assert_eq!(
            menu_actions(&[text, ("TextClipItem", true)], false),
            [Copy, CopyPlain, CopyReversed, Favorite, ToggleTop, Delete]
        );
        assert_eq!(
            menu_actions(&[files, text, image], false),
            [Copy, CopyReversed, Favorite, ToggleTop, Delete]
        );
        assert!(!menu_actions(&[files], false).contains(&Pin));
        assert!(!menu_actions(&[image, image], false).contains(&Recognize));
        assert!(!menu_actions(&[files], false).contains(&Recognize));
        assert!(menu_actions(&[], false).is_empty());
    }

    #[test]
    fn favorites_offer_recognition_only_for_a_single_image() {
        use ItemAction::*;
        assert_eq!(menu_actions(&[("Text", false)], true), [Copy, Pin]);
        assert_eq!(
            menu_actions(&[("Image", false)], true),
            [Copy, Pin, Annotate, Recognize]
        );
        assert!(menu_actions(&[("File", false)], true).is_empty());
        assert!(menu_actions(&[("Text", false), ("Text", false)], true).is_empty());
    }

    #[test]
    fn macos_pin_kinds_exclude_commands_files_and_folders() {
        for kind in ["Image", "ImageClipItem"] {
            assert_eq!(image_kind(kind), Some(true));
        }
        for kind in ["Text", "TextClipItem", "Link", "Html", "QQRichText"] {
            assert_eq!(image_kind(kind), Some(false));
        }
        for kind in [
            "Favorites",
            "File",
            "ActionClipItem",
            "Directory",
            "Step",
            "CmdClipItem",
        ] {
            assert_eq!(image_kind(kind), None);
        }
    }
}
