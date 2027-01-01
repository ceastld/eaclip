//! One explicit action per Mac chooser. Only short summaries, ordering and
//! content receipts survive the load. No window or paste target lives here.
use super::*;
use crate::quick_paste;

const MAX_ROWS: usize = 256;
const SUMMARY_CHARS: usize = 4095;
const PAGE_CHARS: usize = 8192;
const RETIRED: crate::i18n::Text = crate::i18n::Text(
    "便捷粘贴已失效，请重新选择。",
    "Quick Paste expired. Select an item again.",
);
const CHANGED: crate::i18n::Text = crate::i18n::Text(
    "记录已变化，请重新选择。",
    "The item changed. Select it again.",
);
const BUSY: crate::i18n::Text = crate::i18n::Text(
    "剪贴板正忙，请稍后重试。",
    "The clipboard is busy. Try again shortly.",
);

#[derive(Clone, serde::Serialize)]
pub struct MacQuickRow {
    pub title: String,
    pub preview: String,
    pub source: String,
    pub kind: String,
    pub pinned: bool,
    pub number: i32,
    /// A mask applied to only the visible prefix could miss a secret.
    pub truncated: bool,
    /// Titles and process names have independent, smaller display limits.
    #[serde(skip)]
    pub preview_truncated: bool,
    /// Count original Finder entries, not lines of a possibly truncated preview.
    #[serde(skip)]
    pub file_count: u8,
}

// Offer a capability only; no destination string or local path goes to
// AppKit. A missing simulated-typing action still occupies the first slot.
fn row_slots(row: &MacQuickRow, slots: [&str; 2], reveal: bool) -> [u8; 2] {
    const PIN: u8 = 1;
    const OPEN_LINK: u8 = 2;
    const REVEAL: u8 = 3;
    let (automatic, open) = match row.kind.as_str() {
        "ImageClipItem" => ([Some(PIN), None], None),
        "FileClipItem" if reveal => ([Some(REVEAL), None], Some(REVEAL)),
        "TextClipItem" | "LinkClipItem" if !row.truncated && !row.preview_truncated
            && crate::macos_link::validated_url(&row.preview).is_some() =>
        {
            ([None, Some(OPEN_LINK)], Some(OPEN_LINK))
        }
        _ => return [0, 0],
    };
    let slots = slots.map(|slot| match slot.trim().to_ascii_lowercase().as_str() {
        "auto" | "open" | "simulate" => slot,
        _ => "none",
    });
    crate::overlay_row_actions::configured_slots(slots, automatic, None, open)
        .map(Option::unwrap_or_default)
}

fn display_char(ch: char, multiline: bool) -> char {
    match ch {
        '\n' | '\r' | '\t' if multiline => ch,
        c if c.is_control() => ' ',
        c => c,
    }
}

fn bounded(value: &str, max: usize, multiline: bool) -> (String, bool) {
    let mut chars = value.chars();
    let mut text: String = chars
        .by_ref()
        .take(max)
        .map(|ch| display_char(ch, multiline))
        .collect();
    let truncated = chars.next().is_some();
    if truncated {
        text.pop();
        text.push('…');
    }
    (text, truncated)
}

fn plain_body(item: &ClipRecord) -> Option<std::borrow::Cow<'_, str>> {
    use std::borrow::Cow;
    if !item.kind.is_text_like() {
        return None;
    }
    if let Some(body) = item.body_text.as_deref().filter(|s| !s.is_empty()) {
        return Some(Cow::Borrowed(body));
    }
    if matches!(item.kind, ClipKind::HtmlClipItem | ClipKind::QQRichTextItem) {
        return crate::clipboard::macos_rich::html_text(item.html_data.as_deref()?)
            .filter(|text| !text.is_empty())
            .map(Cow::Owned);
    }
    None
}

// The record is already in memory for receipt verification. Retain just
// one UTF-8 page, never a vector of all the pages or a second full body.
fn text_page(item: &ClipRecord, row: &MacQuickRow, page: usize) -> Option<(String, usize)> {
    if !row.preview_truncated || !row.truncated || item.kind.as_str() != row.kind {
        return None;
    }
    let body = plain_body(item)?;
    let (prefix, cut) = bounded(&body, SUMMARY_CHARS, true);
    if !cut || prefix != row.preview {
        return None;
    }
    let count = body.chars().count().div_ceil(PAGE_CHARS);
    if page >= count {
        return None;
    }
    let text = body
        .chars()
        .skip(page.checked_mul(PAGE_CHARS)?)
        .take(PAGE_CHARS)
        .map(|ch| display_char(ch, true))
        .collect();
    Some((text, count))
}

fn summary(item: &ClipRecord) -> Option<MacQuickRow> {
    let source = item.source_process_name.rsplit(['/', '\\']).next()?;
    let (source, short_source) = bounded(source, 95, false);
    let derived;
    let text;
    let (preview, title) = match item.kind {
        ClipKind::ImageClipItem => ("", tr("图片", "Image")),
        ClipKind::FileClipItem => {
            if item.file_paths.is_empty() || item.file_paths.len() > 50 {
                return None;
            }
            let names = item
                .file_paths
                .iter()
                .map(|raw| Path::new(raw).file_name()?.to_str())
                .collect::<Option<Vec<_>>>()?;
            derived = names.join("\n");
            (derived.as_str(), "")
        }
        kind if kind.is_text_like() => {
            text = plain_body(item)?;
            (text.as_ref(), item.title.as_deref().unwrap_or_default().trim())
        }
        _ => return None,
    };
    let (preview, short_preview) = bounded(preview, SUMMARY_CHARS, true);
    let (title, short_title) = if title.is_empty() {
        // The mask also sees the longer preview, including the title prefix.
        (bounded(preview.trim(), 199, false).0, false)
    } else {
        bounded(title, 199, false)
    };
    Some(MacQuickRow {
        title,
        preview,
        source,
        kind: item.kind.as_str().into(),
        pinned: item.is_top,
        number: 0,
        truncated: short_title || short_source || short_preview,
        preview_truncated: short_preview,
        file_count: if item.kind == ClipKind::FileClipItem { item.file_paths.len() as u8 } else { 0 },
    })
}

struct Candidate<A> {
    row: MacQuickRow,
    access: A,
    order: FifoCandidate,
    entry: macos_fifo::Entry,
    #[cfg(target_os = "macos")]
    storage_revision: Option<blake3::Hash>,
}

// Entry covers all serialized fields. The in-place document revision is
// intentionally not serialized and never travels with the preview model.
#[cfg(target_os = "macos")]
fn storage_revision(item: &ClipRecord) -> Option<blake3::Hash> {
    item.storage_revision.as_deref().map(|s| blake3::hash(s.as_bytes()))
}

// Read through the millisecond tie at each limit. Timestamps in the row
// documents are more precise than the SQLite index. Filter before clipping
// so hidden rows and commands cannot crowd out older usable records.
fn candidates<A>(
    store: &Mutex<AppStore>,
    hidden: &HashSet<String>,
    limit: i32,
    current: impl Fn() -> bool,
    eligible: impl Fn(&ClipRecord) -> Option<A>,
) -> Result<Vec<Candidate<A>>, String> {
    let keys = store.lock().list_clip_keys().map_err(|_| CHANGED.get())?;
    let mut result = Vec::new();
    for pinned in [false, true] {
        let capacity = if pinned {
            MAX_ROWS - result.len()
        } else {
            quick_paste::clamp_list_limit(limit) as usize
        };
        if capacity == 0 {
            break;
        }
        let mut rows = Vec::<Candidate<A>>::new();
        let mut iter = keys
            .iter()
            .filter(|k| {
                k.is_top == pinned
                    && !hidden.contains(&k.id)
                    && (k.kind.is_text_like()
                        || matches!(k.kind, ClipKind::ImageClipItem | ClipKind::FileClipItem))
            })
            .peekable();
        while let Some(key) = iter.peek() {
            if rows.len() >= capacity
                && key.create_ms < rows[capacity - 1].order.created_at.timestamp_millis()
            {
                break;
            }
            if !current() {
                return Err(RETIRED.get().into());
            }
            let ids: Vec<_> = iter.by_ref().take(12).map(|k| k.id.as_str()).collect();
            let items = store
                .lock()
                .list_clips_by_ids(&ids)
                .map_err(|_| CHANGED.get())?;
            for id in ids {
                let Some(item) = items.get(id) else { continue };
                if item.is_top != pinned {
                    continue;
                }
                let Some(access) = eligible(item) else {
                    continue;
                };
                let Some(row) = summary(item) else { continue };
                rows.push(Candidate {
                    row,
                    access,
                    order: fifo_candidate(item),
                    entry: macos_fifo::Entry::new(item)?,
                    #[cfg(target_os = "macos")]
                    storage_revision: storage_revision(item),
                });
            }
            rows.sort_by(|a, b| {
                b.order
                    .created_at
                    .cmp(&a.order.created_at)
                    .then_with(|| a.order.sub_index.cmp(&b.order.sub_index))
            });
            rows.truncate(capacity);
        }
        let count = rows.len();
        for (i, mut candidate) in rows.into_iter().enumerate() {
            candidate.row.number = (if pinned { count - i } else { i + 1 }) as i32;
            result.push(candidate);
        }
    }
    Ok(result)
}

