//! A list paste belongs to the page and ordered selection accepted before
//! returning to the original app. It never resolves a new receiver or retries.
use super::macos_copy_notice::MacCopyNotice;
use super::macos_text_actions::MacTextPreview;
use super::*;
use crate::clipboard_payload::MAX_LIST_TEXT_BYTES;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MacHistoryOrder {
    OldestFirst,
    NewestFirst,
}

impl MacHistoryOrder {
    /// Above the 50-item return limit, only explicit text copies can use
    /// this route. Keep the byte and time budgets and verify every selected
    /// record, including media omitted by a text-only command.
    pub fn text_copy_count(count: usize) -> bool {
        count > 50
    }

    pub(crate) fn arrange(self, rows: Vec<ClipRecord>) -> Result<Vec<ClipRecord>, String> {
        if !(2..=50).contains(&rows.len()) {
            return Err(retired());
        }
        Ok(self.sorted(rows))
    }

    fn sorted(self, rows: Vec<ClipRecord>) -> Vec<ClipRecord> {
        let mode = match self {
            Self::OldestFirst => "ascending",
            Self::NewestFirst => "descending",
        };
        // Use the same full timestamps and batch subindices as Windows.
        // Selection::read keeps the caller's order for the revision check.
        order_clips_for_paste(rows, &[], mode)
    }
}

#[derive(Clone, Copy)]
enum HistoryText {
    Mixed,
    TimeCopy(MacHistoryOrder),
    SubsetCopy {
        texts: usize,
        order: Option<MacHistoryOrder>,
    },
}

