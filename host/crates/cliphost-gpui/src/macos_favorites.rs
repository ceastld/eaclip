//! The shared menu and its AppKit fallback return the choice index and,
//! only for explicit clipboard actions, the change counter at that click.
//! The host keeps the original list ticket and the view checks the presentation.
use super::{tr, Context, FavoriteBatch, FavoritesEvent, NativeFavoritesView};
use crate::macos_file_preview::{Candidate, Offer};
use crate::macos_menu_url;
use crate::macos_text_tools::{Outcome, Owner};
use crate::menu::{ContextMenuPopup, InlineAnchor, MacMenu};
use crate::native_dialog::PathPicker;
use crate::panel::macos_paths::picked_paths;
use crate::view::macos_return_ui::{FavoriteStamp, HoverOffer, HoverRow, Mode, Selection};
use cliphost_core::host::{MacClipboardFavorite, NativeClipboardActionRequest};
use cliphost_core::macos_file_preview::Kind;
use cliphost_core::HostState;
use gpui::prelude::*;
use rustshot::macos_pin::ItemAction;
use serde_json::Value;
use std::{ffi::c_void, future::Future, time::Instant};
use tokio::sync::oneshot;

#[path = "macos_favorite_image.rs"]
pub(crate) mod local_image;

unsafe extern "C" {
    fn eaclip_macos_favorite_menu(
        json: *const u8,
        len: usize,
        text_index: i32,
        media_index: i32,
        context: *mut c_void,
        reply: extern "C" fn(*mut c_void, i32, i64),
    ) -> bool;
}

pub(crate) fn interactive() -> bool {
    !cfg!(test)
        && !cliphost_core::NATIVE_ACCEPTANCE_BUILD
        && !cliphost_core::is_headless()
        && std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() != Ok("1")
}

fn add_button_bounds(
    event: &gpui::ClickEvent,
    measured: Option<gpui::Bounds<gpui::Pixels>>,
) -> Option<gpui::Bounds<gpui::Pixels>> {
    let bounds = measured?;
    match event {
        gpui::ClickEvent::Keyboard(key) if key.bounds == bounds => Some(bounds),
        gpui::ClickEvent::Mouse(click) if click.down.button == gpui::MouseButton::Left
            && click.up.button == gpui::MouseButton::Left
            && !click.down.modifiers.control && !click.up.modifiers.control
            && bounds.contains(&click.down.position) && bounds.contains(&click.up.position) => Some(bounds),
        _ => None,
    }
}

// The two Add buttons open above or below the actual control. A keyboard
// activation must not accidentally use a pointer parked in another row.
pub(crate) fn inline_add_button(
    button: gpui::Stateful<gpui::Div>,
    activate: impl Fn(&gpui::Bounds<gpui::Pixels>, &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let measured = std::rc::Rc::new(std::cell::Cell::new(None));
    let paint = measured.clone();
    button.relative()
        .child(gpui::canvas(move |bounds, _, _| paint.set(Some(bounds)), |_, _, _, _| {})
            .absolute().inset_0().size_full())
        .on_mouse_down(gpui::MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(move |event, window, cx| {
            if let Some(bounds) = add_button_bounds(event, measured.get()) {
                activate(&bounds, window, cx);
            }
        })
}

/// Show a single level of dynamic labels. Empty strings are separators and
/// count toward the returned zero-based index. The caller owns the menu lease.
pub(crate) fn popup(labels: &[String]) -> impl Future<Output = Option<usize>> + 'static {
    let choice = popup_with_version(labels, [-1, -1]);
    async move { choice.await.map(|(index, _, _)| index) }
}

pub(crate) fn popup_with_version(
    labels: &[String],
    [text, media]: [i32; 2],
) -> impl Future<Output = Option<(usize, i64, Instant)>> + 'static {
    extern "C" fn finish(context: *mut c_void, index: i32, version: i64) {
        // The panel delivers one result, including cancellation. If it failed
        // before queuing a reply, the caller below completes it instead.
        let tx = unsafe { Box::from_raw(context.cast::<oneshot::Sender<(i32, i64, Instant)>>()) };
        let _ = tx.send((index, version, Instant::now()));
    }

    let enabled = labels.iter().map(|s| !s.is_empty()).collect::<Vec<_>>();
    let (tx, rx) = oneshot::channel::<(i32, i64, Instant)>();
    let context = Box::into_raw(Box::new(tx)).cast();
    let queued = interactive()
        && enabled.contains(&true)
        && serde_json::to_vec(labels).is_ok_and(|data| {
            // AppKit copies the strings before returning to this frame.
            unsafe {
                eaclip_macos_favorite_menu(data.as_ptr(), data.len(), text, media, context, finish)
            }
        });
    if !queued {
        finish(context, -1, -1);
    }
    async move {
        let (index, version, clicked) = rx.await.ok()?;
        Some((native_choice_index(&enabled, index)?, version, clicked))
    }
}

fn native_choice_index(enabled: &[bool], index: i32) -> Option<usize> {
    let index = usize::try_from(index).ok()?;
    enabled.get(index).copied()?.then_some(index)
}

pub(crate) type Choice = (&'static str, &'static str);
const SEPARATOR: Choice = ("", "");

/// A menu may describe a reference, never supply its path to Finder. Both
/// renderers use this same projection, including the accessibility fallback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FinderChoices {
    pub(crate) epoch: u64,
    kind: &'static str,
    allow_folder: bool,
    open: Option<Choice>,
}

impl FinderChoices {
    pub(crate) fn new(
        kind: &str,
        folder: bool,
        count: i32,
        paths: usize,
        epoch: Option<u64>,
    ) -> Option<Self> {
        if folder || usize::try_from(count).ok()? != paths {
            return None;
        }
        let kind = match (kind, paths) {
            ("Image", 0) => "Image",
            ("File", 1..=128) => "File",
            ("Directory", 1..=128) => "Directory",
            _ => return None,
        };
        Some(Self { epoch: epoch?, kind, allow_folder: paths <= 1, open: None })
    }

    pub(crate) fn local_reference(path: &str) -> bool {
        cliphost_core::macos_file_preview::can_reveal_member(path.trim_end_matches('/'))
    }

