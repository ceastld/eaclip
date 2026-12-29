//! Local AppKit menus for favorites. Only the choice index comes from AppKit.
//! The host keeps the original list ticket and the view checks the presentation.
use super::{tr, Context, FavoritesEvent, NativeFavoritesView};
use crate::native_dialog::PathPicker;
use cliphost_core::host::NativeClipboardActionRequest;
use gpui::prelude::*;
use rustshot::macos_pin::ItemAction;
use serde_json::Value;
use std::{ffi::c_void, future::Future};
use tokio::sync::oneshot;

unsafe extern "C" {
    fn eaclip_macos_favorite_menu(
        json: *const u8,
        len: usize,
        context: *mut c_void,
        reply: extern "C" fn(*mut c_void, i32),
    ) -> bool;
}

fn interactive() -> bool {
    !cfg!(test)
        && !cliphost_core::NATIVE_ACCEPTANCE_BUILD
        && !cliphost_core::is_headless()
        && std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() != Ok("1")
}

/// Show a single level of dynamic labels. Empty strings are separators and
/// count toward the returned zero-based index. The caller owns the menu lease.
pub(crate) fn popup(labels: &[String]) -> impl Future<Output = Option<usize>> + 'static {
    extern "C" fn finish(context: *mut c_void, index: i32) {
        // The panel delivers one result, including cancellation. If it failed
        // before queuing a reply, the caller below completes it instead.
        let tx = unsafe { Box::from_raw(context.cast::<oneshot::Sender<i32>>()) };
        let _ = tx.send(index);
    }

    let enabled = labels.iter().map(|s| !s.is_empty()).collect::<Vec<_>>();
    let (tx, rx) = oneshot::channel::<i32>();
    let context = Box::into_raw(Box::new(tx)).cast();
    let queued = interactive()
        && enabled.contains(&true)
        && serde_json::to_vec(labels).is_ok_and(|data| {
            // AppKit copies the strings before returning to this frame.
            unsafe { eaclip_macos_favorite_menu(data.as_ptr(), data.len(), context, finish) }
        });
    if !queued {
        finish(context, -1);
    }
    async move {
        let index = usize::try_from(rx.await.ok()?).ok()?;
        enabled.get(index).copied()?.then_some(index)
    }
}

type Choice = (&'static str, &'static str);
const SEPARATOR: Choice = ("", "");

fn choices(row: Option<(&str, bool)>, full_page: bool, undo: bool) -> Vec<Choice> {
    let mut entries = Vec::new();
    if let Some((kind, folder)) = row {
        let text = matches!(kind, "Text" | "Html" | "QQRichText" | "Link");
        let image = kind == "Image";
        if !folder && (text || image || matches!(kind, "File" | "Directory")) {
            entries.push(("copy-only", tr("复制", "Copy")));
            if image {
                entries.push(("copy-as-gif", tr("复制为 GIF", "Copy as GIF")));
            }
            if full_page && (image || text) {
                entries.push(("pin", tr("贴到屏幕", "Pin to Screen")));
                if image {
                    entries.push(("annotate", tr("标注图片…", "Annotate Image…")));
                    entries.push(("adjust", tr("调整大小与格式…", "Resize and Convert…")));
                    entries.push(("inspect", tr("查看大图、取色与测量…", "Inspect, Pick Color and Measure…")));
                    entries.push(("split", tr("分割图片…", "Split Image…")));
                    entries.push(("pdf", tr("转为 PDF…", "Export as PDF…")));
                    entries.push((
                        "ocr",
                        tr("识别文字并收藏…", "Recognize Text and Save to Favorites…"),
                    ));
                }
            }
            if image || matches!(kind, "File" | "Directory") {
                entries.push(("reveal-file", tr("在 Finder 中显示", "Show in Finder")));
            }
            entries.push(SEPARATOR);
        }
        entries.extend([
            ("edit", tr("编辑…", "Edit…")),
            ("rename", tr("重命名…", "Rename…")),
            ("move", tr("移动到…", "Move to…")),
            SEPARATOR,
            ("delete", tr("移除", "Remove")),
        ]);
    } else if full_page {
        entries.extend([
            ("add-text", tr("添加文本…", "Add Text…")),
            (
                "add-batch-text",
                tr("批量添加文本（每行一条）…", "Add Text by Line…"),
            ),
            SEPARATOR,
            ("add-files", tr("添加文件…", "Add Files…")),
            (
                "add-directories",
                tr("添加本地文件夹…", "Add Local Folder…"),
            ),
            SEPARATOR,
            ("new-folder", tr("新建收藏夹…", "New Favorites Folder…")),
        ]);
    }
    if full_page && undo {
        entries.extend([SEPARATOR, ("undo-drag", tr("撤销拖拽", "Undo Drag"))]);
    }
    entries
}

