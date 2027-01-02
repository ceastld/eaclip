//! Native Mac actions for the current history or favorites row. The selection
//! and core window ticket must both survive asynchronous loading.
use super::macos_history_share as share;
use super::macos_return_ui::{Mode, Selection};
use super::macos_star::Star;
use super::{json, tr, ActionNotice, ClipboardPreview, Context, HashSet, UiModel};
use crate::favorites::SidebarImage;
use crate::macos_file_preview::Candidate;
use crate::macos_menu_url;
use crate::macos_text_tools::{Outcome, Owner};
use cliphost_core::host::{MacHistoryOrder, NativeClipboardActionRequest};
use gpui::prelude::*;
use rustshot::{
    macos_editor,
    macos_pin::{self, HistoryMenuSummary, ItemAction},
};

unsafe extern "C" {
    fn eaclip_macos_queue_available() -> bool;
}

#[derive(Clone, PartialEq, Eq)]
struct Selected {
    id: String,
    ids: Vec<String>,
    summary: HistoryMenuSummary,
    favorite: bool,
    folder: String,
    actions: Vec<ItemAction>,
    return_mode: Option<Mode>,
    file_preview: Option<Candidate>,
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

fn menu_summary(rows: &[(&str, bool)]) -> HistoryMenuSummary {
    let mut summary = HistoryMenuSummary {
        count: rows.len(),
        ..Default::default()
    };
    for &(kind, _) in rows {
        match image_kind(kind) {
            Some(true) => summary.images += 1,
            Some(false) => summary.texts += 1,
            None if matches!(kind, "FileClipItem" | "File") => summary.files += 1,
            _ => {}
        }
    }
    summary
}

fn displayed_summary(summary: HistoryMenuSummary, masked: bool) -> HistoryMenuSummary {
    if masked || summary.count < 2 {
        HistoryMenuSummary {
            count: summary.count,
            ..Default::default()
        }
    } else {
        summary
    }
}

fn large_text_subset(summary: HistoryMenuSummary) -> bool {
    MacHistoryOrder::text_copy_count(summary.count)
        && (1..summary.count).contains(&summary.texts)
        && summary.texts + summary.images + summary.files == summary.count
}

// This command requires a displayed page, unlike the ordinary full-record
// copy. The menu and toolbar must agree on the exact text count shown.
fn history_menu_actions(
    rows: &[(&str, bool)],
    has_page: bool,
    masked: bool,
) -> (HistoryMenuSummary, Vec<ItemAction>) {
    let summary = menu_summary(rows);
    let mut actions = menu_actions(rows, false);
    if has_page && !masked && large_text_subset(summary) && actions.first() == Some(&ItemAction::Copy) {
        actions.insert(1, ItemAction::CopyPlain);
    }
    (summary, actions)
}

fn add_return_actions(actions: &mut Vec<ItemAction>, mode: Option<Mode>) {
    if let Some(mode) = mode {
        if mode.permits(false) {
            actions.push(ItemAction::PasteTo);
        }
        if mode.permits(true) {
            actions.push(ItemAction::PastePlainTo);
        }
        if mode.permits(false) && actions.contains(&ItemAction::CopyReversed) {
            actions.push(ItemAction::PasteReversedTo);
        }
    }
}

// Keep the original order for the menu's selection and generation checks.
// Only transform the records passed to the one-shot paste request.
fn paste_selection(mut ids: Vec<String>, mode: Mode, action: ItemAction) -> Option<Selection> {
    if !(1..=50).contains(&ids.len()) {
        return None;
    }
    match action {
        ItemAction::PasteReversedTo if ids.len() > 1 && mode.permits(false) => ids.reverse(),
        // Mixed text uses the page-bound worker, never the ordinary path.
        ItemAction::PastePlainTo if mode == Mode::WithPlainText => {}
        ItemAction::PasteTo if mode.permits(false) => {}
        _ => return None,
    }
    Some(Selection {
        ids,
        favorite: false,
        mode,
    })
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
        if !favorite {
            let texts = rows
                .iter()
                .filter(|(kind, _)| image_kind(kind) == Some(false))
                .count();
            if texts == rows.len() || (texts > 0 && rows.len() <= 50) {
                actions.push(CopyPlain);
            }
            if texts == rows.len() && rows.len() <= 50 {
                actions.push(TextTools);
            }
        }
        if !single {
            actions.push(CopyReversed);
        }
        if !favorite && rows.len() <= 50 {
            actions.push(PasteQueue);
        }
    }
    if single && visual.is_some() {
        if visual == Some(true) {
            actions.push(CopyGif);
        }
        actions.push(Pin);
        if visual == Some(true) {
            actions.push(Annotate);
            actions.push(Recognize);
            actions.extend([Adjust, Inspect, Measure, Barcode, Table, SplitImage]);
        }
    }
    if rows.len() <= 128 && rows.iter().all(|row| image_kind(row.0) == Some(true)) {
        actions.push(ExportPdf);
        if !single {
            actions.push(ExportBatch);
        }
        if rows.len() == 2 {
            actions.push(Compare);
        }
    }
    if !favorite {
        if (2..=4096).contains(&rows.len())
            && rows.iter().all(|row| image_kind(row.0) == Some(true))
        {
            if rows.len() <= 24 {
                actions.push(PinImages);
            }
            actions.push(Compose);
        }
        if matches!(kind, "ImageClipItem" | "Image" | "FileClipItem" | "File") {
            actions.extend([Reveal, RevealFolder]);
        }
        if single {
            actions.push(Edit);
        }
        actions.push(Favorite);
        actions.push(FavoriteTo);
        if rows.len() <= 50 && rows.iter().all(|row| image_kind(row.0).is_some()) {
            actions.push(ExportFavorites);
        }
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

fn needs_capture(action: ItemAction) -> bool {
    use ItemAction::*;
    matches!(
        action,
        Pin | PinImages
            | Annotate
            | Adjust
            | Measure
            | Barcode
            | Table
            | SplitImage
            | ExportPdf
            | ExportBatch
            | Compare
            | Compose
    )
}

fn offer_device_share(actions: &mut Vec<ItemAction>, favorite: bool, count: usize) {
    if !favorite && (1..=100).contains(&count) && actions.contains(&ItemAction::Copy) {
        actions.push(ItemAction::SendToDevice);
    }
}

async fn save_history_image(
    host: &std::sync::Arc<cliphost_core::HostState>,
    owner: gpui::AnyWindowHandle,
    offer: cliphost_core::host::MacHistoryImageOffer,
    clicked: std::time::Instant,
    cx: &mut gpui::AsyncApp,
    current: impl Fn(&mut gpui::AsyncApp) -> bool,
) -> Result<bool, String> {
    use crate::favorites::macos_favorites::local_image::HistoryConfirmation;
    if !current(cx) {
        return Ok(false);
    }
    let worker = host.clone();
    let plan = if let Some((paths, eligible, batch)) = offer.group_choices() {
        let _hold = offer.hold_menu(host)?;
        let Some((indices, picked)) =
            crate::macos_file_preview::choose_history_images(paths, eligible, batch).await
        else {
            return Ok(false);
        };
        if !current(cx) {
            return Ok(false);
        }
        cx.background_executor()
            .spawn(async move { offer.prepare_selection(&worker, picked, &indices) })
            .await?
    } else {
        cx.background_executor()
            .spawn(async move { offer.prepare(&worker, clicked) })
            .await?
    };
    if !current(cx) || !plan.current(host) {
        return Ok(false);
    }
    let panel = owner
        .update(cx, |_, window, _| HistoryConfirmation::show(window, &plan))
        .ok()
        .flatten()
        .ok_or_else(|| {
            tr("请回到历史窗口重新确认。", "Return to History to confirm.").to_owned()
        })?;
    let approval = panel.approved();
    tokio::pin!(approval);
    let confirmed = loop {
        tokio::select! {
            result = &mut approval => break result?,
            _ = cx.background_executor().timer(std::time::Duration::from_millis(250)) => {
                if !current(cx) || !plan.current(host) {
                    return Ok(false);
                }
            }
        }
    };
    if !confirmed || !current(cx) {
        return Ok(false);
    }
    let worker = host.clone();
    cx.background_executor()
        .spawn(async move { plan.commit(&worker) })
        .await?;
    Ok(true)
}

// Placement changes the history context menu only. It must not change the
// payload kind, app menu, keyboard commands or a favorite's available tools.
fn image_menu_layout(actions: &mut Vec<ItemAction>, config: &serde_json::Value) -> Vec<ItemAction> {
    use cliphost_core::image_menu::{Placement, TOOLS};
    use ItemAction::*;
    let mut submenu = Vec::new();
    actions.retain(|action| {
        let Some(key) = crate::menu::image_menu_key(*action) else { return true };
        match TOOLS
            .iter()
            .find(|tool| tool.key == key)
            .map(|tool| tool.placement(config))
        {
            Some(Placement::Secondary) => {
                submenu.push(*action);
                true
            }
            Some(Placement::Primary) => true,
            _ => false,
        }
    });
    // Keep a path back to settings even when the last secondary tool is
    // promoted or all tools are hidden. This is a menu command, not a tool.
    if !actions.contains(&ImageMenuSettings) {
        actions.push(ImageMenuSettings);
    }
    if !submenu.is_empty() {
        submenu.push(ImageMenuSettings);
    }
    submenu
}

enum ImageReply {
    Content(Vec<Vec<u8>>),
    Barcodes(String),
    Table(rustshot::macos_table_preview::RecognizedTable),
}

fn barcode_error(error: rustshot::macos_image_inspect::BarcodeError) -> String {
    use rustshot::macos_image_inspect::BarcodeError::*;
    match error {
        Busy => tr(
            "正在识别其他图片，请稍后重试。",
            "Reading another image. Try again shortly.",
        ),
        Image => tr(
            "请选择不超过 32 MiB、3200 万像素的静态图片。",
            "Choose a still image up to 32 MiB and 32 megapixels.",
        ),
        NoText => tr(
            "未找到带文字的条码或二维码。",
            "No barcodes or QR codes with text were found.",
        ),
        InvalidText => tr(
            "条码文字过多或包含无法安全显示的字符。",
            "The barcode results are too large or contain unsupported characters.",
        ),
        Unavailable => tr(
            "无法在本机识别条码。",
            "Could not read barcodes on this Mac.",
        ),
    }
    .to_owned()
}

fn split_action(kind: &str, summary: &str, display: &str, files: i32) -> Option<ItemAction> {
    match kind {
        "FileClipItem" | "File" if files > 1 => Some(ItemAction::SplitFiles),
        "TextClipItem" | "HtmlClipItem" | "QQRichTextItem" | "Text" | "Html" | "QQRichText" => {
            let text = if summary.is_empty() { display } else { summary };
            text.contains(['\n', '\r'])
                .then_some(ItemAction::SplitLines)
        }
        _ => None,
    }
}

impl ClipboardPreview {
    pub(super) fn open_macos_history_commands(
        &mut self,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(&self.model, UiModel::Live(service) if !service.isolated())
            || self.exit_pending
            || !self.history_active()
            || self.list_overlay_open()
            || self.search.read(cx).is_composing()
            || self.favorite_lease.is_some()
            || self.menu_lease.is_some()
            || cliphost_core::is_headless()
            || cliphost_core::NATIVE_ACCEPTANCE_BUILD
        {
            return;
        }
        let Some(host) = self.model.host() else {
            return;
        };
        let lease = crate::menu::next_lease();
        if !host.acquire_native_context_menu(lease, "clipboard") {
            return;
        }
        let Ok(ticket) = host.capture_native_clipboard_action(None) else {
            host.release_native_context_menu(lease);
            return;
        };
        self.cancel_native_hover();
        let scope = (self.native_session, self.generation);
        let anchor = crate::menu::InlineAnchor::capture(window, cx);
        self.menu_lease = Some((lease, Vec::new()));
        cx.notify();
        cx.spawn(async move |this, cx| {
            use crate::menu::ContextMenuPopup;
            let current = |view: &ClipboardPreview, app: &gpui::App| {
                !view.exit_pending && view.history_active() && !view.list_overlay_open()
                    && !view.search.read(app).is_composing()
                    && (view.native_session, view.generation) == scope
                    && view.menu_lease.as_ref().is_some_and(|(active, ids)| *active == lease && ids.is_empty())
                    && host.native_context_menu_is_current(lease)
                    && host.is_native_clipboard_action_current(&ticket)
            };
            let choice = if let Some(anchor) = anchor {
                let (tx, rx) = tokio::sync::oneshot::channel();
                let shown = this.update(cx, |view, cx| {
                    if !current(view, cx) { return None; }
                    let handle = ContextMenuPopup::show_mac_history_commands(
                        &host, lease, anchor, view.tokens.clone(), view.dark, tx, cx,
                    )?;
                    view.inline_menu = Some(handle.clone());
                    cx.notify();
                    Some(handle)
                }).ok().flatten();
                if let Some(handle) = shown {
                    ContextMenuPopup::wait_for_selection(handle, lease, rx, cx, |cx| {
                        this.update(cx, |view, app| current(view, app)).unwrap_or(false)
                    }).await.flatten()
                } else {
                    None
                }
            } else if this.update(cx, |view, app| current(view, app)).unwrap_or(false) {
                let entries = crate::menu::history_commands();
                let labels = entries.iter().map(|(_, label)| label.to_string()).collect::<Vec<_>>();
                crate::favorites::macos_favorites::popup(&labels).await
                    .and_then(|index| entries.get(index).map(|(key, _)| *key))
                    .filter(|key| !key.is_empty())
            } else {
                None
            };
            let valid = this.update(cx, |view, cx| {
                let valid = current(view, cx);
                if view.menu_lease.take_if(|(active, _)| *active == lease).is_some() {
                    crate::menu::MacMenu::dismiss(&mut view.inline_menu, cx);
                    cx.notify();
                }
                valid
            }).unwrap_or(false);
            if !host.release_native_context_menu(lease) || !valid { return; }
            let Some(key) = choice else { return };
            let _ = this.update(cx, |this, cx| {
                if host.is_native_clipboard_action_current(&ticket)
                    && !this.exit_pending
                    && this.history_active()
                    && this.menu_lease.is_none()
                    && this.favorite_lease.is_none()
                    && !this.list_overlay_open()
                    && !this.search.read(cx).is_composing()
                    && (this.native_session, this.generation) == scope
                {
                    this.run_menu_action(key, Vec::new(), cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn open_macos_destination(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        self.choose_history_folder(ids, None, cx);
    }

    fn macos_star_current(&self, star: &Star, lease: Option<u64>, cx: &gpui::App) -> bool {
        matches!(&self.model, UiModel::Live(service) if !service.isolated())
            && !cliphost_core::is_headless()
            && !cliphost_core::NATIVE_ACCEPTANCE_BUILD
            && !self.snapshot
            && self.history_active()
            && !self.loading
            && !self.exit_pending
            && !self.native_dragging
            && !cx.has_active_drag()
            && !self.scrollbar_drag_active(cx)
            && !self.favorite_root_saving
            && !self.list_overlay_open()
            && self.menu_lease.is_none()
            && self.favorite_lease == lease
            && !self.search.read(cx).is_composing()
            && self.page_generation == self.generation
            && star.current(
                &self.selected_id,
                &self.selected_ids,
                self.generation,
                self.native_session,
            )
            && star.available(
                self.page.rows.iter().map(|row| row.item.id.as_str()),
                &self.history_delete_pending,
            )
    }

    pub(super) fn macos_star_hover(
        &mut self,
        id: String,
        anchor: Option<(i32, i32, i32, i32)>,
        entered: bool,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if !entered {
            // Once visible the child panel owns the leave delay, so crossing
            // the space between the button and panel cannot cancel a pick.
            if self
                .favorite_hover_pending
                .as_ref()
                .is_some_and(|(pending, _)| pending == &id)
            {
                self.cancel_favorite_hover();
            }
            return;
        }
        let Some(anchor) = anchor else { return };
        if self.favorite_trigger_id.as_ref() == Some(&id) {
            return;
        }
        if self.favorite_trigger_id.is_some() {
            self.close_menu(cx);
        }
        self.cancel_favorite_hover();
        let Some(star) = Star::capture(
            id.clone(),
            &self.selected_id,
            self.selected_ids.clone(),
            self.generation,
            self.native_session,
        ) else {
            return;
        };
        if !self.macos_star_current(&star, None, cx) {
            return;
        }
        let epoch = self.favorite_hover_epoch;
        self.favorite_hover_pending = Some((id, epoch));
        self.favorite_hover_task = Some(cx.spawn_in(window, async move |this, cx| {
            gpui::Timer::after(crate::motion::FAVORITE_SAVE_OPEN).await;
            let _ = this.update_in(cx, |view, window, cx| {
                if view.favorite_hover_pending.as_ref() != Some(&(star.trigger.clone(), epoch))
                    || view.favorite_hover_epoch != epoch
                {
                    return;
                }
                view.favorite_hover_pending = None;
                if view.macos_star_current(&star, None, cx) {
                    view.choose_history_folder(star.ids.clone(), Some((star, window, anchor)), cx);
                }
            });
        }));
    }

    fn choose_history_folder(
        &mut self,
        ids: Vec<String>,
        hover: Option<(Star, &gpui::Window, (i32, i32, i32, i32))>,
        cx: &mut Context<Self>,
    ) {
        use crate::favorite_save::macos_destination::{Loaded, Pending, Picker};
        if self.favorite_root_saving {
            return;
        }
        let selection = if hover.is_none() {
            let Some(selected) = self.macos_selection(cx).filter(|s| {
                !s.favorite && s.ids == ids && s.actions.contains(&ItemAction::FavoriteTo)
            }) else {
                return;
            };
            Some(selected)
        } else {
            None
        };
        let Some(host) = self.model.host() else {
            return;
        };
        let lease = crate::menu::next_lease();
        let star = if let Some((star, window, anchor)) = hover {
            if !Picker::begin_hover(lease, window, anchor, ids.len()) {
                return;
            }
            if !host.try_acquire_history_star(lease) {
                Picker::close(lease);
                return;
            }
            Some(star)
        } else {
            if !host.acquire_native_context_menu(lease, "clipboard") {
                return;
            }
            if let Err(error) = Picker::begin(lease, self.window, cx) {
                host.release_native_context_menu(lease);
                self.show_notice(error, cx);
                return;
            }
            None
        };
        let Ok(ticket) = host.capture_native_clipboard_action(None) else {
            Picker::close(lease);
            host.release_native_context_menu(lease);
            return;
        };
        self.cancel_favorite_hover();
        self.cancel_native_hover();
        self.favorite_lease = Some(lease);
        self.favorite_trigger_id = star.as_ref().map(|s| s.trigger.clone());
        self.action_reply_sequence = self.action_reply_sequence.wrapping_add(1);
        let placement = Picker::placement(lease, star.is_none(), cx);
        let scope = self.action_reply_sequence;
        let count = ids.len();
        cx.spawn(async move |this, cx| {
            // Keep the issued handle even if the list is destroyed during the pick.
            let mut presented = None;
            let result: Result<Option<(String, Option<String>)>, String> = async {
                let stale = || {
                    tr(
                        "列表已变化，请重新选择要收藏的记录。",
                        "The list changed. Select the items again.",
                    )
                    .to_owned()
                };
                let worker = host.clone();
                let snapshot_ticket = ticket.clone();
                let (picker, source, ids) = cx
                    .background_executor()
                    .spawn(async move {
                        let source = worker.capture_favorite_save_source(&ids, &snapshot_ticket, lease)?;
                        Ok::<_, String>((Picker::load(&worker, placement)?, source, ids))
                    })
                    .await?;
                let valid = |view: &ClipboardPreview, app: &gpui::App| {
                    view.action_reply_sequence == scope
                        && !view.favorite_root_saving
                        && match (&star, &selection) {
                            (Some(star), None) => view.macos_star_current(star, Some(lease), app),
                            (None, Some(selection)) => view.macos_selection_for(app, Some(lease)).as_ref() == Some(selection),
                            _ => false,
                        }
                        && host.native_context_menu_is_current(lease)
                        && host.is_native_clipboard_action_current(&ticket)
                };
                let choice = this.update(cx, |view, cx| {
                    if !valid(view, cx) { return Err(stale()); }
                    match picker {
                        Loaded::Native(picker) => Ok(Pending::Native(picker)),
                        Loaded::Cascade(menu) => {
                            let (handle, answer) = menu.show(
                                &host, lease, &ids, &view.tokens, view.dark, cx,
                            )?;
                            view.favorite_popup = handle;
                            presented = handle;
                            Ok(answer)
                        }
                    }
                }).map_err(|_| stale())??;
                // The same session guard applies to the GPUI menu and the
                // system sheet, including a list change while the mouse rests.
                let pending = choice.choose(lease);
                tokio::pin!(pending);
                let chosen = loop {
                    tokio::select! {
                        choice = &mut pending => break choice?,
                        _ = gpui::Timer::after(std::time::Duration::from_millis(180)) => {
                            if !this.update(cx, |view, cx| valid(view, cx)).unwrap_or(false) {
                                return Ok(None);
                            }
                        }
                    }
                };
                let Some(destination) = chosen else {
                    return Ok(None);
                };
                if !this.update(cx, |view, cx| valid(view, cx)).unwrap_or(false) {
                    return Err(stale());
                }
                let worker = host.clone();
                cx.background_executor()
                    .spawn(async move {
                        if !worker.native_context_menu_is_current(lease)
                            || !worker.is_native_clipboard_action_current(&ticket)
                        {
                            return Err(stale());
                        }
                        destination.save(&worker, ids, source).map(Some)
                    })
                    .await
            }
            .await;
            Picker::close(lease);
            host.release_native_context_menu(lease);
            if let Some(handle) = presented {
                let _ = cx.update(|app| {
                    crate::favorite_save::FavoriteSavePopup::hide_matching(handle, Some(lease), app);
                });
            }
            let _ = this.update(cx, |this, cx| {
                if this.favorite_lease == Some(lease) {
                    this.favorite_lease = None;
                    this.favorite_trigger_id = None;
                    this.favorite_popup = None;
                    cx.notify();
                }
                if this.exit_pending || this.action_reply_sequence != scope {
                    return;
                }
                match result {
                    Ok(Some((path, undo))) => {
                        this.error = None;
                        this.show_favorite_saved(count, path, undo, cx);
                    }
                    Ok(None) => {}
                    Err(error) => this.show_notice(error, cx),
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn macos_selection(&self, cx: &gpui::App) -> Option<Selected> {
        self.macos_selection_for(cx, None)
    }

    fn macos_selection_for(&self, cx: &gpui::App, lease: Option<u64>) -> Option<Selected> {
        // Global menu actions must not target the history underneath the gallery.
        if self.gallery_active() {
            return None;
        }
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
            || self.favorite_lease != lease
            || self.more_menu
        {
            return None;
        }
        let mut file_preview = None;
        let mut return_mode = None;
        let (id, ids, summary, actions, generation, folder) = if self.favorites_active() {
            let (item, generation) = self.favorites.as_ref()?.read(cx).macos_selected(cx)?;
            let actions = menu_actions(&[(&item.kind, false)], true);
            (
                &item.id,
                vec![item.id.clone()],
                menu_summary(&[(&item.kind, false)]),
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
            let mut selected: HashSet<_> = ids.iter().collect();
            if !selected.contains(&self.selected_id)
                || selected.len() != ids.len()
                || ids
                    .iter()
                    .any(|id| id.is_empty() || self.history_delete_pending.contains(id))
            {
                return None;
            }
            let mut rows = Vec::with_capacity(ids.len());
            let items = self
                .page
                .rows
                .iter()
                .filter(|row| selected.remove(&row.item.id))
                .map(|row| &row.item);
            let mut return_rows = Vec::with_capacity(ids.len().min(50));
            let mut first = None;
            for row in items {
                if ids.first() == Some(&row.id) {
                    first = Some(rows.len());
                }
                rows.push((row.kind.as_str(), row.is_top));
                if ids.len() <= 50 {
                    return_rows.push((
                        row.kind.as_str(),
                        false,
                        row.file_count,
                        row.file_paths.len(),
                    ));
                }
            }
            if rows.len() != ids.len() {
                return None;
            }
            // Finder acts on the first selected ID, not necessarily the first
            // visible row or the row that was right-clicked.
            rows.swap(0, first?);
            return_mode = Mode::for_items(false, return_rows);
            let (summary, mut actions) = history_menu_actions(
                &rows, self.history_shortcut_stamp.is_some(), macos_menu_url::masked(cx),
            );
            if ids.len() == 1 {
                let row = &self.page.rows.iter().find(|r| r.item.id == ids[0])?.item;
                file_preview = Candidate::new(&row.kind, row.file_count, &row.file_paths);
                if let Some(source) = &file_preview {
                    actions.push(source.action());
                }
                actions.extend(split_action(
                    &row.kind,
                    &row.summary,
                    &row.display_text,
                    row.file_count,
                ));
            }
            (
                &self.selected_id,
                ids,
                summary,
                actions,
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
            summary,
            favorite: self.favorites_active(),
            folder,
            actions,
            return_mode,
            file_preview,
            generation,
            session: self.native_session,
        })
    }

    pub(super) fn macos_history_time_copy_texts(&self, cx: &gpui::App) -> Option<usize> {
        if !self.history_active() || self.history_shortcut_stamp.is_none()
            || !MacHistoryOrder::text_copy_count(self.selected_ids.len())
        {
            return None;
        }
        let item = self.macos_selection(cx)?;
        (!item.favorite && item.ids == self.selected_ids
            && item.actions.contains(&ItemAction::CopyPlain)).then_some(item.summary.texts)
    }

    pub(super) fn macos_return_history(&self, cx: &gpui::App) -> Option<Selection> {
        if !self.history_active() || self.selected_ids.len() > 50 {
            return None;
        }
        let item = self.macos_selection(cx)?;
        Some(Selection {
            ids: item.ids,
            favorite: false,
            mode: item.return_mode?,
        })
    }

    // Only a bound sidebar command enters this branch. Keep global menu and
    // keyboard selection tied to their existing primary page.
    fn macos_image_selection(
        &self,
        sidebar: Option<&SidebarImage>,
        cx: &gpui::App,
    ) -> Option<Selected> {
        let Some(source) = sidebar else {
            return self.macos_selection(cx);
        };
        if !matches!(&self.model, UiModel::Live(service) if !service.isolated())
            || !self.history_active()
            || !self.phrase_enabled()
            || self.native_session != source.session
            || self.phrases.content_generation != source.generation
            || self.phrases.rows.get(source.index) != Some(&source.id)
            || !source.same_column(&self.phrases.image_session(&source.id)?)
            || !source.current(self.favorites.as_ref()?.read(cx), cx)
            || self.snapshot
            || self.loading
            || self.page_generation != self.generation
            || self.main_transition_pending
            || self.list_hover_blocked(cx)
            || self.search.read(cx).is_composing()
        {
            return None;
        }
        let rows = [("Image", false)];
        Some(Selected {
            id: source.id.clone(),
            ids: vec![source.id.clone()],
            summary: menu_summary(&rows),
            favorite: true,
            folder: source.folder.clone(),
            actions: menu_actions(&rows, true),
            return_mode: None,
            file_preview: None,
            generation: source.generation,
            session: source.session,
        })
    }

    pub(super) fn macos_ocr_selection(
        &self,
        id: &str,
        favorite: bool,
        sidebar: Option<&SidebarImage>,
        cx: &gpui::App,
    ) -> Option<(u64, String)> {
        let item = self.macos_image_selection(sidebar, cx)?;
        if item.favorite != favorite
            || item.id != id
            || !item.actions.contains(&ItemAction::Recognize)
        {
            return None;
        }
        Some((item.generation, item.folder))
    }

    pub(super) fn send_history_to_lan_target(
        &mut self,
        ids: Vec<String>,
        _count: usize,
        conversation: String,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self
            .macos_selection(cx)
            .filter(|s| !s.favorite && s.ids == ids && s.actions.contains(&ItemAction::Copy))
        else {
            return;
        };
        let Some(host) = self.model.host() else {
            return;
        };
        let companion = self.lan_companion_is_open(cx);
        let owner = self.window;
        cx.spawn(async move |this, cx| {
            let result = share::to_conversation(&host, owner, &ids, &conversation, cx, |cx| {
                this.update(cx, |view, cx| {
                    view.macos_selection(cx).as_ref() == Some(&item)
                        && (!companion
                            || view
                                .lan_companion
                                .and_then(|handle| handle.read(cx).ok())
                                .and_then(|lan| lan.history_click_target(cx).ok())
                                .as_deref()
                                == Some(conversation.as_str()))
                })
                .unwrap_or(false)
            })
            .await;
            let _ = this.update(cx, |view, cx| {
                if view.macos_selection(cx).as_ref() == Some(&item) {
                    match result {
                        Ok(true) => view.show_notice(ActionNotice::LanQueue(ids.len()).text(), cx),
                        Ok(false) => {}
                        Err(error) => view.show_notice(error, cx),
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn open_macos_item_menu(
        &mut self,
        id: &str,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(item) = self
            .macos_selection(cx)
            .filter(|item| !item.favorite && item.ids.iter().any(|row| row == id))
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
        // Capture in the original mouse event. A file or link check may finish
        // after the pointer has moved to a different row or display.
        let anchor = crate::menu::InlineAnchor::capture(window, cx);
        self.cancel_native_hover();
        let check_link = item.ids.len() == 1
            && self.page.rows.iter().any(|r| {
                r.item.id == item.id
                    && macos_menu_url::eligible(&r.item.kind, false, 1, r.item.text_length)
            });
        let masked = macos_menu_url::masked(cx);
        let truncated = item.ids.len() == 1
            && !item.actions.contains(&ItemAction::SplitLines)
            && self.page.rows.iter().any(|r| {
                r.item.id == item.id
                    && r.item.text_length.is_some()
                    && r.item.summary.ends_with("...")
            });
        let mut actions = item.actions.clone();
        // A temporary editable GPUI window is available independently of
        // RustShot and its desktop pin manager. Retain the original row.
        let text_pin = if !masked && item.ids.len() == 1 {
            self.page.rows.iter().find(|r| {
                r.item.id == item.id && super::history_context_menu::can_pin_text(&r.item)
            }).and_then(|r| host.macos_finder_epoch().map(|epoch| (r.item.clone(), epoch)))
        } else {
            None
        };
        if text_pin.is_some() {
            actions.push(ItemAction::EditableText);
        }
        offer_device_share(&mut actions, item.favorite, item.ids.len());
        let target = item
            .return_mode
            .and_then(|_| crate::macos_return::destination(&host));
        let tools_owner = actions
            .contains(&ItemAction::TextTools)
            .then(|| Owner::arm(lease))
            .flatten();
        if tools_owner.is_none() {
            actions.retain(|action| *action != ItemAction::TextTools);
        }
        let capture_epoch = crate::macos_capture_feature::epoch();
        let owner = self.window;
        cx.spawn(async move |this, cx| {
            let mut prepared = None;
            let mut save_image = None;
            if let Some(source) = item.file_preview.clone() {
                let action = source.action();
                prepared = source
                    .prepare(
                        host.clone(),
                        item.id.clone(),
                        false,
                        lease,
                        request.clone(),
                        cx,
                    )
                    .await
                    .ok();
                if prepared.is_none() {
                    actions.retain(|entry| *entry != action);
                } else if !masked {
                    let single = item.file_preview.as_ref()
                        .and_then(Candidate::history_image_path).map(str::to_owned);
                    let group = prepared.as_ref().and_then(|p| p.group_paths()).map(<[_]>::to_vec);
                    if single.is_some() || group.is_some() {
                        let (worker, id, ticket) = (host.clone(), item.id.clone(), request.clone());
                        save_image = cx
                            .background_executor()
                            .spawn(async move {
                                match (single, group) {
                                    (Some(path), None) => worker.macos_history_image_offer(
                                        &id, &path, lease, &ticket,
                                    ),
                                    (None, Some(paths)) => worker.macos_history_image_group_offer(
                                        &id, &paths, lease, &ticket,
                                    ),
                                    _ => None,
                                }
                            })
                            .await;
                        if save_image.is_some() {
                            actions.push(ItemAction::SaveImageToHistory);
                        }
                    }
                }
            } else if truncated {
                let worker = host.clone();
                let ticket = request.clone();
                let id = item.id.clone();
                if cx
                    .background_executor()
                    .spawn(async move { worker.macos_can_split_lines(&id, &ticket) })
                    .await
                {
                    actions.push(ItemAction::SplitLines);
                }
            }
            let link = if check_link && host.native_context_menu_is_current(lease) {
                macos_menu_url::prepare(&host, &item.id, false, masked, &request, cx).await
            } else {
                None
            };
            if link.is_some() {
                actions.push(ItemAction::OpenUrl);
            }
            // Keep the selection identity independent of tool visibility. Apply
            // the switch before placing commands in either menu level.
            if !crate::macos_capture_feature::current(capture_epoch) {
                actions.retain(|action| !needs_capture(*action));
            }
            let mut submenu = Vec::new();
            if !host.native_context_menu_is_current(lease)
                || !host.is_native_clipboard_action_current(&request)
                || !this
                    .update(cx, |this, cx| {
                        if this.macos_selection(cx).as_ref() != Some(&item)
                            || macos_menu_url::masked(cx) != masked
                        {
                            return false;
                        }
                        if item.summary.images == item.ids.len() {
                            submenu = image_menu_layout(&mut actions, &this.configuration);
                        }
                        true
                    })
                    .unwrap_or(false)
            {
                host.release_native_context_menu(lease);
                return;
            }
            // File checks can outlive a return offer. Never substitute a new
            // application while preparing the menu for this right click.
            let target = target
                .filter(|shown| crate::macos_return::destination(&host).as_ref() == Some(shown));
            add_return_actions(&mut actions, target.as_ref().and(item.return_mode));
            // Only the inline, unmasked menu can show live pairing aliases.
            // Use the native detailed chooser when no safe snapshot is available.
            let recipients = (anchor.is_some() && !masked && actions.contains(&ItemAction::SendToDevice))
                .then(|| host.macos_history_recipients(&request, lease, &item.ids))
                .flatten();
            let (tx, rx) = tokio::sync::oneshot::channel();
            let summary = displayed_summary(item.summary, masked);
            let target_name = target.as_ref().map(|target| target.name.as_str());
            let site = link.as_ref().map(|url| url.site());
            let menu = if let Some(anchor) = anchor {
                let peers = recipients.as_ref().into_iter().flat_map(|r| r.rows())
                    .enumerate()
                    .map(|(index, (name, online, icon))| crate::menu::HistoryMenuPeer {
                        id: index.to_string(),
                        name: name.to_owned(),
                        icon: icon.to_owned(),
                        online,
                        paired: true,
                    }).collect();
                let shown = this.update(cx, |this, cx| {
                    let handle = crate::menu::ContextMenuPopup::show_mac_history(
                        &host, lease, anchor, &actions, &submenu, target_name, site, summary, peers,
                        this.tokens.clone(), this.dark, tx, cx,
                    )?;
                    this.inline_menu = Some(handle.clone());
                    this.menu_lease = Some((lease, item.ids.clone()));
                    cx.notify();
                    Some(handle)
                }).ok().flatten();
                if shown.is_none() {
                    host.release_native_context_menu(lease);
                    return;
                }
                shown
            } else {
                // Keep the native fallback when there is no usable in-window anchor.
                macos_pin::history_item_menu(
                    &actions, &submenu, target_name, site, summary,
                    move |action| {
                        let _ = tx.send((action, std::time::Instant::now(), None));
                    },
                );
                None
            };
            let inline = menu.is_some();
            let answer = if let Some(handle) = menu {
                crate::menu::ContextMenuPopup::wait_for_selection(handle, lease, rx, cx, |cx| {
                    host.native_context_menu_is_current(lease)
                        && host.is_native_clipboard_action_current(&request)
                        && this.update(cx, |view, app| {
                            view.menu_lease.as_ref().is_some_and(|(active, _)| *active == lease)
                                && macos_menu_url::masked(app) == masked
                        }).unwrap_or(false)
                }).await
            } else {
                rx.await.ok()
            };
            let (choice, clicked, recipient_index) =
                answer.unwrap_or_else(|| (None, std::time::Instant::now(), None));
            if inline {
                // Prepared file, link and return offers revalidate the host lease below.
                let current = this.update(cx, |this, cx| {
                    if this.menu_lease.as_ref().map(|(id, _)| *id) != Some(lease) { return false; }
                    this.menu_lease = None;
                    crate::menu::MacMenu::dismiss(&mut this.inline_menu, cx);
                    cx.notify();
                    this.macos_selection(cx).as_ref() == Some(&item)
                        && macos_menu_url::masked(cx) == masked
                }).unwrap_or(false);
                if !current || choice.is_none() || !host.native_context_menu_is_current(lease)
                    || !host.is_native_clipboard_action_current(&request)
                {
                    host.release_native_context_menu(lease);
                    return;
                }
            }
            if choice == Some(ItemAction::SaveImageToHistory) {
                let current = |cx: &mut gpui::AsyncApp| {
                    this.update(cx, |view, cx| {
                        !macos_menu_url::masked(cx)
                            && view.macos_selection(cx).as_ref() == Some(&item)
                    })
                    .unwrap_or(false)
                };
                let result = if let Some(offer) = save_image {
                    save_history_image(&host, owner, offer, clicked, cx, current).await
                } else {
                    Ok(false)
                };
                if host.release_native_context_menu(lease)
                    && host.is_native_clipboard_action_current(&request)
                {
                    let _ = this.update(cx, |view, cx| match result {
                        Ok(true) => view.show_notice(
                            tr("已将图片副本保存到历史。", "Image copy saved to History.").into(),
                            cx,
                        ),
                        Err(error) if view.macos_selection(cx).as_ref() == Some(&item) => {
                            view.show_notice(error, cx)
                        }
                        _ => {}
                    });
                }
                return;
            }
            let open_url = if choice == Some(ItemAction::OpenUrl) {
                Some(macos_menu_url::claim(&host, link, masked, clicked, cx).await)
            } else {
                None
            };
            let share_notice = if choice == Some(ItemAction::SendToDevice) && masked {
                Some(tr(
                    "隐私遮罩开启时无法发送历史。",
                    "History sharing is unavailable while sensitive content is masked.",
                ).to_owned())
            } else if choice == Some(ItemAction::SendToDevice) {
                let receiver = match (&recipients, recipient_index) {
                    (Some(snapshot), Some(index)) => share::Receiver::Menu(snapshot, index),
                    (None, None) => share::Receiver::Prompt,
                    _ => {
                        host.release_native_context_menu(lease);
                        return;
                    }
                };
                match share::run(&host, owner, lease, &request, &item.ids, receiver, cx, |cx| {
                    this.update(cx, |view, cx| {
                        !macos_menu_url::masked(cx) && view.macos_selection(cx).as_ref() == Some(&item)
                    })
                    .unwrap_or(false)
                })
                .await
                {
                    Ok(true) => Some(ActionNotice::LanQueue(item.ids.len()).text()),
                    Ok(false) => None,
                    Err(error) => Some(error),
                }
            } else {
                None
            };
            let export_error = if choice == Some(ItemAction::ExportFavorites) {
                crate::management::export_favorites(
                    &host,
                    owner,
                    lease,
                    &request,
                    &item.ids,
                    false,
                    cx,
                    |cx| {
                        this.update(cx, |view, cx| {
                            view.macos_selection(cx).as_ref() == Some(&item)
                        })
                        .unwrap_or(false)
                    },
                )
                .await
                .err()
            } else {
                None
            };
            let tools = if choice == Some(ItemAction::TextTools) {
                Some(
                    Owner::run(
                        tools_owner,
                        &host,
                        &item.ids,
                        false,
                        target.as_ref(),
                        &request,
                        cx,
                        |cx| {
                            this.update(cx, |view, cx| {
                                view.macos_selection(cx).as_ref() == Some(&item)
                            })
                            .unwrap_or(false)
                        },
                    )
                    .await,
                )
            } else {
                None
            };
            let preview = if let Some(source) = prepared.filter(|_| {
                item.file_preview
                    .as_ref()
                    .is_some_and(|p| choice == Some(p.action()))
            }) {
                source
                    .choose(cx, |cx| {
                        this.update(cx, |this, cx| {
                            this.macos_selection(cx).as_ref() == Some(&item)
                        })
                        .unwrap_or(false)
                    })
                    .await
            } else {
                None
            };
            if !host.release_native_context_menu(lease)
                || !host.is_native_clipboard_action_current(&request)
            {
                return;
            }
            if choice == Some(ItemAction::EditableText) {
                let Some((row, epoch)) = text_pin else { return };
                let worker = host.clone();
                let ticket = request.clone();
                let ready = cx.background_executor().spawn(async move {
                    cliphost_core::host::MacListItem::History(row).prepare_text_pin(
                        worker, epoch, ticket, clicked, super::TextPin::load,
                    )
                }).await;
                let _ = this.update(cx, |view, cx| {
                    if view.exit_pending || macos_menu_url::masked(cx)
                        || view.macos_selection(cx).as_ref() != Some(&item)
                        || !host.is_native_clipboard_action_current(&request)
                    {
                        return;
                    }
                    let result = ready.and_then(|claim| claim()).and_then(|body| {
                        super::TextPin::open(host, view.tokens.clone(), view.dark, body, cx)
                    });
                    if let Err(error) = result {
                        view.show_notice(error, cx);
                    }
                });
                return;
            }
            if (matches!(item.return_mode, Some(Mode::Mixed { .. }))
                && matches!(choice, Some(ItemAction::CopyPlain | ItemAction::PastePlainTo)))
                || (choice == Some(ItemAction::CopyPlain) && large_text_subset(item.summary))
            {
                let destination = if choice == Some(ItemAction::PastePlainTo) {
                    let Some(target) = target else { return };
                    Some(target)
                } else {
                    None
                };
                let _ = owner.update(cx, |_, window, cx| {
                    let _ = this.update(cx, |view, cx| {
                        if view.macos_selection(cx).as_ref() == Some(&item) {
                            view.mac_history_text_output(destination, window, cx);
                        }
                    });
                });
                return;
            }
            let _ = this.update(cx, |this, cx| {
                if this.macos_selection(cx).as_ref() != Some(&item) {
                    return;
                }
                let Some(action) = choice else {
                    return;
                };
                if needs_capture(action) && !crate::macos_capture_feature::current(capture_epoch) {
                    return;
                }
                match action {
                    // Completed above while the original menu lease was still held.
                    ItemAction::SaveImageToHistory | ItemAction::EditableText => {}
                    ItemAction::OpenUrl => {
                        if let Err(error) = macos_menu_url::open(&host, open_url, cx) {
                            this.show_notice(error, cx);
                        }
                    }
                    ItemAction::PasteTo
                    | ItemAction::PastePlainTo
                    | ItemAction::PasteReversedTo => {
                        let (Some(target), Some(mode)) = (target, item.return_mode) else {
                            return;
                        };
                        let Some(selection) = paste_selection(item.ids, mode, action) else {
                            return;
                        };
                        if let Err(error) =
                            selection.paste(host, target, action == ItemAction::PastePlainTo, cx)
                        {
                            this.error = Some(error);
                            cx.notify();
                        }
                    }
                    ItemAction::TextTools => match tools {
                        Some(Ok(Outcome::Manage)) => {
                            this.open_settings_route("/main/settings/textActions", cx)
                        }
                        Some(Ok(Outcome::Copied)) => {
                            this.show_notice(ActionNotice::MacCopy.text(), cx)
                        }
                        Some(Ok(Outcome::Paste(plan))) => {
                            let (Some(target), Some(mode)) = (target, item.return_mode) else {
                                return;
                            };
                            let selection = Selection {
                                ids: item.ids,
                                favorite: false,
                                mode,
                            };
                            if let Err(error) = selection.paste_result(host, target, plan, cx) {
                                this.show_notice(error, cx);
                            }
                        }
                        Some(Err(error)) => this.show_notice(error, cx),
                        _ => {}
                    },
                    ItemAction::PreviewFiles
                    | ItemAction::PreviewVideo
                    | ItemAction::PreviewText
                    | ItemAction::PreviewImage => {
                        if let Some(Err(error)) =
                            preview.map(|source| source.and_then(|v| v.open(capture_epoch)))
                        {
                            this.show_notice(error, cx);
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
                    ItemAction::PasteQueue => {
                        if unsafe { eaclip_macos_queue_available() } {
                            this.open_fifo(item.ids, cx);
                        } else {
                            this.show_notice(
                                tr(
                                    "连续粘贴需要菜单栏图标。",
                                    "The menu bar item is required for the paste queue.",
                                )
                                .into(),
                                cx,
                            );
                        }
                    }
                    ItemAction::CopyGif => {
                        this.run_host(false, Some(ActionNotice::MacCopy), cx, move |host| {
                            host.copy_macos_gif_native(&item.id, item.favorite, &request)
                        });
                    }
                    ItemAction::Recognize => {
                        if this.image_ocr_pending.is_some() {
                            return;
                        }
                        this.action_reply_sequence = this.action_reply_sequence.wrapping_add(1);
                        this.recognize_image(item.id, item.favorite, request, cx)
                    }
                    ItemAction::Edit => this.run_menu_action("edit", item.ids, cx),
                    ItemAction::Favorite => this.favorite_save_invoked(item.id, None, None, cx),
                    ItemAction::FavoriteTo => this.open_favorite_save(item.ids, cx),
                    ItemAction::SendToDevice => {
                        if let Some(notice) = share_notice {
                            this.show_notice(notice, cx);
                        }
                    }
                    ItemAction::ExportFavorites => {
                        if let Some(error) = export_error {
                            this.show_notice(error, cx);
                        }
                    }
                    ItemAction::SplitLines => this.macos_split_lines(item.id, request, cx),
                    ItemAction::SplitFiles => this.run_menu_action("split-files", item.ids, cx),
                    ItemAction::Reveal | ItemAction::RevealFolder => {
                        let Some(id) = item.ids.into_iter().next() else {
                            return;
                        };
                        let target = if action == ItemAction::Reveal {
                            "file"
                        } else {
                            "folder"
                        };
                        match host.capture_macos_menu_reveal(request) {
                            Ok(ticket) => this.run_host(false, None, cx, move |host| {
                                host.reveal_item_native(&json!({"id":id,"target":target}), &ticket)
                            }),
                            Err(error) => this.show_notice(error, cx),
                        }
                    }
                    ItemAction::ImageMenuSettings => {
                        this.open_settings_route(crate::settings::IMAGE_MENU_ROUTE, cx)
                    }
                    ItemAction::Pin
                    | ItemAction::PinImages
                    | ItemAction::Annotate
                    | ItemAction::Compose
                    | ItemAction::Measure
                    | ItemAction::Barcode
                    | ItemAction::Table
                    | ItemAction::ExportPdf
                    | ItemAction::ExportBatch
                    | ItemAction::SplitImage
                    | ItemAction::Adjust
                    | ItemAction::Inspect
                    | ItemAction::Compare => this.macos_open_selected_at(action, capture_epoch, cx),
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
        self.macos_open_selected(
            if pin {
                ItemAction::Pin
            } else {
                ItemAction::Annotate
            },
            cx,
        );
    }

    pub fn macos_compose_selected(&mut self, cx: &mut Context<Self>) {
        self.macos_open_selected(ItemAction::Compose, cx);
    }

    pub fn macos_open_selected(&mut self, action: ItemAction, cx: &mut Context<Self>) {
        self.macos_open_selected_at(action, crate::macos_capture_feature::epoch(), cx);
    }

    pub(super) fn macos_open_selected_at(
        &mut self,
        action: ItemAction,
        capture_epoch: u64,
        cx: &mut Context<Self>,
    ) {
        self.macos_open_image_action(action, capture_epoch, None, cx);
    }

    pub(super) fn macos_sidebar_image(
        &mut self,
        source: SidebarImage,
        action: ItemAction,
        capture_epoch: u64,
        ticket: NativeClipboardActionRequest,
        cx: &mut Context<Self>,
    ) {
        if !self.model.host().is_some_and(|host| host.is_native_clipboard_action_current(&ticket))
            || self.macos_image_selection(Some(&source), cx).is_none()
        {
            return;
        }
        if action == ItemAction::Recognize {
            self.recognize_image_from(source.id.clone(), true, ticket, Some(source), cx);
        } else {
            self.macos_open_image_action(action, capture_epoch, Some((source, ticket)), cx);
        }
    }

    fn macos_open_image_action(
        &mut self,
        action: ItemAction,
        capture_epoch: u64,
        bound: Option<(SidebarImage, NativeClipboardActionRequest)>,
        cx: &mut Context<Self>,
    ) {
        let permitted = move || {
            action == ItemAction::Inspect
                || (needs_capture(action) && crate::macos_capture_feature::current(capture_epoch))
        };
        if !permitted() {
            return;
        }
        let pin = matches!(action, ItemAction::Pin | ItemAction::PinImages);
        let compose = action == ItemAction::Compose;
        let pdf = action == ItemAction::ExportPdf;
        let (sidebar, original) = bound.unzip();
        let Some(item) = self.macos_image_selection(sidebar.as_ref(), cx).filter(|item| {
            item.actions.contains(&action) || (pin && item.actions.contains(&ItemAction::PinImages))
        }) else {
            self.show_notice(
                if pdf {
                    tr(
                        "请选择 1 至 128 张静态图片。",
                        "Select 1 to 128 still images.",
                    )
                } else if compose {
                    tr(
                        "请在历史中选中至少两张静态图片。",
                        "Select at least two still images in history.",
                    )
                } else if pin {
                    tr(
                        "请先选择一条文字或一组图片。",
                        "Select a text item or one or more images.",
                    )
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
        let request = match original.map_or_else(|| host.capture_native_clipboard_action(None), Ok) {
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
        let ids = item.ids.clone();
        let favorite = item.favorite;
        let batch = pin && ids.len() > 1;
        let image = item.summary.images == item.ids.len();
        let source = sidebar.clone();
        let owner = self.window;
        cx.spawn(async move |this, cx| {
            let data = cx
                .background_executor()
                .spawn(async move {
                    let check = || {
                        permitted().then_some(()).ok_or_else(|| {
                            tr("图片工具已关闭。", "Image tools were disabled.").to_owned()
                        })
                    };
                    check()?;
                    if let Some(source) = &source {
                        source.verify_revision(&worker)?;
                    }
                    if compose && !(2..=4096).contains(&ids.len()) {
                        return Err(tr(
                            "请选择 2 至 4096 张静态图片。",
                            "Select 2 to 4096 still images.",
                        )
                        .to_owned());
                    }
                    if pin && (ids.is_empty() || ids.len() > 24) {
                        return Err(
                            tr("一次最多贴出 24 张图片。", "Select up to 24 images.").to_owned()
                        );
                    }
                    if matches!(action, ItemAction::Barcode | ItemAction::Table) {
                        let [id] = ids.as_slice() else {
                            return Err(tr("请先选择一张图片。", "Select one image.").to_owned());
                        };
                        let original = worker.macos_rustshot_item(id, favorite, true, &ticket)?;
                        check()?;
                        let reply = if action == ItemAction::Table {
                            ImageReply::Table(rustshot::macos_table_preview::recognize(&original)?)
                        } else {
                            ImageReply::Barcodes(
                                rustshot::macos_image_inspect::read_barcodes(&original)
                                    .map_err(barcode_error)?,
                            )
                        };
                        // Vision can take longer than a list revision. Verify both
                        // the original bytes and the owner before showing results.
                        check()?;
                        if let Some(source) = &source {
                            source.verify_image(&worker, &ticket, &original)?;
                        } else if worker.macos_rustshot_item(id, favorite, true, &ticket)? != original {
                            return Err(tr(
                                "原图已更改，请重新选择。",
                                "The image changed. Select it again.",
                            )
                            .to_owned());
                        }
                        return Ok(reply);
                    }
                    let mut remaining = 64usize * 1024 * 1024;
                    let mut parts = Vec::with_capacity(ids.len());
                    for id in ids {
                        check()?;
                        let bytes = worker.macos_rustshot_item(&id, favorite, image, &ticket)?;
                        if let Some(source) = &source {
                            check()?;
                            source.verify_image(&worker, &ticket, &bytes)?;
                        }
                        remaining = remaining.checked_sub(bytes.len()).ok_or_else(|| {
                            tr(
                                "所选图片总大小不能超过 64 MiB。",
                                "Selected images exceed 64 MiB.",
                            )
                            .to_owned()
                        })?;
                        parts.push(bytes);
                    }
                    Ok(ImageReply::Content(parts))
                })
                .await;
            if sidebar.is_some() && !owner.update(cx, |_, window, _| window.is_window_active()).unwrap_or(false) {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                if !permitted()
                    || this.action_reply_sequence != sequence
                    || this.macos_image_selection(sidebar.as_ref(), cx).as_ref() != Some(&item)
                    || !host.is_native_clipboard_action_current(&request)
                {
                    return;
                }
                let result = data.and_then(|reply| {
                    let parts = match reply {
                        ImageReply::Table(rows) => {
                            return rows.open();
                        }
                        ImageReply::Barcodes(text) => {
                            return crate::macos_file_preview::show_read_only_text(
                                tr("条码识别结果", "Barcode Results"),
                                text,
                            );
                        }
                        ImageReply::Content(parts) => parts,
                    };
                    if action == ItemAction::Measure {
                        return rustshot::macos_image_inspect::pick_color(&parts[0])
                            .map_err(|error| error.to_string());
                    }
                    if matches!(action, ItemAction::ExportBatch | ItemAction::SplitImage) {
                        return rustshot::macos_image_batch::open(&parts);
                    }
                    if matches!(action, ItemAction::Inspect | ItemAction::Compare) {
                        let read_only = !crate::macos_capture_feature::current(capture_epoch);
                        return rustshot::macos_image_inspect::preview(&parts, read_only)
                            .map_err(|error| error.to_string());
                    }
                    if action == ItemAction::Adjust {
                        return rustshot::macos_image_tools::adjust_image(&parts[0])
                            .map_err(|error| error.to_string());
                    }
                    if pdf {
                        return rustshot::macos_image_tools::images_to_pdf(&parts)
                            .map_err(|error| error.to_string());
                    }
                    if compose {
                        return rustshot::macos_image_tools::open_images(&parts)
                            .map_err(|error| error.to_string());
                    }
                    if batch {
                        return macos_pin::pin_images(&parts).map_err(|error| error.to_string());
                    }
                    let bytes = &parts[0];
                    if !pin {
                        macos_editor::edit(bytes, None).map_err(|error| error.to_string())
                    } else if image {
                        macos_pin::pin_image(bytes).map_err(|error| error.to_string())
                    } else {
                        let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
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
    fn macos_url_history_needs_an_explicit_offer_and_survives_clipboard_only_mode() {
        let mut actions = menu_actions(&[("TextClipItem", false)], false);
        assert!(!actions.contains(&ItemAction::OpenUrl));
        actions.push(ItemAction::OpenUrl);
        actions.retain(|action| !needs_capture(*action));
        add_return_actions(&mut actions, Some(Mode::WithPlainText));
        assert!(actions.starts_with(&[ItemAction::Copy, ItemAction::CopyPlain]));
        assert_eq!(
            actions
                .iter()
                .filter(|a| **a == ItemAction::OpenUrl)
                .count(),
            1
        );
        assert!(actions.contains(&ItemAction::PastePlainTo));
    }

    #[test]
    fn macos_capture_feature_history_keeps_view_ocr_and_clipboard_actions() {
        use ItemAction::*;
        for count in [1, 2] {
            let mut actions = menu_actions(&vec![("ImageClipItem", false); count], false);
            assert!(actions.iter().any(|action| needs_capture(*action)));
            actions.retain(|action| !needs_capture(*action));
            let secondary = image_menu_layout(&mut actions, &serde_json::json!({}));
            for action in [
                Pin,
                PinImages,
                Annotate,
                Measure,
                Adjust,
                Compare,
                Compose,
                SplitImage,
                ExportPdf,
                ExportBatch,
                Barcode,
                Table,
            ] {
                assert!(!actions.contains(&action) && !secondary.contains(&action));
            }
            for action in [Recognize, CopyGif, Inspect] {
                assert_eq!(actions.contains(&action), count == 1);
            }
            assert!(actions.contains(&Copy) && actions.contains(&ImageMenuSettings));
        }
        assert!(!needs_capture(PreviewImage) && !needs_capture(PreviewVideo));
        assert!(!needs_capture(SaveImageToHistory));
        assert!(!needs_capture(EditableText));
        assert!(!needs_capture(Unpin) && !needs_capture(MoveToTop));
    }

    #[test]
    fn macos_file_preview_maps_each_supported_format_to_its_own_action() {
        for (name, expected) in [
            ("one.mov", ItemAction::PreviewVideo),
            ("two.png", ItemAction::PreviewImage),
            ("three.txt", ItemAction::PreviewText),
        ] {
            let paths = [format!("/Users/example/Desktop/{name}")];
            let candidate = Candidate::new("FileClipItem", 1, &paths).unwrap();
            assert_eq!(candidate.action(), expected);
            assert!(Candidate::new("FileClipItem", 2, &paths).is_none());
        }
        let paths = ["/work/one.txt".into(), "/work/two.png".into()];
        let group = Candidate::new("FileClipItem", 2, &paths).unwrap();
        assert_eq!(group.action(), ItemAction::PreviewFiles);
    }

    #[test]
    fn macos_history_menu_summary_counts_each_record_and_hides_masked_types() {
        let image = ("ImageClipItem", false);
        let file = ("FileClipItem", false);
        let text = ("TextClipItem", true);
        for count in [1, 2, 50, 51, 100, 129] {
            let rows = vec![image; count];
            let summary = menu_summary(&rows);
            assert_eq!(summary.count, count);
            assert_eq!(summary.images, count);
            let generic = HistoryMenuSummary {
                count,
                ..Default::default()
            };
            assert_eq!(displayed_summary(summary, true), generic);
            assert_eq!(
                displayed_summary(summary, false),
                if count == 1 { generic } else { summary }
            );
        }
        let mut mixed = [
            file,
            text,
            ("Link", true),
            ("HtmlClipItem", false),
            ("QQRichTextItem", false),
            image,
            ("QuickerAction", false),
        ];
        let summary = menu_summary(&mixed);
        assert_eq!(
            summary,
            HistoryMenuSummary {
                count: 7,
                images: 1,
                texts: 4,
                files: 1
            }
        );
        mixed.reverse();
        assert_eq!(menu_summary(&mixed), summary);
        // The heading never authorizes copying unknown types.
        assert!(!menu_actions(&mixed, false).contains(&ItemAction::Copy));
        let mut rows = vec![text; 49];
        rows.push(file);
        assert!(menu_actions(&rows, false).contains(&ItemAction::CopyPlain));
        rows.push(file);
        assert_eq!(menu_summary(&rows).texts, 49);
        assert!(!menu_actions(&rows, false).contains(&ItemAction::CopyPlain));
    }

    #[test]
    fn history_menu_actions_follow_the_entire_selection() {
        use ItemAction::*;
        let text = ("HtmlClipItem", false);
        let image = ("ImageClipItem", true);
        let files = ("FileClipItem", false);
        assert_eq!(
            menu_actions(&[text], false),
            [
                Copy,
                CopyPlain,
                TextTools,
                PasteQueue,
                Pin,
                Edit,
                Favorite,
                FavoriteTo,
                ExportFavorites,
                MoveToTop,
                Delete
            ]
        );
        assert_eq!(
            menu_actions(&[image], false),
            [
                Copy,
                PasteQueue,
                CopyGif,
                Pin,
                Annotate,
                Recognize,
                Adjust,
                Inspect,
                Measure,
                Barcode,
                Table,
                SplitImage,
                ExportPdf,
                Reveal,
                RevealFolder,
                Edit,
                Favorite,
                FavoriteTo,
                ExportFavorites,
                Unpin,
                Delete
            ]
        );
        assert_eq!(
            menu_actions(&[text, ("TextClipItem", true)], false),
            [
                Copy,
                CopyPlain,
                TextTools,
                CopyReversed,
                PasteQueue,
                Favorite,
                FavoriteTo,
                ExportFavorites,
                ToggleTop,
                Delete
            ]
        );
        assert_eq!(
            menu_actions(&[files, text, image], false),
            [
                Copy,
                CopyPlain,
                CopyReversed,
                PasteQueue,
                Reveal,
                RevealFolder,
                Favorite,
                FavoriteTo,
                ToggleTop,
                Delete
            ]
        );
        assert!(!menu_actions(&[files], false).contains(&Pin));
        assert!(!menu_actions(&[image, image], false).contains(&Recognize));
        assert!(menu_actions(&[image, image], false).contains(&PinImages));
        assert!(!menu_actions(&[image, text], false).contains(&PinImages));
        assert!(!menu_actions(&[files], false).contains(&Recognize));
        assert!(menu_actions(&[], false).is_empty());
    }

    #[test]
    fn macos_history_share_requires_a_copyable_history_selection_and_explicit_approval() {
        use ItemAction::*;
        let offered = |rows: &[(&str, bool)], favorite| {
            let mut actions = menu_actions(rows, favorite);
            offer_device_share(&mut actions, favorite, rows.len());
            actions.contains(&SendToDevice)
        };
        assert!(offered(
            &[("Text", false), ("Image", true), ("File", false)],
            false
        ));
        assert!(offered(&[("Text", false); 100], false));
        assert!(!offered(&[("Text", false); 101], false));
        assert!(!offered(&[("Text", false)], true));
        assert!(!offered(&[("Text", false), ("Action", false)], false));
        assert!(!offered(&[], false));
        assert!(share::approved(Some(1), true));
        assert!(!share::approved(Some(1), false));
        for answer in [None, Some(0), Some(2)] {
            assert!(!share::approved(answer, true));
        }
    }

    #[test]
    fn macos_selection_export_history_checks_every_row_and_limit() {
        let text = ("TextClipItem", false);
        let image = ("ImageClipItem", true);
        let allowed = |rows: &[(&str, bool)]| {
            menu_actions(rows, false).contains(&ItemAction::ExportFavorites)
        };
        assert!(allowed(&[
            image,
            ("HtmlClipItem", false),
            text,
            ("LinkClipItem", true)
        ]));
        assert!(allowed(&[("QQRichTextItem", false); 50]));
        assert!(!allowed(&[text; 51]));
        assert!(!allowed(&[]));
        for kind in ["FileClipItem", "Directory", "QuickerAction", "Unknown"] {
            assert!(!allowed(&[text, (kind, true), image]));
        }
    }

    #[test]
    fn macos_history_subset_copy_menu_requires_a_complete_unmasked_page() {
        use ItemAction::*;
        let text = ("HtmlClipItem", false);
        let image = ("ImageClipItem", false);
        let file = ("FileClipItem", true);
        let mut rows = vec![text; 49];
        rows.extend([image, file]);
        let (summary, actions) = history_menu_actions(&rows, true, false);
        assert_eq!((summary.texts, summary.images, summary.files), (49, 1, 1));
        assert!(large_text_subset(summary));
        assert!(actions.starts_with(&[Copy, CopyPlain, CopyReversed]));
        assert!(!actions.iter().any(|action| matches!(action,
            PasteTo | PastePlainTo | PasteReversedTo | PasteQueue | TextTools
        )));
        for (has_page, masked) in [(false, false), (true, true)] {
            let (_, hidden) = history_menu_actions(&rows, has_page, masked);
            assert!(!hidden.contains(&CopyPlain));
            assert!(hidden.contains(&Copy) && hidden.contains(&CopyReversed));
        }
        rows[50] = ("ActionClipItem", false);
        assert!(!history_menu_actions(&rows, true, false).1.contains(&CopyPlain));
        rows.fill(image);
        assert!(!history_menu_actions(&rows, true, false).1.contains(&CopyPlain));
        rows.fill(text);
        let (all, actions) = history_menu_actions(&rows, true, true);
        assert!(!large_text_subset(all));
        assert_eq!(actions.iter().filter(|action| **action == CopyPlain).count(), 1);
    }

    #[test]
    fn macos_multi_select_large_copy_requires_plain_text_in_every_row() {
        let mut rows = vec![("TextClipItem", false); 51];
        for kind in ["TextClipItem", "HtmlClipItem", "QQRichTextItem", "LinkClipItem"] {
            rows[50] = (kind, true);
            assert!(menu_actions(&rows, false).contains(&ItemAction::CopyPlain));
        }
        for kind in ["FileClipItem", "ImageClipItem", "ActionClipItem", "Unknown"] {
            rows[50] = (kind, false);
            assert!(!menu_actions(&rows, false).contains(&ItemAction::CopyPlain));
        }
    }

    #[test]
    fn macos_history_text_menu_allows_mixed_plain_copy_and_only_explicit_return() {
        use ItemAction::*;
        let text = ("TextClipItem", false);
        let file = ("FileClipItem", false);
        let image = ("ImageClipItem", false);
        for rows in [vec![text, image], vec![file, text], vec![file, image, text]] {
            let mut actions = menu_actions(&rows, false);
            assert!(actions.contains(&CopyPlain));
            assert!(!actions.contains(&TextTools));
            assert!(!actions.contains(&PastePlainTo));
            let mode = Mode::Mixed { original: true };
            add_return_actions(&mut actions, Some(mode));
            for action in [PasteTo, PastePlainTo, PasteReversedTo] {
                assert_eq!(actions.iter().filter(|a| **a == action).count(), 1);
            }
            // The ordinary return route must never accept this projection.
            assert!(paste_selection(vec!["a".into(), "b".into()], mode, PastePlainTo).is_none());
        }
        let mut actions = menu_actions(&[file, text], false);
        add_return_actions(&mut actions, Some(Mode::Mixed { original: false }));
        assert!(actions.contains(&PastePlainTo));
        assert!(!actions.contains(&PasteTo) && !actions.contains(&PasteReversedTo));
        for rows in [
            vec![file, image],
            vec![file, file],
            vec![text, ("QuickerAction", false)],
        ] {
            assert!(!menu_actions(&rows, false).contains(&CopyPlain));
        }
        let mut rows = vec![text; 49];
        rows.push(file);
        assert!(menu_actions(&rows, false).contains(&CopyPlain));
        rows.push(text);
        assert!(!menu_actions(&rows, false).contains(&CopyPlain));
        assert!(menu_actions(&[text; 51], false).contains(&CopyPlain));
    }

    #[test]
    fn macos_return_menu_only_exposes_available_history_modes() {
        use ItemAction::*;
        for (mode, expected) in [
            (None, vec![Copy]),
            (Some(Mode::Original), vec![Copy, PasteTo]),
            (Some(Mode::WithPlainText), vec![Copy, PasteTo, PastePlainTo]),
        ] {
            let mut actions = vec![Copy];
            add_return_actions(&mut actions, mode);
            assert_eq!(actions, expected);
        }
    }

    #[test]
    fn macos_return_reverse_requires_multiple_rows_and_a_live_target() {
        use ItemAction::*;
        let text = ("TextClipItem", false);
        let image = ("ImageClipItem", false);
        for (rows, mode, allowed) in [
            (vec![text], Some(Mode::WithPlainText), false),
            (vec![text, image], None, false),
            (vec![text, image], Some(Mode::Original), true),
            (vec![text; 50], Some(Mode::WithPlainText), true),
        ] {
            let mut actions = menu_actions(&rows, false);
            add_return_actions(&mut actions, mode);
            assert_eq!(actions.contains(&PasteReversedTo), allowed);
        }
        let original = vec!["b".into(), "c".into(), "a".into()];
        let paste = |action| paste_selection(original.clone(), Mode::Original, action);
        let reversed = paste(PasteReversedTo).unwrap();
        assert_eq!(reversed.ids, ["a", "c", "b"]);
        assert!(!reversed.favorite);
        assert_eq!(paste(PasteTo).unwrap().ids, original);
        assert!(paste(PastePlainTo).is_none());
        assert!(paste(CopyReversed).is_none());
        for count in [0, 1, 51] {
            let ids = (0..count).map(|i| i.to_string()).collect();
            assert!(paste_selection(ids, Mode::WithPlainText, PasteReversedTo).is_none());
        }
    }

    #[test]
    fn macos_text_tools_history_requires_one_to_fifty_text_rows() {
        use ItemAction::TextTools;
        for kind in [
            "TextClipItem",
            "HtmlClipItem",
            "QQRichTextItem",
            "LinkClipItem",
        ] {
            let text = (kind, false);
            assert!(menu_actions(&[text], false).contains(&TextTools));
            assert!(menu_actions(&[text; 50], false).contains(&TextTools));
            assert!(!menu_actions(&[text; 51], false).contains(&TextTools));
            for other in ["FileClipItem", "ImageClipItem", "QuickerAction"] {
                assert!(!menu_actions(&[text, (other, false)], false).contains(&TextTools));
            }
        }
    }

    #[test]
    fn macos_queue_menu_supports_history_only_and_caps_explicit_selections() {
        use ItemAction::PasteQueue;
        let text = ("TextClipItem", false);
        assert!(menu_actions(&[text], false).contains(&PasteQueue));
        assert!(menu_actions(&[text; 50], false).contains(&PasteQueue));
        assert!(!menu_actions(&[text; 51], false).contains(&PasteQueue));
        assert!(!menu_actions(&[text], true).contains(&PasteQueue));
        assert!(!menu_actions(&[text, ("QuickerAction", false)], false).contains(&PasteQueue));
    }

    #[test]
    fn macos_image_tools_route_exact_counts_and_reject_mixed_records() {
        use ItemAction::*;
        let image = ("ImageClipItem", false);
        for n in [1, 2, 3, 24, 25, 128, 129] {
            let actions = menu_actions(&vec![image; n], false);
            for tool in [Inspect, Measure, Barcode, Table, Adjust, SplitImage] {
                assert_eq!(actions.contains(&tool), n == 1);
            }
            assert_eq!(actions.contains(&Compare), n == 2);
            assert_eq!(actions.contains(&ExportBatch), (2..=128).contains(&n));
        }
        for other in ["Text", "FileClipItem", "HtmlClipItem"] {
            let actions = menu_actions(&[image, (other, false)], false);
            for tool in [
                Inspect,
                Measure,
                Barcode,
                Table,
                Adjust,
                SplitImage,
                Compare,
                ExportBatch,
            ] {
                assert!(!actions.contains(&tool));
            }
        }
    }

    #[test]
    fn pdf_requires_one_to_128_managed_images() {
        use ItemAction::ExportPdf;
        let image = ("ImageClipItem", false);
        assert!(menu_actions(&[image], false).contains(&ExportPdf));
        assert!(menu_actions(&[image; 128], false).contains(&ExportPdf));
        assert!(!menu_actions(&[image; 129], false).contains(&ExportPdf));
        assert!(!menu_actions(&[image, ("File", false)], false).contains(&ExportPdf));
    }

    #[test]
    fn macos_copy_as_gif_requires_a_single_image() {
        use ItemAction::CopyGif;
        let image = ("ImageClipItem", false);
        assert!(menu_actions(&[image], false).contains(&CopyGif));
        assert!(!menu_actions(&[image, image], false).contains(&CopyGif));
        assert!(!menu_actions(&[("FileClipItem", false)], false).contains(&CopyGif));
        assert!(!menu_actions(&[("Text", false)], true).contains(&CopyGif));
    }

    #[test]
    fn macos_table_requires_one_image_and_honors_its_own_menu_setting() {
        use ItemAction::*;
        let image = ("Image", false);
        for name in ["Image", "ImageClipItem"] {
            assert!(menu_actions(&[(name, false)], true).contains(&Table));
        }
        for rows in [
            vec![image, image],
            vec![image, ("Text", false)],
            vec![("File", false)],
            vec![("Text", false)],
        ] {
            assert!(!menu_actions(&rows, false).contains(&Table));
        }
        for (place, available, sub) in [
            ("primary", true, false),
            ("secondary", true, true),
            ("hidden", false, false),
            ("unknown", true, true),
        ] {
            let mut actions = menu_actions(&[image], false);
            let secondary = image_menu_layout(
                &mut actions,
                &json!({"imageMenu":{"image-table":place,"raishot-ocr":"hidden"}}),
            );
            assert_eq!(actions.contains(&Table), available);
            assert_eq!(secondary.contains(&Table), sub);
            assert!(!actions.contains(&Recognize));
            assert!(actions.contains(&Barcode));
        }
    }

    #[test]
    fn macos_image_menu_has_independent_barcode_measure_and_settings_routes() {
        use ItemAction::*;
        let image = ("ImageClipItem", false);
        let mut actions = menu_actions(&[image], false);
        let secondary = image_menu_layout(
            &mut actions,
            &json!({"imageMenu": {
                "image-view":"hidden","image-measure":"secondary","image-barcode":"primary"
            }}),
        );
        assert!(!actions.contains(&Inspect));
        assert!(secondary.contains(&Measure) && !secondary.contains(&Barcode));
        assert!(actions.contains(&Barcode) && actions.contains(&Measure));
        assert_eq!(secondary.last(), Some(&ImageMenuSettings));
        let mut config = json!({"imageMenu": {}});
        for tool in cliphost_core::image_menu::TOOLS {
            config["imageMenu"][tool.key] = json!("hidden");
        }
        let mut actions = menu_actions(&[image], false);
        assert!(image_menu_layout(&mut actions, &config).is_empty());
        assert_eq!(
            actions.iter().filter(|a| **a == ImageMenuSettings).count(),
            1
        );
        assert!(!actions.contains(&Measure) && !actions.contains(&Barcode));
        assert!(actions.contains(&Copy) && actions.contains(&Edit));
    }

    #[test]
    fn macos_image_menu_places_only_enabled_tools_and_caps_multi_pin() {
        use ItemAction::*;
        let image = ("ImageClipItem", false);
        let mut actions = menu_actions(&[image], false);
        let tools = image_menu_layout(
            &mut actions,
            &json!({"imageMenu":{
                "raishot-pin":"hidden","raishot-edit":"secondary","copy-as-gif":"primary",
                "image-pdf":"Hidden","image-view":"invalid"
            }}),
        );
        assert!(!actions.contains(&Pin) && !actions.contains(&ExportPdf));
        assert!(actions.contains(&CopyGif) && !tools.contains(&CopyGif));
        assert!(tools.contains(&Annotate) && tools.contains(&Inspect));
        assert!(actions.contains(&Copy) && actions.contains(&Delete));
        let mut pair = menu_actions(&[image; 24], false);
        assert!(pair.contains(&PinImages));
        image_menu_layout(&mut pair, &json!({"imageMenu":{"raishot-pin":"hidden"}}));
        assert!(!pair.contains(&PinImages) && pair.contains(&Compose));
        let large = menu_actions(&[image; 25], false);
        assert!(
            !large.contains(&PinImages) && large.contains(&Compose) && large.contains(&ExportPdf)
        );
    }

    #[test]
    fn macos_finder_uses_the_first_selected_record_even_for_mixed_batches() {
        use ItemAction::*;
        let image = ("ImageClipItem", false);
        let files = ("FileClipItem", false);
        let text = ("TextClipItem", true);
        assert!(menu_actions(&[image, image], false).contains(&Compose));
        for rows in [
            vec![image],
            vec![image, files],
            vec![files, files],
            vec![image, text],
        ] {
            assert!(!menu_actions(&rows, false).contains(&Compose));
        }
        for action in [Reveal, RevealFolder] {
            for row in [image, files] {
                assert!(menu_actions(&[row], false).contains(&action));
                assert!(menu_actions(&[row, text], false).contains(&action));
                assert!(!menu_actions(&[text, row], false).contains(&action));
                assert!(!menu_actions(&[row], true).contains(&action));
            }
            assert!(!menu_actions(&[text], false).contains(&action));
        }
    }

    #[test]
    fn splits_match_the_supported_text_and_file_kinds() {
        use ItemAction::*;
        assert_eq!(
            split_action("TextClipItem", "一\r二", "", 0),
            Some(SplitLines)
        );
        assert_eq!(
            split_action("HtmlClipItem", "", "first\nsecond", 0),
            Some(SplitLines)
        );
        assert_eq!(split_action("LinkClipItem", "一\n二", "", 0), None);
        assert_eq!(split_action("FileClipItem", "a\nb", "", 1), None);
        assert_eq!(split_action("FileClipItem", "", "", 3), Some(SplitFiles));
    }

    #[test]
    fn favorites_offer_recognition_only_for_a_single_image() {
        use ItemAction::*;
        assert_eq!(menu_actions(&[("Text", false)], true), [Copy, Pin]);
        assert_eq!(
            menu_actions(&[("Image", false)], true),
            [
                Copy, CopyGif, Pin, Annotate, Recognize, Adjust, Inspect, Measure, Barcode, Table,
                SplitImage, ExportPdf
            ]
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