    /// Both menu renderers get labels only. Never forward a path supplied by
    /// the view to a document application or probe the filesystem on hover.
    pub(crate) fn with_paths<'a>(mut self, mut paths: impl Iterator<Item = &'a str>) -> Self {
        let Some(first) = paths.next() else { return self };
        self.allow_folder &= Self::local_reference(first);
        let document = self.kind == "File" && cliphost_core::macos_file_preview::can_open_document(first);
        // A single directory already gets the dedicated Open Folder action.
        let directory = self.opens_directory() && !self.allow_folder && Self::local_reference(first);
        if (document || directory) && !paths.any(|other| other == first) {
            let label = if self.allow_folder {
                tr("打开文件", "Open File")
            } else {
                tr("打开第一项", "Open First Item")
            };
            self.open = Some(("open-file", label));
        }
        self
    }

    pub(crate) fn opens_directory(self) -> bool {
        self.kind == "Directory"
    }

    pub(crate) fn actions(self) -> impl Iterator<Item = Choice> {
        let label = if self.kind == "Directory" {
            tr("打开文件夹", "Open Folder")
        } else {
            tr("打开所在文件夹", "Open Containing Folder")
        };
        self.open.into_iter()
            .chain(std::iter::once(("reveal-file", tr("在 Finder 中显示", "Show in Finder"))))
            .chain(self.allow_folder.then_some(("reveal-folder", label)))
    }

    pub(crate) fn accepts(self, key: &str, host: &HostState, cx: &gpui::App) -> bool {
        !macos_menu_url::masked(cx) && host.macos_finder_epoch() == Some(self.epoch)
            && self.actions().any(|(offered, _)| offered == key)
    }

    pub(crate) fn folder_for(self, key: &str) -> Option<&'static str> {
        (key == "reveal-folder").then_some(self.kind)
    }

    pub(crate) fn project(items: &mut Vec<Choice>, offer: Option<Self>) {
        if let Some(index) = items.iter().position(|entry| entry.0 == "reveal-file") {
            items.splice(index..=index, offer.into_iter().flat_map(Self::actions));
        }
    }
}

/// A right-click in the phrase column owns a favorite, never the selected
/// history item. The column retires its token even on an A → B → A switch.
#[derive(Clone, Debug)]
pub struct SidebarImage {
    pub(crate) id: String,
    pub(crate) folder: String,
    pub(crate) index: usize,
    pub(crate) generation: u64,
    pub(crate) session: u64,
    revision: String,
    preview: String,
    column: std::sync::Weak<()>,
}

impl SidebarImage {
    pub(crate) fn new(
        item: &super::FavorItemDto,
        revision: &str,
        column: std::sync::Weak<()>,
        index: usize,
        generation: u64,
        session: u64,
    ) -> Option<Self> {
        (super::raishot_image(item) && !revision.is_empty()).then(|| Self {
            id: item.id.clone(),
            folder: item.parent_id.clone(),
            index,
            generation,
            session,
            revision: revision.into(),
            preview: super::preview_key(item),
            column,
        })
    }

    pub(crate) fn same_column(&self, live: &std::sync::Weak<()>) -> bool {
        self.column.strong_count() > 0 && self.column.ptr_eq(live)
    }

    pub(crate) fn matches(&self, item: &super::FavorItemDto, revision: &str) -> bool {
        self.column.strong_count() > 0
            && self.revision == revision
            && self.id == item.id
            && self.folder == item.parent_id
            && super::raishot_image(item)
            && self.preview == super::preview_key(item)
    }

    pub(crate) fn current(&self, view: &NativeFavoritesView, cx: &gpui::App) -> bool {
        !view.active
            && !macos_menu_url::masked(cx)
            && view.accepts_image_draft(&self.id, cx)
            && view.sidebar.as_ref().is_some_and(|(snapshot, rows)| {
                rows.get(self.index) == Some(&self.id)
                    && snapshot.item(&self.id).is_some_and(|item| self.matches(item, &snapshot.revision))
            })
    }

    // Worker only. Check the store on both sides of the file/recognition
    // operation, including when the GPUI snapshot has not been refreshed yet.
    pub(crate) fn verify_revision(&self, host: &HostState) -> Result<(), String> {
        if self.column.strong_count() == 0
            || !host.favorite_drag_revision().is_ok_and(|current| current == self.revision)
        {
            return Err(changed());
        }
        Ok(())
    }

    pub(crate) fn verify_image(
        &self,
        host: &HostState,
        ticket: &NativeClipboardActionRequest,
        original: &[u8],
    ) -> Result<(), String> {
        if self.column.strong_count() == 0
            || host.macos_rustshot_item(&self.id, true, true, ticket)? != original
        {
            return Err(changed());
        }
        self.verify_revision(host)
    }
}

pub(crate) fn image_command(key: &str) -> Option<ItemAction> {
    Some(match key {
        "pin" => ItemAction::Pin,
        "annotate" => ItemAction::Annotate,
        "adjust" => ItemAction::Adjust,
        "inspect" => ItemAction::Inspect,
        "measure" => ItemAction::Measure,
        "barcode" => ItemAction::Barcode,
        "table" => ItemAction::Table,
        "split" => ItemAction::SplitImage,
        "pdf" => ItemAction::ExportPdf,
        "ocr" => ItemAction::Recognize,
        _ => return None,
    })
}

fn filter_capture_tools(items: &mut Vec<Choice>, enabled: bool) {
    if !enabled {
        items.retain(|(key, _)| matches!(
            image_command(key),
            None | Some(ItemAction::Inspect | ItemAction::Recognize)
        ));
    }
}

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

fn offer_url(items: &mut Vec<Choice>) {
    if items.first().is_some_and(|entry| entry.0 == "copy-only") {
        items.insert(1, ("open-url", tr("打开网址", "Open URL")));
    }
}

