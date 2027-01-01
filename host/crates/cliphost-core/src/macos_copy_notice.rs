//! Private, bounded Mac capture notices. No history DTO, path or action
//! payload crosses the generic event/overlay transport. Check the persisted
//! row separately before every action or unmasked thumbnail read.
use super::*;
use std::sync::Weak;
use tokio::sync::mpsc::{channel, Receiver, Sender};

const CAPACITY: usize = 6;
const LIFETIME: Duration = Duration::from_secs(60);
const OPEN_LIFETIME: Duration = Duration::from_secs(5);
const TEXT_LIMIT: usize = 256 * 1024;
const SUMMARY_CHARS: usize = 120;

fn stale() -> String {
    tr(
        "复制提示已失效或记录已变化。",
        "This copy notice expired or the item changed.",
    )
    .into()
}

fn failed() -> String {
    tr(
        "无法处理此记录，请在剪贴板历史中重试。",
        "This item is unavailable. Try again in clipboard history.",
    )
    .into()
}

fn private() -> String {
    tr(
        "隐私遮盖已开启，预览、编辑和贴图不可用。",
        "Privacy masking is on. Preview, editing and pinning are unavailable.",
    )
    .into()
}

struct Live {
    id: String,
    cancelled: AtomicBool,
    favorited: AtomicBool,
    opened: AtomicBool,
    paste_attempted: AtomicBool,
}

#[derive(Default)]
pub(super) struct Center {
    sender: Option<Sender<MacCopyNotice>>,
    cards: VecDeque<Weak<Live>>,
    generation: AtomicU64,
    #[cfg(test)]
    test_session: Option<u64>,
}

impl Center {
    pub(super) fn retire_if(&self, matches: impl Fn(&str) -> bool) {
        for card in self.cards.iter().filter_map(Weak::upgrade) {
            if matches(&card.id) {
                card.cancelled.store(true, Ordering::Release);
            }
        }
    }

    pub(super) fn reset(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.retire_if(|_| true);
    }

    pub(super) fn config_changed(&self, old: &ClipConfigDto, new: &ClipConfigDto) {
        if old.show_copy_message != new.show_copy_message
            || old.clip_monitor_on != new.clip_monitor_on
            || old.mask_sensitive_text != new.mask_sensitive_text
            || old.copy_toast_placement != new.copy_toast_placement
            || old.black_list != new.black_list
        {
            self.reset();
        }
    }

    fn session(&self) -> Option<u64> {
        #[cfg(test)]
        {
            self.test_session
        }
        #[cfg(not(test))]
        {
            crate::clipboard::macos_notice_session()
        }
    }