fn picked_paths(reply: Value, folder: bool) -> Result<Vec<String>, String> {
    if reply["cancelled"] == true {
        return Ok(Vec::new());
    }
    let invalid = || tr("无法读取所选路径。", "Unable to read the selected paths.").to_string();
    let paths = if folder {
        vec![reply["path"].as_str().ok_or_else(invalid)?.to_owned()]
    } else {
        serde_json::from_value::<Vec<String>>(reply["paths"].clone()).map_err(|_| invalid())?
    };
    // Native batches accept at most 50 entries. Never silently
    // drop a tail or send a relative or trimmed path to the wrong location.
    if paths.len() > 50 {
        return Err(tr(
            "请一次选择不超过 50 项。",
            "Select up to 50 items at a time.",
        )
        .into());
    }
    if paths.iter().any(|path| {
        !std::path::Path::new(path).is_absolute() || path.trim() != path || path.contains('\0')
    }) {
        return Err(invalid());
    }
    Ok(paths)
}

#[derive(PartialEq, Eq)]
struct Scope {
    session: u64,
    generation: u64,
    dialog_generation: u64,
    full_page: bool,
    folder: Option<String>,
    revision: String,
    selected_path: Vec<String>,
}

impl NativeFavoritesView {
    fn macos_menu_scope(&self, id: &str, cx: &gpui::App) -> Option<Scope> {
        if !self.actions_presented()
            || self.loading
            || self.blocks_external_navigation()
            || self.display_panel
            || self.native_dragging
            || self.scrollbar_drag_active()
            || self.is_composing(cx)
            || cx.has_active_drag()
        {
            return None;
        }
        if id.is_empty() {
            if !self.active {
                return None;
            }
        } else {
            // A folder in the left directory tree is outside the visible
            // contents list. A phrase-column row must still be in that column.
            let item = self.action_tree().items.get(id)?;
            if (self.active && self.selected != id)
                || (!item.is_folder && self.presented_item(id).is_none())
            {
                return None;
            }
        }
        Some(Scope {
            session: self.native_session,
            generation: self.generation,
            dialog_generation: self.dialog_generation,
            full_page: self.active,
            folder: self.folder.clone(),
            revision: self.action_tree().drag_revision.clone(),
            selected_path: self.selected_path.clone(),
        })
    }

    pub(super) fn open_macos_favorites_menu(&mut self, id: String, cx: &mut Context<Self>) {
        if !interactive() {
            return;
        }
        let Some(scope) = self.macos_menu_scope(&id, cx) else {
            return;
        };
        let row = self
            .action_tree()
            .items
            .get(&id)
            .map(|item| (item.kind.as_str(), item.is_folder));
        let items = choices(row, self.active, self.has_drag_undo());
        if items.is_empty() {
            return;
        }
        self.close_menu(cx);
        let lease = crate::menu::next_lease();
        let host = self.host.clone();
        if !host.acquire_native_context_menu(lease, "clipboard") {
            return;
        }
        let Ok(ticket) = host.capture_native_clipboard_action(None) else {
            host.release_native_context_menu(lease);
            return;
        };
        self.menu_lease = Some((lease, id.clone()));
        self.cancel_native_hover();
        cx.notify();
        let labels = items
            .iter()
            .map(|(_, label)| label.to_string())
            .collect::<Vec<_>>();
        let choice = popup(&labels);
        cx.spawn(async move |this, cx| {
            let key = choice.await.and_then(|i| items.get(i)).map(|entry| entry.0);
            // Keep the same owner through the native panel. Losing the list
            // while it is open invalidates the selection even after A → B → A.
            let picked = if matches!(key, Some("add-files" | "add-directories")) {
                let folder = key == Some("add-directories");
                let selection = this
                    .update(cx, |this, cx| {
                        if !host.native_context_menu_is_current(lease)
                            || !host.is_native_clipboard_action_current(&ticket)
                            || this.macos_menu_scope(&id, cx).as_ref() != Some(&scope)
                        {
                            return None;
                        }
                        let picker = if folder {
                            PathPicker::Folder
                        } else {
                            PathPicker::Files
                        };
                        Some(picker.prompt(&host, cx))
                    })
                    .ok()
                    .flatten();
                match selection {
                    Some(selection) => Some(
                        selection
                            .await
                            .and_then(|reply| picked_paths(reply, folder)),
                    ),
                    None => None,
                }
            } else {
                None
            };
            let released = host.release_native_context_menu(lease);
            let _ = this.update(cx, |this, cx| {
                if this
                    .menu_lease
                    .take_if(|(current, _)| *current == lease)
                    .is_none()
                {
                    return;
                }
                cx.notify();
                let Some(key) = key else {
                    return;
                };
                if !released
                    || !host.is_native_clipboard_action_current(&ticket)
                    || this.macos_menu_scope(&id, cx).as_ref() != Some(&scope)
                {
                    return;
                }
                match key {
                    "pin" => cx.emit(FavoritesEvent::MacImageOrPin(ItemAction::Pin)),
                    "annotate" => cx.emit(FavoritesEvent::MacImageOrPin(ItemAction::Annotate)),
                    "adjust" => cx.emit(FavoritesEvent::MacImageOrPin(ItemAction::Adjust)),
                    "inspect" => cx.emit(FavoritesEvent::MacImageOrPin(ItemAction::Inspect)),
                    "split" => cx.emit(FavoritesEvent::MacImageOrPin(ItemAction::SplitImage)),
                    "pdf" => cx.emit(FavoritesEvent::MacImageOrPin(ItemAction::ExportPdf)),
                    "ocr" => cx.emit(FavoritesEvent::RecognizeImage(id, ticket)),
                    "copy-as-gif" => this.run(false, cx, move |host| {
                        host.copy_macos_gif_native(&id, true, &ticket)
                    }),
                    "reveal-file" => match host.capture_macos_favorite_reveal(ticket) {
                        Ok(request) => this.run(false, cx, move |host| {
                            host.reveal_favorite_native(&id, &request)
                        }),
                        Err(error) => this.error = Some(error),
                    },
                    "add-files" | "add-directories" => match picked {
                        Some(Ok(paths)) if !paths.is_empty() => {
                            this.add_macos_paths(paths, key == "add-directories", scope, ticket, cx)
                        }
                        Some(Err(error)) => this.error = Some(error),
                        _ => {}
                    },
                    _ => this.run_menu_action(id, key, cx),
                }
            });
        })
        .detach();
    }