#[cfg(target_os = "macos")]
pub use native::MacQuickSession;
#[cfg(target_os = "macos")]
pub(super) use native::Ticket;

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use crate::clipboard_payload::{pasteboard_version, PreparedClipboard};
    use crate::macos_file_preview::{can_reveal_member, classify, decode, Kind};
    use crate::settings_form::macos_quick_keys::codes;
    use macos_fifo::visible;

    impl HostInner {
        pub(in crate::host) fn macos_quick_keys_changing(&mut self, next: &QuickPasteConfig) {
            if next.enable_delete_shortcut != self.qp_config.enable_delete_shortcut
                || codes(next) != codes(&self.qp_config)
                || next.shortcut1_action != self.qp_config.shortcut1_action
                || next.shortcut2_action != self.qp_config.shortcut2_action
            {
                // A change back to the previous keys cannot revive a pending delete.
                self.qp.cancel_generation = self.qp.cancel_generation.wrapping_add(1);
            }
        }
    }

    fn key_snapshot(config: &QuickPasteConfig, generation: u64) -> u64 {
        // The short generation is only a panel refresh hint. Ticket::live
        // compares the full counter, including after a 16-bit rollover.
        let [d, f, prev, next, primary, secondary] = codes(config);
        (generation << 48) | u64::from_le_bytes([d, f, prev, next, primary, secondary, 0, 0])
    }

    fn bounded_html(kind: ClipKind, html: Option<String>) -> Option<String> {
        if !matches!(kind, ClipKind::HtmlClipItem | ClipKind::QQRichTextItem) {
            return None;
        }
        // The renderer enforces the 64 KiB markup budget separately from
        // embedded thumbnails. Never pass larger ordinary documents down.
        html.filter(|s| !s.is_empty() && s.len() <= 1024 * 1024 && !s.contains('\0')
            && (s.len() <= 64 * 1024 || s.as_bytes().windows(11)
                .any(|w| w.eq_ignore_ascii_case(b"data:image/"))))
    }

    pub(in crate::host) struct Ticket {
        cancelled: Arc<AtomicBool>,
        claimed: AtomicBool,
        version: i64,
        queue_token: Option<u64>,
        deadline: Instant,
        fifo_generation: u64,
        cancel_generation: u64,
        config: QuickPasteConfig,
        mask_sensitive: bool,
        mask_epoch: u64,
    }

    pub struct MacQuickSession {
        pub rows: Vec<MacQuickRow>,
        pub selected: usize,
        pub deadline: Instant,
        pub mask_sensitive: bool,
        pub can_arm: bool,
        pub can_delete: bool,
        pub key_snapshot: u64,
        /// One-based position of the head and total count at arm time.
        /// This is display data, never authority for a queue operation.
        pub queue_progress: Option<(u32, u32)>,
        ticket: Arc<Ticket>,
        order: Vec<FifoCandidate>,
        entries: Vec<macos_fifo::Entry>,
        storage_revisions: Vec<Option<blake3::Hash>>,
        access: Vec<Access>,
    }

    struct FilePreview {
        member: usize,
        stamp: macos_local_paths::Stamp,
        requested: AtomicBool,
    }

    #[derive(Default)]
    struct Access {
        row_image: Option<macos_local_paths::Stamp>,
        files: Vec<FilePreview>,
        reveal: Option<macos_local_paths::Stamp>,
    }

    impl Access {
        fn requested_files(&self) -> impl Iterator<Item = &FilePreview> {
            self.files.iter().filter(|file| file.requested.load(Ordering::Acquire))
        }
    }

    fn idle(inner: &HostInner) -> bool {
        !inner.macos_fifo.armed()
            && inner.fifo.as_ref().is_none_or(Vec::is_empty)
            && !inner.qp.overlay_visible
            && !inner.qp.commit_in_flight
    }

    impl Ticket {
        fn live(&self, inner: &HostInner) -> bool {
            std::ptr::eq(inner.macos_quick.as_ptr(), self)
                && !self.cancelled.load(Ordering::Acquire)
                && Instant::now() < self.deadline
                && inner.fifo_generation == self.fifo_generation
                && inner.qp.cancel_generation == self.cancel_generation
                && inner.config.mask_sensitive_text == self.mask_sensitive
                && inner.macos_mask_epoch == self.mask_epoch
        }

        fn current(&self, inner: &HostInner) -> bool {
            self.live(inner) && match self.queue_token {
                None => idle(inner),
                Some(token) => inner.macos_fifo.quick_entries(inner, token, self.version).is_some(),
            }
        }

        // A reserved delivery is busy, which deliberately invalidates all
        // further preview requests. Its original privacy and gesture guards
        // must still hold through the final accessibility press.
        pub(in crate::host) fn queue_gesture_current(&self, inner: &HostInner, token: u64) -> bool {
            self.queue_token == Some(token) && self.claimed.load(Ordering::Acquire)
                && self.live(inner) && !inner.qp.overlay_visible && !inner.qp.commit_in_flight
        }
    }

    fn eligible(paths: &AppPaths, item: &ClipRecord) -> Option<Access> {
        if item.id.trim().is_empty() || crate::clipboard_payload::require_output_projection(item).is_err() {
            return None;
        }
        let mut access = Access::default();
        let allowed = match item.kind {
            ClipKind::ImageClipItem => {
                let name = item.image_path.as_ref()?;
                let path = Path::new(name);
                path.starts_with(&paths.image_library)
                    && paths.is_allowed_image_content_file(path)
                    && item.content_hash.len() == 64
                    && item.content_hash.bytes().all(|c| c.is_ascii_hexdigit())
                    && macos_local_paths::open_for_reveal(path, true)
                        .is_some_and(|f| f.metadata().is_ok_and(|m| {
                            // Smaller budget for automatic list images. Large
                            // managed originals still have the selected preview.
                            if (1..=8 * 1024 * 1024).contains(&m.len()) {
                                access.row_image = macos_local_paths::Stamp::read(&f).ok();
                            }
                            (1..=crate::clipboard_sync::MAX_IMAGE_BYTES as u64).contains(&m.len())
                        }))
            }
            ClipKind::FileClipItem => {
                // Reuse the existing metadata-only handles. Never read image
                // data or retain a file descriptor while populating the list.
                let pins = macos_local_paths::pin_paths(&item.file_paths, None).ok()?;
                if let ([path], [pin]) = (item.file_paths.as_slice(), pins.as_slice()) {
                    if can_reveal_member(path) {
                        access.reveal = macos_local_paths::Stamp::read(pin).ok();
                    }
                }
                // The panel displays one base name per line. A hostile name
                // must not shift the correspondence between lines and files.
                if item.file_paths.iter().any(|path| {
                    Path::new(path).file_name().and_then(|n| n.to_str()).is_none_or(|name| {
                        name.is_empty() || name.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
                    })
                }) {
                    return Some(access);
                }
                for (member, (path, pin)) in item.file_paths.iter().zip(&pins).enumerate() {
                    if classify(path) == Some(Kind::Image)
                        && pin.metadata().is_ok_and(|m| {
                            m.is_file()
                                && (1..=crate::clipboard_sync::MAX_IMAGE_BYTES as u64)
                                    .contains(&m.len())
                        })
                    {
                        if let Ok(stamp) = macos_local_paths::Stamp::read(pin) {
                            access.files.push(FilePreview { member, stamp, requested: AtomicBool::new(false) });
                        }
                    }
                }
                true
            }
            kind => kind.is_text_like(),
        };
        allowed.then_some(access)
    }

    impl HostState {
        /// The settings recorder sees only four fields. Check the hidden
        /// assignments against the current profile without exposing them in UI.
        pub fn macos_quick_key_draft(&self) -> Option<(QuickPasteConfig, String)> {
            let inner = self.inner.try_lock()?;
            Some((inner.qp_config.clone(), inner.hotkeys.hotkey_quick_paste.clone()))
        }

        /// Sample before the AX snapshot or any worker hop. Never wait for
        /// a settings write or read a configuration file on the main thread.
        pub fn macos_quick_key_snapshot(&self) -> Option<u64> {
            let inner = self.inner.try_lock()?;
            Some(key_snapshot(&inner.qp_config, inner.qp.cancel_generation))
        }

        /// Sample synchronously at the key/menu event. Never read the contents.
        pub fn macos_quick_version() -> Option<i64> {
            pasteboard_version()
        }

        pub fn macos_quick_start(
            &self,
            version: i64,
            cancelled: Arc<AtomicBool>,
        ) -> Result<MacQuickSession, String> {
            let deadline = Instant::now() + Duration::from_secs(30);
            self.require_external_effects("start Mac quick paste")?;
            self.quick_load(version, cancelled, deadline, pasteboard_version)
        }

        /// Explicit held Option gesture only. Loading does not reserve or
        /// advance anything, and the menu never receives these rows.
        pub fn macos_quick_queue_start(
            &self, token: u64, version: i64, cancelled: Arc<AtomicBool>,
        ) -> Result<MacQuickSession, String> {
            self.require_external_effects("preview Mac paste queue")?;
            self.quick_load_for(Some(token), version, cancelled,
                Instant::now() + Duration::from_secs(30), pasteboard_version)
        }

        fn quick_load(
            &self,
            version: i64,
            cancelled: Arc<AtomicBool>,
            deadline: Instant,
            board: impl Fn() -> Option<i64>,
        ) -> Result<MacQuickSession, String> {
            self.quick_load_for(None, version, cancelled, deadline, board)
        }

        #[cfg(test)]
        pub(in crate::host) fn test_queue_load(
            &self, token: u64, version: i64, cancelled: Arc<AtomicBool>,
        ) -> Result<MacQuickSession, String> {
            self.quick_load_for(Some(token), version, cancelled,
                Instant::now() + Duration::from_secs(30), || Some(version))
        }

        fn quick_load_for(
            &self,
            queue_token: Option<u64>,
            version: i64,
            cancelled: Arc<AtomicBool>,
            deadline: Instant,
            board: impl Fn() -> Option<i64>,
        ) -> Result<MacQuickSession, String> {
            if version < 0 || board() != Some(version) {
                return Err(RETIRED.get().into());
            }
            let (ticket, store, paths, hidden, queue) = {
                let mut inner = self.inner.lock();
                if cancelled.load(Ordering::Acquire) || deadline <= Instant::now() {
                    return Err(RETIRED.get().into());
                }
                let queue = if let Some(token) = queue_token {
                    let entries = inner.macos_fifo.quick_entries(&inner, token, version)
                        .ok_or(RETIRED.get())?;
                    Some((entries.to_vec(), inner.fifo_total as u32))
                } else if !idle(&inner) {
                    return Err(tr(
                        "请先完成或取消连续粘贴。",
                        "Finish or cancel sequential paste first.",
                    )
                    .into());
                } else { None };
                let ticket = Arc::new(Ticket {
                    cancelled,
                    claimed: AtomicBool::new(false),
                    version,
                    queue_token,
                    deadline,
                    fifo_generation: inner.fifo_generation,
                    cancel_generation: inner.qp.cancel_generation,
                    config: inner.qp_config.clone(),
                    mask_sensitive: inner.config.mask_sensitive_text,
                    mask_epoch: inner.macos_mask_epoch,
                });
                inner.macos_quick = Arc::downgrade(&ticket);
                let mut hidden = inner.deferred_hidden.lock().clone();
                if let Some(clear) = &inner.pending_clear {
                    hidden.extend(clear.ids.iter().cloned());
                }
                (ticket, inner.store.clone(), inner.paths.clone(), hidden, queue)
            };
            let queue_progress = queue.as_ref().map(|(entries, total)| {
                (*total - entries.len() as u32 + 1, *total)
            });
            let list = if let Some((entries, _)) = queue {
                // Preserve the exact remaining suffix. Filtering, sorting or
                // falling back to recent history could paste the wrong field.
                let mut rows = Vec::with_capacity(entries.len());
                for entry in entries {
                    if hidden.contains(&entry.id) || !ticket.current(&self.inner.lock()) {
                        return Err(RETIRED.get().into());
                    }
                    let item = store.lock().get_clip(&entry.id).map_err(|_| CHANGED.get())?;
                    entry.check(&item)?;
                    let mut access = eligible(&paths, &item).ok_or(CHANGED.get())?;
                    // Retain any file identity captured before arming. A
                    // queue preview must not acquire new Finder permissions.
                    access.files.clear();
                    access.reveal = None;
                    let mut row = summary(&item).ok_or(CHANGED.get())?;
                    row.number = rows.len() as i32 + 1;
                    rows.push(Candidate {
                        row, access, entry, order: fifo_candidate(&item),
                        storage_revision: storage_revision(&item),
                    });
                }
                rows
            } else {
                candidates(
                    &store,
                    &hidden,
                    ticket.config.list_limit,
                    || ticket.current(&self.inner.lock()),
                    |item| eligible(&paths, item),
                )?
            };
            if board() != Some(version) {
                return Err(RETIRED.get().into());
            }
            let selected = {
                let inner = self.inner.lock();
                if !ticket.current(&inner) || list.iter().any(|row| !visible(&inner, &row.order.id))
                {
                    return Err(RETIRED.get().into());
                }
                if list.is_empty() {
                    return Err(tr(
                        "没有可用的便捷粘贴记录。",
                        "No items are available for Quick Paste.",
                    )
                    .into());
                }
                if queue_progress.is_some() {
                    0
                } else {
                    let (index, age) = inner
                        .qp
                        .remembered
                        .map(|m| (m.next_index, m.at.elapsed().as_secs_f64()))
                        .unwrap_or((i32::MIN, f64::MAX));
                    resolve_chord_selection_index(
                        0,
                        list.len() as i32,
                        inner.qp_config.remember_selection,
                        inner.qp_config.selection_memory_seconds,
                        index,
                        age,
                    )
                }
            };
            let key_snapshot = key_snapshot(&ticket.config, ticket.cancel_generation);
            let [delete, fifo, _, _] = (key_snapshot as u32).to_le_bytes();
            let mut session = MacQuickSession {
                rows: Vec::with_capacity(list.len()),
                selected,
                deadline,
                mask_sensitive: ticket.mask_sensitive,
                can_arm: queue_progress.is_none() && fifo != 0 && ticket.config.enable_fifo_shortcut,
                can_delete: queue_progress.is_none() && delete != 0 && ticket.config.enable_delete_shortcut,
                key_snapshot,
                queue_progress,
                ticket,
                order: Vec::with_capacity(list.len()),
                entries: Vec::with_capacity(list.len()),
                storage_revisions: Vec::with_capacity(list.len()),
                access: Vec::with_capacity(list.len()),
            };
            for item in list {
                session.rows.push(item.row);
                session.order.push(item.order);
                session.entries.push(item.entry);
                session.storage_revisions.push(item.storage_revision);
                session.access.push(item.access);
            }
            Ok(session)
        }

        /// A cancelled chooser may remember its selection, never advance it.
        /// Called before the UI sets its cancellation flag. No database or AX.
        pub fn macos_quick_remember(&self, session: &MacQuickSession, index: usize) {
            if let Some(mut inner) = self.inner.try_lock() {
                if !session.ticket.claimed.load(Ordering::Acquire) {
                    session.remember(&mut inner, index);
                }
            }
        }

        /// Automatic thumbnails are limited to managed image records.
        pub fn macos_quick_image(&self, session: &MacQuickSession, index: usize) -> Option<Vec<u8>> {
            self.require_external_effects("preview Mac quick paste").ok()?;
            session.image(self, index, pasteboard_version)
        }

        /// No Finder bytes or text-derived paths. Validate the exact receipt
        /// and inode after decoding and while the visible row stays on screen.
        pub fn macos_quick_row_unchanged(&self, session: &MacQuickSession, index: usize) -> bool {
            self.require_external_effects("preview Mac quick paste").is_ok()
                && session.row_unchanged(self, index, pasteboard_version)
        }

        /// Last, nonblocking main-thread gate for a completed thumbnail.
        pub fn macos_quick_row_current(&self, session: &MacQuickSession, index: usize) -> bool {
            session.can_preview_row(index)
                && pasteboard_version() == Some(session.ticket.version)
                && self.inner.try_lock().is_some_and(|inner| session.valid(&inner, index))
        }

        /// This explicit click never consumes the copy/paste operation. The
        /// original file identity remains binding even after collapsing it.
        pub fn macos_quick_request_file(&self, session: &MacQuickSession, index: usize, page: usize) -> bool {
            session.request_file(self, index, page, pasteboard_version)
        }

        /// Main thread. No file I/O, database access or blocking lock.
        pub fn macos_quick_file_current(&self, session: &MacQuickSession, index: usize) -> bool {
            session.file_current(self, index, pasteboard_version)
        }

        /// Worker only. A file name, encoded file or path never crosses into
        /// AppKit. The single latest request owns at most one 640px thumbnail.
        pub fn macos_quick_file_pixels(
            &self,
            session: &MacQuickSession,
            index: usize,
            page: usize,
            current: impl Fn() -> bool,
        ) -> Option<(u32, u32, Vec<u8>)> {
            self.allow_local_preview().ok()?;
            session.file_pixels(self, index, page, pasteboard_version, current)
        }

        /// Worker only. Recheck an already visible snapshot without reading
        /// file contents or granting access to a replacement path.
        pub fn macos_quick_file_unchanged(&self, session: &MacQuickSession, index: usize, page: usize) -> bool {
            self.allow_local_preview().is_ok()
                && session.file_unchanged(self, index, page, pasteboard_version)
        }

        /// Worker only, for an explicit Reveal click or armed slot. Unlike
        /// a history menu this gesture owns a quick ticket, not a list page.
        pub fn macos_quick_reveal(
            &self,
            session: &MacQuickSession,
            index: usize,
            received: Instant,
        ) -> Result<(), String> {
            self.allow_finder()?;
            if self.keyboard_input_qa || self.inner.lock().macos_isolated_core {
                return Err(RETIRED.get().into());
            }
            session.reveal_with(self, index, received, pasteboard_version, || {}, Self::run_finder)
        }

        /// Fetch only the selected record on the preview worker. Keep markup
        /// out of the chooser model and avoid projecting any resource paths.
        pub fn macos_quick_html(&self, session: &MacQuickSession, index: usize) -> Option<String> {
            self.require_external_effects("preview Mac quick paste").ok()?;
            session.html(self, index, pasteboard_version)
        }

        /// Worker only. The full record stays in the store layer. The UI
        /// receives the selected plain-text page and total number of pages.
        pub fn macos_quick_text_page(
            &self,
            session: &MacQuickSession,
            index: usize,
            page: usize,
        ) -> Option<(String, usize)> {
            self.require_external_effects("preview Mac quick paste").ok()?;
            session.read_text_page(self, index, page, pasteboard_version)
        }

        /// A queued reply may have waited on the main run loop. Do not
        /// block that loop on the database or on a busy UI-state lock.
        pub fn macos_quick_text_current(&self, session: &MacQuickSession, index: usize) -> bool {
            session.text_current(self, index, pasteboard_version)
        }

        /// Additional formatting for a previously authorized hover body.
        /// A replaced record cannot supply styles for a different message.
        pub fn macos_hover_html(
            &self,
            id: &str,
            favorite: bool,
            body: &str,
            request: &MacHoverRequest,
        ) -> Option<String> {
            self.require_external_effects("preview rich text").ok()?;
            if !request.authorize(self, id, favorite) {
                return None;
            }
            let current = || {
                let inner = self.inner.lock();
                request.permits_locked(self, &inner, id, favorite)
                    && (favorite || visible(&inner, id))
            };
            if body.is_empty() || body.chars().nth(2048).is_some() || !current() {
                return None;
            }
            let store = self.store();
            let (kind, plain, html) = if favorite {
                let db = store.lock();
                if !request.matches_store(&db) { return None; }
                let item = db.get_favor(id).ok()?;
                if item.is_folder {
                    return None;
                }
                (item.kind, item.body_text, item.html_data)
            } else {
                let item = store.lock().get_clip(id).ok()?;
                (item.kind, item.body_text, item.html_data)
            };
            if plain.as_deref() != Some(body) || !current() {
                return None;
            }
            bounded_html(kind, html)
        }

        /// Final main-thread gate after loading the selected original on a
        /// worker. A pin consumes the chooser without touching paste history.
        pub fn macos_quick_claim_pin(
            &self,
            session: &MacQuickSession,
            index: usize,
            received: Instant,
        ) -> Result<(), String> {
            if self.keyboard_input_qa {
                return Err(RETIRED.get().into());
            }
            session.claim_pin(self, index, received, pasteboard_version)
        }

        /// Validate the clicked preview on the worker before handing it back
        /// to AppKit. This action cannot consume or modify the clipboard.
        pub fn macos_quick_check_link(
            &self,
            session: &MacQuickSession,
            index: usize,
        ) -> Result<(), String> {
            self.require_external_effects("open a link from Quick Paste")?;
            if self.keyboard_input_qa || session.ticket.claimed.load(Ordering::Acquire)
                || pasteboard_version() != Some(session.ticket.version)
            {
                return Err(RETIRED.get().into());
            }
            let item = session.load_source(self, index)?;
            session.link_body(index, &item)?;
            session.check(self, index)
        }

        /// Final main-thread gate for an explicit Open click. Return only the
        /// original URL shown by this chooser, never an arbitrary input URI.
        pub fn macos_quick_claim_link(
            &self,
            session: &MacQuickSession,
            index: usize,
            received: Instant,
        ) -> Result<String, String> {
            if self.keyboard_input_qa {
                return Err(RETIRED.get().into());
            }
            session.claim_link(self, index, received, pasteboard_version)
        }

        /// Pass None only for an explicit copy. A failed paste never falls
        /// back to copying into a new context or to a different receiver.
        pub fn macos_quick_commit(
            &self,
            session: &MacQuickSession,
            index: usize,
            target: Option<MacPasteTarget>,
            received: Instant,
        ) -> Result<(), String> {
            session.claim(self, index, true)?;
            self.require_external_effects("commit Mac quick paste")?;
            if received.elapsed() > Duration::from_millis(300)
                || pasteboard_version() != Some(session.ticket.version)
            {
                return Err(RETIRED.get().into());
            }
            if let Some(target) = &target {
                session.check(self, index)?;
                target.begin()?;
            }
            let item = session.load(self, index)?;
            let handles = if item.kind == ClipKind::FileClipItem {
                macos_local_paths::pin_paths(&item.file_paths, None)?
            } else {
                vec![]
            };
            let prepared = self.prepare_macos_record(&item, Some(&item.content_hash))?;
            session.publish(self, index, received, prepared, &handles, target)?;
            session.remember(&mut self.inner.lock(), (index + 1) % session.entries.len());
            self.touch_clip_usage(&item.id);
            Ok(())
        }

        pub fn macos_quick_arm(&self, session: &MacQuickSession, index: usize) -> Result<(), String> {
            session.claim(self, index, false)?;
            self.require_external_effects("arm Mac quick paste")?;
            session.arm(self, index, pasteboard_version)
        }

        pub fn macos_quick_delete(
            &self,
            session: &MacQuickSession,
            index: usize,
            received: Instant,
        ) -> Result<(), String> {
            self.require_external_effects("delete from Mac quick paste")?;
            session.delete(self, index, received, pasteboard_version)
        }
    }

    impl MacQuickSession {
        /// Display suggestions for the two configurable keyboard slots.
        /// A physical key and a painted action are both required by the panel.
        pub fn row_actions(&self, index: usize) -> [u8; 2] {
            let Some(row) = self.rows.get(index) else { return [0, 0] };
            if self.queue_token().is_some() || self.mask_sensitive || self.ticket.mask_sensitive {
                return [0, 0];
            }
            let cfg = &self.ticket.config;
            row_slots(row, [&cfg.shortcut1_action, &cfg.shortcut2_action], self.can_reveal_file(index))
        }

        pub fn can_reveal_file(&self, index: usize) -> bool {
            self.queue_token().is_none() && !self.mask_sensitive && !self.ticket.mask_sensitive
                && self.access.get(index).is_some_and(|a| a.reveal.is_some())
                && self.rows.get(index).is_some_and(|row| {
                    row.kind == "FileClipItem" && row.file_count == 1
                        && !row.truncated && !row.preview_truncated
                })
        }

        fn reveal_with(
            &self,
            host: &HostState,
            index: usize,
            received: Instant,
            board: impl Fn() -> Option<i64>,
            after_pin: impl FnOnce(),
            run: impl FnOnce(std::process::Command) -> Result<(), String>,
        ) -> Result<(), String> {
            let fresh = || received.elapsed() < Duration::from_secs(5)
                && !self.ticket.claimed.load(Ordering::Acquire)
                && board() == Some(self.ticket.version);
            if !self.can_reveal_file(index) || !fresh() {
                return Err(RETIRED.get().into());
            }
            let store = host.store();
            let item = self.load_source(host, index)?;
            crate::clipboard_payload::require_output_projection(&item)?;
            let [path] = item.file_paths.as_slice() else {
                return Err(CHANGED.get().into());
            };
            if item.kind != ClipKind::FileClipItem || !can_reveal_member(path)
                || Path::new(path).file_name().and_then(|n| n.to_str()) != Some(self.rows[index].preview.as_str())
            {
                return Err(CHANGED.get().into());
            }
            // Stamp was taken from the metadata-only handle at menu load.
            // Check the same file or directory, without reading its contents.
            let stamp = self.access[index].reveal.as_ref().ok_or(CHANGED.get())?;
            let pin = macos_local_paths::pin_paths(&item.file_paths, None)?
                .pop().ok_or(CHANGED.get())?;
            if &macos_local_paths::Stamp::read(&pin)? != stamp {
                return Err(CHANGED.get().into());
            }
            let command = HostState::finder_selection(&item.file_paths);
            after_pin();
            self.load_source(host, index)?;
            macos_local_paths::verify_pin(path, &pin).map_err(|_| CHANGED.get())?;
            if &macos_local_paths::Stamp::read(&pin)? != stamp || !fresh() {
                return Err(CHANGED.get().into());
            }
            {
                let inner = host.inner.try_lock().ok_or(BUSY.get())?;
                if !Arc::ptr_eq(&store, &inner.store) || !self.valid(&inner, index)
                    || self.ticket.claimed.swap(true, Ordering::AcqRel)
                {
                    return Err(RETIRED.get().into());
                }
            }
            // A failed launch still consumes this gesture: there is never a
            // fallback to pasting, selecting a different row, or a second try.
            run(command)
        }

        pub(in crate::host) fn queue_token(&self) -> Option<u64> {
            self.ticket.queue_token
        }

        pub(in crate::host) fn claim_queue(
            &self, inner: &HostInner, index: usize, entry: &macos_fifo::Entry, token: u64, board: i64,
        ) -> Result<Arc<Ticket>, String> {
            if self.queue_token() != Some(token) || self.ticket.version != board
                || self.entries.get(index) != Some(entry) || !self.valid(inner, index)
                || self.ticket.claimed.swap(true, Ordering::AcqRel)
            {
                return Err(RETIRED.get().into());
            }
            Ok(self.ticket.clone())
        }

        pub fn can_preview_row(&self, index: usize) -> bool {
            !self.ticket.mask_sensitive && !self.mask_sensitive
                && !self.ticket.claimed.load(Ordering::Acquire)
                && self.access.get(index).is_some_and(|a| a.row_image.is_some())
                && self.rows.get(index).is_some_and(|row| row.kind == "ImageClipItem")
        }

        fn row_unchanged(&self, host: &HostState, index: usize, board: impl Fn() -> Option<i64>) -> bool {
            if !self.can_preview_row(index) || board() != Some(self.ticket.version) {
                return false;
            }
            let Ok(item) = self.load_source(host, index) else { return false };
            item.kind == ClipKind::ImageClipItem
                && storage_revision(&item) == self.storage_revisions[index]
                && item.image_path.as_deref().is_some_and(|path| {
                    self.access[index].row_image.as_ref().is_some_and(|stamp| stamp.verify(Path::new(path)).is_ok())
                })
                && self.check(host, index).is_ok()
                && !self.ticket.claimed.load(Ordering::Acquire)
                && board() == Some(self.ticket.version)
        }

        fn valid(&self, inner: &HostInner, index: usize) -> bool {
            self.ticket.current(inner) && self.order.get(index).is_some_and(|row| visible(inner, &row.id))
        }

        fn check(&self, host: &HostState, index: usize) -> Result<(), String> {
            if !self.valid(&host.inner.lock(), index) {
                return Err(RETIRED.get().into());
            }
            Ok(())
        }

        fn remember(&self, inner: &mut HostInner, index: usize) {
            if self.queue_token().is_none() && self.valid(inner, index)
                && inner.qp_config.remember_selection
                && inner.qp_config.selection_memory_seconds > 0
            {
                inner.qp.remembered = Some(QuickPasteSelectionMemory {
                    next_index: index as i32,
                    session_revision: inner.qp.session_revision,
                    at: Instant::now(),
                });
            }
        }

        fn claim(&self, host: &HostState, index: usize, remember: bool) -> Result<(), String> {
            let mut inner = host.inner.lock();
            if self.queue_token().is_some() || !self.ticket.current(&inner)
                || index >= self.order.len()
                || self.ticket.claimed.swap(true, Ordering::AcqRel)
                || !visible(&inner, &self.order[index].id)
            {
                return Err(RETIRED.get().into());
            }
            if remember {
                self.remember(&mut inner, index);
            }
            Ok(())
        }

        fn load_source(&self, host: &HostState, index: usize) -> Result<ClipRecord, String> {
            self.check(host, index)?;
            let item = host
                .store()
                .lock()
                .get_clip(&self.order[index].id)
                .map_err(|_| CHANGED.get())?;
            self.entries[index]
                .check(&item)
                .map_err(|_| CHANGED.get())?;
            Ok(item)
        }

        fn load(&self, host: &HostState, index: usize) -> Result<ClipRecord, String> {
            let item = self.load_source(host, index)?;
            let item = host.project_output_clip(&item)?;
            crate::clipboard_payload::require_output_projection(&item)?;
            self.check(host, index)?;
            Ok(item)
        }

        fn claim_pin(
            &self,
            host: &HostState,
            index: usize,
            received: Instant,
            board: impl Fn() -> Option<i64>,
        ) -> Result<(), String> {
            if self.queue_token().is_some() || !self.rows.get(index).is_some_and(|row| row.kind == "ImageClipItem")
                || board() != Some(self.ticket.version)
            {
                return Err(RETIRED.get().into());
            }
            let inner = host.inner.try_lock().ok_or(BUSY.get())?;
            if inner.macos_isolated_core
                || !self.valid(&inner, index)
                || received.elapsed() > Duration::from_secs(5)
                || self.ticket.claimed.swap(true, Ordering::AcqRel)
            {
                return Err(RETIRED.get().into());
            }
            Ok(())
        }

        fn link_body(&self, index: usize, item: &ClipRecord) -> Result<&str, String> {
            let row = self.rows.get(index).ok_or(RETIRED.get())?;
            if self.queue_token().is_some() || row.truncated
                || self.order.get(index).is_none_or(|entry| entry.id != item.id)
                || self.storage_revisions.get(index) != Some(&storage_revision(item))
                || !matches!(item.kind, ClipKind::TextClipItem | ClipKind::LinkClipItem)
                || row.kind != item.kind.as_str()
                || item.body_text.as_deref() != Some(row.preview.as_str())
                || crate::macos_link::validated_url(&row.preview).is_none()
            {
                return Err(CHANGED.get().into());
            }
            Ok(&row.preview)
        }

        fn claim_link(
            &self,
            host: &HostState,
            index: usize,
            received: Instant,
            board: impl Fn() -> Option<i64>,
        ) -> Result<String, String> {
            let fresh = || received.elapsed() < Duration::from_secs(5)
                && !self.ticket.claimed.load(Ordering::Acquire);
            if !fresh() || board() != Some(self.ticket.version) {
                return Err(RETIRED.get().into());
            }
            let store = {
                let inner = host.inner.try_lock().ok_or(BUSY.get())?;
                if inner.macos_isolated_core || !self.valid(&inner, index) {
                    return Err(RETIRED.get().into());
                }
                inner.store.clone()
            };
            // A queued main-thread callback may outlive the row that the
            // worker inspected. Fail closed if a writer owns the database.
            let db = store.try_lock().ok_or(BUSY.get())?;
            let item = db.get_clip(&self.order[index].id).map_err(|_| CHANGED.get())?;
            let body = self.link_body(index, &item)?;
            self.entries[index].check(&item).map_err(|_| CHANGED.get())?;
            if board() != Some(self.ticket.version) {
                return Err(RETIRED.get().into());
            }
            let inner = host.inner.try_lock().ok_or(BUSY.get())?;
            if !fresh() || !Arc::ptr_eq(&store, &inner.store) || inner.macos_isolated_core
                || !self.valid(&inner, index)
                || self.ticket.claimed.swap(true, Ordering::AcqRel)
            {
                return Err(RETIRED.get().into());
            }
            Ok(body.to_owned())
        }

        pub fn can_preview_file(&self, index: usize) -> bool {
            self.queue_token().is_none() && !self.ticket.mask_sensitive
                && !self.mask_sensitive
                && self.access.get(index).is_some_and(|a| !a.files.is_empty())
                && self.rows.get(index).is_some_and(|row| {
                    row.kind == "FileClipItem" && !row.truncated && !row.preview_truncated
                })
        }

        /// Ordered offsets within the original record. Only the row's
        /// display labels and these offsets are shared with the panel.
        pub fn file_preview_members(&self, index: usize) -> Vec<usize> {
            if !self.can_preview_file(index) {
                return Vec::new();
            }
            self.access[index].files.iter().map(|f| f.member).collect()
        }

        fn file_current(
            &self,
            host: &HostState,
            index: usize,
            board: impl Fn() -> Option<i64>,
        ) -> bool {
            self.can_preview_file(index)
                && !self.ticket.claimed.load(Ordering::Acquire)
                && board() == Some(self.ticket.version)
                && host
                    .inner
                    .try_lock()
                    .is_some_and(|inner| self.valid(&inner, index))
        }

        fn request_file(
            &self,
            host: &HostState,
            index: usize,
            page: usize,
            board: impl Fn() -> Option<i64>,
        ) -> bool {
            if !self.file_current(host, index, board) {
                return false;
            }
            let Some(file) = self.access[index].files.get(page) else { return false };
            file.requested.store(true, Ordering::Release);
            true
        }

        fn file_source(&self, host: &HostState, index: usize, page: usize) -> Option<String> {
            let file = self.access.get(index)?.files.get(page)?;
            if !file.requested.load(Ordering::Acquire) {
                return None;
            }
            let item = self.load_source(host, index).ok()?;
            crate::clipboard_payload::require_output_projection(&item).ok()?;
            let path = item.file_paths.get(file.member)?;
            let row = self.rows.get(index)?;
            if item.kind != ClipKind::FileClipItem
                || self.storage_revisions.get(index)? != &storage_revision(&item)
                || classify(path) != Some(Kind::Image)
                || item.file_paths.len() != usize::from(row.file_count)
                || Path::new(path).file_name()?.to_str()? != row.preview.split('\n').nth(file.member)?
            {
                return None;
            }
            Some(path.clone())
        }

        // A transient UI lock should not make a visible thumbnail disappear.
        // Only the worker waits for it, never while holding the store.
        fn file_worker_current(
            &self,
            host: &HostState,
            index: usize,
            board: impl Fn() -> Option<i64>,
        ) -> bool {
            self.can_preview_file(index)
                && !self.ticket.claimed.load(Ordering::Acquire)
                && board() == Some(self.ticket.version)
                && self.check(host, index).is_ok()
        }

        fn file_unchanged(
            &self,
            host: &HostState,
            index: usize,
            page: usize,
            board: impl Fn() -> Option<i64>,
        ) -> bool {
            if !self.file_worker_current(host, index, &board) {
                return false;
            }
            let Some(path) = self.file_source(host, index, page) else {
                return false;
            };
            self.access[index].files[page].stamp.verify(Path::new(&path)).is_ok()
                && self.file_worker_current(host, index, board)
        }

        fn file_pixels(
            &self,
            host: &HostState,
            index: usize,
            page: usize,
            board: impl Fn() -> Option<i64>,
            current: impl Fn() -> bool,
        ) -> Option<(u32, u32, Vec<u8>)> {
            let active = || current() && self.file_worker_current(host, index, &board);
            if !active() {
                return None;
            }
            let raw = self.file_source(host, index, page)?;
            let path = Path::new(&raw);
            let stamp = &self.access[index].files.get(page)?.stamp;
            let pin = macos_local_paths::pin_paths(std::slice::from_ref(&raw), Some(false))
                .ok()?
                .pop()?;
            if &macos_local_paths::Stamp::read(&pin).ok()? != stamp || !active() {
                return None;
            }
            let bytes = macos_local_paths::read_pinned_preview(
                path,
                &pin,
                crate::clipboard_sync::MAX_IMAGE_BYTES,
            )?;
            if !active() || &macos_local_paths::Stamp::read(&pin).ok()? != stamp {
                return None;
            }
            let pixels = decode::still_pixels(bytes, path, 640)?;
            if !current() || !self.file_unchanged(host, index, page, &board) || !current() {
                return None;
            }
            Some((pixels.width(), pixels.height(), pixels.into_raw()))
        }

        fn text_current(
            &self,
            host: &HostState,
            index: usize,
            board: impl Fn() -> Option<i64>,
        ) -> bool {
            !self.ticket.mask_sensitive
                && !self.mask_sensitive
                && !self.ticket.claimed.load(Ordering::Acquire)
                && self.rows.get(index).is_some_and(|row| row.preview_truncated)
                && board() == Some(self.ticket.version)
                && host.inner.try_lock().is_some_and(|inner| self.valid(&inner, index))
        }

        fn read_text_page(
            &self,
            host: &HostState,
            index: usize,
            page: usize,
            board: impl Fn() -> Option<i64>,
        ) -> Option<(String, usize)> {
            if !self.text_current(host, index, &board) {
                return None;
            }
            let load = || {
                let item = self.load_source(host, index).ok()?;
                (self.storage_revisions.get(index)? == &storage_revision(&item)).then_some(item)
            };
            let result = text_page(&load()?, &self.rows[index], page)?;
            // A tail edit can preserve the whole visible prefix. Check the
            // original record receipt again after scanning a large body.
            load()?;
            self.text_current(host, index, board).then_some(result)
        }

        fn html(&self, host: &HostState, index: usize, board: impl Fn() -> Option<i64>) -> Option<String> {
            let row = self.rows.get(index)?;
            let active = || {
                !self.ticket.claimed.load(Ordering::Acquire)
                    && self.check(host, index).is_ok()
                    && board() == Some(self.ticket.version)
            };
            if row.truncated || !matches!(row.kind.as_str(), "HtmlClipItem" | "QQRichTextItem")
                || !active()
            {
                return None;
            }
            let item = self.load_source(host, index).ok()?;
            let html = bounded_html(item.kind, item.html_data)?;
            active().then_some(html)
        }

        fn image(&self, host: &HostState, index: usize, board: impl Fn() -> Option<i64>) -> Option<Vec<u8>> {
            let active = || {
                !self.ticket.claimed.load(Ordering::Acquire)
                    && self.check(host, index).is_ok()
                    && board() == Some(self.ticket.version)
            };
            if !active() {
                return None;
            }
            let item = self.load(host, index).ok()?;
            let bytes = host
                .read_macos_managed_image(&item, Some(&item.content_hash))
                .ok()?;
            self.load(host, index).ok()?;
            active().then_some(bytes)
        }

        fn publish(
            &self,
            host: &HostState,
            index: usize,
            received: Instant,
            prepared: PreparedClipboard,
            handles: &[std::fs::File],
            target: Option<MacPasteTarget>,
        ) -> Result<(), String> {
            let _operation = host.clipboard_operation.try_lock().ok_or(BUSY.get())?;
            let fresh = || received.elapsed() < Duration::from_secs(10);
            let verify = || -> Result<(), String> {
                let item = self.load(host, index)?;
                if item.kind == ClipKind::FileClipItem {
                    if handles.len() != item.file_paths.len() {
                        return Err(CHANGED.get().into());
                    }
                    for (handle, path) in handles.iter().zip(&item.file_paths) {
                        macos_local_paths::verify_pin(path, handle).map_err(|_| CHANGED.get())?;
                    }
                    for file in self.access[index].requested_files() {
                        let handle = handles.get(file.member).ok_or(CHANGED.get())?;
                        if macos_local_paths::Stamp::read(handle)? != file.stamp {
                            return Err(CHANGED.get().into());
                        }
                    }
                }
                self.check(host, index)
            };
            // The last gate runs synchronously after AX checks. It must not
            // wait for the database, another input operation or a host lock.
            let gate = || {
                fresh()
                    && host
                        .inner
                        .try_lock()
                        .is_some_and(|inner| self.valid(&inner, index))
            };
            let version = prepared.write_macos_if_unchanged(self.ticket.version, || {
                if let Some(target) = &target {
                    target.guarded(self.ticket.version, false, &gate)?;
                }
                // Recheck the document and files after the potentially slow
                // AX queries, then let AppKit compare the original version.
                verify()?;
                if !gate() {
                    return Err(RETIRED.get().into());
                }
                Ok(())
            })?;
            if let Some(target) = target {
                verify()?;
                target.guarded(version, true, &gate)?;
            }
            Ok(())
        }

        // D consumes this chooser just like a copy or paste. Never delete by
        // the position of a row in a freshly loaded list.
        fn delete(
            &self,
            host: &HostState,
            index: usize,
            received: Instant,
            board: impl Fn() -> Option<i64>,
        ) -> Result<(), String> {
            self.claim(host, index, false)?;
            if !self.can_delete || !self.ticket.config.enable_delete_shortcut || board() != Some(self.ticket.version) {
                return Err(RETIRED.get().into());
            }
            let id = &self.order[index].id;
            let store = host.store();
            // Never hold the host lock while waiting for a writer. The final
            // gate can still roll back a stale or cancelled gesture.
            let current = || {
                board() == Some(self.ticket.version)
                    && received.elapsed() <= Duration::from_millis(500)
                    && host.inner.try_lock().is_some_and(|inner| {
                        Arc::ptr_eq(&store, &inner.store)
                            && inner.qp_config.enable_delete_shortcut
                            && self.valid(&inner, index)
                    })
            };
            let deleted = store
                .try_lock()
                .ok_or(BUSY.get())?
                .delete_clip_if_current(id, |item| self.entries[index].check(item).is_ok(), current)
                .map_err(|_| CHANGED.get())?;
            if !deleted {
                return Err(RETIRED.get().into());
            }
            let mut inner = host.inner.lock();
            if std::ptr::eq(inner.macos_quick.as_ptr(), self.ticket.as_ref()) {
                inner.qp.remembered = None;
            }
            drop(inner);
            host.emit_clip_changed(&[], std::slice::from_ref(id));
            Ok(())
        }

        fn arm(&self, host: &HostState, index: usize, board: impl Fn() -> Option<i64>) -> Result<(), String> {
            let cfg = &self.ticket.config;
            self.check(host, index)?;
            if !self.can_arm || !cfg.enable_fifo_shortcut || board() != Some(self.ticket.version) {
                return Err(RETIRED.get().into());
            }
            let ids = infer_from_endpoint(
                &self.order,
                &self.order[index].id,
                cfg.burst_gap_seconds.max(0) as u32,
                cfg.max_queue_length.max(1) as usize,
                true,
            );
            let paths = host.inner.lock().paths.clone();
            let mut entries = Vec::with_capacity(ids.len());
            for id in &ids {
                let position = self
                    .order
                    .iter()
                    .position(|row| &row.id == id)
                    .ok_or(CHANGED.get())?;
                let item = self.load(host, position)?;
                let access = eligible(&paths, &item).ok_or(CHANGED.get())?;
                let mut entry = self.entries[position].clone();
                let original = &self.access[position];
                for file in original.requested_files() {
                    if !access.files.iter().any(|f| f.member == file.member && f.stamp == file.stamp) {
                        return Err(CHANGED.get().into());
                    }
                    entry.previewed_files.push((file.member, file.stamp.clone()));
                }
                entries.push(entry);
            }
            let queue = macos_fifo::Queue::from_verified(entries, Some(self.ticket.version))?;
            let _operation = host.clipboard_operation.try_lock().ok_or(BUSY.get())?;
            if board() != Some(self.ticket.version) {
                return Err(RETIRED.get().into());
            }
            let mut inner = host.inner.lock();
            if !self.ticket.current(&inner)
                || !inner.qp_config.enable_fifo_shortcut
                || ids.iter().any(|id| !visible(&inner, id))
            {
                return Err(RETIRED.get().into());
            }
            HostState::qp_retire_fifo_session_locked(&mut inner);
            inner.fifo_generation = inner.fifo_generation.wrapping_add(1);
            inner.fifo_total = ids.len() as i32;
            inner.fifo = Some(ids);
            inner.fifo_last_activity = Some(Instant::now());
            inner.macos_fifo.arm(queue);
            Ok(())
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::clipboard_payload::private_search_record;

        const VERSION: i64 = (1_i64 << 32) + 9;

        fn fixture() -> (tempfile::TempDir, HostState) {
            crate::clipboard::force_headless(true);
            let root = super::super::test_root();
            let paths = AppPaths::from_data_root(root.path().to_owned());
            let host = HostState::open_isolated_visual(paths, 29065).unwrap();
            (root, host)
        }

        fn open(host: &HostState, board: i64) -> MacQuickSession {
            host.quick_load(
                board,
                Arc::new(AtomicBool::new(false)),
                Instant::now() + Duration::from_secs(30),
                || Some(board),
            )
            .unwrap()
        }

        #[test]
        fn macos_quick_session_is_bound_cancelable_and_remembers_only_the_current_selection() {
            fn shareable<T: Send + Sync>() {}
            shareable::<MacQuickSession>();
            let (_root, host) = fixture();
            let (_other, other) = fixture();
            let items = super::super::samples(3);
            host.store().lock().insert_clips(&items).unwrap();
            host.inner.lock().config.mask_sensitive_text = true;
            let cancel = Arc::new(AtomicBool::new(false));
            assert_eq!(HostState::macos_quick_version(), None);
            assert!(host.macos_quick_start(VERSION, cancel.clone()).is_err());
            assert!(host
                .quick_load(VERSION, cancel.clone(), Instant::now(), || Some(VERSION))
                .is_err());
            assert!(host
                .quick_load(VERSION, cancel, Instant::now() + Duration::from_secs(1), || Some(
                    VERSION as u32 as i64
                ))
                .is_err());
            let first = open(&host, VERSION);
            assert!(first.mask_sensitive);
            assert!(first.claim(&other, 0, false).is_err());
            assert!(first.claim(&host, first.rows.len(), false).is_err());
            host.macos_quick_remember(&first, 2);
            let second = open(&host, VERSION);
            assert_eq!(second.selected, 2);
            assert!(first.claim(&host, 0, false).is_err());
            second.ticket.cancelled.store(true, Ordering::Release);
            assert!(second.claim(&host, 2, true).is_err());
            {
                let mut inner = host.inner.lock();
                inner.qp.remembered.as_mut().unwrap().at = Instant::now() - Duration::from_secs(11);
            }
            let third = open(&host, VERSION);
            assert_eq!(third.selected, 0);
            host.inner
                .lock()
                .deferred_hidden
                .lock()
                .insert(items[0].id.clone());
            assert!(third.claim(&host, 0, true).is_err());
            let fourth = open(&host, VERSION);
            assert_eq!(fourth.rows.len(), 2);
            assert!(host.macos_quick_commit(&fourth, 0, None, Instant::now()).is_err());
            assert!(fourth.claim(&host, 0, false).is_err());
        }

        #[test]
        fn macos_quick_keys_host_validates_before_persisting_and_reloads_the_same_map() {
            let (root, host) = fixture();
            let save = |values| host.settings_form_update(&serde_json::json!({
                "configId":"quickPaste", "values":values,
            }));
            save(serde_json::json!({
                "QuickPasteDeleteKey":"F12","QuickPasteNextKey":"Z",
                "QuickPastePrimaryKey":"A","QuickPasteSecondaryKey":"F20"
            })).unwrap();
            let snapshot = host.macos_quick_key_snapshot().unwrap();
            assert_eq!(snapshot.to_le_bytes()[..6], [0x7b, b'F', b'Q', b'Z', b'A', 0x83]);
            assert!(save(serde_json::json!({"QuickPasteNextKey":"F12"})).is_err());
            assert!(save(serde_json::json!({"QuickPasteNextKey":"E"})).is_err());
            assert!(save(serde_json::json!({"QuickPastePrimaryKey":"F20"})).is_err());
            assert_eq!(host.macos_quick_key_snapshot(), Some(snapshot));
            drop(host);
            let paths = AppPaths::from_data_root(root.path().to_owned());
            let reopened = HostState::open_isolated_visual(paths, 29065).unwrap();
            let reloaded = reopened.macos_quick_key_snapshot().unwrap();
            assert_eq!(reloaded.to_le_bytes()[..6], snapshot.to_le_bytes()[..6]);
        }

        #[test]
        fn macos_quick_keys_full_generation_guards_actions_after_snapshot_wrap_and_policy_changes() {
            let (_root, host) = fixture();
            host.store().lock().insert_clips(&samples(1)).unwrap();
            let session = open(&host, VERSION);
            host.inner.lock().qp.cancel_generation += 1 << 16;
            assert_eq!(host.macos_quick_key_snapshot(), Some(session.key_snapshot));
            assert!(!session.valid(&host.inner.lock(), 0));
            let fresh = open(&host, VERSION);
            let mut inner = host.inner.lock();
            let mut cfg = inner.qp_config.clone();
            cfg.shortcut2_action = "None".into();
            inner.macos_quick_keys_changing(&cfg);
            assert!(!fresh.valid(&inner, 0));
        }

        #[test]
        fn macos_quick_keys_change_retires_delete_and_queue_even_after_restore() {
            let (_root, host) = fixture();
            host.store().lock().insert_clips(&samples(2)).unwrap();
            let session = open(&host, VERSION);
            assert_eq!(host.macos_quick_key_snapshot(), Some(session.key_snapshot));
            let change = |key: &str| {
                let mut inner = host.inner.lock();
                let mut next = inner.qp_config.clone();
                next.action_keys.delete = key.into();
                inner.macos_quick_keys_changing(&next);
                inner.qp_config = next;
            };
            change("D");
            assert!(session.valid(&host.inner.lock(), 1));
            change("J");
            change("D");
            assert_ne!(host.macos_quick_key_snapshot(), Some(session.key_snapshot));
            assert!(!session.valid(&host.inner.lock(), 1));
            assert!(session.delete(&host, 1, Instant::now(), || Some(VERSION)).is_err());
            change("D1");
            let session = open(&host, VERSION);
            assert!(!session.can_delete);
            assert!(session.delete(&host, 1, Instant::now(), || Some(VERSION)).is_err());
            assert!(host.store().lock().get_clip(&session.order[1].id).is_ok());
            let session = open(&host, VERSION);
            change("Z");
            assert!(session.arm(&host, 1, || Some(VERSION)).is_err());
        }

        #[test]
        fn macos_quick_delete_consumes_only_the_visible_original_revision() {
            let (_root, host) = fixture();
            let items = samples(2);
            for item in &items {
                host.store().lock().insert_clip(item, true).unwrap();
            }
            for case in 0..9 {
                host.inner.lock().qp_config.enable_delete_shortcut = case != 0;
                let session = open(&host, VERSION);
                assert_eq!(session.can_delete, case != 0);
                let id = &session.order[1].id;
                let mut board = VERSION;
                let mut received = Instant::now();
                match case {
                    0 => host.inner.lock().qp_config.enable_delete_shortcut = true,
                    1 => host.inner.lock().qp_config.enable_delete_shortcut = false,
                    2 => board += 1,
                    3 => received -= Duration::from_secs(1),
                    4 => session.ticket.cancelled.store(true, Ordering::Release),
                    5 => {
                        host.inner.lock().deferred_hidden.lock().insert(id.clone());
                    }
                    6 => {
                        let mut item = host.store().lock().get_clip(id).unwrap();
                        item.is_top = !item.is_top;
                        host.store().lock().save_clip(&item).unwrap();
                    }
                    _ => {}
                }
                let reads = std::cell::Cell::new(0);
                let result = session.delete(&host, 1, received, || {
                    reads.set(reads.get() + 1);
                    Some(if case == 7 && reads.get() > 1 { board + 1 } else { board })
                });
                assert_eq!(result.is_ok(), case == 8, "case {case}");
                assert!(session.claim(&host, 1, true).is_err());
                assert!(host.store().lock().get_clip(&session.order[0].id).is_ok());
                assert_eq!(host.store().lock().get_clip(id).is_ok(), case != 8);
                host.inner.lock().deferred_hidden.lock().remove(id);
            }
            assert_eq!(open(&host, VERSION).rows.len(), 1);
        }

        #[test]
        fn macos_quick_publish_checks_rich_content_and_private_board_exactly_once() {
            let (_root, host) = fixture();
            let mut item = ClipRecord::new_text("text", "fixture");
            item.kind = ClipKind::HtmlClipItem;
            item.html_data = Some("<b>text</b>".into());
            host.store().lock().insert_clip(&item, true).unwrap();
            for mode in 0..4 {
                let (prepared, board) = private_search_record(&item).unwrap();
                let version = if mode == 1 { board + (1_i64 << 32) } else { board };
                let session = open(&host, version);
                session.claim(&host, 0, true).unwrap();
                assert!(session.claim(&host, 0, false).is_err());
                if mode == 2 {
                    session.ticket.cancelled.store(true, Ordering::Release);
                } else if mode == 3 {
                    let mut edited = host.store().lock().get_clip(&item.id).unwrap();
                    edited.html_data = Some("<i>text</i>".into());
                    host.store().lock().save_clip(&edited).unwrap();
                }
                assert_eq!(
                    session
                        .publish(&host, 0, Instant::now(), prepared, &[], None)
                        .is_ok(),
                    mode == 0
                );
            }
        }

        #[test]
        fn macos_quick_rejects_replaced_file_references_before_private_board_write() {
            let (root, host) = fixture();
            let path = root.path().join("attachment.txt");
            std::fs::write(&path, b"first").unwrap();
            let mut item = ClipRecord::new_text("", "fixture");
            item.kind = ClipKind::FileClipItem;
            item.file_paths = vec![path.to_string_lossy().into_owned()];
            host.store().lock().insert_clip(&item, true).unwrap();
            let (prepared, version) = private_search_record(&item).unwrap();
            let session = open(&host, version);
            let handles = macos_local_paths::pin_paths(&item.file_paths, None).unwrap();
            session.claim(&host, 0, true).unwrap();
            std::fs::rename(&path, root.path().join("old.txt")).unwrap();
            std::fs::write(&path, b"replacement").unwrap();
            assert_eq!(
                session.publish(&host, 0, Instant::now(), prepared, &handles, None),
                Err(CHANGED.get().into())
            );
        }

        fn file_fixture() -> (tempfile::TempDir, tempfile::TempDir, HostState, ClipRecord) {
            finder_fixture(false)
        }

        fn finder_fixture(group: bool) -> (tempfile::TempDir, tempfile::TempDir, HostState, ClipRecord) {
            // Keep the isolated host under the required repository .tmp.
            // Only the synthetic Finder image needs a non-hidden directory.
            let (data, host) = fixture();
            let base = Path::new(env!("CARGO_MANIFEST_DIR"))
                .ancestors()
                .nth(2)
                .unwrap()
                .join("target");
            std::fs::create_dir_all(&base).unwrap();
            let root = tempfile::Builder::new()
                .prefix("macos-quick-file-")
                .tempdir_in(base)
                .unwrap();
            host.inner.lock().config.mask_sensitive_text = false;
            let path = root.path().join("青屿 海报.png");
            image::RgbaImage::from_pixel(1280, 24, image::Rgba([60, 90, 255, 255]))
                .save(&path)
                .unwrap();
            let mut item = ClipRecord::new_text("", "fixture");
            item.kind = ClipKind::FileClipItem;
            item.file_paths = vec![path.to_string_lossy().into_owned()];
            if group {
                let other = root.path().join("second");
                std::fs::create_dir(&other).unwrap();
                let twin = other.join(path.file_name().unwrap());
                image::RgbaImage::new(8, 13).save(&twin).unwrap();
                let notes = root.path().join("notes.txt");
                std::fs::write(&notes, "notes").unwrap();
                item.file_paths = [notes, path, other, twin].map(|p| p.to_string_lossy().into_owned()).to_vec();
            }
            host.store().lock().insert_clip(&item, true).unwrap();
            (root, data, host, item)
        }

        #[test]
        fn macos_quick_reveal_selects_only_the_original_single_file_or_folder_once() {
            use std::ffi::OsStr;
            let (root, _data, host, item) = file_fixture();
            let folder = root.path().join("Folder #1");
            std::fs::create_dir(&folder).unwrap();
            let board = || Some(VERSION);
            for path in [Path::new(&item.file_paths[0]), folder.as_path()] {
                let mut row = host.store().lock().get_clip(&item.id).unwrap();
                row.file_paths = vec![path.to_string_lossy().into_owned()];
                host.store().lock().save_clip(&row).unwrap();
                let session = open(&host, VERSION);
                assert_eq!(session.row_actions(0), [3, 0]);
                assert_eq!(session.row_actions(1), [0, 0]);
                assert!(session.can_reveal_file(0));
                assert_eq!(session.access[0].requested_files().count(), 0);
                assert!(host.macos_quick_reveal(&session, 0, Instant::now()).is_err());
                let mut calls = 0;
                session.reveal_with(&host, 0, Instant::now(), board, || {}, |command| {
                    calls += 1;
                    assert_eq!(command.get_program(), OsStr::new("/usr/bin/open"));
                    assert_eq!(command.get_args().collect::<Vec<_>>(), [OsStr::new("-R"), path.as_os_str()]);
                    Ok(())
                }).unwrap();
                assert_eq!(calls, 1);
                assert!(session.reveal_with(&host, 0, Instant::now(), board, || {}, |_| panic!()).is_err());
                assert!(session.claim(&host, 0, true).is_err());
                assert!(host.inner.lock().qp.remembered.is_none());
            }
        }

        #[test]
        fn macos_quick_reveal_rejects_expiry_replacement_mask_and_selection_changes() {
            let (root, _data, host, item) = file_fixture();
            let path = Path::new(&item.file_paths[0]);
            let now = Instant::now();
            let board = || Some(VERSION);
            let reject: fn(std::process::Command) -> Result<(), String> =
                |_| panic!("stale target reached the Finder runner");
            let mut s = open(&host, VERSION);
            assert!(s.reveal_with(&host, 0, now, || Some(VERSION + 1), || {}, reject).is_err());
            assert!(s.reveal_with(&host, 0, now - Duration::from_secs(6), board, || {}, reject).is_err());
            s.rows[0].preview = "different.png".into();
            assert!(s.reveal_with(&host, 0, now, board, || {}, reject).is_err());
            let s = open(&host, VERSION);
            let old = root.path().join("old.png");
            std::fs::rename(path, &old).unwrap();
            std::fs::copy(&old, path).unwrap();
            assert!(s.reveal_with(&host, 0, now, board, || {}, reject).is_err());
            let s = open(&host, VERSION);
            assert!(s.reveal_with(&host, 0, now, board, || {
                std::fs::write(path, "changed").unwrap();
            }, reject).is_err());
            let s = open(&host, VERSION);
            assert!(s.reveal_with(&host, 0, now, board, || {
                let mut changed = host.store().lock().get_clip(&item.id).unwrap();
                changed.title = Some("renamed".into());
                host.store().lock().save_clip(&changed).unwrap();
            }, reject).is_err());
            let s = open(&host, VERSION);
            assert!(s.reveal_with(&host, 0, now, board, || {
                host.inner.lock().macos_mask_epoch += 2;
            }, reject).is_err());
            host.inner.lock().config.mask_sensitive_text = true;
            let s = open(&host, VERSION);
            assert!(!s.can_reveal_file(0));
            assert_eq!(s.row_actions(0), [0, 0]);
            assert!(s.reveal_with(&host, 0, now, board, || {}, reject).is_err());
            host.inner.lock().config.mask_sensitive_text = false;
            let s = open(&host, VERSION);
            assert!(s.reveal_with(&host, 0, now, board, || {
                s.ticket.cancelled.store(true, Ordering::Release);
            }, reject).is_err());
            let s = open(&host, VERSION);
            assert!(s.reveal_with(&host, 0, Instant::now(), board, || {}, |_| Err("failed".into())).is_err());
            assert!(s.claim(&host, 0, true).is_err());
        }

        #[test]
        fn macos_quick_file_group_pages_use_original_indices_and_publish_all_files() {
            let (_root, _data, host, item) = finder_fixture(true);
            let (mut prepared, version) = private_search_record(&item).unwrap();
            prepared.expect_private_file_order(&item.file_paths);
            let session = open(&host, version);
            let board = || Some(version);
            assert_eq!(session.file_preview_members(0), [1, 3]);
            assert_eq!(session.rows[0].file_count, 4);
            assert!(!session.can_reveal_file(0));
            assert!(!session.request_file(&host, 0, 2, board));
            assert!(!session.request_file(&host, 0, 1, || Some(version + 1)));
            assert!(session.request_file(&host, 0, 1, board));
            assert!(session.file_pixels(&host, 0, 0, board, || true).is_none());
            assert!(session.file_pixels(&host, 0, 1, board, || false).is_none());
            let (w, h, _) = session.file_pixels(&host, 0, 1, board, || true).unwrap();
            assert_eq!((w, h), (8, 13));
            assert_eq!(session.access[0].requested_files().count(), 1);
            assert!(session.request_file(&host, 0, 0, board));
            let (w, h, _) = session.file_pixels(&host, 0, 0, board, || true).unwrap();
            assert_eq!((w, h), (640, 12));
            let handles = macos_local_paths::pin_paths(&item.file_paths, None).unwrap();
            session.claim(&host, 0, true).unwrap();
            assert_eq!(session.load(&host, 0).unwrap().file_paths, item.file_paths);
            session.publish(&host, 0, Instant::now(), prepared, &handles, None).unwrap();
        }

        #[test]
        fn macos_quick_file_group_guards_previously_viewed_images_after_switch_and_queue() {
            for queued in [false, true] {
                let (_root, _data, host, item) = finder_fixture(true);
                let (prepared, version) = private_search_record(&item).unwrap();
                let board = || Some(version);
                let session = open(&host, version);
                for page in [1, 0] {
                    assert!(session.request_file(&host, 0, page, board));
                    assert!(session.file_pixels(&host, 0, page, board, || true).is_some());
                }
                session.claim(&host, 0, !queued).unwrap();
                if queued {
                    session.arm(&host, 0, board).unwrap();
                }
                // The previous page had the same name, but a different path.
                image::RgbaImage::new(2, 4).save(&item.file_paths[3]).unwrap();
                if queued {
                    let token = host.inner.lock().macos_fifo.test_token();
                    assert!(host.test_queue_load(token, version, Arc::new(AtomicBool::new(false))).is_err());
                } else {
                    let handles = macos_local_paths::pin_paths(&item.file_paths, None).unwrap();
                    assert!(session.publish(&host, 0, Instant::now(), prepared, &handles, None).is_err());
                }
            }
        }

        #[test]
        fn macos_quick_file_group_mask_and_queue_never_grant_new_image_access() {
            let (_root, _data, host, item) = finder_fixture(true);
            host.inner.lock().config.mask_sensitive_text = true;
            let masked = open(&host, VERSION);
            assert!(masked.file_preview_members(0).is_empty());
            assert!(!masked.request_file(&host, 0, 1, || Some(VERSION)));
            host.inner.lock().config.mask_sensitive_text = false;
            let session = open(&host, VERSION);
            assert!(session.request_file(&host, 0, 1, || Some(VERSION)));
            session.claim(&host, 0, false).unwrap();
            session.arm(&host, 0, || Some(VERSION)).unwrap();
            let token = host.inner.lock().macos_fifo.test_token();
            let queue = host.test_queue_load(token, VERSION, Arc::new(AtomicBool::new(false))).unwrap();
            assert!(queue.file_preview_members(0).is_empty());
            assert!(!queue.request_file(&host, 0, 0, || Some(VERSION)));
            assert_eq!(queue.load_source(&host, 0).unwrap().file_paths, item.file_paths);
            assert_eq!(queue.entries[0].previewed_files.len(), 1);
            assert_eq!(queue.entries[0].previewed_files[0].0, 3);
        }

        #[test]
        fn macos_quick_file_explicit_thumbnail_preserves_the_private_board_file_action() {
            let (_root, _data, host, item) = file_fixture();
            let (prepared, version) = private_search_record(&item).unwrap();
            let session = open(&host, version);
            let board = || Some(version);
            assert!(session.can_preview_file(0));
            assert_eq!(session.rows[0].file_count, 1);
            assert!(!session.can_preview_row(0));
            assert!(!session.row_unchanged(&host, 0, board));
            assert!(!session.can_preview_file(1));
            assert_eq!(session.rows[0].preview, "青屿 海报.png");
            assert_eq!(session.rows[0].kind, "FileClipItem");
            assert!(session.file_pixels(&host, 0, 0, board, || true).is_none());
            assert!(!session.request_file(&host, 0, 0, || Some(version + 1)));
            assert!(session.request_file(&host, 0, 0, board));
            // The public reader is still unavailable in tests and isolation.
            assert!(host.macos_quick_file_pixels(&session, 0, 0, || true).is_none());
            let (w, h, pixels) = session.file_pixels(&host, 0, 0, board, || true).unwrap();
            assert_eq!((w, h, pixels.len()), (640, 12, 640 * 12 * 4));
            assert!(session.file_unchanged(&host, 0, 0, board));
            assert!(!session.file_unchanged(&host, 0, 0, || Some(version + 1)));
            let handles = macos_local_paths::pin_paths(&item.file_paths, None).unwrap();
            session.claim(&host, 0, true).unwrap();
            assert!(!session.file_unchanged(&host, 0, 0, board));
            session
                .publish(&host, 0, Instant::now(), prepared, &handles, None)
                .unwrap();
            let stored = host.store().lock().get_clip(&item.id).unwrap();
            assert_eq!(stored.kind, ClipKind::FileClipItem);
            assert_eq!(stored.file_paths, item.file_paths);
        }

        #[test]
        fn macos_quick_file_rejects_replacement_and_edited_pixels_before_paste() {
            let (root, _data, host, item) = file_fixture();
            let path = Path::new(&item.file_paths[0]);
            let bytes = std::fs::read(path).unwrap();
            for replace in [true, false] {
                let (prepared, version) = private_search_record(&item).unwrap();
                let session = open(&host, version);
                let board = || Some(version);
                assert!(session.request_file(&host, 0, 0, board));
                assert!(session.file_pixels(&host, 0, 0, board, || true).is_some());
                if replace {
                    std::fs::rename(path, root.path().join("prior.png")).unwrap();
                    std::fs::write(path, &bytes).unwrap();
                } else {
                    image::RgbaImage::new(2, 4).save(path).unwrap();
                }
                assert!(!session.file_unchanged(&host, 0, 0, board));
                assert!(session.file_pixels(&host, 0, 0, board, || true).is_none());
                // Even fresh write handles must not publish a replacement
                // for the file that the user inspected.
                let handles = macos_local_paths::pin_paths(&item.file_paths, None).unwrap();
                session.claim(&host, 0, true).unwrap();
                assert!(session
                    .publish(&host, 0, Instant::now(), prepared, &handles, None)
                    .is_err());
            }
        }

        #[test]
        fn macos_quick_queue_keeps_bound_finder_stamp_without_new_preview_access() {
            let (root, _data, host, item) = file_fixture();
            let path = Path::new(&item.file_paths[0]);
            let session = open(&host, VERSION);
            assert!(session.request_file(&host, 0, 0, || Some(VERSION)));
            session.claim(&host, 0, false).unwrap();
            session.arm(&host, 0, || Some(VERSION)).unwrap();
            let token = host.inner.lock().macos_fifo.test_token();
            let queue = host.test_queue_load(token, VERSION, Arc::new(AtomicBool::new(false))).unwrap();
            assert_eq!(queue.queue_progress, Some((1, 1)));
            assert!(!queue.can_preview_file(0));
            assert!(!queue.can_reveal_file(0));
            assert_eq!(queue.row_actions(0), [0, 0]);
            assert!(queue.reveal_with(&host, 0, Instant::now(), || Some(VERSION), || {}, |_| panic!()).is_err());
            assert!(!queue.request_file(&host, 0, 0, || Some(VERSION)));
            assert!(queue.claim(&host, 0, true).is_err());
            let old = root.path().join("old.png");
            std::fs::rename(path, &old).unwrap();
            std::fs::copy(&old, path).unwrap();
            assert!(queue.load_source(&host, 0).is_err());
            assert!(host.test_queue_load(token, VERSION, Arc::new(AtomicBool::new(false))).is_err());
        }

        #[test]
        fn macos_quick_file_queue_rechecks_preview_before_and_after_arming() {
            for (preview, arm_first) in [(true, false), (true, true), (false, true)] {
                let (root, _data, host, item) = file_fixture();
                let path = Path::new(&item.file_paths[0]);
                let board = || Some(VERSION);
                let session = open(&host, VERSION);
                if preview {
                    assert!(session.request_file(&host, 0, 0, board));
                    assert!(session.file_pixels(&host, 0, 0, board, || true).is_some());
                }
                session.claim(&host, 0, false).unwrap();
                if arm_first {
                    session.arm(&host, 0, board).unwrap();
                }
                let old = root.path().join("original.png");
                std::fs::rename(path, &old).unwrap();
                std::fs::copy(&old, path).unwrap();
                if arm_first {
                    let head = {
                        let inner = host.inner.lock();
                        inner
                            .macos_fifo
                            .test_head(inner.fifo.as_deref().unwrap())
                            .unwrap()
                    };
                    let stored = host.store().lock().get_clip(&item.id).unwrap();
                    assert_eq!(head.check(&stored).is_err(), preview);
                } else {
                    assert!(session.arm(&host, 0, board).is_err());
                    assert!(!host.inner.lock().macos_fifo.armed());
                }
            }
        }

        #[test]
        fn macos_quick_file_rechecks_selection_mask_record_and_cancellation() {
            let (_root, _data, host, item) = file_fixture();
            let board = || Some(VERSION);
            let session = open(&host, VERSION);
            assert!(session.request_file(&host, 0, 0, board));
            let polls = std::cell::Cell::new(0);
            let stale = session.file_pixels(&host, 0, 0, board, || {
                polls.set(polls.get() + 1);
                polls.get() < 4
            });
            assert!(stale.is_none() && polls.get() >= 4);
            assert!(session.file_pixels(&host, 0, 0, board, || false).is_none());
            for on in [true, false] {
                let mut inner = host.inner.lock();
                let mut config = inner.config.clone();
                config.mask_sensitive_text = on;
                inner.macos_config_changing(&config);
                inner.config = config;
            }
            assert!(!session.file_unchanged(&host, 0, 0, board));
            host.inner.lock().config.mask_sensitive_text = true;
            let masked = open(&host, VERSION);
            assert!(!masked.can_preview_file(0) && !masked.request_file(&host, 0, 0, board));
            host.inner.lock().config.mask_sensitive_text = false;
            let old = open(&host, VERSION);
            assert!(old.request_file(&host, 0, 0, board));
            let next = open(&host, VERSION);
            assert!(!old.file_unchanged(&host, 0, 0, board));
            assert!(next.request_file(&host, 0, 0, board));
            next.ticket.cancelled.store(true, Ordering::Release);
            assert!(!next.file_unchanged(&host, 0, 0, board));
            let latest = open(&host, VERSION);
            assert!(latest.request_file(&host, 0, 0, board));
            let mut edited = host.store().lock().get_clip(&item.id).unwrap();
            edited.title = Some("new".into());
            host.store().lock().save_clip(&edited).unwrap();
            assert!(!latest.file_unchanged(&host, 0, 0, board));
        }

        #[test]
        fn macos_quick_file_rejects_unsafe_paths_bad_and_oversized_images() {
            use std::fs;
            let (root, _data, host, mut item) = file_fixture();
            let path = root.path().join("bad.png");
            fs::write(&path, b"not a PNG").unwrap();
            let paths = host.inner.lock().paths.clone();
            item.file_paths.push(path.to_string_lossy().into_owned());
            assert_eq!(eligible(&paths, &item).unwrap().files.len(), 2);
            assert!(eligible(&paths, &item).unwrap().reveal.is_none());
            for name in [".hidden.png", "notes.txt", "credentials/key.png"] {
                let file = root.path().join(name);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::copy(&path, &file).unwrap();
                item.file_paths = vec![file.to_string_lossy().into_owned()];
                assert!(eligible(&paths, &item).is_none_or(|access| access.files.is_empty()));
                if name != "notes.txt" {
                    assert!(eligible(&paths, &item).is_none_or(|access| access.reveal.is_none()));
                }
            }
            let link = root.path().join("link.png");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            for file in [link, root.path().join("CloudStorage/never.png")] {
                item.file_paths = vec![file.to_string_lossy().into_owned()];
                assert!(eligible(&paths, &item).is_none());
            }
            let original = root.path().join("青屿 海报.png");
            fs::copy(&path, &original).unwrap();
            let session = open(&host, VERSION);
            assert!(session.request_file(&host, 0, 0, || Some(VERSION)));
            assert!(session
                .file_pixels(&host, 0, 0, || Some(VERSION), || true)
                .is_none());
            fs::File::create(&original)
                .unwrap()
                .set_len(crate::clipboard_sync::MAX_IMAGE_BYTES as u64 + 1)
                .unwrap();
            let session = open(&host, VERSION);
            assert!(!session.can_preview_file(0));
        }

        #[test]
        fn macos_quick_arm_uses_visible_endpoint_once_without_displacing_a_queue() {
            let (_root, host) = fixture();
            let mut items = super::super::samples(5);
            items[4].is_top = true;
            host.store().lock().insert_clips(&items).unwrap();
            host.inner.lock().qp_config.max_queue_length = 2;
            let first = open(&host, VERSION);
            assert!(first.can_arm);
            host.macos_quick_remember(&first, 3);
            first.claim(&host, 1, false).unwrap();
            assert!(first.arm(&host, 1, || Some(9)).is_err());
            let second = open(&host, VERSION);
            second.claim(&host, 1, false).unwrap();
            host.inner
                .lock()
                .deferred_hidden
                .lock()
                .insert(items[2].id.clone());
            assert!(second.arm(&host, 1, || Some(VERSION)).is_err());
            let last = open(&host, VERSION);
            last.claim(&host, 1, false).unwrap();
            last.arm(&host, 1, || Some(VERSION)).unwrap();
            assert!(last.arm(&host, 1, || Some(VERSION)).is_err());
            assert!(host
                .quick_load(
                    VERSION,
                    Arc::new(AtomicBool::new(false)),
                    Instant::now() + Duration::from_secs(1),
                    || Some(VERSION)
                )
                .is_err());
            let inner = host.inner.lock();
            assert_eq!(
                inner.fifo.as_ref().unwrap(),
                &vec![items[3].id.clone(), items[1].id.clone()]
            );
            assert!(inner.macos_fifo.armed());
            assert_eq!(inner.qp.remembered.unwrap().next_index, 3);
        }

        #[test]
        fn macos_quick_pin_claim_is_image_only_current_and_exclusive_with_paste() {
            let (_root, host) = fixture();
            let text = ClipRecord::new_text("plain", "fixture");
            host.store().lock().insert_clip(&text, true).unwrap();
            let first = open(&host, VERSION);
            let now = Instant::now();
            let board = || Some(VERSION);
            assert!(first.claim_pin(&host, 0, now, board).is_err());
            let path = host.inner.lock().paths.image_library.join("pin.png");
            image::RgbaImage::new(3, 2).save(&path).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            let mut item = ClipRecord::new_text("", "fixture");
            item.kind = ClipKind::ImageClipItem;
            item.image_path = Some(path.to_string_lossy().into_owned());
            item.content_hash = crate::model::sha256_hex(&bytes);
            host.store().lock().insert_clip(&item, true).unwrap();
            let session = open(&host, VERSION);
            let index = session.rows.iter().position(|row| row.kind == "ImageClipItem").unwrap();
            assert_eq!(session.image(&host, index, board), Some(bytes));
            assert!(host.macos_quick_claim_pin(&session, index, now).is_err());
            assert!(session.claim_pin(&host, index, now, || Some(VERSION + 1)).is_err());
            assert!(session.claim_pin(&host, index, now - Duration::from_secs(6), board).is_err());
            assert!(session.claim_pin(&host, index, now, board).is_ok());
            assert!(session.claim_pin(&host, index, now, board).is_err());
            assert!(session.claim(&host, index, true).is_err());
            assert!(session.image(&host, index, board).is_none());
            assert!(host.inner.lock().qp.remembered.is_none());
            assert_eq!(host.store().lock().get_clip(&item.id).unwrap().usage_count, item.usage_count);
            let cancelled = open(&host, VERSION);
            cancelled.ticket.cancelled.store(true, Ordering::Release);
            assert!(cancelled.claim_pin(&host, index, now, board).is_err());
        }

        #[test]
        fn macos_quick_link_claim_requires_the_same_record_version_and_policy_once() {
            let (_root, host) = fixture();
            let address = "https://example.org/path";
            let mut item = ClipRecord::new_text(address, "fixture");
            item.kind = ClipKind::LinkClipItem;
            host.store().lock().insert_clip(&item, true).unwrap();
            let session = open(&host, VERSION);
            let now = Instant::now();
            let board = || Some(VERSION);
            let claim = || session.claim_link(&host, 0, now, board);
            assert!(host.macos_quick_check_link(&session, 0).is_err());
            assert!(host.macos_quick_claim_link(&session, 0, now).is_err());
            assert!(session.claim_link(&host, 1, now, board).is_err());
            assert!(session.claim_link(&host, 0, now, || Some(VERSION + (1_i64 << 32))).is_err());
            assert!(session.claim_link(&host, 0, now - Duration::from_secs(6), board).is_err());
            {
                let store = host.store();
                let _busy = store.lock();
                assert!(claim().is_err());
            }
            let mask = host.inner.lock().config.mask_sensitive_text;
            host.inner.lock().config.mask_sensitive_text = !mask;
            assert!(claim().is_err());
            host.inner.lock().config.mask_sensitive_text = mask;
            let mut edited = host.store().lock().get_clip(&item.id).unwrap();
            edited.body_text = Some("https://example.org/changed".into());
            host.store().lock().save_clip(&edited).unwrap();
            assert!(claim().is_err());
            let replaced = open(&host, VERSION);
            let current = open(&host, VERSION);
            assert!(replaced.claim_link(&host, 0, now, board).is_err());
            // The fake gate only returns a string. No external opener or
            // clipboard writer is called, including on the successful path.
            assert_eq!(current.claim_link(&host, 0, now, board).unwrap(), "https://example.org/changed");
            assert!(current.claim_link(&host, 0, now, board).is_err());
            assert!(current.claim(&host, 0, false).is_err());
            let cancelled = open(&host, VERSION);
            cancelled.ticket.cancelled.store(true, Ordering::Release);
            assert!(cancelled.claim_link(&host, 0, now, board).is_err());
        }

        #[test]
        fn macos_quick_link_rejects_hidden_truncated_or_substituted_targets() {
            let (_root, host) = fixture();
            let address = "https://example.org/path";
            let mut item = ClipRecord::new_text(address, "fixture");
            item.kind = ClipKind::TextClipItem;
            host.store().lock().insert_clip(&item, true).unwrap();
            let mut session = open(&host, VERSION);
            let mut item = host.store().lock().get_clip(&item.id).unwrap();
            assert_eq!(session.link_body(0, &item).unwrap(), address);
            let original = item.storage_revision.replace("different revision".into());
            assert!(session.link_body(0, &item).is_err());
            item.storage_revision = original;
            session.rows[0].truncated = true;
            assert!(session.link_body(0, &item).is_err());
            session.rows[0].truncated = false;
            session.rows[0].preview = "https://other.example.org/".into();
            assert!(session.link_body(0, &item).is_err());
            session.rows[0].preview = address.into();
            item.kind = ClipKind::HtmlClipItem;
            assert!(session.link_body(0, &item).is_err());
            host.inner.lock().deferred_hidden.lock().insert(item.id.clone());
            assert!(session.claim_link(&host, 0, Instant::now(), || Some(VERSION)).is_err());
        }

        #[test]
        fn macos_quick_long_text_rechecks_mask_version_and_unseen_tail() {
            let (_root, host) = fixture();
            host.inner.lock().config.mask_sensitive_text = false;
            let body = format!("{}{}末行", "甲".repeat(PAGE_CHARS), "🦀".repeat(PAGE_CHARS));
            let item = ClipRecord::new_text(body.clone(), "fixture");
            host.store().lock().insert_clip(&item, true).unwrap();
            let mut session = open(&host, VERSION);
            assert_eq!(session.rows[0].preview.chars().count(), SUMMARY_CHARS);
            assert_eq!(
                session.read_text_page(&host, 0, 1, || Some(VERSION)),
                Some(("🦀".repeat(PAGE_CHARS), 3))
            );
            assert_eq!(
                session.read_text_page(&host, 0, 2, || Some(VERSION)),
                Some(("末行".into(), 3))
            );
            assert!(session.read_text_page(&host, 1, 0, || Some(VERSION)).is_none());
            assert!(session.read_text_page(&host, 0, 0, || Some(VERSION + 1)).is_none());
            let original = session.storage_revisions[0].replace(blake3::hash(b"stale"));
            assert!(session.read_text_page(&host, 0, 0, || Some(VERSION)).is_none());
            session.storage_revisions[0] = original;
            host.inner.lock().deferred_hidden.lock().insert(item.id.clone());
            assert!(session.read_text_page(&host, 0, 0, || Some(VERSION)).is_none());
            host.inner.lock().deferred_hidden.lock().remove(&item.id);
            for on in [true, false] {
                let mut inner = host.inner.lock();
                let mut config = inner.config.clone();
                config.mask_sensitive_text = on;
                inner.macos_config_changing(&config);
                inner.config = config;
            }
            assert!(session.read_text_page(&host, 0, 0, || Some(VERSION)).is_none());
            host.inner.lock().config.mask_sensitive_text = true;
            let mut private = open(&host, VERSION);
            private.mask_sensitive = false;
            assert!(private.read_text_page(&host, 0, 0, || Some(VERSION)).is_none());
            host.inner.lock().config.mask_sensitive_text = false;
            let original = open(&host, VERSION);
            let replacement = open(&host, VERSION);
            assert!(original.read_text_page(&host, 0, 0, || Some(VERSION)).is_none());
            let mut edited = host.store().lock().get_clip(&item.id).unwrap();
            assert_eq!(edited.body_text.as_deref(), Some(body.as_str()));
            edited.body_text.as_mut().unwrap().push('!');
            host.store().lock().save_clip(&edited).unwrap();
            assert!(replacement.read_text_page(&host, 0, 2, || Some(VERSION)).is_none());
            let latest = open(&host, VERSION);
            latest.ticket.cancelled.store(true, Ordering::Release);
            assert!(latest.read_text_page(&host, 0, 1, || Some(VERSION)).is_none());
        }

        #[test]
        fn macos_quick_html_binds_plain_preview_to_the_original_revision() {
            let (_root, host) = fixture();
            let mut item = ClipRecord::new_text("styled", "fixture");
            item.kind = ClipKind::HtmlClipItem;
            item.html_data = Some("<b>styled</b>".into());
            host.store().lock().insert_clip(&item, true).unwrap();
            let session = open(&host, VERSION);
            let read = || session.html(&host, 0, || Some(VERSION));
            assert_eq!(read(), item.html_data);
            assert_eq!(session.rows[0].preview, "styled");
            assert!(session.html(&host, 0, || Some(VERSION + 1)).is_none());
            assert!(session.html(&host, 1, || Some(VERSION)).is_none());
            assert!(read().is_some());
            let mut edited = host.store().lock().get_clip(&item.id).unwrap();
            edited.html_data = Some("<i>styled</i>".into());
            host.store().lock().save_clip(&edited).unwrap();
            assert!(read().is_none());
            let updated = open(&host, VERSION);
            assert_eq!(updated.html(&host, 0, || Some(VERSION)), edited.html_data);
            updated.ticket.cancelled.store(true, Ordering::Release);
            assert!(updated.html(&host, 0, || Some(VERSION)).is_none());
            assert!(bounded_html(ClipKind::HtmlClipItem, Some("x".repeat(65537))).is_none());
            let rich = format!("styled<img src='DATA:IMAGE/PNG;base64,{}'>", "a".repeat(65537));
            assert!(bounded_html(ClipKind::HtmlClipItem, Some(rich.clone())).is_some());
            assert!(bounded_html(ClipKind::HtmlClipItem, Some(rich.repeat(16))).is_none());
            assert!(bounded_html(ClipKind::TextClipItem, item.html_data).is_none());
        }

        #[test]
        fn macos_quick_rows_require_live_unmasked_managed_images_and_the_same_file() {
            let (_root, host) = fixture();
            let path = host.inner.lock().paths.image_library.join("list-row.png");
            image::RgbaImage::new(3, 2).save(&path).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            let mut item = ClipRecord::new_text("", "fixture");
            item.kind = ClipKind::ImageClipItem;
            item.image_path = Some(path.to_string_lossy().into_owned());
            item.content_hash = crate::model::sha256_hex(&bytes);
            host.store().lock().insert_clip(&item, true).unwrap();
            host.inner.lock().config.mask_sensitive_text = true;
            let masked = open(&host, VERSION);
            assert!(!masked.can_preview_row(0));
            host.inner.lock().config.mask_sensitive_text = false;
            let session = open(&host, VERSION);
            assert!(session.can_preview_row(0));
            assert!(!session.can_preview_row(1));
            assert!(!session.can_preview_file(0));
            assert!(session.row_unchanged(&host, 0, || Some(VERSION)));
            assert!(!session.row_unchanged(&host, 0, || Some(VERSION + 1)));
            host.inner.lock().config.mask_sensitive_text = true;
            assert!(!session.row_unchanged(&host, 0, || Some(VERSION)));
            host.inner.lock().config.mask_sensitive_text = false;
            let current = open(&host, VERSION);
            assert!(!session.row_unchanged(&host, 0, || Some(VERSION)));
            let replacement = path.with_file_name("new-row.png");
            std::fs::write(&replacement, &bytes).unwrap();
            std::fs::rename(replacement, &path).unwrap();
            assert!(!current.row_unchanged(&host, 0, || Some(VERSION)));
            let current = open(&host, VERSION);
            assert!(current.row_unchanged(&host, 0, || Some(VERSION)));
            host.inner.lock().deferred_hidden.lock().insert(item.id.clone());
            assert!(!current.row_unchanged(&host, 0, || Some(VERSION)));
        }

        #[test]
        fn macos_quick_image_reads_only_unchanged_local_managed_bytes() {
            let (root, host) = fixture();
            let path = host.inner.lock().paths.image_library.join("sample.png");
            image::RgbaImage::new(2, 2).save(&path).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            let mut item = ClipRecord::new_text("", "fixture");
            item.kind = ClipKind::ImageClipItem;
            item.image_path = Some(path.to_string_lossy().into_owned());
            item.content_hash = crate::model::sha256_hex(&bytes);
            host.store().lock().insert_clip(&item, true).unwrap();
            let session = open(&host, VERSION);
            assert!(!session.rows[0].title.contains("sample.png"));
            assert!(host.macos_quick_image(&session, 0).is_none());
            assert_eq!(session.image(&host, 0, || Some(VERSION)).as_ref(), Some(&bytes));
            assert!(session.image(&host, 0, || Some(9)).is_none());
            std::fs::write(&path, b"changed").unwrap();
            assert!(session.image(&host, 0, || Some(VERSION)).is_none());
            let outside = root.path().join("outside.png");
            std::fs::write(&outside, &bytes).unwrap();
            std::fs::remove_file(&path).unwrap();
            std::os::unix::fs::symlink(&outside, &path).unwrap();
            assert!(session.image(&host, 0, || Some(VERSION)).is_none());
        }
    }
}

