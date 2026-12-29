//! Local AppKit menus for favorites. Only the choice index comes from AppKit.
//! The host keeps the original list ticket and the view checks the presentation.
use super::{tr, Context, FavoritesEvent, NativeFavoritesView};
use crate::macos_file_preview::Candidate;
use crate::macos_text_tools::{Outcome, Owner};
use crate::native_dialog::PathPicker;
use crate::view::macos_return_ui::{Mode, Selection};
use cliphost_core::host::NativeClipboardActionRequest;
use cliphost_core::macos_file_preview::Kind;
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

fn add_return_actions(items: &mut Vec<Choice>, mode: Option<Mode>) {
    if !items.first().is_some_and(|item| item.0 == "copy-only") {
        return;
    }
    if let Some(mode) = mode {
        items.insert(1, ("paste-to", tr("粘贴到", "Paste to")));
        if mode == Mode::WithPlainText {
            items.insert(
                2,
                ("paste-plain-to", tr("粘贴纯文本到", "Paste Plain Text to")),
            );
        }
    }
}

fn choices(
    row: Option<(&str, bool)>,
    full_page: bool,
    undo: bool,
    preview: Option<Kind>,
) -> Vec<Choice> {
    let mut entries = Vec::new();
    if let Some((kind, folder)) = row {
        let text = matches!(kind, "Text" | "Html" | "QQRichText" | "Link");
        let image = kind == "Image";
        if !folder && (text || image || matches!(kind, "File" | "Directory")) {
            entries.push(("copy-only", tr("复制", "Copy")));
            if text {
                entries.push(("text-tools", tr("文本操作…", "Text Actions…")));
            }
            if image {
                entries.push(("copy-as-gif", tr("复制为 GIF", "Copy as GIF")));
            }
            if full_page && (image || text) {
                entries.push(("pin", tr("贴到屏幕", "Pin to Screen")));
                if image {
                    entries.push(("annotate", tr("标注图片…", "Annotate Image…")));
                    entries.push(("adjust", tr("调整大小与格式…", "Resize and Convert…")));
                    entries.push((
                        "inspect",
                        tr("查看大图、取色与测量…", "Inspect, Pick Color and Measure…"),
                    ));
                    entries.push(("split", tr("分割图片…", "Split Image…")));
                    entries.push(("pdf", tr("转为 PDF…", "Export as PDF…")));
                    entries.push((
                        "ocr",
                        tr("识别文字并收藏…", "Recognize Text and Save to Favorites…"),
                    ));
                }
            }
            if let Some(kind) = preview.filter(|_| kind == "File") {
                entries.push((
                    "preview-file",
                    match kind {
                        Kind::Video => tr(
                            "预览视频、截帧与 GIF…",
                            "Preview Video, Extract Frame or GIF…",
                        ),
                        Kind::Image => tr(
                            "查看图片、取色与测量…",
                            "Inspect Image, Pick Color and Measure…",
                        ),
                        Kind::Text => tr("预览文本文件…", "Preview Text File…"),
                    },
                ));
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
            (
                "add-clipboard-text",
                tr("从剪贴板收藏文字…", "Save Clipboard Text…"),
            ),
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

fn clipboard_text_requested(key: Option<&str>, id: &str, full_page: bool) -> bool {
    full_page && id.is_empty() && key == Some("add-clipboard-text")
}

// Same UTF-16 ceiling as clipboard history, including projected HTML/RTF.
// Never trim or truncate the user's draft, and never echo it in errors.
fn clipboard_draft(text: Option<String>) -> Result<String, &'static str> {
    const LIMIT: usize = 100 * 1024;
    let Some(text) = text.filter(|s| !s.trim().is_empty() && !s.contains('\0')) else {
        return Err(tr(
            "没有可用文字。剪贴板内容可能受保护或无法读取。",
            "No usable text. Clipboard content may be protected or unavailable.",
        ));
    };
    if text.encode_utf16().take(LIMIT + 1).count() > LIMIT {
        return Err(tr(
            "文字过长，请先选取较短的内容。",
            "Text is too long. Copy a shorter selection.",
        ));
    }
    if crate::sensitive_text::contains_sensitive_text(&text) {
        return Err(tr(
            "文字可能包含密码或密钥，未自动填入。请核对后使用“添加文本”。",
            "This may contain a password or key. Review it before using Add Text.",
        ));
    }
    Ok(text)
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
    file_preview: Option<Candidate>,
    session: u64,
    generation: u64,
    dialog_generation: u64,
    full_page: bool,
    folder: Option<String>,
    revision: String,
    selected_path: Vec<String>,
}

impl NativeFavoritesView {
    pub(crate) fn macos_return_selected_id(&self) -> &str {
        &self.selected
    }

    pub(crate) fn macos_return_favorite(&self, id: &str) -> Option<Selection> {
        if id.is_empty()
            || self.native_dragging
            || self.scrollbar_drag_active()
            || self.drag_ui.active()
        {
            return None;
        }
        let row = self.presented_item(id)?;
        Some(Selection {
            ids: vec![id.to_owned()],
            favorite: true,
            mode: Mode::for_items(
                true,
                [(
                    row.kind.as_str(),
                    row.is_folder,
                    row.file_count,
                    row.file_paths.len(),
                )],
            )?,
        })
    }

    pub(crate) fn macos_return_error(&mut self, error: String, cx: &mut Context<Self>) {
        self.error = Some(error);
        cx.notify();
    }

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
            file_preview: self
                .action_tree()
                .items
                .get(id)
                .filter(|item| !item.is_folder)
                .and_then(|item| Candidate::new(&item.kind, item.file_count, &item.file_paths)),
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
        let mut items = choices(
            row,
            self.active,
            self.has_drag_undo(),
            scope.file_preview.as_ref().map(|source| source.kind),
        );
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
        let target = crate::macos_return::destination(&host);
        let selection = target
            .as_ref()
            .and_then(|_| self.macos_return_favorite(&id));
        add_return_actions(&mut items, selection.as_ref().map(|s| s.mode));
        let tools_owner = items
            .iter()
            .any(|entry| entry.0 == "text-tools")
            .then(|| Owner::arm(lease))
            .flatten();
        if tools_owner.is_none() {
            items.retain(|entry| entry.0 != "text-tools");
        }
        let labels = items
            .iter()
            .map(|&(key, label)| match (key, &target) {
                ("paste-to", Some(app)) => format!("{label} {}  ⌘↩", app.name),
                ("paste-plain-to", Some(app)) => format!("{label} {}  ⇧⌘↩", app.name),
                _ => label.to_string(),
            })
            .collect::<Vec<_>>();
        let choice = popup(&labels);
        cx.spawn(async move |this, cx| {
            let key = choice.await.and_then(|i| items.get(i)).map(|entry| entry.0);
            let tools = if key == Some("text-tools") {
                Some(
                    Owner::run(
                        tools_owner,
                        &host,
                        std::slice::from_ref(&id),
                        true,
                        &ticket,
                        cx,
                        |cx| {
                            this.update(cx, |view, cx| {
                                view.menu_lease
                                    .as_ref()
                                    .is_some_and(|(current, item)| *current == lease && *item == id)
                                    && view.macos_menu_scope(&id, cx).as_ref() == Some(&scope)
                            })
                            .unwrap_or(false)
                        },
                    )
                    .await,
                )
            } else {
                None
            };
            let preview =
                if let Some(source) = scope.file_preview.clone().filter(|_| {
                    key == Some("preview-file")
                        && this
                            .update(cx, |this, cx| {
                                this.macos_menu_scope(&id, cx).as_ref() == Some(&scope)
                            })
                            .unwrap_or(false)
                }) {
                    let worker = host.clone();
                    let request = ticket.clone();
                    let selected = id.clone();
                    Some(cx.background_executor().spawn(async move {
                    source.load(&worker, &selected, true, lease, &request)
                }).await)
                } else {
                    None
                };
            // Menu construction and dismissal must never inspect the pasteboard.
            // Retain the same ticket through AppKit access and text conversion.
            let draft = if clipboard_text_requested(key, &id, scope.full_page) {
                let reader = this
                    .update(cx, |this, cx| {
                        if !host.native_context_menu_is_current(lease)
                            || !host.is_native_clipboard_action_current(&ticket)
                            || this.macos_menu_scope(&id, cx).as_ref() != Some(&scope)
                        {
                            return None;
                        }
                        crate::editor::rich_editor::macos_favorite_text_reader()
                    })
                    .ok()
                    .flatten();
                Some(match reader {
                    Some(read) => {
                        cx.background_executor()
                            .spawn(async move { clipboard_draft(read()) })
                            .await
                    }
                    None => clipboard_draft(None),
                })
            } else {
                None
            };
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
                    "paste-to" | "paste-plain-to" => {
                        let (Some(target), Some(selection)) = (target, selection) else {
                            return;
                        };
                        if this.macos_return_favorite(&id).as_ref() != Some(&selection) {
                            return;
                        }
                        if let Err(error) =
                            selection.paste(host, target, key == "paste-plain-to", cx)
                        {
                            this.macos_return_error(error, cx);
                        }
                    }
                    "text-tools" => match tools {
                        Some(Ok(Outcome::Manage)) => {
                            host.show_web_route("/main/settings/textActions")
                        }
                        Some(Ok(Outcome::Copied)) => this.error = None,
                        Some(Err(error)) => this.error = Some(error),
                        _ => {}
                    },
                    "preview-file" => {
                        if let Some(Err(error)) =
                            preview.map(|source| source.and_then(|v| v.open()))
                        {
                            this.error = Some(error);
                        }
                    }
                    "add-clipboard-text" => match draft {
                        Some(Ok(text)) => cx.emit(FavoritesEvent::MacClipboardText {
                            folder: scope.folder.unwrap_or_default(),
                            text,
                            ticket,
                        }),
                        Some(Err(message)) => this.error = Some(message.into()),
                        None => {}
                    },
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
        choices(row, full_page, false, None)
            .into_iter()
            .map(|(key, _)| key)
            .filter(|key| !key.is_empty())
            .collect()
    }

    #[test]
    fn macos_return_menu_favorites_keep_copy_first_and_plain_text_conditional() {
        for full_page in [true, false] {
            let mut items = choices(Some(("Html", false)), full_page, false, None);
            let original = items.clone();
            add_return_actions(&mut items, None);
            assert_eq!(items, original);
            add_return_actions(&mut items, Some(Mode::WithPlainText));
            assert_eq!(
                (items[0].0, items[1].0, items[2].0),
                ("copy-only", "paste-to", "paste-plain-to")
            );
            let mut image = choices(Some(("Image", false)), full_page, false, None);
            add_return_actions(&mut image, Some(Mode::Original));
            assert_eq!(image[1].0, "paste-to");
            assert!(!image.iter().any(|row| row.0 == "paste-plain-to"));
            let mut folder = choices(Some(("Text", true)), full_page, false, None);
            let original = folder.clone();
            add_return_actions(&mut folder, Some(Mode::WithPlainText));
            assert_eq!(folder, original);
        }
    }

    #[test]
    fn macos_favorites_additions_are_local_and_do_not_read_the_clipboard() {
        assert!(!interactive());
        assert_eq!(
            keys(None, true),
            [
                "add-clipboard-text",
                "add-text",
                "add-batch-text",
                "add-files",
                "add-directories",
                "new-folder"
            ]
        );
        assert!(keys(None, false).is_empty());
        assert!(!clipboard_text_requested(None, "", true));
        assert!(!clipboard_text_requested(
            Some("add-clipboard-text"),
            "row",
            true
        ));
        assert!(!clipboard_text_requested(
            Some("add-clipboard-text"),
            "",
            false
        ));
        for key in keys(None, true) {
            assert_eq!(
                clipboard_text_requested(Some(key), "", true),
                key == "add-clipboard-text"
            );
        }
        assert_eq!(
            choices(None, true, true, None).last().unwrap().0,
            "undo-drag"
        );
    }

    #[test]
    fn macos_file_preview_favorites_offer_only_typed_files_in_either_presentation() {
        for page in [true, false] {
            for kind in ["File", "Text", "Link", "Directory", "Image"] {
                let preview = |enabled| {
                    choices(Some((kind, false)), page, false, enabled)
                        .iter()
                        .any(|entry| entry.0 == "preview-file")
                };
                for media in [Kind::Image, Kind::Text, Kind::Video] {
                    assert_eq!(preview(Some(media)), kind == "File");
                }
                assert!(!preview(None));
            }
        }
    }

    #[test]
    fn macos_favorites_clipboard_text_is_bounded_private_and_not_truncated() {
        const LIMIT: usize = 100 * 1024;
        let sample = "  第一行\n第二行 🖊  ".to_owned();
        assert_eq!(clipboard_draft(Some(sample.clone())).unwrap(), sample);
        assert!(clipboard_draft(None).is_err());
        for value in [
            "",
            " \r\n ",
            "x\0y",
            "正文\n密码：abc123",
            "token=example1234",
        ] {
            assert!(clipboard_draft(Some(value.into())).is_err());
        }
        let limit = "🖊".repeat(LIMIT / 2);
        assert!(clipboard_draft(Some(limit.clone())).is_ok());
        assert!(clipboard_draft(Some(format!("{limit}x"))).is_err());
        assert!(crate::editor::rich_editor::macos_favorite_text_reader().is_none());
    }

    #[test]
    fn macos_favorites_only_offer_supported_row_commands() {
        let management = ["edit", "rename", "move", "delete"];
        assert_eq!(keys(Some(("Favorites", true)), true), management);
        assert_eq!(keys(Some(("QuickerAction", false)), true), management);
        for kind in ["Text", "Html", "QQRichText", "Link"] {
            let actions = keys(Some((kind, false)), true);
            assert_eq!(&actions[..3], &["copy-only", "text-tools", "pin"]);
            assert_eq!(&actions[3..], &management);
            assert!(keys(Some((kind, false)), false).contains(&"text-tools"));
            assert!(!keys(Some((kind, true)), false).contains(&"text-tools"));
        }
        for kind in ["File", "Directory"] {
            let actions = keys(Some((kind, false)), true);
            assert_eq!(&actions[..2], &["copy-only", "reveal-file"]);
            assert_eq!(&actions[2..], &management);
        }
        let image = keys(Some(("Image", false)), true);
        assert_eq!(
            &image[..10],
            &[
                "copy-only",
                "copy-as-gif",
                "pin",
                "annotate",
                "adjust",
                "inspect",
                "split",
                "pdf",
                "ocr",
                "reveal-file"
            ]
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