    fn add_macos_paths(
        &mut self,
        paths: Vec<String>,
        directory: bool,
        scope: Scope,
        ticket: NativeClipboardActionRequest,
        cx: &mut Context<Self>,
    ) {
        self.run(true, cx, move |host| {
            host.macos_favorite_add_paths(
                &paths,
                directory,
                scope.folder.as_deref(),
                &scope.revision,
                &ticket,
            )
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn keys(row: Option<(&str, bool)>, full_page: bool) -> Vec<&'static str> {
        choices(row, full_page, false)
            .into_iter()
            .map(|(key, _)| key)
            .filter(|key| !key.is_empty())
            .collect()
    }

    #[test]
    fn macos_favorites_additions_are_local_and_do_not_read_the_clipboard() {
        assert!(!interactive());
        assert_eq!(
            keys(None, true),
            [
                "add-text",
                "add-batch-text",
                "add-files",
                "add-directories",
                "new-folder"
            ]
        );
        assert!(keys(None, false).is_empty());
        assert_eq!(choices(None, true, true).last().unwrap().0, "undo-drag");
    }

    #[test]
    fn macos_favorites_only_offer_supported_row_commands() {
        let management = ["edit", "rename", "move", "delete"];
        assert_eq!(keys(Some(("Favorites", true)), true), management);
        assert_eq!(keys(Some(("QuickerAction", false)), true), management);
        for kind in ["Text", "Html", "QQRichText", "Link"] {
            let actions = keys(Some((kind, false)), true);
            assert_eq!(&actions[..2], &["copy-only", "pin"]);
            assert_eq!(&actions[2..], &management);
        }
        for kind in ["File", "Directory"] {
            let actions = keys(Some((kind, false)), true);
            assert_eq!(&actions[..2], &["copy-only", "reveal-file"]);
            assert_eq!(&actions[2..], &management);
        }
        let image = keys(Some(("Image", false)), true);
        assert_eq!(
            &image[..10],
            &["copy-only", "copy-as-gif", "pin", "annotate", "adjust", "inspect", "split",
              "pdf", "ocr", "reveal-file"]
        );
        assert_eq!(&image[10..], &management);
        assert!(!keys(Some(("Image", false)), false).contains(&"ocr"));
    }

    #[test]
    fn macos_finder_only_reveals_file_and_image_rows() {
        for full_page in [false, true] {
            for kind in [
                "File",
                "Directory",
                "Image",
                "Link",
                "Text",
                "QuickerAction",
            ] {
                let actions = keys(Some((kind, false)), full_page);
                assert_eq!(
                    actions.contains(&"reveal-file"),
                    matches!(kind, "File" | "Directory" | "Image")
                );
                assert!(!actions.contains(&"open-file"));
                assert!(!keys(Some((kind, true)), full_page).contains(&"reveal-file"));
            }
        }
    }

    #[test]
    fn macos_favorites_normalize_file_and_folder_replies_without_io() {
        assert!(
            picked_paths(json!({"cancelled":true,"paths":["/fixture"]}), false)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            picked_paths(json!({"path":"/fixture/目录"}), true).unwrap(),
            ["/fixture/目录"]
        );
        let paths = vec!["/fixture/first", "/fixture/second"];
        assert_eq!(picked_paths(json!({"paths":paths}), false).unwrap(), paths);
        assert!(picked_paths(json!({"paths":vec!["/fiction";51]}), false).is_err());
        assert!(picked_paths(json!({"path":"relative"}), true).is_err());
        assert!(picked_paths(json!({"path":"/fixture/space "}), true).is_err());
        assert!(picked_paths(json!({"paths":[1]}), false).is_err());
    }
}