#[cfg(test)]
pub(super) fn test_root() -> tempfile::TempDir {
    let parent = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .join(".tmp");
    std::fs::create_dir_all(&parent).unwrap();
    tempfile::Builder::new()
        .prefix("macos-quick-")
        .tempdir_in(parent)
        .unwrap()
}

#[cfg(test)]
fn samples(n: usize) -> Vec<ClipRecord> {
    let now = Utc::now();
    (0..n)
        .map(|i| {
            let mut item = ClipRecord::new_text(format!("row-{i}"), "fixture");
            item.create_time = now - chrono::Duration::seconds(i as i64);
            item
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_quick_rows_keep_slot_numbers_without_simulation_or_path_inference() {
        let mut item = ClipRecord::new_text("https://example.org/checkout", "fixture");
        let mut url = summary(&item).unwrap();
        let auto = ["Auto", "Auto"];
        assert_eq!(row_slots(&url, auto, false), [0, 2]);
        assert_eq!(row_slots(&url, ["simulate", "open"], false), [0, 2]);
        assert_eq!(row_slots(&url, ["Open", "None"], false), [2, 0]);
        assert_eq!(row_slots(&url, ["None", "Simulate"], false), [0, 0]);
        assert_eq!(row_slots(&url, ["Other", "Unknown"], false), [0, 0]);
        url.truncated = true;
        assert_eq!(row_slots(&url, auto, false), [0, 0]);
        for text in ["/Users/test/report.pdf", "see https://example.org/", "file:///tmp/report",
            "https://name@example.org/", "www.example.org", "ordinary text"] {
            let row = summary(&ClipRecord::new_text(text, "fixture")).unwrap();
            assert_eq!(row_slots(&row, ["Open", "Auto"], false), [0, 0]);
        }
        item.kind = ClipKind::ImageClipItem;
        let image = summary(&item).unwrap();
        assert_eq!(row_slots(&image, auto, false), [1, 0]);
        assert_eq!(row_slots(&image, ["Open", "Auto"], false), [0, 0]);
        item.kind = ClipKind::FileClipItem;
        item.file_paths = vec!["/Users/test/file.pdf".into()];
        let file = summary(&item).unwrap();
        assert_eq!(row_slots(&file, auto, true), [3, 0]);
        assert_eq!(row_slots(&file, ["None", "Open"], true), [0, 3]);
        assert_eq!(row_slots(&file, ["Open", "Open"], false), [0, 0]);
    }

    #[test]
    fn macos_quick_rows_keep_file_count_separate_from_lines_and_paths() {
        let mut item = ClipRecord::new_text("", "fixture");
        item.kind = ClipKind::FileClipItem;
        item.file_paths = vec!["/synthetic/a\nb.png".into(), "/synthetic/file.txt".into()];
        let row = summary(&item).unwrap();
        assert_eq!(row.file_count, 2);
        assert!(!row.title.contains("synthetic"));
        assert!(!row.preview.contains("synthetic"));
        item.file_paths.clear();
        assert!(summary(&item).is_none());
        assert_eq!(summary(&samples(1)[0]).unwrap().file_count, 0);
    }

    #[test]
    fn macos_quick_long_text_pages_preserve_unicode_boundaries_and_middle() {
        for len in [SUMMARY_CHARS + 1, PAGE_CHARS, PAGE_CHARS + 1, PAGE_CHARS * 4] {
            let body = "甲🦀\n\té".chars().cycle().take(len).collect::<String>();
            let mut item = ClipRecord::new_text(body.clone(), "source");
            item.title = Some("Do not use the title as the body".into());
            let mut row = summary(&item).unwrap();
            let pages = len.div_ceil(PAGE_CHARS);
            let mut restored = String::new();
            for page in 0..pages {
                let (text, total) = text_page(&item, &row, page).unwrap();
                assert_eq!(total, pages);
                assert!(text.len() <= PAGE_CHARS * 4 && text.chars().count() <= PAGE_CHARS);
                restored.push_str(&text);
            }
            assert_eq!(restored, body);
            assert!(text_page(&item, &row, pages).is_none());
            assert!(text_page(&item, &row, usize::MAX).is_none());
            row.preview.push('!');
            assert!(text_page(&item, &row, 0).is_none());
        }
        let mut item = ClipRecord::new_text("x".repeat(SUMMARY_CHARS), "test");
        assert!(text_page(&item, &summary(&item).unwrap(), 0).is_none());
        item.kind = ClipKind::HtmlClipItem;
        item.html_data = Some("<img src='https://example.invalid/'>".into());
        item.body_text = Some(format!("{}\0end", "x".repeat(PAGE_CHARS)));
        let row = summary(&item).unwrap();
        assert_eq!(text_page(&item, &row, 1), Some((" end".into(), 2)));
        item.kind = ClipKind::FileClipItem;
        assert!(text_page(&item, &row, 0).is_none());
    }

    #[test]
    fn macos_quick_preview_distinguishes_body_and_metadata_truncation() {
        let mut item = ClipRecord::new_text("🦀".repeat(4095), "fixture");
        item.title = Some("标".repeat(201));
        let row = summary(&item).unwrap();
        assert!(row.truncated && !row.preview_truncated);
        assert_eq!(row.preview, item.body_text.as_deref().unwrap());
        item.title = None;
        item.body_text.as_mut().unwrap().push('末');
        let row = summary(&item).unwrap();
        assert!(row.truncated && row.preview_truncated);
        assert_eq!(row.preview, format!("{}…", "🦀".repeat(4094)));
        assert!(item.body_text.as_deref().unwrap().ends_with('末'));
    }

    #[test]
    fn macos_quick_summary_bounds_unicode_and_omits_paths_and_commands() {
        let mut item = ClipRecord::new_text(format!("a\nb\0{}", "🎨".repeat(5000)), "/path/Sample.app");
        item.title = Some("长".repeat(250));
        let row = summary(&item).unwrap();
        assert!(row.preview.starts_with("a\nb "));
        assert_eq!(row.preview.chars().count(), 4095);
        assert_eq!(row.title.chars().count(), 199);
        assert_eq!(row.source, "Sample.app");
        assert!(row.truncated);
        item.kind = ClipKind::FileClipItem;
        item.file_paths = vec!["/private/one".into(), "/private/two".into()];
        let row = summary(&item).unwrap();
        assert_eq!(row.preview, "one\ntwo");
        assert!(!row.title.contains("private"));
        item.kind = ClipKind::CmdClipItem;
        assert!(summary(&item).is_none());
        item.kind = ClipKind::HtmlClipItem;
        item.body_text = None;
        item.html_data = Some("<b>富文本</b>".into());
        assert_eq!(summary(&item).unwrap().preview, "富文本");
    }

    #[test]
    fn macos_quick_rows_filter_before_limit_and_preserve_shared_order_and_numbering() {
        let root = test_root();
        let db = Mutex::new(AppStore::open(&root.path().join("userdata.db")).unwrap());
        let mut items = samples(270);
        items[0].kind = ClipKind::ActionClipItem;
        items[1].kind = ClipKind::CmdClipItem;
        items[2].kind = ClipKind::StepClipItem;
        items[4].create_time = items[5].create_time;
        items[4].sub_index = 17;
        for row in &mut items[9..] {
            row.is_top = true;
        }
        db.lock().insert_clips(&items).unwrap();
        let hidden = HashSet::from([items[3].id.clone()]);
        let rows = candidates(&db, &hidden, 3, || true, |_| Some(())).unwrap();
        let mut expected = quick_paste::select_session_items(&items[4..], 3);
        expected.truncate(MAX_ROWS);
        assert_eq!(rows.len(), MAX_ROWS);
        for (i, actual) in rows.iter().enumerate() {
            assert_eq!(actual.order.id, expected[i].id);
            assert_eq!(actual.row.number, quick_paste::get_display_number(&expected, i));
            actual.entry.check(&expected[i]).unwrap();
        }
        assert!(candidates(&db, &hidden, 3, || false, |_| Some(())).is_err());
    }
}
