//! Native Mac actions for the current history or favorites row. The selection
//! and core window ticket must both survive asynchronous loading.
use super::*;
use rustshot::{
    macos_editor,
    macos_pin::{self, ItemAction},
};

#[derive(Clone, PartialEq, Eq)]
struct Selected {
    id: String,
    favorite: bool,
    image: bool,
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
        let (id, kind, generation) = if self.favorites_active {
            let (item, generation) = self.favorites.as_ref()?.read(cx).macos_selected(cx)?;
            (&item.id, &item.kind, generation)
        } else {
            if self.loading
                || self.page_generation != self.generation
                || self.search.read(cx).is_composing()
                || (!self.selected_ids.is_empty()
                    && self.selected_ids.as_slice() != std::slice::from_ref(&self.selected_id))
                || self.history_delete_pending.contains(&self.selected_id)
            {
                return None;
            }
            let item = &self
                .page
                .rows
                .iter()
                .find(|r| r.item.id == self.selected_id)?
                .item;
            (&item.id, &item.kind, self.generation)
        };
        if id.is_empty() {
            return None;
        }
        Some(Selected {
            id: id.clone(),
            favorite: self.favorites_active,
            image: image_kind(kind)?,
            generation,
            session: self.native_session,
        })
    }

    pub(super) fn open_macos_item_menu(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(item) = self.macos_selection(cx).filter(|item| item.id == id) else {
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
        macos_pin::item_menu(item.image, move |action| {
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
                match choice {
                    Some(ItemAction::Copy) if item.favorite => {
                        if let Some(view) = &this.favorites {
                            view.update(cx, |view, cx| view.macos_copy_selected(cx));
                        }
                    }
                    Some(ItemAction::Copy) => this.execute_selected("copy", cx),
                    Some(ItemAction::Pin) => this.macos_edit_selected(true, cx),
                    Some(ItemAction::Annotate) => this.macos_edit_selected(false, cx),
                    None => {}
                }
            });
        })
        .detach();
        true
    }

    /// The native app menu and row menus share this entry point. Only an
    /// explicit Copy action may publish a result to the system pasteboard.
    pub fn macos_edit_selected(&mut self, pin: bool, cx: &mut Context<Self>) {
        let Some(item) = self.macos_selection(cx).filter(|item| pin || item.image) else {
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
        let source = item.clone();
        cx.spawn(async move |this, cx| {
            let data = cx
                .background_executor()
                .spawn(async move {
                    worker.macos_rustshot_item(&source.id, source.favorite, source.image, &ticket)
                })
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
                    } else if item.image {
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