pub(crate) fn choices(
    row: Option<(&str, bool)>,
    full_page: bool,
    undo: bool,
    preview: Option<Offer>,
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
            if image || (full_page && text) {
                entries.push(("pin", tr("贴到屏幕", "Pin to Screen")));
                if image {
                    entries.push(("annotate", tr("标注图片…", "Annotate Image…")));
                    entries.push(("adjust", tr("调整大小与格式…", "Resize and Convert…")));
                    entries.push(("inspect", tr("查看大图…", "View Full Image…")));
                    entries.push(("measure", tr("取色与测量…", "Pick Color and Measure…")));
                    entries.push(("barcode", tr("识别条码…", "Read Barcodes…")));
                    entries.push(("table", tr("识别表格…", "Recognize Table…")));
                    entries.push(("split", tr("分割图片…", "Split Image…")));
                    entries.push(("pdf", tr("转为 PDF…", "Export as PDF…")));
                    entries.push((
                        "ocr",
                        tr("识别文字并收藏…", "Recognize Text and Save to Favorites…"),
                    ));
                }
            }
            if let Some(offer) = preview
                .filter(|offer| kind == "File" || (kind == "Directory" && *offer == Offer::Group))
            {
                entries.push((
                    "preview-file",
                    match offer {
                        Offer::Group => tr("选择文件预览…", "Choose File to Preview…"),
                        Offer::Single(Kind::Video) if !crate::macos_capture_feature::enabled() => {
                            tr("预览视频…", "Preview Video…")
                        }
                        Offer::Single(Kind::Image) if !crate::macos_capture_feature::enabled() => {
                            tr("查看图片…", "View Image…")
                        }
                        Offer::Single(Kind::Video) => tr(
                            "预览视频、截帧与 GIF…",
                            "Preview Video, Extract Frame or GIF…",
                        ),
                        Offer::Single(Kind::Image) => tr(
                            "查看图片、取色与测量…",
                            "Inspect Image, Pick Color and Measure…",
                        ),
                        Offer::Single(Kind::Text) => tr("预览文本文件…", "Preview Text File…"),
                    },
                ));
            }
            if image || matches!(kind, "File" | "Directory") {
                entries.push(("reveal-file", tr("在 Finder 中显示", "Show in Finder")));
            }
            entries.push(SEPARATOR);
        }
        if folder {
            entries.push(("open-panel", tr("在收藏面板中打开", "Open in Favorites Panel")));
        }
        if folder || text || image {
            entries.push((
                "export-favorites",
                tr("导出为收藏文件…", "Export as Favorites File…"),
            ));
        }
        entries.extend([
            ("edit", tr("编辑…", "Edit…")),
            ("rename", tr("重命名…", "Rename…")),
            ("move", tr("移动到…", "Move to…")),
            SEPARATOR,
            ("delete", tr("移除", "Remove")),
        ]);
    } else if full_page {
        entries.extend(clipboard_choices());
        entries.extend([
            ("add-text", tr("添加文本…", "Add Text…")),
            (
                "add-batch-text",
                tr("批量添加文本（每行一条）…", "Add Text by Line…"),
            ),
            ("add-link", tr("添加网址…", "Add URL…")),
            SEPARATOR,
            ("import-image", tr("导入图片副本…", "Import Image Copy…")),
            ("add-files", tr("添加文件引用…", "Add File References…")),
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

pub(crate) fn clipboard_choices() -> [Choice; 2] {
    [
        ("add-clipboard-text", tr("从剪贴板收藏文字…", "Save Clipboard Text…")),
        ("add-clipboard-media", tr("从剪贴板收藏图片或文件…", "Save Clipboard Images or Files…")),
    ]
}

fn clipboard_text_requested(key: Option<&str>, id: &str, full_page: bool) -> bool {
    full_page && id.is_empty() && key == Some("add-clipboard-text")
}

fn clipboard_indices(items: &[Choice], id: &str, full_page: bool) -> [i32; 2] {
    // Both menu backends sample the pasteboard change count at the click.
    // The batch menu contains no clipboard import commands.
    if full_page && !id.is_empty() && items.first().is_some_and(|item| item.0 == "copy-selected") {
        return [0, -1];
    }
    if !full_page || !id.is_empty() {
        return [-1, -1];
    }
    clipboard_slots(items.iter().map(|item| item.0))
}

pub(crate) fn clipboard_slots<'a>(keys: impl Iterator<Item = &'a str> + Clone) -> [i32; 2] {
    clipboard_choices().map(|(key, _)| {
        keys.clone()
            .position(|item| item == key)
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(-1)
    })
}

pub(crate) fn changed() -> String {
    tr(
        "剪贴板或收藏位置已变化，请重新选择。",
        "The clipboard or destination changed. Please choose again.",
    )
    .to_owned()
}

pub(crate) fn same_version(clicked: i64, observed: Option<i64>) -> bool {
    clicked >= 0 && observed == Some(clicked)
}

// A confirmation needs only the count, type and destination scope. Keep names,
// paths and image bytes out of the dialog, even when masking is disabled.
fn media_prompt(kind: &str, count: usize, root: bool) -> Option<(String, &'static str)> {
    let folder = if root {
        tr("收藏总目录", "the root of Favorites")
    } else {
        tr("当前收藏夹", "the current folder")
    };
    match (kind, count) {
        ("image", 1..=20) => Some((
            cliphost_core::trf!("将 {count} 张图片保存到{folder}？", "Save clipboard images ({count}) to {folder}?"),
            tr("将保存图片副本，不会开启自动记录。", "Saves image copies without enabling automatic capture."),
        )),
        ("file", 1..=50) => Some((
            cliphost_core::trf!("将 {count} 个文件或目录添加到{folder}？", "Add Finder items ({count}) to {folder}?"),
            tr("仅保存本机路径。原件移动或删除后，收藏可能无法打开。", "Only local paths are saved. Moving or deleting the originals may break these links."),
        )),
        _ => None,
    }
}

fn approved<T>(
    plan: T,
    answer: Option<usize>,
    current: impl FnOnce() -> bool,
) -> Result<Option<T>, String> {
    if answer != Some(1) {
        return Ok(None);
    }
    if !current() {
        return Err(changed());
    }
    Ok(Some(plan))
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

/// Read AppKit only for an explicit import. Decode rich fallback text on a
/// worker, keeping both the initial click and the final UI version checks.
pub(crate) async fn read_clipboard_draft(
    version: i64,
    cx: &mut gpui::AsyncApp,
) -> Result<String, &'static str> {
    let reader = if same_version(version, HostState::macos_quick_version()) {
        crate::editor::rich_editor::macos_favorite_text_reader()
            .filter(|_| same_version(version, HostState::macos_quick_version()))
    } else {
        None
    };
    match reader {
        Some(read) => cx.background_executor().spawn(async move { clipboard_draft(read()) }).await,
        None => clipboard_draft(None),
    }
}

pub(crate) enum CaptureTarget {
    Page(Option<String>),
    Sidebar {
        source: String,
        group: String,
        session: std::sync::Weak<()>,
    },
}

/// Both entry points use the same region editor. Check the initiating view
/// before entering AppKit and after it returns, with no GPUI borrow held.
pub(crate) async fn capture_to_favorites(
    host: &std::sync::Arc<HostState>,
    target: CaptureTarget,
    revision: String,
    lease: u64,
    ticket: &NativeClipboardActionRequest,
    generation: u64,
    cx: &mut gpui::AsyncApp,
    visible: impl Fn(&mut gpui::AsyncApp) -> bool,
) -> Result<Option<Value>, String> {
    use crate::macos_capture_feature as feature;

    let valid = |cx: &mut gpui::AsyncApp| {
        feature::current(generation)
            && host.native_context_menu_is_current(lease)
            && host.is_native_clipboard_action_current(ticket)
            && visible(cx)
    };
    if !valid(cx) {
        return Err(changed());
    }
    let worker = host.clone();
    let request = ticket.clone();
    let capture = cx
        .background_executor()
        .spawn(async move {
            match target {
                CaptureTarget::Page(parent) => worker.macos_prepare_favorite_capture(
                    parent.as_deref(),
                    &revision,
                    &request,
                    lease,
                    generation,
                    feature::current,
                ),
                CaptureTarget::Sidebar {
                    source,
                    group,
                    session,
                } => worker.macos_prepare_sidebar_capture(
                    (&source, &group),
                    session,
                    &revision,
                    &request,
                    lease,
                    generation,
                    feature::current,
                ),
            }
        })
        .await?;
    if !valid(cx) {
        return Err(changed());
    }
    let Some(png) = feature::capture_for_favorite(host, generation, cx).await? else {
        return Ok(None);
    };
    if !valid(cx) {
        return Err(changed());
    }
    let worker = host.clone();
    cx.background_executor()
        .spawn(async move { worker.macos_commit_favorite_capture(capture, png) })
        .await
        .map(Some)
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

impl Scope {
    fn accepts_capture(&self, session: u64, rendered: u64, generation: u64) -> bool {
        self.full_page
            && self.session == session
            && !self.revision.is_empty()
            && rendered == generation
    }

    fn owns_add_menu(&self, held: Option<&(u64, String)>, lease: u64, live: Option<&Self>) -> bool {
        self.full_page
            && held.is_some_and(|(active, id)| *active == lease && id.is_empty())
            && live == Some(self)
    }

    fn current_add(
        &self,
        this: &NativeFavoritesView,
        lease: u64,
        ticket: &NativeClipboardActionRequest,
        cx: &gpui::App,
    ) -> bool {
        self.owns_add_menu(
            this.menu_lease.as_ref(),
            lease,
            this.macos_menu_scope("", cx).as_ref(),
        ) && this.host.native_context_menu_is_current(lease)
            && this.host.is_native_clipboard_action_current(ticket)
    }

    async fn confirm_media(
        &self,
        view: &gpui::WeakEntity<NativeFavoritesView>,
        lease: u64,
        ticket: &NativeClipboardActionRequest,
        version: i64,
        cx: &mut gpui::AsyncApp,
    ) -> Result<Option<MacClipboardFavorite>, String> {
        let current =
            |this: &NativeFavoritesView, cx: &gpui::App| self.current_add(this, lease, ticket, cx);
        let (host, owner) = view
            .update(cx, |this, cx| {
                current(this, cx).then(|| (this.host.clone(), this.window))
            })
            .ok()
            .flatten()
            .ok_or_else(changed)?;
        if !same_version(version, HostState::macos_quick_version()) {
            return Err(changed());
        }
        // AppKit can prompt during the read. Release the GPUI entity first.
        // Image decoding and Finder metadata checks run on the worker.
        let captured = host.macos_prepare_clipboard_favorite(
            self.folder.as_deref(),
            &self.revision,
            version,
            ticket,
        )?;
        let checked = cx
            .background_executor()
            .spawn(async move { host.macos_check_clipboard_favorite(captured) })
            .await?;
        let still_current = |cx: &mut gpui::AsyncApp| {
            view.update(cx, |this, cx| current(this, cx))
                .unwrap_or(false)
                && same_version(version, HostState::macos_quick_version())
        };
        confirm_clipboard_media(checked, owner, self.folder.is_none(), still_current, cx).await
    }
}

pub(crate) async fn confirm_clipboard_media(
    checked: MacClipboardFavorite,
    owner: gpui::AnyWindowHandle,
    root: bool,
    still_current: impl Fn(&mut gpui::AsyncApp) -> bool,
    cx: &mut gpui::AsyncApp,
) -> Result<Option<MacClipboardFavorite>, String> {
    if !still_current(cx) {
        return Err(changed());
    }
    let (title, detail) = media_prompt(checked.kind(), checked.count(), root).ok_or_else(changed)?;
    let Ok(Some(prompt)) = owner.update(cx, |_, window, cx| {
        window.is_window_active().then(|| {
            window.prompt(
                gpui::PromptLevel::Info,
                &title,
                Some(detail),
                &[
                    gpui::PromptButton::Cancel(tr("取消", "Cancel").into()),
                    gpui::PromptButton::new(tr("收藏", "Save to Favorites")),
                ],
                cx,
            )
        })
    }) else {
        return Err(tr(
            "请回到收藏窗口后重试。",
            "Return to the Favorites window and try again.",
        ).into());
    };
    approved(checked, prompt.await.ok(), || still_current(cx))
}

impl NativeFavoritesView {
    pub(super) fn capture_macos_to_folder(
        &mut self,
        session: u64,
        rendered: u64,
        cx: &mut Context<Self>,
    ) {
        use crate::macos_capture_feature as feature;

        let generation = feature::epoch();
        if !interactive()
            || !feature::current(generation)
            || !self.host.capture_enabled()
            || self.menu_lease.is_some()
            || self.sidebar.is_some()
            || self.drag_ui.active()
        {
            return;
        }
        let Some(scope) = self.macos_menu_scope("", cx) else {
            return;
        };
        if !scope.accepts_capture(session, rendered, generation) {
            return;
        }
        let host = self.host.clone();
        let lease = crate::menu::next_lease();
        if !host.acquire_native_context_menu(lease, "clipboard") {
            return;
        }
        let Ok(ticket) = host.capture_native_clipboard_action(None) else {
            host.release_native_context_menu(lease);
            return;
        };
        self.menu_lease = Some((lease, String::new()));
        self.cancel_native_hover();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = capture_to_favorites(
                &host,
                CaptureTarget::Page(scope.folder.clone()),
                scope.revision.clone(),
                lease,
                &ticket,
                generation,
                cx,
                |cx| {
                    this.update(cx, |view, cx| {
                        scope.owns_add_menu(
                            view.menu_lease.as_ref(),
                            lease,
                            view.macos_menu_scope("", cx).as_ref(),
                        )
                    })
                    .unwrap_or(false)
                },
            )
            .await;
            let released = host.release_native_context_menu(lease);
            let _ = this.update(cx, |view, cx| {
                if view.menu_lease.take_if(|(id, _)| *id == lease).is_none() {
                    return;
                }
                cx.notify();
                if !released || !view.active {
                    return;
                }
                match result {
                    Ok(Some(_)) => {
                        host.show_host_toast(
                            tr("已添加截图到收藏夹", "Screenshot added to favorites"),
                            "success",
                            None,
                            Some(2300),
                            None,
                        );
                        view.refresh(cx);
                    }
                    Err(message)
                        if host.is_native_clipboard_action_current(&ticket)
                            && view.macos_menu_scope("", cx).as_ref() == Some(&scope) =>
                    {
                        view.error = Some(message);
                    }
                    _ => {}
                }
            });
        })
        .detach();
    }

    pub(crate) fn macos_return_selected_id(&self) -> &str {
        self.single_list_id().unwrap_or_default()
    }

    fn toolbar_favorite_row(&self, index: usize, cx: &gpui::App) -> Option<HoverRow> {
        if !self.active || !self.native_owner_enabled || self.sidebar.is_some() || self.loading
            || self.blocks_external_navigation() || self.display_panel || self.menu_lease.is_some()
            || self.native_dragging || self.native_drag_over.is_some() || self.scrollbar_drag_active()
            || self.drag_ui.has_multiple_selection() || self.is_composing(cx) || cx.has_active_drag()
            || macos_menu_url::masked(cx) || crate::editor::has_active_input_windows()
            || self.tree.drag_revision.is_empty()
        {
            return None;
        }
        let item = self.visible.get(index)?;
        if item.id.is_empty() || item.is_folder || item.kind == "Directory" {
            return None;
        }
        Some(HoverRow {
            id: item.id.clone(),
            index,
            generation: self.generation,
            session: self.native_session,
            favorite: Some(FavoriteStamp {
                revision: self.tree.drag_revision.clone(),
                preview: super::preview_key(item),
                occurrence: self.occurrence_key(index),
                dialog: self.dialog_generation,
            }),
        })
    }

    pub(super) fn macos_toolbar_paste(
        &self, index: usize, item: &super::FavorItemDto, cx: &Context<Self>,
    ) -> Option<crate::appearance::HoverPaste> {
        let target = crate::macos_return::destination(&self.host)?;
        if item.is_folder || !interactive() {
            return None;
        }
        let row = self.toolbar_favorite_row(index, cx)?;
        if row.id != item.id {
            return None;
        }
        let mode = Mode::for_items(true, [(item.kind.as_str(), false, item.file_count, item.file_paths.len())])?;
        let offer = HoverOffer { row, target, mode, stamp: None };
        let weak = cx.weak_entity();
        Some(offer.button(move |offer, event, window, cx| {
            let _ = weak.update(cx, |this, cx| {
                if matches!(&event, crate::appearance::HoverGesture::Press(_)) {
                    this.begin_pointer_sequence();
                }
                let current = this.toolbar_favorite_row(index, cx).filter(|_| {
                    !this.content_drag_blocks_click()
                        && !this.native_suppress_click.is_some_and(|until| Instant::now() < until)
                });
                if let Err(message) = offer.gesture(&mut this.hover_paste, current.as_ref(),
                    event, this.host.clone(), window, cx)
                {
                    this.macos_return_error(message, cx);
                }
            });
        }))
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

    pub(super) fn open_macos_favorites_menu(
        &mut self,
        id: String,
        sidebar: Option<SidebarImage>,
        batch: Option<FavoriteBatch>,
        trigger: Option<gpui::Bounds<gpui::Pixels>>,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if !interactive() {
            return;
        }
        let Some(scope) = self.macos_menu_scope(&id, cx) else {
            return;
        };
        let check_link = batch.is_none() && self.action_tree().items.get(&id).is_some_and(|item| {
            macos_menu_url::eligible(&item.kind, item.is_folder, 1, item.text_length)
        });
        let masked = macos_menu_url::masked(cx);
        let row = self
            .action_tree()
            .items
            .get(&id)
            .map(|item| (item.kind.as_str(), item.is_folder));
        let mut items = if let Some(batch) = &batch {
            let commands = batch.choices(!masked, self.has_drag_undo());
            if commands.is_empty() {
                self.error = Some(tr("请在原收藏夹中选择要移动的项目。", "Select the items in their original folder to move them.").into());
                cx.notify();
                return;
            }
            commands
        } else {
            choices(row, self.active, self.has_drag_undo(), scope.file_preview.as_ref().map(|source| source.offer))
        };
        let finder = self.action_tree().items.get(&id)
            .filter(|_| batch.is_none() && !masked && !scope.revision.is_empty())
            .and_then(|item| {
                FinderChoices::new(
                    &item.kind, item.is_folder, item.file_count, item.file_paths.len(),
                    self.host.macos_finder_epoch(),
                ).map(|offer| offer.with_paths(item.file_paths.iter().map(String::as_str)))
            });
        FinderChoices::project(&mut items, finder);
        if !scope.full_page && !sidebar.as_ref().is_some_and(|source| {
            source.id == id && source.current(self, cx)
        }) {
            items.retain(|(key, _)| image_command(key).is_none());
        }
        let capture_epoch = crate::macos_capture_feature::epoch();
        filter_capture_tools(
            &mut items,
            crate::macos_capture_feature::current(capture_epoch),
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
        // Link checks can yield, so retain the original local position.
        let anchor = match trigger {
            Some(bounds) => InlineAnchor::button(window, cx, bounds),
            None => InlineAnchor::capture(window, cx),
        };
        let target = batch.is_none().then(|| crate::macos_return::destination(&host)).flatten();
        let selection = target
            .as_ref()
            .and_then(|_| self.macos_return_favorite(&id));
        let tools_owner = items
            .iter()
            .any(|entry| entry.0 == "text-tools")
            .then(|| Owner::arm(lease))
            .flatten();
        if tools_owner.is_none() {
            items.retain(|entry| entry.0 != "text-tools");
        }
        let owner = self.window;
        cx.spawn(async move |this, cx| {
            let current = |cx: &mut gpui::AsyncApp| {
                this.update(cx, |view, cx| {
                    view.menu_lease
                        .as_ref()
                        .is_some_and(|(current, item)| *current == lease && *item == id)
                        && macos_menu_url::masked(cx) == masked
                        && batch.as_ref().is_none_or(|shown| view.selected_batch().as_ref() == Some(shown))
                        && view.macos_menu_scope(&id, cx).as_ref() == Some(&scope)
                })
                .unwrap_or(false)
            };
            let link = if check_link {
                macos_menu_url::prepare(&host, &id, true, masked, &ticket, cx).await
            } else {
                None
            };
            // A worker may finish after a different favorite was selected.
            // A cancelled request still goes through the normal release path.
            let choice = if host.native_context_menu_is_current(lease)
                && host.is_native_clipboard_action_current(&ticket)
                && current(cx)
            {
                if link.is_some() {
                    offer_url(&mut items);
                }
                if target.is_some() && target == crate::macos_return::destination(&host) {
                    add_return_actions(&mut items, selection.as_ref().map(|s| s.mode));
                }
                filter_capture_tools(
                    &mut items,
                    crate::macos_capture_feature::current(capture_epoch),
                );
                let labels = items
                    .iter()
                    .map(|&(key, label)| match (key, &target) {
                        ("paste-to", Some(app)) => format!("{label} {}  ⌘↩", app.name),
                        ("paste-plain-to", Some(app)) => format!("{label} {}  ⇧⌘↩", app.name),
                        ("open-url", _) => {
                            format!("{label}  {}", link.as_ref().expect("offered URL").site())
                        }
                        _ => label.to_owned(),
                    })
                    .collect::<Vec<_>>();
                let clipboard = clipboard_indices(&items, &id, scope.full_page);
                if let Some(anchor) = anchor {
                    let (tx, rx) = oneshot::channel();
                    let shown = this.update(cx, |view, cx| {
                        let handle = ContextMenuPopup::show_mac_favorites(
                            &host, lease, anchor, &items, &labels, clipboard,
                            batch.as_ref().map_or(1, |b| b.paths.len()), view.tokens.clone(), view.dark, tx, cx,
                        )?;
                        view.inline_menu = Some(handle.clone());
                        cx.notify();
                        Some(handle)
                    }).ok().flatten();
                    // A changed folder, mask or retired lease must also dismiss an
                    // idle panel. Do not leave its URL or previous target visible.
                    if let Some(handle) = shown {
                        let answer = ContextMenuPopup::wait_for_selection(handle, lease, rx, cx, |cx| {
                            host.native_context_menu_is_current(lease)
                                && host.is_native_clipboard_action_current(&ticket)
                                && current(cx)
                        }).await.flatten();
                        let _ = this.update(cx, |view, cx| {
                            if view.menu_lease.as_ref().is_some_and(|(active, _)| *active == lease) {
                                MacMenu::dismiss(&mut view.inline_menu, cx);
                                cx.notify();
                            }
                        });
                        answer
                    } else {
                        None
                    }
                } else {
                    popup_with_version(&labels, clipboard).await
                }
            } else {
                None
            };
            let choice = choice.filter(|_| {
                host.native_context_menu_is_current(lease)
                    && host.is_native_clipboard_action_current(&ticket)
                    && current(cx)
            });
            let (key, version, clicked) = choice
                .map(|(i, version, clicked)| (items.get(i).map(|entry| entry.0), version, clicked))
                .unwrap_or_else(|| (None, -1, Instant::now()));
            let open_url = if key == Some("open-url") && current(cx) {
                Some(macos_menu_url::claim(&host, link, masked, clicked, cx).await)
            } else {
                None
            };
            let export_error = if key == Some("export-favorites") {
                crate::management::export_favorites(
                    &host,
                    owner,
                    lease,
                    &ticket,
                    std::slice::from_ref(&id),
                    true,
                    cx,
                    &current,
                )
                .await
                .err()
            } else {
                None
            };
            let tools = if key == Some("text-tools") {
                Some(
                    Owner::run(
                        tools_owner,
                        &host,
                        std::slice::from_ref(&id),
                        true,
                        selection.as_ref().and(target.as_ref()),
                        &ticket,
                        cx,
                        &current,
                    )
                    .await,
                )
            } else {
                None
            };
            let preview = if let Some(source) = scope
                .file_preview
                .as_ref()
                .filter(|_| key == Some("preview-file") && current(cx))
            {
                match source
                    .clone()
                    .prepare(host.clone(), id.clone(), true, lease, ticket.clone(), cx)
                    .await
                {
                    Ok(ready) => ready.choose(cx, &current).await,
                    Err(error) => Some(Err(error)),
                }
            } else {
                None
            };
            // Only an explicit choice in the full page's Add menu can read
            // the clipboard. Keep its lease until the sheet has been answered.
            let media = if key == Some("import-image") && scope.full_page && id.is_empty() {
                Some(scope.confirm_image(&this, lease, &ticket, cx).await)
            } else if key == Some("add-clipboard-media") && scope.full_page && id.is_empty() {
                Some(
                    scope
                        .confirm_media(&this, lease, &ticket, version, cx)
                        .await,
                )
            } else {
                None
            };
            let draft = if clipboard_text_requested(key, &id, scope.full_page) {
                let current = this
                    .update(cx, |this, cx| {
                        host.native_context_menu_is_current(lease)
                            && host.is_native_clipboard_action_current(&ticket)
                            && scope.owns_add_menu(
                                this.menu_lease.as_ref(),
                                lease,
                                this.macos_menu_scope(&id, cx).as_ref(),
                            )
                    })
                    .unwrap_or(false);
                Some(if current {
                    read_clipboard_draft(version, cx).await
                } else {
                    clipboard_draft(None)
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
                if let Some(batch) = batch {
                    if this.selected_batch().as_ref() != Some(&batch) || macos_menu_url::masked(cx) != masked {
                        return;
                    }
                    if key == "copy-selected" && !masked {
                        this.copy_macos_batch(batch, version, ticket, cx);
                    } else {
                        this.run_batch_command(&batch, key, cx);
                    }
                    return;
                }
                if key == "open-panel" && (id.trim().is_empty()
                    || !this.action_tree().items.get(&id).is_some_and(|item| item.is_folder))
                {
                    return;
                }
                if let Some(action) = image_command(key) {
                    if !matches!(action, ItemAction::Inspect | ItemAction::Recognize)
                        && !crate::macos_capture_feature::current(capture_epoch)
                    {
                        return;
                    }
                    if !scope.full_page {
                        let Some(source) = sidebar.filter(|s| s.id == id && s.current(this, cx)) else {
                            return;
                        };
                        cx.emit(FavoritesEvent::MacSidebarImage {
                            source, action, epoch: capture_epoch, ticket,
                        });
                    } else if action == ItemAction::Recognize {
                        cx.emit(FavoritesEvent::RecognizeImage(id, ticket));
                    } else {
                        cx.emit(FavoritesEvent::MacImageOrPin(action, capture_epoch));
                    }
                    return;
                }
                match key {
                    "open-url" => this.error = macos_menu_url::open(&host, open_url, cx).err(),
                    "export-favorites" => this.error = export_error,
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
                        Some(Ok(Outcome::Paste(plan))) => {
                            let (Some(target), Some(selection)) = (target, selection) else {
                                return;
                            };
                            if this.macos_return_favorite(&id).as_ref() != Some(&selection) {
                                return;
                            }
                            if let Err(error) = selection.paste_result(host, target, plan, cx) {
                                this.macos_return_error(error, cx);
                            }
                        }
                        Some(Err(error)) => this.error = Some(error),
                        _ => {}
                    },
                    "preview-file" => {
                        if let Some(Err(error)) =
                            preview.map(|source| source.and_then(|v| v.open(capture_epoch)))
                        {
                            this.error = Some(error);
                        }
                    }
                    "add-clipboard-media" | "import-image" => match media {
                        Some(Ok(Some(checked))) => this.run(true, cx, move |host| {
                            host.macos_commit_clipboard_favorite(checked)
                        }),
                        Some(Err(error)) => this.error = Some(error),
                        _ => {}
                    },
                    "add-clipboard-text"
                        if !same_version(version, HostState::macos_quick_version()) =>
                    {
                        this.error = Some(changed());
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
                    "copy-as-gif" => this.run(false, cx, move |host| {
                        host.copy_macos_gif_native(&id, true, &ticket)
                    }),
                    "open-file" | "reveal-file" | "reveal-folder" => {
                        let Some(choice) = finder.filter(|f| f.accepts(key, &host, cx)) else {
                            return;
                        };
                        if key == "open-file" {
                            this.run(false, cx, move |host| {
                                host.macos_open_favorite_file(
                                    &id, &scope.revision, choice.epoch, choice.opens_directory(), &ticket, clicked,
                                )
                            });
                            return;
                        }
                        match host.capture_macos_favorite_reveal(ticket) {
                            Ok(request) => this.run(false, cx, move |host| {
                                host.macos_reveal_favorite(
                                    &id, &scope.revision, choice.epoch, choice.folder_for(key), &request,
                                )
                            }),
                            Err(error) => this.error = Some(error),
                        }
                    }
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

    #[test]
    fn macos_favorites_menu_add_button_uses_live_bounds_for_both_footers() {
        use gpui::{point, px, size, Bounds, ClickEvent, MouseButton, MouseClickEvent};
        let bounds = Bounds::new(point(px(305.5), px(461.)), size(px(24.), px(24.)));
        let mut click = MouseClickEvent::default();
        click.down.button = MouseButton::Left;
        click.up.button = MouseButton::Left;
        click.down.position = bounds.center();
        click.up.position = point(px(329.), px(484.));
        let anchor = |event| add_button_bounds(&event, Some(bounds));
        assert_eq!(anchor(ClickEvent::Mouse(click.clone())), Some(bounds));
        click.down.modifiers.control = true;
        assert_eq!(anchor(ClickEvent::Mouse(click.clone())), None);
        click.down.modifiers.control = false;
        click.down.position.x = px(290.);
        assert_eq!(anchor(ClickEvent::Mouse(click)), None);
        let key = ClickEvent::Keyboard(gpui::KeyboardClickEvent { bounds, ..Default::default() });
        assert_eq!(anchor(key.clone()), Some(bounds));
        assert_eq!(add_button_bounds(&key, None), None);
        assert_eq!(anchor(ClickEvent::default()), None);
    }

    fn keys(row: Option<(&str, bool)>, full_page: bool) -> Vec<&'static str> {
        choices(row, full_page, false, None)
            .into_iter()
            .map(|(key, _)| key)
            .filter(|key| !key.is_empty())
            .collect()
    }

    #[test]
    fn macos_url_favorites_support_both_lists_without_consuming_the_clipboard() {
        for full in [false, true] {
            for kind in ["Link", "Text"] {
                let mut items = choices(Some((kind, false)), full, false, None);
                assert!(!items.iter().any(|item| item.0 == "open-url"));
                offer_url(&mut items);
                add_return_actions(&mut items, Some(Mode::WithPlainText));
                filter_capture_tools(&mut items, false);
                assert_eq!(
                    items.iter().take(4).map(|item| item.0).collect::<Vec<_>>(),
                    ["copy-only", "paste-to", "paste-plain-to", "open-url"]
                );
                assert_eq!(clipboard_indices(&items, "favorite", full), [-1, -1]);
            }
        }
        let mut items = choices(None, true, false, None);
        let before = clipboard_indices(&items, "", true);
        offer_url(&mut items);
        assert_eq!(clipboard_indices(&items, "", true), before);
        assert!(!items.iter().any(|item| item.0 == "open-url"));
    }

    #[test]
    fn macos_sidebar_image_source_rejects_moved_replaced_or_retired_rows() {
        use std::sync::Arc;
        let column = Arc::new(());
        let mut row: super::super::FavorItemDto = serde_json::from_value(json!({
            "id":"same-id", "parentId":"original", "title":"photo", "summary":"",
            "kind":"Image", "isFolder":false, "childrenCount":0,
            "createTime":"2026-10-12T00:00:00Z", "updateTime":"2026-10-12T00:00:00Z",
            "sourceProcessName":"", "fileCount":0, "filePaths":[], "textLength":null,
            "imRichOrigin":null, "imRichSegments":[]
        })).unwrap();
        let bind = |row: &super::super::FavorItemDto, revision: &str| {
            SidebarImage::new(row, revision, Arc::downgrade(&column), 3, 11, 27)
        };
        assert!(bind(&row, "").is_none());
        let source = bind(&row, "v1").unwrap();
        assert!(source.matches(&row, "v1"));
        assert_eq!(source.folder, "original");
        assert!(source.same_column(&Arc::downgrade(&column)));
        assert!(!source.same_column(&Arc::downgrade(&Arc::new(()))));
        assert!(!source.matches(&row, "v2"));
        row.is_folder = true;
        assert!(bind(&row, "v1").is_none());
        row.is_folder = false;
        row.kind = "Text".into();
        assert!(bind(&row, "v1").is_none());
        row.kind = "Image".into();
        row.parent_id.clear();
        assert!(!source.matches(&row, "v1"));
        row.parent_id = "original".into();
        row.title = "different".into();
        assert!(!source.matches(&row, "v1"));
        row.title = "photo".into();
        assert!(source.matches(&row, "v1"));
        drop(column);
        assert!(!source.matches(&row, "v1"));
    }

    #[test]
    fn macos_sidebar_image_commands_share_full_page_and_respect_capture_policy() {
        use ItemAction::*;
        let row = Some(("Image", false));
        let mut sidebar = choices(row, false, false, None);
        assert_eq!(sidebar, choices(row, true, false, None));
        let commands = |items: &[Choice]| {
            items.iter().filter_map(|(key, _)| image_command(key)).collect::<Vec<_>>()
        };
        assert_eq!(commands(&sidebar), [
            Pin, Annotate, Adjust, Inspect, Measure, Barcode, Table, SplitImage, ExportPdf, Recognize,
        ]);
        filter_capture_tools(&mut sidebar, false);
        assert_eq!(commands(&sidebar), [Inspect, Recognize]);
        assert_eq!(clipboard_indices(&sidebar, "photo", false), [-1, -1]);
        for row in [Some(("Text", false)), Some(("Image", true)), None] {
            assert!(commands(&choices(row, false, false, None)).is_empty());
        }
    }

    #[test]
    fn macos_capture_feature_favorites_keep_read_only_and_clipboard_actions() {
        let mut image = choices(Some(("Image", false)), true, false, None);
        let original = image.clone();
        filter_capture_tools(&mut image, true);
        assert_eq!(image, original);
        filter_capture_tools(&mut image, false);
        let keys = image.iter().map(|entry| entry.0).collect::<Vec<_>>();
        assert_eq!(
            &keys[..5],
            &["copy-only", "copy-as-gif", "inspect", "ocr", "reveal-file"]
        );
        for kind in ["Text", "Html", "Link"] {
            let mut text = choices(Some((kind, false)), true, false, None);
            filter_capture_tools(&mut text, false);
            assert!(!text.iter().any(|entry| entry.0 == "pin"));
            assert!(text.iter().any(|entry| entry.0 == "text-tools"));
        }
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
    fn macos_favorites_panel_command_uses_the_voiceover_folder_index_without_clipboard_actions() {
        for full in [true, false] {
            let mut items = choices(Some(("Favorite", true)), full, true, None);
            filter_capture_tools(&mut items, false);
            add_return_actions(&mut items, Some(Mode::WithPlainText));
            let enabled: Vec<_> = items.iter().map(|entry| !entry.1.is_empty()).collect();
            let index = items.iter().position(|item| item.0 == "open-panel").unwrap();
            assert_eq!(native_choice_index(&enabled, index as i32), Some(index));
            assert_eq!(clipboard_indices(&items, "folder-id", full), [-1, -1]);
            assert_eq!(native_choice_index(&enabled, -1), None);
            assert_eq!(native_choice_index(&enabled, items.len() as i32), None);
            let separator = items.iter().position(|item| item.0.is_empty()).unwrap();
            assert_eq!(native_choice_index(&enabled, separator as i32), None);
            for row in [None, Some(("Directory", false)), Some(("Text", false)), Some(("Image", false))] {
                assert!(!keys(row, full).contains(&"open-panel"));
            }
        }
    }

    #[test]
    fn macos_favorites_additions_are_local_and_do_not_read_the_clipboard() {
        assert!(!interactive());
        assert_eq!(
            keys(None, true),
            [
                "add-clipboard-text",
                "add-clipboard-media",
                "add-text",
                "add-batch-text",
                "add-link",
                "import-image",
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
    fn macos_favorites_batch_clipboard_stamp_is_exclusive_to_the_main_copy_row() {
        let items = [("copy-selected", "Copy"), ("move-selected", "Move")];
        assert_eq!(clipboard_indices(&items, "a", true), [0, -1]);
        assert_eq!(clipboard_indices(&items, "a", false), [-1, -1]);
        assert_eq!(clipboard_indices(&items, "", true), [-1, -1]);
        assert_eq!(clipboard_indices(&items[1..], "a", true), [-1, -1]);
    }

    #[test]
    fn macos_favorites_clipboard_choice_binds_only_explicit_add_commands() {
        let items = choices(None, true, true, None);
        let [text, media] = clipboard_indices(&items, "", true);
        assert_eq!(items[text as usize].0, "add-clipboard-text");
        assert_eq!(items[media as usize].0, "add-clipboard-media");
        assert_eq!(clipboard_indices(&items, "item", true), [-1, -1]);
        assert_eq!(clipboard_indices(&items, "", false), [-1, -1]);
        let row = choices(Some(("Image", false)), true, false, None);
        assert_eq!(clipboard_indices(&row, "", true), [-1, -1]);
        assert!(same_version(0, Some(0)));
        assert!(!same_version(-1, Some(-1)));
        assert!(!same_version(42, None));
        assert!(!same_version(42, Some(43)));
    }

    #[test]
    fn macos_favorites_clipboard_media_confirmation_is_bounded_and_private() {
        for (kind, max) in [("image", 20), ("file", 50)] {
            assert!(media_prompt(kind, 0, true).is_none());
            assert!(media_prompt(kind, max + 1, false).is_none());
            let (root, detail) = media_prompt(kind, max, true).unwrap();
            let (folder, _) = media_prompt(kind, max, false).unwrap();
            assert_ne!(folder, root);
            assert!(root.contains(&max.to_string()));
            assert!(!detail.is_empty());
            assert!(media_prompt(kind, 1, false).is_some());
        }
        for kind in ["text", "action", "unknown", "/Users/hidden/example.png"] {
            assert!(media_prompt(kind, 1, true).is_none());
        }
    }

    #[test]
    fn macos_favorite_capture_requires_the_rendered_page_folder_and_feature_epoch() {
        let scope = || Scope {
            file_preview: None,
            session: 17,
            generation: 1,
            dialog_generation: 42,
            full_page: true,
            folder: Some("work".into()),
            revision: "revision".into(),
            selected_path: vec!["work".into(), "entry".into()],
        };
        let mut shown = scope();
        assert!(shown.accepts_capture(17, 5, 5));
        assert!(!shown.accepts_capture(16, 5, 5));
        assert!(!shown.accepts_capture(17, 5, 13));
        let held = (32, String::new());
        let mut live = scope();
        assert!(shown.owns_add_menu(Some(&held), 32, Some(&live)));
        live.folder = None;
        assert!(!shown.owns_add_menu(Some(&held), 32, Some(&live)));
        live.folder = Some("work".into());
        live.generation += 1;
        assert!(!shown.owns_add_menu(Some(&held), 32, Some(&live)));
        shown.full_page = false;
        assert!(!shown.accepts_capture(17, 5, 5));
        shown.full_page = true;
        shown.revision.clear();
        assert!(!shown.accepts_capture(17, 5, 5));
    }

    #[test]
    fn macos_favorites_clipboard_media_requires_same_folder_ticket_and_approval() {
        let scope = || Scope {
            file_preview: None,
            session: 1,
            generation: 7,
            dialog_generation: 2,
            full_page: true,
            folder: Some("destination".into()),
            revision: "original".into(),
            selected_path: vec!["item".into()],
        };
        let original = scope();
        let held = (3, String::new());
        let valid = |now: &Scope| original.owns_add_menu(Some(&held), 3, Some(now));
        assert!(valid(&scope()));
        assert!(!original.owns_add_menu(None, 3, Some(&scope())));
        assert!(!original.owns_add_menu(Some(&held), 4, Some(&scope())));
        assert!(!original.owns_add_menu(Some(&held), 3, None));
        for now in [
            Scope {
                session: 2,
                ..scope()
            },
            Scope {
                generation: 9,
                ..scope()
            },
            Scope {
                dialog_generation: 3,
                ..scope()
            },
            Scope {
                full_page: false,
                ..scope()
            },
            Scope {
                folder: None,
                ..scope()
            },
            Scope {
                revision: "changed".into(),
                ..scope()
            },
        ] {
            assert!(approved("plan", Some(1), || valid(&now)).is_err());
        }
        for answer in [None, Some(0), Some(2)] {
            assert_eq!(
                approved("plan", answer, || panic!(
                    "cancel must not inspect the clipboard"
                )),
                Ok(None)
            );
        }
        assert!(approved("plan", Some(1), || same_version(3, Some(4))).is_err());
        assert_eq!(
            approved("plan", Some(1), || valid(&scope())),
            Ok(Some("plan"))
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
                    assert_eq!(preview(Some(Offer::Single(media))), kind == "File");
                }
                assert_eq!(
                    preview(Some(Offer::Group)),
                    matches!(kind, "File" | "Directory")
                );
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
        let portable = ["export-favorites", "edit", "rename", "move", "delete"];
        let folder = keys(Some(("Favorites", true)), true);
        assert_eq!(folder[0], "open-panel");
        assert_eq!(&folder[1..], &portable);
        assert_eq!(keys(Some(("QuickerAction", false)), true), management);
        for kind in ["Text", "Html", "QQRichText", "Link"] {
            let actions = keys(Some((kind, false)), true);
            assert_eq!(&actions[..3], &["copy-only", "text-tools", "pin"]);
            assert_eq!(&actions[3..], &portable);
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
            &image[..13],
            &[
                "copy-only",
                "copy-as-gif",
                "pin",
                "annotate",
                "adjust",
                "inspect",
                "measure",
                "barcode",
                "table",
                "split",
                "pdf",
                "ocr",
                "reveal-file"
            ]
        );
        assert_eq!(&image[13..], &portable);
        assert_eq!(keys(Some(("Image", false)), false), image);
    }

    #[test]
    fn macos_selection_export_favorites_include_subtrees_in_both_views() {
        for full in [false, true] {
            let export = |row| keys(row, full).contains(&"export-favorites");
            assert!(export(Some(("Favorites", true))));
            for kind in ["Text", "Html", "QQRichText", "Link", "Image"] {
                assert!(export(Some((kind, false))));
            }
            for kind in ["File", "Directory", "QuickerAction", "Unknown"] {
                assert!(!export(Some((kind, false))));
            }
            assert!(!export(None));
        }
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