fn retired() -> String {
    tr(
        "所选内容、窗口或剪贴板已变化，已取消粘贴。",
        "The selection, window or clipboard changed. Paste cancelled.",
    )
    .into()
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub(super) fn super_menu_copy_changed() -> String {
    tr(
        "菜单、所选内容或剪贴板已变化，请重新打开菜单。",
        "The menu, selection or clipboard changed. Reopen the menu.",
    )
    .into()
}

fn unsupported() -> String {
    tr(
        "请选择可粘贴的文字、受管图片或本机文件。",
        "Select text, managed images or local files to paste.",
    )
    .into()
}

fn options(inner: &HostInner, plain: bool) -> PasteOptions {
    let mut opts = paste_options_from_config(&inner.config);
    // The Windows input path has a 50 ms floor. On Mac the receiver must
    // already be active, so zero really means no additional wait.
    opts.delay_ms = inner.config.default_paste_delay.clamp(0, 2000);
    opts.plain_text |= plain;
    opts
}

fn distinct_ids(ids: &[String]) -> bool {
    ids.iter().all(|id| !id.trim().is_empty())
        && ids.iter().collect::<HashSet<_>>().len() == ids.len()
}

fn distinct_batch(ids: &[String]) -> bool {
    (1..=50).contains(&ids.len()) && distinct_ids(ids)
}

fn validate_batch(ids: &[String], favorite: bool) -> Result<(), String> {
    if !distinct_batch(ids) || (favorite && ids.len() != 1) {
        Err(tr(
            "请选择 1 到 50 条历史记录或一条收藏。",
            "Select 1–50 history entries or one favorite.",
        )
        .into())
    } else {
        Ok(())
    }
}

fn validate_item(item: &ClipRecord, plain: bool) -> Result<(), String> {
    crate::clipboard_payload::require_output_projection(item).map_err(|_| unsupported())?;
    let supported = match item.kind {
        ClipKind::FileClipItem => !plain && !item.file_paths.is_empty(),
        ClipKind::ImageClipItem => {
            !plain && item.image_path.as_deref().is_some_and(|p| !p.is_empty())
        }
        kind if kind.is_text_like() => {
            let text = item.body_text.as_deref().unwrap_or_default();
            !text.contains('\0')
                && (!text.is_empty()
                    || matches!(kind, ClipKind::HtmlClipItem | ClipKind::QQRichTextItem)
                        && item
                            .html_data
                            .as_deref()
                            .is_some_and(|html| !html.is_empty()))
        }
        _ => false,
    };
    if supported {
        Ok(())
    } else {
        Err(unsupported())
    }
}

// Only the explicit mixed-selection command may skip media. Never substitute
// file/image descriptions, link titles, source URLs or a raw rich payload.
fn join_history_text(rows: &[ClipRecord], mixed: bool) -> Result<String, String> {
    let mut text = String::new();
    let mut skipped_media = false;
    for item in rows {
        match item.kind {
            ClipKind::FileClipItem | ClipKind::ImageClipItem if mixed => {
                skipped_media = true;
                continue;
            }
            kind if kind.is_text_like() => {}
            _ => return Err(unsupported()),
        }
        let projected;
        let body: &str = match item.body_text.as_deref().filter(|s| !s.is_empty()) {
            Some(body) => body,
            None if matches!(item.kind, ClipKind::HtmlClipItem | ClipKind::QQRichTextItem) => {
                projected = item
                    .html_data
                    .as_deref()
                    .and_then(crate::clipboard::macos_rich::html_text)
                    .ok_or_else(unsupported)?;
                &projected
            }
            None => return Err(unsupported()),
        };
        if body.is_empty() || body.contains('\0') {
            return Err(unsupported());
        }
        let separator = if text.is_empty() { "" } else { "\r\n" };
        if text.len() + separator.len() + body.len() > MAX_LIST_TEXT_BYTES {
            return Err(tr(
                "所选文字过大，请分批操作。",
                "Too much text. Select fewer entries.",
            )
            .into());
        }
        text.push_str(separator);
        text.push_str(body);
    }
    if skipped_media != mixed || text.is_empty() {
        return Err(unsupported());
    }
    Ok(text)
}

fn output_idle(inner: &HostInner) -> bool {
    #[cfg(target_os = "macos")]
    if inner.macos_fifo.armed() || inner.macos_quick.strong_count() != 0 {
        return false;
    }
    inner.fifo.as_ref().is_none_or(Vec::is_empty)
        && !inner.qp.overlay_visible
        && !inner.qp.commit_in_flight
}

impl HostState {
    pub fn macos_history_output_idle(&self) -> bool {
        output_idle(&self.inner.lock())
    }
}

// The panel has its own lifetime and adjacency. Never acquire a clipboard
// window hold, a target or a replacement folder for a panel click.
pub(in crate::host) struct PanelSource {
    request: NativePanelPasteRequest,
    snapshot: FavoriteSnapshot,
}

// Both favorites surfaces display a revision of the complete graph. Check it
// once, then bind every re-read to SQLite and the separate root order.
struct FavoriteSnapshot {
    paths: AppPaths,
    roots: Vec<String>,
    changes: (u64, i64),
}

impl FavoriteSnapshot {
    fn root_order(paths: &AppPaths) -> Result<Vec<String>, String> {
        if favorites_drag::has_pending_recovery(paths) {
            return Err(retired());
        }
        let config: crate::extra_settings::FavorSettings =
            crate::config_compat::load(&paths.configs.join("FavorConfig.json"))
                .map_err(|_| retired())?;
        Ok(config.root_children)
    }

    fn capture(
        paths: AppPaths,
        store: &Mutex<AppStore>,
        revision: &str,
        contains: impl FnOnce(&[FavorRecord]) -> bool,
    ) -> Result<Self, String> {
        let db = store.lock();
        if db.is_core_store() || revision.is_empty() {
            return Err(retired());
        }
        let changes = db.change_stamp().map_err(|_| retired())?;
        let roots = Self::root_order(&paths)?;
        let rows = db.list_favors().map_err(|_| retired())?;
        // Same token as favorite_drag_revision / favor_tree, without
        // recovering or writing anything to the user's store on copy.
        if favorites_drag::snapshot_revision(&rows, &roots).map_err(|_| retired())? != revision
            || !contains(&rows)
            || db.change_stamp().map_err(|_| retired())? != changes
        {
            return Err(retired());
        }
        Ok(Self { paths, roots, changes })
    }

    // A shared child can have several occurrences. Walk the exact displayed
    // folder chain, including older ParentId-only edges, without following a
    // cycle or substituting the first occurrence of the same leaf.
    fn contains_list(rows: &[FavorRecord], parent: &[String], ids: &[String]) -> bool {
        let by_id: HashMap<_, _> = rows.iter().map(|f| (f.id.as_str(), f)).collect();
        if by_id.len() != rows.len()
            || !distinct_ids(parent)
            || parent.iter().any(|id| !by_id.get(id.as_str()).is_some_and(|row| row.is_folder))
            || ids.iter().any(|id| by_id.get(id.as_str()).is_none_or(|row| row.is_folder))
        {
            return false;
        }
        let edges = crate::panel::effective_children(rows);
        let referenced: HashSet<_> = edges.values().flatten().collect();
        let root = |id: &String| !referenced.contains(id);
        let Some(folder) = parent.last() else {
            return ids.iter().all(root);
        };
        root(&parent[0])
            && parent.windows(2).all(|pair| edges[&pair[0]].contains(&pair[1]))
            && ids.iter().all(|id| edges[folder].contains(id))
    }
}

impl PanelSource {
    pub(in crate::host) fn changes(&self) -> (u64, i64) {
        self.snapshot.changes
    }

    pub(in crate::host) fn contains(rows: &[FavorRecord], folder: &str, ids: &[String]) -> bool {
        let by_id: HashMap<_, _> = rows.iter().map(|f| (f.id.as_str(), f)).collect();
        if by_id.len() != rows.len()
            || ids.iter().any(|id| by_id.get(id.as_str()).is_none_or(|row| row.is_folder))
        {
            return false;
        }
        // panel::page deliberately uses ParentId == None for this virtual
        // page. The favorites tree's root additionally excludes shared edges.
        if crate::panel::is_orphans_folder_id(folder) {
            return ids.iter().all(|id| by_id[id.as_str()].parent_id.is_none());
        }
        let edges = crate::panel::effective_children(rows);
        if crate::panel::is_root_folder_id(folder) {
            let referenced: HashSet<_> = edges.values().flatten().map(String::as_str).collect();
            return ids.iter().all(|id| {
                by_id[id.as_str()].parent_id.as_deref().is_none_or(str::is_empty)
                    && !referenced.contains(id.as_str())
            });
        }
        by_id.get(folder).is_some_and(|row| row.is_folder)
            && edges.get(folder).is_some_and(|children| ids.iter().all(|id| children.contains(id)))
    }

    pub(in crate::host) fn capture(
        host: &HostState,
        ids: &[String],
        revision: &str,
        request: &NativePanelPasteRequest,
        continuous: bool,
    ) -> Result<Self, String> {
        if !distinct_batch(ids) || revision.is_empty() {
            return Err(retired());
        }
        let _settings = host.settings_operation.try_lock().ok_or_else(retired)?;
        let (folder, paths, store) = {
            let inner = host.inner.lock();
            let folder = if continuous {
                host.macos_panel_source_folder_locked(&inner, request)
            } else {
                host.macos_panel_copy_folder_locked(&inner, request)
            }.ok_or_else(retired)?;
            (folder, inner.paths.clone(), inner.store.clone())
        };
        let snapshot = FavoriteSnapshot::capture(paths, &store, revision, |rows| {
            Self::contains(rows, folder, ids)
        })?;
        Ok(Self {
            request: request.clone(),
            snapshot,
        })
    }
}

enum Origin {
    #[cfg(all(target_os = "macos", feature = "fusion"))]
    SuperMenu {
        request: Box<NativeSuperMenuRequest>,
        page: MacHistoryShortcut,
    },
    Panel(Box<PanelSource>),
    ListFavorites {
        _presentation: NativeRevealRequest,
        ticket: NativeClipboardActionRequest,
        snapshot: Box<FavoriteSnapshot>,
    },
    #[cfg(target_os = "macos")]
    PanelDrag {
        panel: Box<PanelSource>,
        lease: u64,
        mask_epoch: u64,
    },
    TextResult(Box<MacTextPreview>),
    Notice {
        card: Arc<MacCopyNotice>,
        epoch: u64,
        current: fn(u64) -> bool,
    },
    List {
        _presentation: NativeRevealRequest,
        ticket: NativeClipboardActionRequest,
        // All plain-text projections are bound to the exact displayed page.
        text_page: Option<(MacHistoryShortcut, HistoryText)>,
    },
    #[cfg(target_os = "macos")]
    Drag {
        ticket: NativeClipboardActionRequest,
        lease: u64,
        mask_epoch: u64,
    },
    #[cfg(target_os = "macos")]
    Search {
        request: NativeCeaBoxExecuteRequest,
        revision: [u8; 32],
    },
}

impl Origin {
    fn favorite_snapshot(&self) -> Option<&FavoriteSnapshot> {
        match self {
            Self::ListFavorites { snapshot, .. } => Some(snapshot),
            _ => self.panel_source().map(|panel| &panel.snapshot),
        }
    }

    fn panel_source(&self) -> Option<&PanelSource> {
        match self {
            Self::Panel(panel) => Some(panel),
            #[cfg(target_os = "macos")]
            Self::PanelDrag { panel, .. } => Some(panel),
            _ => None,
        }
    }

    fn current(&self, host: &HostState, inner: &HostInner) -> bool {
        match self {
            #[cfg(all(target_os = "macos", feature = "fusion"))]
            Self::SuperMenu { request, .. } => host.macos_menu_copy_current_locked(inner, request),
            #[cfg(target_os = "macos")]
            Self::PanelDrag { panel, lease, mask_epoch } => {
                host.panel_drag_source_current(inner, &panel.request, *lease, *mask_epoch)
            }
            Self::Panel(panel) => {
                !inner.ole_drag_active
                    && inner.native_incoming_drag.is_none()
                    && inner.native_reveal_in_flight == 0
                    && inner.native_context_menu.is_none()
                    && host
                        .macos_panel_copy_folder_locked(inner, &panel.request)
                        .is_some()
            }
            Self::ListFavorites { ticket, .. } => {
                inner.native_reveal_in_flight == 1
                    && host.macos_list_favorites_current_locked(inner, ticket)
            }
            Self::TextResult(preview) => preview.paste_current(host, inner),
            Self::Notice {
                card,
                epoch,
                current,
            } => {
                current(*epoch)
                    && !host.keyboard_input_qa
                    && inner.native_reveal_in_flight == 0
                    && inner.native_context_menu.is_none()
                    && !inner.spa_modal_open
                    && !inner.spa_overlay_open
                    && !inner.has_open_host_overlay
                    && !inner.ole_drag_active
                    && output_idle(inner)
                    && card.paste_current(host, inner)
            }
            Self::List { ticket, text_page: Some((_, HistoryText::SubsetCopy { .. })), .. } => {
                inner.native_reveal_in_flight == 1
                    && is_clipboard_chrome_route(&inner.ui.clipboard_route)
                    && host.macos_unmasked_list_copy_current_locked(inner, ticket)
            }
            Self::List { ticket, .. } => host
                .verify_native_clipboard_action_locked(inner, ticket)
                .is_ok(),
            #[cfg(target_os = "macos")]
            Self::Drag { ticket, lease, mask_epoch } => {
                !inner.config.mask_sensitive_text
                    && inner.macos_mask_epoch == *mask_epoch
                    && !inner.spa_overlay_open
                    && !inner.has_open_host_overlay
                    && !native_context_menu_for(inner, "clipboard")
                    && inner.native_incoming_drag.is_some_and(|gesture| {
                        gesture.id == *lease && gesture.owner == "clipboard"
                    })
                    && host.verify_native_clipboard_action_locked(inner, ticket).is_ok()
            }
            #[cfg(target_os = "macos")]
            Self::Search { request, .. } => host.search_paste_current(inner, request),
        }
    }
}

/// A history shortcut refers to the rows the user saw. Remember the
/// connection and both change counters at query time, before the first paint.
#[derive(Clone)]
pub struct MacHistoryShortcut {
    store: std::sync::Weak<Mutex<AppStore>>,
    changes: (u64, i64),
}

impl HostState {
    /// Run on the paging worker. Never hold the store while querying the host.
    pub fn macos_history_page<T>(
        &self,
        read: impl FnOnce() -> T,
    ) -> (T, Option<MacHistoryShortcut>) {
        let store = self.store();
        let before = store.lock().change_stamp().ok();
        let page = read();
        let stamp = before
            .filter(|stamp| {
                Arc::ptr_eq(&store, &self.store())
                    && store.lock().change_stamp().ok() == Some(*stamp)
            })
            .map(|changes| MacHistoryShortcut {
                store: Arc::downgrade(&store),
                changes,
            });
        (page, stamp)
    }
}

impl MacHistoryShortcut {
    // Visibility only. A concurrent read must not dismiss the menu. The
    // worker always checks both counters before preparing a real operation.
    #[cfg(any(all(target_os = "macos", feature = "fusion"), test))]
    pub(super) fn macos_super_menu_page_attached(&self, host: &HostState) -> bool {
        let store = host.store();
        if !self.store.ptr_eq(&Arc::downgrade(&store)) {
            return false;
        }
        let db = store.try_lock();
        db.is_none_or(|db| db.connection().local_change_count() == self.changes.0)
    }

    // Worker only. Include changes committed by other database connections.
    #[cfg(any(all(target_os = "macos", feature = "fusion"), test))]
    pub(super) fn macos_super_menu_page_current(&self, host: &HostState) -> bool {
        let store = host.store();
        if !self.store.ptr_eq(&Arc::downgrade(&store)) {
            return false;
        }
        let stamp = store.lock().change_stamp().ok();
        stamp == Some(self.changes) && Arc::ptr_eq(&store, &host.store())
    }

    // No SQL or blocking lock acquisition in a click/key handler.
    pub fn current(&self, host: &HostState) -> bool {
        host.inner.try_lock().is_some_and(|inner| {
            self.store.ptr_eq(&Arc::downgrade(&inner.store))
                && inner
                    .store
                    .try_lock()
                    .is_some_and(|db| db.connection().local_change_count() == self.changes.0)
        })
    }

    // A click or a number always identifies just one row.
    fn matches(&self, selection: &Selection) -> bool {
        selection.ids.len() == 1 && self.matches_page(selection)
    }

    // Return may act on the entire rendered selection in its original order.
    // Never substitute the current page order or a partial batch.
    fn matches_enter(&self, selection: &Selection, shown: &[String]) -> bool {
        validate_batch(shown, false).is_ok()
            && selection.ids == shown
            && self.matches_page(selection)
    }

    // On the worker check external commits as well as same-process writes.
    fn matches_page(&self, selection: &Selection) -> bool {
        matches!(
            selection.origin,
            Origin::List {
                text_page: None,
                ..
            }
        ) && !selection.favorite
            && !selection.plain
            && selection.changes == self.changes.0
            && self.store.ptr_eq(&Arc::downgrade(&selection.store))
            && selection.store.lock().change_stamp().ok() == Some(self.changes)
    }
}

struct Selection {
    origin: Origin,
    ids: Vec<String>,
    favorite: bool,
    plain: bool,
    opts: PasteOptions,
    generation: u64,
    fifo_generation: u64,
    cancel_generation: u64,
    #[cfg(target_os = "macos")]
    quick: std::sync::Weak<macos_quick_paste::Ticket>,
    deadline: Instant,
    store: Arc<Mutex<AppStore>>,
    revision: blake3::Hash,
    changes: u64,
}

impl Selection {
    fn list_favorites(
        host: &HostState,
        paths: &[Vec<String>],
        revision: &str,
        ticket: &NativeClipboardActionRequest,
    ) -> Result<(Self, Vec<ClipRecord>), String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        if !(1..=50).contains(&paths.len()) {
            return Err(unsupported());
        }
        let (_, parent) = paths[0].split_last().ok_or_else(retired)?;
        let mut ids = Vec::with_capacity(paths.len());
        for path in paths {
            let (id, folder) = path.split_last().ok_or_else(retired)?;
            if folder != parent {
                return Err(retired());
            }
            ids.push(id.clone());
        }
        if !distinct_batch(&ids) {
            return Err(retired());
        }
        let presentation = host.hold_native_reveal(ticket.clone(), None)?;
        let snapshot = {
            let _settings = host.settings_operation.try_lock().ok_or_else(retired)?;
            let (paths, store) = {
                let inner = host.inner.lock();
                if inner.native_reveal_in_flight != 1
                    || !output_idle(&inner)
                    || !host.macos_list_favorites_current_locked(&inner, ticket)
                {
                    return Err(retired());
                }
                (inner.paths.clone(), inner.store.clone())
            };
            FavoriteSnapshot::capture(paths, &store, revision, |rows| {
                FavoriteSnapshot::contains_list(rows, parent, &ids)
            })?
        };
        let origin = Origin::ListFavorites {
            _presentation: presentation,
            ticket: ticket.clone(),
            snapshot: Box::new(snapshot),
        };
        Self::capture_origin(host, &ids, true, false, origin, deadline)
    }

    fn panel(
        host: &HostState,
        ids: &[String],
        revision: &str,
        request: &NativePanelPasteRequest,
    ) -> Result<(Self, Vec<ClipRecord>), String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let source = PanelSource::capture(host, ids, revision, request, false)?;
        Self::capture_origin(
            host,
            ids,
            true,
            false,
            Origin::Panel(Box::new(source)),
            deadline,
        )
    }

    // A non-activating notice has its own lifetime, independent of a visible
    // list or search window. Never acquire a new target on the worker.
    fn notice(
        host: &HostState,
        card: Arc<MacCopyNotice>,
        received: Instant,
        epoch: u64,
        current: fn(u64) -> bool,
    ) -> Result<(Self, Vec<ClipRecord>), String> {
        if !Instant::now()
            .checked_duration_since(received)
            .is_some_and(|age| age <= Duration::from_millis(300))
            || !current(epoch)
            || card.paste_attempted()
        {
            return Err(retired());
        }
        let id = card.paste_id().to_owned();
        let origin = Origin::Notice {
            card,
            epoch,
            current,
        };
        Self::capture_origin(
            host,
            &[id],
            false,
            false,
            origin,
            received + Duration::from_secs(10),
        )
    }

    fn text_result(
        host: &HostState,
        preview: MacTextPreview,
        deadline: Instant,
    ) -> Result<(Self, i64), String> {
        let (ids, favorite, revision, version) = preview.paste_source(host)?;
        validate_batch(&ids, favorite)?;
        let (selection, _) = Self::capture_origin(
            host,
            &ids,
            favorite,
            true,
            Origin::TextResult(Box::new(preview)),
            deadline,
        )?;
        // Both paths hash the full records, in order, with storage revisions.
        // Do not promote a row edit that raced the initial preview check.
        if selection.revision != revision {
            return Err(retired());
        }
        Ok((selection, version))
    }

    fn capture(
        host: &HostState,
        ids: &[String],
        favorite: bool,
        plain: bool,
        ticket: &NativeClipboardActionRequest,
        deadline: Instant,
    ) -> Result<(Self, Vec<ClipRecord>), String> {
        validate_batch(ids, favorite)?;
        let hold = host.hold_native_reveal(ticket.clone(), None)?;
        let origin = Origin::List {
            _presentation: hold,
            ticket: ticket.clone(),
            text_page: None,
        };
        Self::capture_origin(host, ids, favorite, plain, origin, deadline)
    }

    fn capture_history_text(
        host: &HostState,
        ids: &[String],
        shown: MacHistoryShortcut,
        projection: HistoryText,
        ticket: &NativeClipboardActionRequest,
        deadline: Instant,
    ) -> Result<(Self, String), String> {
        match projection {
            HistoryText::Mixed => validate_batch(ids, false)?,
            HistoryText::TimeCopy(_) | HistoryText::SubsetCopy { .. } => {
                if !MacHistoryOrder::text_copy_count(ids.len()) || !distinct_ids(ids) {
                    return Err(retired());
                }
                if let HistoryText::SubsetCopy { texts, .. } = projection {
                    if !(1..ids.len()).contains(&texts) {
                        return Err(retired());
                    }
                }
            }
        }
        let origin = Origin::List {
            _presentation: host.hold_native_reveal(ticket.clone(), None)?,
            ticket: ticket.clone(),
            text_page: Some((shown, projection)),
        };
        let (selection, rows) = Self::capture_origin(host, ids, false, true, origin, deadline)?;
        let text = match projection {
            HistoryText::Mixed => join_history_text(&rows, true)?,
            HistoryText::TimeCopy(order) => join_history_text(&order.sorted(rows), false)?,
            HistoryText::SubsetCopy { texts, order } => {
                if rows.iter().filter(|row| row.kind.is_text_like()).count() != texts {
                    return Err(retired());
                }
                let rows = if let Some(order) = order { order.sorted(rows) } else { rows };
                join_history_text(&rows, true)?
            }
        };
        Ok((selection, text))
    }

    fn text_page(&self) -> Option<&(MacHistoryShortcut, HistoryText)> {
        match &self.origin {
            Origin::List { text_page, .. } => text_page.as_ref(),
            _ => None,
        }
    }

    fn copy_only_text(&self) -> bool {
        matches!(self.text_page(), Some((_, HistoryText::TimeCopy(_) | HistoryText::SubsetCopy { .. })))
    }

    #[cfg(target_os = "macos")]
    fn search(
        host: &HostState,
        request: NativeCeaBoxExecuteRequest,
        version: i64,
        deadline: Instant,
    ) -> Result<(Self, Vec<ClipRecord>), String> {
        let (id, favorite, revision) = host.claim_search_paste(&request, version)?;
        let origin = Origin::Search { request, revision };
        Self::capture_origin(host, &[id], favorite, false, origin, deadline)
    }

    fn capture_origin(
        host: &HostState,
        ids: &[String],
        favorite: bool,
        plain: bool,
        origin: Origin,
        deadline: Instant,
    ) -> Result<(Self, Vec<ClipRecord>), String> {
        let mut selection = {
            let mut inner = host.inner.lock();
            if !origin.current(host, &inner) {
                return Err(retired());
            }
            inner.macos_list_generation = inner.macos_list_generation.wrapping_add(1);
            Self {
                origin,
                ids: ids.to_vec(),
                favorite,
                plain,
                opts: options(&inner, plain),
                generation: inner.macos_list_generation,
                fifo_generation: inner.fifo_generation,
                cancel_generation: inner.qp.cancel_generation,
                #[cfg(target_os = "macos")]
                quick: inner.macos_quick.clone(),
                deadline,
                store: inner.store.clone(),
                revision: blake3::hash(&[]),
                changes: 0,
            }
        };
        if !selection.valid(host, &host.inner.lock()) {
            return Err(retired());
        }
        let (rows, revision, changes) = selection.read()?;
        selection.revision = revision;
        selection.changes = changes;
        if !selection.preparing(host) {
            return Err(retired());
        }
        Ok((selection, rows))
    }

    fn valid(&self, host: &HostState, inner: &HostInner) -> bool {
        if Instant::now() >= self.deadline
            || !Arc::ptr_eq(&self.store, &inner.store)
            || inner.macos_list_generation != self.generation
            || inner.fifo_generation != self.fifo_generation
            || inner.qp.cancel_generation != self.cancel_generation
            || !output_idle(inner)
            || !self.origin.current(host, inner)
        {
            return false;
        }
        #[cfg(target_os = "macos")]
        if !inner.macos_quick.ptr_eq(&self.quick) {
            return false;
        }
        let cfg = &inner.config;
        if self.opts.plain_text != (self.plain || cfg.plain_text_paste_by_default)
            || self.opts.standard_paste != cfg.standard_paste
            || self.opts.paste_with_new_line != cfg.paste_with_new_line
            || self.opts.delay_ms != cfg.default_paste_delay.clamp(0, 2000)
        {
            return false;
        }
        // The search window has its own presentation and execution epochs.
        // Never borrow the clipboard page's visibility for a search result.
        if matches!(self.origin, Origin::List { .. }) {
            let route = &inner.ui.clipboard_route;
            if !is_clipboard_chrome_route(route)
                && !(self.favorite
                    && route
                        .strip_prefix("/favorites")
                        .is_some_and(|tail| tail.is_empty() || tail.starts_with(['/', '?', '#'])))
            {
                return false;
            }
        }
        self.favorite
            || inner.deferred_hidden.try_lock().is_some_and(|hidden| {
                self.ids.iter().all(|id| {
                    !hidden.contains(id)
                        && !inner
                            .pending_clear
                            .as_ref()
                            .is_some_and(|clear| clear.ids.contains(id))
                })
            })
    }

    fn preparing(&self, host: &HostState) -> bool {
        // A history drag concurrently reads the favorites tree for internal
        // drops. Only its background export worker may wait for that read.
        #[cfg(target_os = "macos")]
        if matches!(self.origin, Origin::Drag { .. } | Origin::PanelDrag { .. }) {
            let valid = self.valid(host, &host.inner.lock());
            return valid && self.store.lock().connection().local_change_count() == self.changes;
        }
        self.current(host)
    }

    // The final AX callback may run after slow target queries. Fail closed on
    // contention or a local write since verification. No SQL, path IO or wait.
    fn current(&self, host: &HostState) -> bool {
        let Some(inner) = host.inner.try_lock() else {
            return false;
        };
        self.valid(host, &inner)
            && self
                .store
                .try_lock()
                .is_some_and(|db| db.connection().local_change_count() == self.changes)
    }

    // Read all or none in the caller's order. Bind the complete favorite,
    // including folder/parent changes, before projecting it to copy data.
    fn read(&self) -> Result<(Vec<ClipRecord>, blake3::Hash, u64), String> {
        let mut rows = Vec::with_capacity(self.ids.len());
        let mut hash = blake3::Hasher::new();
        let mut bytes = 0usize;
        let db = self.store.lock();
        let before = db.change_stamp().map_err(|_| retired())?;
        // Bind each re-read to the complete checked tree, including changes
        // from another connection and root ordering outside SQLite. No need
        // to serialize the entire favorites library on every write guard.
        if let Some(snapshot) = self.origin.favorite_snapshot() {
            if !self.favorite
                || before != snapshot.changes
                || FavoriteSnapshot::root_order(&snapshot.paths)? != snapshot.roots
            {
                return Err(retired());
            }
        }
        let page = match &self.origin {
            #[cfg(all(target_os = "macos", feature = "fusion"))]
            Origin::SuperMenu { page, .. } => Some(page),
            _ => self.text_page().map(|(page, _)| page),
        };
        if let Some(page) = page {
            if !page.store.ptr_eq(&Arc::downgrade(&self.store)) || before != page.changes {
                return Err(retired());
            }
        }
        for id in &self.ids {
            if Instant::now() >= self.deadline {
                return Err(retired());
            }
            let item = if self.favorite {
                let favor = db.get_favor(id).map_err(|_| retired())?;
                #[cfg(target_os = "macos")]
                if let Origin::Search { revision, .. } = &self.origin {
                    if favor.is_folder || crate::ceabox::revision(&favor) != Some(*revision) {
                        return Err(retired());
                    }
                }
                serde_json::to_writer(&mut hash, &(&favor, &favor.storage_revision))
                    .map_err(|_| retired())?;
                favor_as_clip(&favor).map_err(|_| unsupported())?
            } else {
                let row = db.get_clip(id).map_err(|_| retired())?;
                if let Origin::Notice { card, .. } = &self.origin {
                    if !card.matches_paste_row(&row) {
                        card.cancel();
                        return Err(retired());
                    }
                }
                #[cfg(target_os = "macos")]
                if let Origin::Search { revision, .. } = &self.origin {
                    if crate::ceabox::clip_revision(&row) != Some(*revision) {
                        return Err(retired());
                    }
                }
                serde_json::to_writer(&mut hash, &(&row, &row.storage_revision))
                    .map_err(|_| retired())?;
                row
            };
            if item.id != *id {
                return Err(retired());
            }
            // Hash skipped media without resolving paths. A full text copy
            // still requires every row to be text, including on re-read.
            let mixed = matches!(self.text_page(), Some((_, HistoryText::Mixed | HistoryText::SubsetCopy { .. })));
            validate_item(&item, self.plain && !mixed)?;
            bytes += [
                &item.title,
                &item.body_text,
                &item.html_data,
                &item.qq_rich_text,
            ]
            .into_iter()
            .flatten()
            .map(String::len)
            .sum::<usize>();
            if bytes > MAX_LIST_TEXT_BYTES {
                return Err(tr(
                    "所选文字过大，请分批粘贴。",
                    "Too much text. Paste a smaller selection.",
                )
                .into());
            }
            rows.push(item);
        }
        if db.change_stamp().map_err(|_| retired())? != before {
            return Err(retired());
        }
        Ok((rows, hash.finalize(), before.0))
    }

    fn verify(&self, host: &HostState) -> Result<(), String> {
        if !self.current(host) || self.read()?.1 != self.revision || !self.current(host) {
            return Err(retired());
        }
        // The menu registry is separate from HostInner. Never lock it while
        // holding either the database connection or the host lock.
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        if let Origin::SuperMenu { request, .. } = &self.origin {
            if !host.native_super_menu_request_is_current(request) {
                return Err(retired());
            }
        }
        Ok(())
    }

    // Stay in AppKit's Arrived stage, which still owns the original receiver
    // and pasteboard version. Check cancellation in short intervals without
    // a host/store lock, an AX query or a clipboard write during the wait.
    async fn wait_after_activation<F: std::future::Future>(
        &self,
        host: &HostState,
        active: impl Fn() -> bool,
        mut pause: impl FnMut(Duration) -> F,
    ) -> Result<(), String> {
        let mut remaining = Duration::from_millis(self.opts.delay_ms as u64);
        if Instant::now() + remaining >= self.deadline || !active() || !self.current(host) {
            return Err(retired());
        }
        if remaining.is_zero() {
            return Ok(());
        }
        while !remaining.is_zero() {
            let slice = remaining.min(Duration::from_millis(100));
            pause(slice).await;
            if !active() || Instant::now() >= self.deadline {
                return Err(retired());
            }
            remaining -= slice;
        }
        if !self.current(host) {
            return Err(retired());
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use crate::clipboard_payload::{pasteboard_version, prepare_pinned_records, PreparedClipboard};
    use std::{fs::File, os::unix::fs::MetadataExt};

    struct Pin {
        path: String,
        file: File,
        stamp: (u64, i64, i64, i64, i64),
    }

    impl Pin {
        fn stamp(file: &File) -> Result<(u64, i64, i64, i64, i64), String> {
            let m = file.metadata().map_err(|_| retired())?;
            Ok((
                m.len(),
                m.mtime(),
                m.mtime_nsec(),
                m.ctime(),
                m.ctime_nsec(),
            ))
        }

        fn read_image(
            selection: &Selection,
            pins: &[Self],
            host: &HostState,
            item: &ClipRecord,
        ) -> Result<Vec<u8>, String> {
            if !selection.preparing(host) {
                return Err(retired());
            }
            let path = item.image_path.as_deref().ok_or_else(unsupported)?;
            let pin = pins.iter().find(|pin| pin.path == path).ok_or_else(retired)?;
            let bytes = macos_local_paths::read_pinned_preview(
                Path::new(path),
                &pin.file,
                crate::clipboard_sync::MAX_IMAGE_BYTES,
            )
            .ok_or_else(retired)?;
            if !selection.favorite
                && !crate::model::sha256_hex(&bytes).eq_ignore_ascii_case(&item.content_hash)
            {
                return Err(retired());
            }
            Ok(bytes)
        }

        fn collect(host: &HostState, rows: &[ClipRecord]) -> Result<Vec<Self>, String> {
            let paths = host.inner.lock().paths.clone();
            let mut files = Vec::new();
            let mut images = Vec::new();
            for item in rows {
                if item.kind == ClipKind::FileClipItem {
                    if files.len() + item.file_paths.len() > macos_local_paths::MAX_PATHS {
                        return Err(tr(
                            "一次最多粘贴 50 个路径。",
                            "Paste up to 50 paths at a time.",
                        )
                        .into());
                    }
                    files.extend(item.file_paths.iter().cloned());
                } else if item.kind == ClipKind::ImageClipItem {
                    let name = item.image_path.as_deref().ok_or_else(unsupported)?;
                    let path = Path::new(name);
                    if !path.starts_with(&paths.image_library)
                        || !paths.is_allowed_image_content_file(path)
                    {
                        return Err(unsupported());
                    }
                    // Duplicate history is allowed. Pin its managed image
                    // once, but keep every pasteboard item in selected order.
                    if !images.iter().any(|p| p == name) {
                        images.push(name.to_owned());
                    }
                }
            }
            let mut pins = Vec::new();
            for (names, kind) in [(files, None), (images, Some(false))] {
                if names.is_empty() {
                    continue;
                }
                let handles = macos_local_paths::pin_paths(&names, kind)?;
                for (path, file) in names.into_iter().zip(handles) {
                    pins.push(Self {
                        path,
                        stamp: Self::stamp(&file)?,
                        file,
                    });
                }
            }
            Ok(pins)
        }
    }

    /// Only the worker can build the payload. Consuming it transfers the
    /// original target exactly once, including failure and uncertain delivery.
    pub struct MacListPaste {
        selection: Selection,
        pins: Vec<Pin>,
        payload: PreparedClipboard,
        pub(super) version: i64,
    }

    impl MacListPaste {
        pub fn matches_history_shortcut(&self, shortcut: &MacHistoryShortcut) -> bool {
            shortcut.matches(&self.selection)
        }

        pub fn matches_history_enter(
            &self,
            shortcut: &MacHistoryShortcut,
            shown: &[String],
        ) -> bool {
            shortcut.matches_enter(&self.selection, shown)
        }

        pub async fn wait_after_activation<F: std::future::Future>(
            &self,
            host: &HostState,
            active: impl Fn() -> bool,
            pause: impl FnMut(Duration) -> F,
        ) -> Result<(), String> {
            self.selection
                .wait_after_activation(host, active, pause)
                .await
        }

        pub fn matches_text_result(&self, ids: &[String], favorite: bool, version: i64) -> bool {
            matches!(self.selection.origin, Origin::TextResult(_))
                && self.selection.favorite == favorite
                && self.selection.ids == ids
                && self.version == version
        }

        pub(super) fn prepare_text_result(
            host: &HostState,
            selection: Selection,
        ) -> Result<Self, String> {
            let Origin::TextResult(preview) = &selection.origin else {
                return Err(retired());
            };
            // Never apply automatic standardization, newlines or rich text
            // to a result the user has already reviewed as plain text.
            let (payload, version) =
                crate::clipboard_payload::prepare_reviewed_text(preview.output())?;
            selection.verify(host)?;
            Ok(Self {
                selection,
                pins: Vec::new(),
                payload,
                version,
            })
        }

        pub fn matches_history(&self, ids: &[String], version: i64) -> bool {
            !self.selection.favorite
                && !self.selection.plain
                && ids.len() >= 2
                && ids == self.selection.ids
                && version == self.version
        }

        pub fn matches_history_text(&self, ids: &[String], version: i64) -> bool {
            matches!(self.selection.text_page(), Some((_, HistoryText::Mixed)))
                && !self.selection.favorite
                && self.selection.plain
                && ids.len() >= 2
                && ids == self.selection.ids
                && version == self.version
        }

        // A file may be offline, missing or unrelated to this device. There
        // is deliberately no Pin::collect or image decoding in this path.
        pub(super) fn prepare_history_text(
            host: &HostState,
            ids: &[String],
            shown: MacHistoryShortcut,
            projection: HistoryText,
            ticket: &NativeClipboardActionRequest,
        ) -> Result<Self, String> {
            let deadline = Instant::now() + Duration::from_secs(10);
            let (selection, text) =
                Selection::capture_history_text(host, ids, shown, projection, ticket, deadline)?;
            let (payload, version) = crate::clipboard_payload::prepare_history_text(&text)?;
            selection.verify(host)?;
            Ok(Self {
                selection,
                pins: Vec::new(),
                payload,
                version,
            })
        }

        // Copy-only has no destination, simulated keystroke or usage update.
        // Perform the same final guards even when history capture is paused.
        pub(super) fn copy_history(self, host: &HostState) -> Result<(), String> {
            if !self.matches_history(&self.selection.ids, self.version)
                && !self.matches_history_text(&self.selection.ids, self.version)
                && !self.selection.copy_only_text()
            {
                return Err(retired());
            }
            self.copy_guarded(host)
        }

        pub(super) fn copy_favorites(self, host: &HostState, version: i64) -> Result<(), String> {
            if !matches!(self.selection.origin, Origin::Panel(_) | Origin::ListFavorites { .. })
                || !self.selection.favorite
                || self.version != version
                || version < 0
            {
                return Err(retired());
            }
            let _settings = host.settings_operation.try_lock().ok_or_else(retired)?;
            self.copy_guarded(host)
        }

        fn copy_guarded(self, host: &HostState) -> Result<(), String> {
            let Self {
                selection,
                pins,
                payload,
                version,
            } = self;
            let _operation = host.clipboard_operation.try_lock().ok_or_else(retired)?;
            verify(&selection, &pins, host)?;
            payload.write_macos_if_unchanged(version, || verify(&selection, &pins, host))?;
            Ok(())
        }

        pub(super) fn prepare(
            host: &HostState,
            selection: Selection,
            rows: &[ClipRecord],
        ) -> Result<Self, String> {
            let pins = Pin::collect(host, rows)?;
            let read = |item: &ClipRecord| Pin::read_image(&selection, &pins, host, item);
            let (payload, version) =
                prepare_pinned_records(rows, &selection.opts, &read).map_err(|_| unsupported())?;
            let prepared = Self {
                selection,
                pins,
                payload,
                version,
            };
            verify(&prepared.selection, &prepared.pins, host)?;
            Ok(prepared)
        }

        pub(super) fn deliver(
            self,
            host: &HostState,
            cancelled: &AtomicBool,
            begin: impl FnOnce() -> Result<(), String>,
            target: impl Fn(i64, bool, &dyn Fn() -> bool) -> Result<(), String>,
        ) -> Result<(), String> {
            #[cfg(feature = "fusion")]
            if matches!(self.selection.origin, Origin::SuperMenu { .. }) {
                return Err(retired());
            }
            if self.selection.origin.favorite_snapshot().is_some() || self.selection.copy_only_text() {
                return Err(retired());
            }
            let Self {
                selection,
                pins,
                payload,
                version,
            } = self;
            let gate = || selection.current(host) && !cancelled.load(Ordering::Acquire);
            if !gate() {
                return Err(retired());
            }
            verify(&selection, &pins, host)?;
            if !gate() {
                return Err(retired());
            }
            begin()?;
            let operation = host.clipboard_operation.try_lock().ok_or_else(retired)?;
            let settings = if matches!(selection.origin, Origin::TextResult(_)) {
                Some(host.settings_operation.try_lock().ok_or_else(retired)?)
            } else {
                None
            };
            let notice = match &selection.origin {
                Origin::Notice { card, .. } => Some(card.as_ref()),
                _ => None,
            };
            let result = (|| {
                let published = payload.write_macos_if_unchanged(version, || {
                    if !gate() {
                        return Err(retired());
                    }
                    target(version, false, &gate)?;
                    verify(&selection, &pins, host)?;
                    if !gate() || notice.is_some_and(|card| !card.claim_publication()) {
                        return Err(retired());
                    }
                    Ok(())
                })?;
                verify(&selection, &pins, host)?;
                if !gate() {
                    return Err(retired());
                }
                // Check the held local descriptors again if the final AX
                // query was slow. Do not traverse paths or read file bytes.
                target(published, true, &|| {
                    (notice.is_none()
                        || pins
                            .iter()
                            .all(|p| Pin::stamp(&p.file).ok() == Some(p.stamp)))
                        && gate()
                })
            })();
            if result.is_err() && notice.is_some_and(MacCopyNotice::paste_attempted) {
                // A native write error may follow clearContents. A failed
                // Press may have been handled by the other app already.
                return Err(tr(
                    "请勿重复粘贴。剪贴板可能已更新，请先检查目标应用。",
                    "Do not paste again. The clipboard may have changed. Check the destination app first.",
                ).into());
            }
            result?;
            drop(settings);
            drop(operation);
            for id in &selection.ids {
                if selection.favorite {
                    host.touch_favor_usage(id);
                } else {
                    host.touch_clip_usage(id);
                }
            }
            Ok(())
        }
    }

    fn verify_pins(pins: &[Pin]) -> Result<(), String> {
        for pin in pins {
            macos_local_paths::verify_pin(&pin.path, &pin.file).map_err(|_| retired())?;
            if Pin::stamp(&pin.file)? != pin.stamp {
                return Err(retired());
            }
        }
        Ok(())
    }

    fn verify(selection: &Selection, pins: &[Pin], host: &HostState) -> Result<(), String> {
        verify_pins(pins)?;
        selection.verify(host)
    }

    // Shares the exact descriptor checks and output formats above, without a
    // clipboard, input target, list hide or usage update.
    include!("macos_drag_export.rs");

    impl HostState {
        /// A menu selection has its own presentation and never acquires a
        /// receiver. Reuse the checked file handles and full-record readback
        /// used by other Mac copies without returning a paste-capable plan.
        #[cfg(feature = "fusion")]
        pub(in crate::host) fn copy_macos_super_menu_selection(
            &self,
            id: &str,
            favorite: bool,
            request: &NativeSuperMenuRequest,
            page: MacHistoryShortcut,
            clicked: Instant,
            version: Option<i64>,
        ) -> Result<(), String> {
            use super::super_menu_copy_changed as changed;
            let failure = |error: String| {
                if error == retired() {
                    changed()
                } else {
                    tr(
                        "无法复制所选内容。请检查文字、图片或本机文件是否可用。",
                        "Could not copy the selection. Check the text, image or local files.",
                    )
                    .to_owned()
                }
            };
            // Tests create a fresh private board for each prepared batch.
            #[cfg(not(test))]
            if version.is_none() || pasteboard_version() != version {
                return Err(changed());
            }
            let ids = [id.to_owned()];
            validate_batch(&ids, favorite).map_err(failure)?;
            let origin = Origin::SuperMenu {
                request: Box::new(request.clone()),
                page,
            };
            let (selection, mut rows) = Selection::capture_origin(
                self,
                &ids,
                favorite,
                false,
                origin,
                clicked + Duration::from_secs(10),
            )
            .map_err(failure)?;
            // The standard link writer prepends the title if present. The
            // menu copies just the link, while the revision covers both.
            if rows[0].kind == ClipKind::LinkClipItem {
                rows[0].title = None;
            }
            let prepared = MacListPaste::prepare(self, selection, &rows).map_err(failure)?;
            #[cfg(test)]
            let prepared = {
                let mut checked = prepared;
                if rows[0].kind == ClipKind::FileClipItem {
                    checked
                        .payload
                        .expect_private_file_order(&rows[0].file_paths);
                }
                checked
            };
            if version.is_some_and(|v| v < 0 || prepared.version != v) {
                return Err(changed());
            }
            let _settings = self.settings_operation.try_lock().ok_or_else(changed)?;
            prepared.copy_guarded(self).map_err(failure)
        }

        /// Worker only. Copy the complete selection in the panel's order.
        /// No activation, folder navigation, usage update or action execution.
        pub fn macos_copy_panel_favorites(
            &self,
            ids: &[String],
            revision: &str,
            version: i64,
            request: &NativePanelPasteRequest,
        ) -> Result<(), String> {
            self.copy_favorites_checked(
                version,
                tr(
                    "面板、收藏或剪贴板已变化，请重新选择后复制。",
                    "The panel, favorites or clipboard changed. Select the items again to copy.",
                ),
                || {
                    if !distinct_batch(ids) {
                        return Err(unsupported());
                    }
                    Selection::panel(self, ids, revision, request)
                },
            )
        }

        /// Explicit copy from the main favorites tab. Occurrence paths are
        /// supplied in visible order. This never borrows a panel or a target.
        pub fn macos_copy_list_favorites(
            &self,
            paths: &[Vec<String>],
            revision: &str,
            version: i64,
            request: &NativeClipboardActionRequest,
        ) -> Result<(), String> {
            self.copy_favorites_checked(
                version,
                tr(
                    "列表、收藏或剪贴板已变化，请重新选择后复制。",
                    "The list, favorites or clipboard changed. Select the items again to copy.",
                ),
                || Selection::list_favorites(self, paths, revision, request),
            )
        }

        fn copy_favorites_checked(
            &self,
            version: i64,
            stale: &str,
            capture: impl FnOnce() -> Result<(Selection, Vec<ClipRecord>), String>,
        ) -> Result<(), String> {
            let changed = || stale.to_owned();
            let preparation = |error: String| {
                if error == retired() {
                    changed()
                } else {
                    tr(
                        "无法完整复制。请选择 1 至 50 条文字、图片或本机文件收藏，检查文件是否可用或减少选择。",
                        "Could not copy every item. Select 1–50 text, image or local file favorites. Check the files or reduce the selection.",
                    ).to_owned()
                }
            };
            self.require_external_effects("copy selected favorites").map_err(|_| {
                tr("当前模式下无法复制收藏。", "Copying favorites is unavailable in this mode.").to_owned()
            })?;
            if version < 0 || pasteboard_version() != Some(version) {
                return Err(changed());
            }
            let (selection, rows) = capture().map_err(preparation)?;
            let prepared =
                MacListPaste::prepare(self, selection, &rows).map_err(preparation)?;
            if pasteboard_version() != Some(version) {
                return Err(changed());
            }
            prepared
                .copy_favorites(self, version)
                .map_err(|error| if error == retired() { changed() } else { error })
        }

        /// Worker only. The callback must be a non-blocking atomic epoch
        /// check, including when invoked immediately before the AX press.
        pub fn macos_paste_notice(
            &self,
            notice: Arc<MacCopyNotice>,
            target: MacPasteTarget,
            version: i64,
            received: Instant,
            epoch: u64,
            current: fn(u64) -> bool,
        ) -> Result<(), String> {
            if version < 0 || !current(epoch) || pasteboard_version() != Some(version) {
                return Err(retired());
            }
            self.require_external_effects("paste copy notice")
                .map_err(|_| retired())?;
            let (selection, rows) = Selection::notice(self, notice, received, epoch, current)?;
            let prepared = MacListPaste::prepare(self, selection, &rows)?;
            if prepared.version != version || pasteboard_version() != Some(version) {
                return Err(retired());
            }
            prepared.deliver(
                self,
                &AtomicBool::new(false),
                || target.begin(),
                |version, press, gate| target.guarded(version, press, &gate),
            )
        }

        pub fn macos_prepare_text_paste(
            &self,
            preview: MacTextPreview,
        ) -> Result<MacListPaste, String> {
            self.require_external_effects("paste text action result")?;
            let deadline = Instant::now() + Duration::from_secs(10);
            let before = pasteboard_version().ok_or_else(retired)?;
            let (selection, version) = Selection::text_result(self, preview, deadline)?;
            if before != version {
                return Err(retired());
            }
            let plan = MacListPaste::prepare_text_result(self, selection)?;
            if plan.version != version || pasteboard_version() != Some(version) {
                return Err(retired());
            }
            Ok(plan)
        }

        /// A prepared batch owns one reveal hold, which keeps the clipboard
        /// window visible. The normal hide snapshot reports that hold as a
        /// modal. Permit only the caller's hold, never a competing operation.
        pub fn macos_list_action_ready(&self, batch: Option<&MacListPaste>) -> bool {
            let inner = self.inner.lock();
            inner.window_visible
                && !inner.is_collapsed
                && !inner.edge_tucked
                && !inner.spa_modal_open
                && !inner.spa_overlay_open
                && !inner.has_open_host_overlay
                && !inner.is_layout_busy
                && !inner.move_interaction_active
                && !inner.ole_drag_active
                && !native_incoming_drag_for(&inner, "clipboard")
                && !native_context_menu_for(&inner, "clipboard")
                && !crate::window_chrome::is_in_move_size(inner.host_hwnd)
                && inner.native_reveal_in_flight == usize::from(batch.is_some())
                && batch.is_none_or(|plan| plan.selection.valid(self, &inner))
        }

        pub fn macos_prepare_list_paste(
            &self,
            ids: &[String],
            favorite: bool,
            plain: bool,
            version: i64,
            ticket: &NativeClipboardActionRequest,
        ) -> Result<MacListPaste, String> {
            self.prepare_macos_list_output(ids, favorite, plain, None, version, ticket)
        }

        pub fn macos_prepare_search_paste(
            &self,
            request: NativeCeaBoxExecuteRequest,
            version: i64,
        ) -> Result<MacListPaste, String> {
            let deadline = Instant::now() + Duration::from_secs(10);
            self.require_external_effects("paste search result")?;
            if pasteboard_version() != Some(version) {
                return Err(retired());
            }
            let (selection, rows) = Selection::search(self, request, version, deadline)?;
            let prepared = MacListPaste::prepare(self, selection, &rows)?;
            if prepared.version != version || pasteboard_version() != Some(version) {
                return Err(retired());
            }
            Ok(prepared)
        }

        pub fn macos_prepare_history_batch(
            &self,
            ids: &[String],
            order: MacHistoryOrder,
            version: i64,
            ticket: &NativeClipboardActionRequest,
        ) -> Result<MacListPaste, String> {
            self.prepare_macos_list_output(ids, false, false, Some(order), version, ticket)
        }

        pub fn macos_prepare_history_text(
            &self,
            ids: &[String],
            shown: MacHistoryShortcut,
            version: i64,
            ticket: &NativeClipboardActionRequest,
        ) -> Result<MacListPaste, String> {
            self.prepare_history_text_output(ids, shown, HistoryText::Mixed, version, ticket)
        }

        pub fn macos_prepare_history_time_copy(
            &self,
            ids: &[String],
            shown: MacHistoryShortcut,
            order: MacHistoryOrder,
            version: i64,
            ticket: &NativeClipboardActionRequest,
        ) -> Result<MacListPaste, String> {
            self.prepare_history_text_output(ids, shown, HistoryText::TimeCopy(order), version, ticket)
        }

        pub fn macos_prepare_history_subset_copy(
            &self,
            ids: &[String],
            shown: MacHistoryShortcut,
            texts: usize,
            order: Option<MacHistoryOrder>,
            version: i64,
            ticket: &NativeClipboardActionRequest,
        ) -> Result<MacListPaste, String> {
            self.prepare_history_text_output(
                ids, shown, HistoryText::SubsetCopy { texts, order }, version, ticket,
            )
        }

        fn prepare_history_text_output(
            &self,
            ids: &[String],
            shown: MacHistoryShortcut,
            projection: HistoryText,
            version: i64,
            ticket: &NativeClipboardActionRequest,
        ) -> Result<MacListPaste, String> {
            self.require_external_effects("prepare history text")?;
            if version < 0 || pasteboard_version() != Some(version) {
                return Err(retired());
            }
            let prepared = MacListPaste::prepare_history_text(self, ids, shown, projection, ticket)?;
            if prepared.version != version || pasteboard_version() != Some(version) {
                return Err(retired());
            }
            Ok(prepared)
        }

        pub fn macos_commit_history_copy(&self, prepared: MacListPaste) -> Result<(), String> {
            self.require_external_effects("copy selected history")?;
            if !self.macos_list_action_ready(Some(&prepared))
                || pasteboard_version() != Some(prepared.version)
            {
                return Err(retired());
            }
            prepared.copy_history(self)
        }

        fn prepare_macos_list_output(
            &self,
            ids: &[String],
            favorite: bool,
            plain: bool,
            order: Option<MacHistoryOrder>,
            version: i64,
            ticket: &NativeClipboardActionRequest,
        ) -> Result<MacListPaste, String> {
            let deadline = Instant::now() + Duration::from_secs(10);
            self.require_external_effects("prepare list paste")?;
            if version < 0 || pasteboard_version() != Some(version) {
                return Err(retired());
            }
            let (selection, rows) =
                Selection::capture(self, ids, favorite, plain, ticket, deadline)?;
            let rows = match order {
                Some(order) => order.arrange(rows)?,
                None => rows,
            };
            let prepared = MacListPaste::prepare(self, selection, &rows)?;
            if prepared.version != version || pasteboard_version() != Some(version) {
                return Err(retired());
            }
            Ok(prepared)
        }

        /// UI check before reactivation. The caller owns the cancellation flag.
        pub fn macos_list_paste_current(&self, prepared: &MacListPaste) -> bool {
            prepared.selection.current(self)
        }

        pub fn macos_commit_list_paste(
            &self,
            prepared: MacListPaste,
            target: MacPasteTarget,
            cancelled: Arc<AtomicBool>,
        ) -> Result<(), String> {
            self.require_external_effects("commit list paste")?;
            if cancelled.load(Ordering::Acquire) || pasteboard_version() != Some(prepared.version) {
                return Err(retired());
            }
            prepared.deliver(
                self,
                &cancelled,
                || target.begin(),
                |version, press, gate| target.guarded(version, press, &gate),
            )
        }
    }
}

#[cfg(target_os = "macos")]
pub use native::{MacDragExport, MacListPaste};

#[cfg(test)]
#[path = "macos_list_paste_tests.rs"]
mod tests;