    fn track(&mut self, live: &Arc<Live>) {
        self.cards.retain(|card| card.strong_count() > 0);
        while self.cards.len() >= CAPACITY {
            if let Some(old) = self.cards.pop_front().and_then(|card| card.upgrade()) {
                old.cancelled.store(true, Ordering::Release);
            }
        }
        self.cards.push_back(Arc::downgrade(live));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Policy {
    generation: u64,
    session: u64,
    masked: bool,
}

fn policy(inner: &HostInner) -> Option<Policy> {
    policy_with_session(inner, Center::session)
}

fn policy_with_session(
    inner: &HostInner,
    session: impl FnOnce(&Center) -> Option<u64>,
) -> Option<Policy> {
    let center = &inner.macos_notices;
    if !inner.config.show_copy_message
        || !inner.config.clip_monitor_on
        || !inner.monitor_on.load(Ordering::Relaxed)
        || center.sender.as_ref()?.is_closed()
    {
        return None;
    }
    Some(Policy {
        generation: center.generation.load(Ordering::Relaxed),
        session: session(center)?,
        masked: inner.config.mask_sensitive_text,
    })
}

/// Shared by the native card and its workers. Deliberately not serializable.
pub struct MacCopyNotice {
    pub title: String,
    pub summary: String,
    pub placement: String,
    pub image: bool,
    pub pinnable: bool,
    pub masked: bool,
    folder: bool,
    address: Option<String>,
    color: Option<String>,
    owner: Weak<host_lock::HostLock<HostInner>>,
    live: Arc<Live>,
    policy: Policy,
    expires: Instant,
    revision: [u8; 32],
}

fn revision(item: &ClipRecord) -> Option<[u8; 32]> {
    crate::ceabox::revision(&(crate::ceabox::clip_revision(item)?, &item.storage_revision))
}

fn supported(item: &ClipRecord) -> bool {
    if item.id.is_empty() || crate::clipboard_payload::require_output_projection(item).is_err() {
        return false;
    }
    match item.kind {
        ClipKind::ImageClipItem => {
            item.image_path.as_deref().is_some_and(|p| !p.is_empty())
                && item.content_hash.len() == 64
                && item.content_hash.bytes().all(|c| c.is_ascii_hexdigit())
        }
        ClipKind::FileClipItem => (1..=50).contains(&item.file_paths.len()),
        kind if kind.is_text_like() => {
            item.body_text.as_deref().is_some_and(|s| !s.is_empty())
                || matches!(kind, ClipKind::HtmlClipItem | ClipKind::QQRichTextItem)
                    && item.html_data.as_deref().is_some_and(|s| !s.is_empty())
        }
        _ => false,
    }
}

fn labels(item: &ClipRecord, masked: bool) -> (&'static str, String) {
    if masked {
        return (
            tr("已复制", "Copied"),
            tr("已隐藏预览", "Preview hidden").into(),
        );
    }
    match item.kind {
        ClipKind::ImageClipItem => (tr("已复制图片", "Image copied"), String::new()),
        ClipKind::FileClipItem => {
            let count = item.file_paths.len();
            (
                tr("已复制文件", "Files copied"),
                crate::trf!("{count} 项", "{count} items"),
            )
        }
        _ => {
            let text = item.body_text.as_deref().unwrap_or_default();
            let mut chars = text.chars();
            let mut summary: String = chars
                .by_ref()
                .take(SUMMARY_CHARS)
                .map(|c| {
                    if c.is_control() || matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                    {
                        ' '
                    } else {
                        c
                    }
                })
                .collect();
            if chars.next().is_some() {
                summary.pop();
                summary.push('…');
            }
            (tr("已复制文字", "Text copied"), summary)
        }
    }
}

// The whole original body must be visible, never an extracted URL, title
// or truncated label. Show the exact ASCII destination used by NSWorkspace.
fn notice_address(item: &ClipRecord, summary: &str) -> Option<String> {
    if !matches!(item.kind, ClipKind::TextClipItem | ClipKind::LinkClipItem)
        || item.body_text.as_deref() != Some(summary)
        || summary.chars().nth(SUMMARY_CHARS).is_some()
    {
        return None;
    }
    crate::macos_link::validated_url(summary).filter(|value| value.len() <= SUMMARY_CHARS)
}

// The display string alone cannot establish whether a value came from a
// complete plain-text record. Never turn a shortened prefix into a swatch.
fn notice_color(item: &ClipRecord, summary: &str) -> Option<String> {
    let text = item.body_text.as_deref()?;
    (item.kind == ClipKind::TextClipItem
        && item.html_data.is_none()
        && item.html_source_url.is_none()
        && item.qq_rich_text.is_none()
        && item.image_path.is_none()
        && item.file_paths.is_empty()
        && !text.is_empty()
        && text.len() <= 120
        && text == summary
        && !text.chars().any(char::is_control))
    .then(|| text.to_owned())
}

impl MacCopyNotice {
    /// A capability only. There is no path in the card or its event.
    pub fn can_reveal_folder(&self) -> bool {
        self.folder
            && !self.masked
            && !self.policy.masked
            && !self.live.cancelled.load(Ordering::Acquire)
            && !self.live.opened.load(Ordering::Acquire)
            && Instant::now() < self.expires
    }

    pub fn color_candidate(&self) -> Option<&str> {
        let text = self.color.as_deref()?;
        (!self.masked
            && !self.policy.masked
            && text == self.summary
            && !self.live.cancelled.load(Ordering::Acquire)
            && Instant::now() < self.expires)
            .then_some(text)
    }

    /// A write or the subsequent AX press may have reached its destination.
    /// Keep the card live for feedback, but never issue a second paste.
    pub fn paste_attempted(&self) -> bool {
        self.live.paste_attempted.load(Ordering::Acquire)
    }

    pub(super) fn claim_publication(&self) -> bool {
        !self.live.paste_attempted.swap(true, Ordering::AcqRel)
    }

    pub(super) fn paste_id(&self) -> &str {
        &self.live.id
    }

    pub(super) fn matches_paste_row(&self, row: &ClipRecord) -> bool {
        row.id == self.live.id && supported(row) && revision(row) == Some(self.revision)
    }

    pub(super) fn paste_current(&self, host: &HostState, inner: &HostInner) -> bool {
        #[cfg(test)]
        let observed = policy(inner);
        #[cfg(not(test))]
        let observed = policy_with_session(inner, |_| crate::clipboard::macos_try_notice_session());
        !self.masked && !self.policy.masked && self.current_for_policy(host, inner, observed)
    }

    pub fn link_address(&self) -> Option<&str> {
        if self.masked || self.policy.masked {
            return None;
        }
        self.address.as_deref()
    }

    fn dispatch_link(
        &self,
        host: &HostState,
        received: Instant,
        open: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        let address = self.link_address().ok_or_else(stale)?;
        self.dispatch_external(
            host,
            received,
            |item| notice_address(item, &self.summary).as_deref() == Some(address),
            || open(address),
        )
    }

    fn dispatch_external(
        &self,
        host: &HostState,
        received: Instant,
        matches: impl FnOnce(&ClipRecord) -> bool,
        open: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let fresh = || received.elapsed() < OPEN_LIFETIME;
        // The event queue may have waited behind an edit or clipboard job.
        // Recheck the original row at dispatch. A newer copy with another ID
        // does not invalidate the target on this particular card.
        {
            let store = {
                let inner = host.inner.try_lock().ok_or_else(stale)?;
                if !fresh()
                    || !self.current(host, &inner)
                    || self.live.opened.load(Ordering::Acquire)
                {
                    return Err(stale());
                }
                inner.store.clone()
            };
            let db = store.try_lock().ok_or_else(stale)?;
            if db.is_core_store() {
                return Err(stale());
            }
            let item = db.get_clip(&self.live.id).map_err(|_| {
                self.cancel();
                stale()
            })?;
            if item.id != self.live.id
                || !supported(&item)
                || !matches(&item)
                || revision(&item) != Some(self.revision)
            {
                self.cancel();
                return Err(stale());
            }
            let inner = host.inner.try_lock().ok_or_else(stale)?;
            if !fresh()
                || !Arc::ptr_eq(&store, &inner.store)
                || !self.current(host, &inner)
                || self.live.opened.swap(true, Ordering::AcqRel)
            {
                return Err(stale());
            }
        }
        // Never hold the host, store or stack lock across AppKit callbacks.
        let result = open();
        if result.is_err() {
            self.live.opened.store(false, Ordering::Release);
        }
        result
    }

    #[cfg(target_os = "macos")]
    pub fn open_link(&self, host: &HostState, received: Instant) -> Result<(), String> {
        self.dispatch_link(host, received, |address| host.open_macos_link(address))
    }

    pub fn cancel(&self) {
        self.live.cancelled.store(true, Ordering::Release);
    }

    fn current(&self, host: &HostState, inner: &HostInner) -> bool {
        self.current_for_policy(host, inner, policy(inner))
    }

    fn current_for_policy(
        &self,
        host: &HostState,
        inner: &HostInner,
        observed: Option<Policy>,
    ) -> bool {
        self.owner.ptr_eq(&Arc::downgrade(&host.inner))
            && Instant::now() < self.expires
            && !self.live.cancelled.load(Ordering::Acquire)
            && observed == Some(self.policy)
            && inner
                .deferred_hidden
                .try_lock()
                .is_some_and(|hidden| !hidden.contains(&self.live.id))
    }

    fn check(&self, host: &HostState) -> Result<(), String> {
        if host.macos_notice_current(self) {
            Ok(())
        } else {
            Err(stale())
        }
    }

    fn load(&self, host: &HostState) -> Result<ClipRecord, String> {
        self.check(host)?;
        let item = host.store().lock().get_clip(&self.live.id).map_err(|_| {
            self.cancel();
            stale()
        })?;
        if !supported(&item) || revision(&item) != Some(self.revision) {
            self.cancel();
            return Err(stale());
        }
        self.check(host)?;
        Ok(item)
    }

    fn visible_item(&self, host: &HostState) -> Result<ClipRecord, String> {
        self.check(host)?;
        if self.policy.masked {
            return Err(private());
        }
        self.load(host)
    }
}

impl HostState {
    pub fn macos_copy_notices(&self) -> Receiver<MacCopyNotice> {
        let (sender, receiver) = channel(CAPACITY);
        let mut inner = self.inner.lock();
        inner.macos_notices.reset();
        inner.macos_notices.cards.clear();
        inner.macos_notices.sender = Some(sender);
        receiver
    }

    pub fn macos_notice_current(&self, notice: &MacCopyNotice) -> bool {
        notice.current(self, &self.inner.lock())
    }

    /// Capture consent before debounce, private rendering or SQLite waits.
    /// A disabled observation never gains a ticket when the setting changes.
    pub(super) fn observe_macos_copy_notice(&self) -> Option<crate::clipboard::MacNoticeDelivery> {
        if self.keyboard_input_qa {
            return None;
        }
        let initial = policy(&self.inner.lock())?;
        let expires = Instant::now() + LIFETIME;
        let host = self.clone();
        Some(Box::new(move |saved| {
            host.emit_macos_copy_notice(saved, initial, expires)
        }))
    }

    fn emit_macos_copy_notice(&self, saved: &ClipRecord, initial: Policy, expires: Instant) {
        let (live, store, placement) = {
            let mut inner = self.inner.lock();
            if Instant::now() >= expires
                || policy(&inner) != Some(initial)
                || inner.deferred_hidden.lock().contains(&saved.id)
            {
                return;
            }
            let center = &inner.macos_notices;
            center.retire_if(|id| id == saved.id);
            if center.sender.as_ref().is_none_or(|s| s.capacity() == 0) || !supported(saved) {
                return;
            }
            if saved.kind == ClipKind::ImageClipItem
                && !saved.image_path.as_deref().is_some_and(|name| {
                    let path = Path::new(name);
                    path.starts_with(&inner.paths.image_library)
                        && inner.paths.is_allowed_image_content_file(path)
                })
            {
                return;
            }
            // Register before reading the persisted row. Edits and deletions
            // now cancel this particular card even while it is being built.
            // Unrelated DB writes and brief contention do not discard it.
            let live = Arc::new(Live {
                id: saved.id.clone(),
                cancelled: AtomicBool::new(false),
                favorited: AtomicBool::new(false),
                opened: AtomicBool::new(false),
                paste_attempted: AtomicBool::new(false),
            });
            inner.macos_notices.track(&live);
            (
                live,
                inner.store.clone(),
                Self::copy_toast_placement_token(&inner.config.copy_toast_placement),
            )
        };
        // A merge can reuse a previous ID. Read the committed row, including
        // any legacy document token, never the pre-deduplication object.
        let item = {
            let db = store.lock();
            if db.is_core_store() {
                return;
            }
            let Ok(item) = db.get_clip(&saved.id) else {
                return;
            };
            item
        };
        let Some(digest) = crate::ceabox::clip_revision(&item) else {
            return;
        };
        if !supported(&item) || Some(digest) != crate::ceabox::clip_revision(saved) {
            return;
        }
        let Some(revision) = crate::ceabox::revision(&(digest, &item.storage_revision)) else {
            return;
        };
        let (title, summary) = labels(&item, initial.masked);
        let image = item.kind == ClipKind::ImageClipItem;
        let notice = MacCopyNotice {
            title: title.into(),
            folder: !initial.masked && (image || item.kind == ClipKind::FileClipItem),
            address: if initial.masked {
                None
            } else {
                notice_address(&item, &summary)
            },
            color: if initial.masked {
                None
            } else {
                notice_color(&item, &summary)
            },
            summary,
            placement: placement.into(),
            image,
            pinnable: !initial.masked
                && (image
                    || item.kind.is_text_like()
                        && item
                            .body_text
                            .as_deref()
                            .is_none_or(|body| body.len() <= TEXT_LIMIT && !body.contains('\0'))),
            masked: initial.masked,
            owner: Arc::downgrade(&self.inner),
            live,
            policy: initial,
            expires,
            revision,
        };
        let inner = self.inner.lock();
        if notice.current(self, &inner) {
            if let Some(sender) = &inner.macos_notices.sender {
                let _ = sender.try_send(notice);
            }
        }
    }

    /// Load the exact saved version, including rich fields and the editor's
    /// optimistic write revision. Keep this snapshot in Rust only. Looking it
    /// up again by an ID from the UI could open a replacement record.
    pub fn macos_notice_edit_detail(&self, notice: &MacCopyNotice) -> Result<Value, String> {
        let item = notice.visible_item(self)?;
        let detail = serde_json::to_value(clip_to_detail(&item)).map_err(|_| failed())?;
        notice.check(self)?;
        Ok(detail)
    }

    pub fn macos_notice_text(&self, notice: &MacCopyNotice) -> Result<String, String> {
        let item = notice.visible_item(self)?;
        if !item.kind.is_text_like() {
            return Err(failed());
        }
        let body = item
            .body_text
            .filter(|s| !s.is_empty())
            .or_else(|| {
                let html = item.html_data.as_deref()?;
                crate::clipboard::macos_rich::html_text(html)
            })
            .ok_or_else(failed)?;
        if body.is_empty() || body.contains('\0') || body.len() > TEXT_LIMIT {
            return Err(tr(
                "文字为空或超过贴图上限。",
                "Text is empty or too large to pin.",
            )
            .into());
        }
        notice.check(self)?;
        Ok(body)
    }
}

#[cfg(target_os = "macos")]
impl HostState {
    /// Worker only. The card has its own lease, even when the clipboard
    /// window is hidden. Never synthesize a new clipboard page or menu.
    pub fn macos_notice_reveal_folder(
        &self,
        notice: &MacCopyNotice,
        received: Instant,
    ) -> Result<(), String> {
        self.allow_finder()?;
        self.reveal_notice_folder_with(notice, received, || {}, Self::run_finder)
    }

    fn reveal_notice_folder_with(
        &self,
        notice: &MacCopyNotice,
        received: Instant,
        after_pin: impl FnOnce(),
        run: impl FnOnce(std::process::Command) -> Result<(), String>,
    ) -> Result<(), String> {
        let current = || {
            if !notice.can_reveal_folder() || received.elapsed() >= OPEN_LIFETIME {
                return Err(stale());
            }
            notice.check(self)
        };
        current()?;
        let item = notice.visible_item(self)?;
        current()?;
        let mut pins = pin_paths(&item)?;
        let first = match item.kind {
            ClipKind::FileClipItem => item
                .file_paths
                .first()
                .map(String::as_str)
                .ok_or_else(stale)?,
            ClipKind::ImageClipItem => {
                let raw = item.image_path.as_deref().ok_or_else(stale)?;
                let path = Path::new(raw);
                let paths = self.inner.lock().paths.clone();
                if !path.starts_with(&paths.image_library)
                    || !paths.is_allowed_image_content_file(path)
                {
                    return Err(stale());
                }
                pins.push(macos_local_paths::open_for_reveal(path, true).ok_or_else(failed)?);
                raw
            }
            _ => return Err(stale()),
        };
        let stamps = pins
            .iter()
            .map(macos_local_paths::Stamp::read)
            .collect::<Result<Vec<_>, _>>()?;
        let parent = Self::pin_finder_folder(first)?;
        // Finder file records only need metadata. A managed image also has
        // a digest, which can reject a replacement from before the click.
        if item.kind == ClipKind::ImageClipItem {
            current()?;
            self.read_macos_managed_image(&item, Some(&item.content_hash))
                .map_err(|_| failed())?;
        }
        after_pin();
        current()?;
        notice.dispatch_external(
            self,
            received,
            |row| {
                row.kind == item.kind
                    && row.file_paths == item.file_paths
                    && row.image_path == item.image_path
            },
            || {
                // Recheck descriptors after the final row lookup. Do not
                // hold a host or database lock while checking paths or running Finder.
                verify_files(&item, &pins)?;
                if item.kind == ClipKind::ImageClipItem {
                    macos_local_paths::verify_pin(first, &pins[0]).map_err(|_| stale())?;
                }
                for (pin, stamp) in pins.iter().zip(&stamps) {
                    if &macos_local_paths::Stamp::read(pin)? != stamp {
                        return Err(stale());
                    }
                }
                let command = Self::finder_folder_command(&parent)?;
                notice.check(self)?;
                if received.elapsed() >= OPEN_LIFETIME {
                    return Err(stale());
                }
                run(command)
            },
        )
    }

    pub fn macos_notice_preview(&self, notice: &MacCopyNotice) -> Result<Vec<u8>, String> {
        let item = notice.visible_item(self)?;
        let bytes = self
            .read_macos_managed_image(&item, Some(&item.content_hash))
            .map_err(|_| failed())?;
        notice.load(self)?;
        Ok(bytes)
    }

    pub fn macos_notice_copy(&self, notice: &MacCopyNotice, version: i64) -> Result<(), String> {
        self.require_external_effects("copy notice")
            .map_err(|_| failed())?;
        notice.check(self)?;
        if Self::macos_quick_version() != Some(version) {
            return Err(board_changed());
        }
        let (payload, observed, pins) = self.prepare_notice_copy(notice)?;
        if version != observed {
            return Err(board_changed());
        }
        self.publish_notice_copy(notice, version, payload, &pins)
    }

    fn prepare_notice_copy(
        &self,
        notice: &MacCopyNotice,
    ) -> Result<
        (
            crate::clipboard_payload::PreparedClipboard,
            i64,
            Vec<std::fs::File>,
        ),
        String,
    > {
        let item = notice.load(self)?;
        let pins = pin_paths(&item)?;
        let (payload, version) = crate::clipboard_payload::prepare_pinned_records(
            std::slice::from_ref(&item),
            &self.paste_options(),
            &|image| self.read_macos_managed_image(image, Some(&image.content_hash)),
        )
        .map_err(|_| failed())?;
        Ok((payload, version, pins))
    }

    fn publish_notice_copy(
        &self,
        notice: &MacCopyNotice,
        version: i64,
        payload: crate::clipboard_payload::PreparedClipboard,
        pins: &[std::fs::File],
    ) -> Result<(), String> {
        let _write = self
            .clipboard_operation
            .try_lock()
            .ok_or_else(board_changed)?;
        payload
            .write_macos_if_unchanged(version, || {
                let item = notice.load(self)?;
                verify_files(&item, pins)?;
                notice.check(self)
            })
            .map_err(|_| {
                if self.macos_notice_current(notice) {
                    board_changed()
                } else {
                    stale()
                }
            })?;
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn board_changed() -> String {
    tr(
        "剪贴板已更新或不可用，未能复制。",
        "Clipboard changed or unavailable. Copy failed.",
    )
    .into()
}

fn pin_paths(item: &ClipRecord) -> Result<Vec<std::fs::File>, String> {
    if item.kind != ClipKind::FileClipItem {
        return Ok(Vec::new());
    }
    #[cfg(target_os = "macos")]
    {
        macos_local_paths::pin_paths(&item.file_paths, None).map_err(|_| failed())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(failed())
    }
}

fn verify_files(item: &ClipRecord, pins: &[std::fs::File]) -> Result<(), String> {
    if item.kind != ClipKind::FileClipItem {
        return Ok(());
    }
    if pins.is_empty() || item.file_paths.len() != pins.len() {
        return Err(stale());
    }
    #[cfg(target_os = "macos")]
    for (path, pin) in item.file_paths.iter().zip(pins) {
        macos_local_paths::verify_pin(path, pin).map_err(|_| stale())?;
    }
    Ok(())
}

impl HostState {
    pub fn macos_notice_favorite(&self, notice: &MacCopyNotice) -> Result<(), String> {
        self.require_external_effects("favorite notice")
            .map_err(|_| failed())?;
        notice.check(self)?;
        if notice.live.favorited.swap(true, Ordering::AcqRel) {
            return Err(tr(
                "此记录已收藏或正在收藏。",
                "Already saved or being added to favorites.",
            )
            .into());
        }
        let result = self.save_notice_favorite(notice, || {});
        if result.is_err() {
            notice.live.favorited.store(false, Ordering::Release);
            notice.check(self)?;
        }
        result
    }

    fn save_notice_favorite(
        &self,
        notice: &MacCopyNotice,
        before_commit: impl FnOnce(),
    ) -> Result<(), String> {
        let item = notice.load(self)?;
        let pins = pin_paths(&item)?;
        let library = self.inner.lock().paths.image_library.clone();
        let (favorite, assets) =
            favorites_drag::PreparedAssets::notice(&item, &library).map_err(|_| failed())?;
        verify_files(&item, &pins)?;
        notice.check(self)?;
        {
            let _operation = self.settings_operation.try_lock().ok_or_else(failed)?;
            let store = self.store();
            let db = store.lock();
            db.insert_favor_from_source_guarded(
                &favorite,
                "clip_item",
                &item.id,
                item.storage_revision.as_deref(),
                || {
                    before_commit();
                    let row = db.get_clip(&item.id)?;
                    if revision(&row) != Some(notice.revision) {
                        return Err(StoreError::Core(stale()));
                    }
                    // The transaction may have waited behind another writer.
                    // Bind the same file identities just before commit.
                    verify_files(&item, &pins).map_err(StoreError::Core)?;
                    // Never wait for the host lock while holding the store.
                    if !self
                        .inner
                        .try_lock()
                        .is_some_and(|inner| notice.current(self, &inner))
                    {
                        return Err(StoreError::Core(stale()));
                    }
                    Ok(())
                },
            )
            .map_err(|_| failed())?;
        }
        assets.commit_notice();
        self.emit_favorites_changed(&[favorite.id], &[]);
        Ok(())
    }
}

#[cfg(test)]
#[path = "macos_copy_notice_tests.rs"]
mod tests;

#[cfg(test)]
pub(super) use tests::{fixture as test_fixture, save as test_save};
