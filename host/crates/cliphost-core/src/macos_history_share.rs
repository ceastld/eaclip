//! One confirmation owns one selection and one set of paired receivers.
//! Only an explicit approval may read file contents or create an outbox entry.
use super::{macos_favorite_clipboard::Asset, macos_local_paths as local, *};
use crate::lan::{self, LanDiscoveredPeer as Peer, LanProtocolAttachment as Attachment};
use std::{
    ffi::{c_char, CString},
    fs::File,
    os::fd::{AsRawFd, FromRawFd},
};

#[cfg(test)]
#[path = "macos_history_share_tests.rs"]
mod tests;

const MAX_BYTES: usize = 64 * 1024 * 1024;

// Matches cliphost-http's MaxPrepareJsonBytes. Account for JSON escaping
// and metadata using the same wire type as the receiving service.
fn check_request(payload: &Value) -> Result<(), String> {
    let request: LanPrepareMessageRequest =
        serde_json::from_value(payload.clone()).map_err(|_| changed())?;
    if serde_json::to_vec(&request).map_err(|_| changed())?.len()
        > lan::MAX_TEXT_LENGTH + 512 * 1024
    {
        return Err(tr(
            "编码后的消息过长，请分批发送。",
            "Encoded message too long. Send fewer items at a time.",
        )
        .into());
    }
    Ok(())
}

fn changed() -> String {
    tr(
        "选择、附件或配对已变化，请重新选择。",
        "The selection, files or pairing changed. Choose again.",
    )
    .into()
}
fn unavailable() -> String {
    tr("只能发送本机上的非空普通文件和原图，不支持文件夹、链接或云端文件。",
       "Choose nonempty local files or original images. Folders, links and cloud files are unsupported.").into()
}
fn too_large() -> String {
    tr(
        "正文最多 1 MiB，附件最多 100 个、合计 64 MiB。",
        "Limit: 1 MiB of text and 100 attachments totaling 64 MiB.",
    )
    .into()
}

fn safe_label(s: &str) -> bool {
    !s.trim().is_empty()
        && !s.chars().any(|c| {
            c.is_control()
                || matches!(c,
        '\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
}

#[derive(PartialEq, Eq)]
struct Recipient {
    id: String,
    binding: String,
    alias: String,
    online: bool,
}
impl Recipient {
    fn of(peer: &Peer) -> Result<Self, String> {
        if !peer.trusted()
            || peer.is_pull()
            || peer.token.as_deref().is_none_or(str::is_empty)
            || lan::safe_identifier(&peer.device_id).is_err()
            || !safe_label(&peer.alias)
        {
            return Err(changed());
        }
        Ok(Self {
            id: peer.device_id.clone(),
            binding: HostState::lan_pairing_binding(peer),
            alias: peer.alias.clone(),
            online: peer.online,
        })
    }

    fn label(&self) -> String {
        let state = if self.online {
            tr("在线", "Online")
        } else {
            tr("离线", "Offline")
        };
        format!(
            "{} · {state} · {}",
            self.alias.chars().take(40).collect::<String>(),
            self.id
        )
    }
}

struct Source {
    path: PathBuf,
    name: String,
    pin: File,
    stamp: local::Stamp,
    digest: Option<String>,
    len: usize,
}
#[derive(Default)]
struct Content {
    text: String,
    sources: Vec<Source>,
    bytes: usize,
}

impl Content {
    fn collect(
        &mut self,
        row: ClipRecord,
        paths: &AppPaths,
        files: &mut Vec<(PathBuf, Option<String>)>,
    ) -> Result<(), String> {
        match row.kind {
            kind if kind.is_text_like() => {
                let plain = row
                    .body_text
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        row.html_data
                            .as_deref()
                            .and_then(crate::clipboard::macos_rich::html_text)
                    })
                    .filter(|s| !s.trim().is_empty() && !s.contains('\0'))
                    .ok_or_else(|| {
                        tr(
                            "请选择含有正文的记录。",
                            "Select items with a plain-text representation.",
                        )
                        .to_owned()
                    })?;
                if !self.text.is_empty() {
                    self.text.push_str("\n\n");
                }
                if self.text.len() + plain.len() > lan::MAX_TEXT_LENGTH {
                    return Err(too_large());
                }
                self.text.push_str(&plain);
            }
            ClipKind::ImageClipItem => {
                let path = Path::new(row.image_path.as_deref().ok_or_else(unavailable)?);
                if !path.starts_with(&paths.image_library)
                    || !paths.is_allowed_image_content_file(path)
                {
                    return Err(unavailable());
                }
                files.push((path.to_owned(), Some(row.content_hash)));
            }
            ClipKind::FileClipItem if !row.file_paths.is_empty() => {
                files.extend(row.file_paths.into_iter().map(|p| (PathBuf::from(p), None)));
            }
            _ => return Err(unavailable()),
        }
        Ok(())
    }

    fn file(&mut self, path: &Path, digest: Option<&str>) -> Result<(), String> {
        if let Some(existing) = self.sources.iter_mut().find(|s| s.path == path) {
            if let Some(hash) = digest {
                if existing.digest.as_deref().is_some_and(|old| old != hash) {
                    return Err(changed());
                }
                existing.digest = Some(hash.into());
            }
            return Ok(());
        }
        if self.sources.len() >= lan::MAX_ATTACHMENTS {
            return Err(too_large());
        }
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| safe_label(s) && !s.contains('\\'))
            .ok_or_else(unavailable)?;
        let pin = local::open_for_reveal(path, true).ok_or_else(unavailable)?;
        let stamp = local::Stamp::read(&pin)?;
        let len = usize::try_from(pin.metadata().map_err(|_| unavailable())?.len())
            .map_err(|_| too_large())?;
        if len == 0 {
            return Err(unavailable());
        }
        if len > MAX_BYTES - self.bytes {
            return Err(too_large());
        }
        self.bytes += len;
        self.sources.push(Source {
            path: path.into(),
            name: name.into(),
            pin,
            stamp,
            digest: digest.map(str::to_owned),
            len,
        });
        Ok(())
    }
}

fn read_selection(
    db: &AppStore,
    ids: &[String],
    mut visit: impl FnMut(ClipRecord) -> Result<(), String>,
) -> Result<blake3::Hash, String> {
    let before = db.change_stamp().map_err(|_| changed())?;
    let mut hash = blake3::Hasher::new();
    for id in ids {
        let row = db.get_clip(id).map_err(|_| changed())?;
        if row.id != *id {
            return Err(changed());
        }
        crate::clipboard_payload::require_output_projection(&row)?;
        serde_json::to_writer(&mut hash, &(&row, &row.storage_revision)).map_err(|_| changed())?;
        visit(row)?;
    }
    if db.change_stamp().map_err(|_| changed())? != before {
        return Err(changed());
    }
    Ok(hash.finalize())
}

// Directory creation and rollback stay under pinned descriptors, even if
// someone replaces a component of the path during the review.
unsafe extern "C" {
    fn eaclip_outbox_child(parent: i32, leaf: *const c_char, exclusive: bool) -> i32;
    fn eaclip_discard_empty_outbox(parent: i32, leaf: *const c_char, directory: i32);
}
struct Outbox {
    parent: File,
    name: CString,
    dir: Arc<File>,
    assets: Vec<Asset>,
    retained: bool,
}
impl Outbox {
    fn create(root: &Path, id: &str) -> Result<Self, String> {
        fn child(parent: &File, leaf: &std::ffi::CStr, exclusive: bool) -> Result<File, String> {
            let fd = unsafe { eaclip_outbox_child(parent.as_raw_fd(), leaf.as_ptr(), exclusive) };
            if fd < 0 {
                return Err(unavailable());
            }
            Ok(unsafe { File::from_raw_fd(fd) })
        }
        let data = local::open_image_library(root).ok_or_else(unavailable)?;
        let share = child(&data, c"LanShare", false)?;
        let parent = child(&share, c"Outbox", false)?;
        let name = CString::new(lan::safe_identifier(id)?).map_err(|_| unavailable())?;
        let dir = Arc::new(child(&parent, &name, true)?);
        Ok(Self {
            parent,
            name,
            dir,
            assets: vec![],
            retained: false,
        })
    }

    fn stage(&mut self, folder: &Path, source: &Source) -> Result<Value, String> {
        source.stamp.verify(&source.path)?;
        let bytes = local::read_pinned_preview(&source.path, &source.pin, source.len)
            .ok_or_else(changed)?;
        if bytes.len() != source.len
            || source
                .digest
                .as_deref()
                .is_some_and(|hash| !hash.eq_ignore_ascii_case(&crate::model::sha256_hex(&bytes)))
        {
            return Err(changed());
        }
        let meta = Attachment {
            id: Uuid::new_v4().simple().to_string(),
            name: source.name.clone(),
            mime_type: lan::resolve_mime(&source.name),
            size_bytes: bytes.len() as i64,
            sha256: lan::sha256_hex(&bytes),
        };
        let mut asset = Asset::write_new(self.dir.clone(), folder, &meta.id, &bytes)?;
        asset.release_handle();
        let mut att = json!(meta);
        att["localPath"] = json!(asset.path());
        att["status"] = json!("staged");
        self.assets.push(asset);
        Ok(att)
    }
}
impl Drop for Outbox {
    fn drop(&mut self) {
        if !self.retained {
            self.assets.clear();
            unsafe {
                eaclip_discard_empty_outbox(
                    self.parent.as_raw_fd(),
                    self.name.as_ptr(),
                    self.dir.as_raw_fd(),
                );
            }
        }
    }
}

/// A retry sends only the verified bytes, never a file reopened by path after
/// checking the digest. An incomplete message cannot fall back to text-only.
pub(super) fn snapshots(staged: &[(Attachment, PathBuf)]) -> Result<Vec<Vec<u8>>, String> {
    let mut budget = MAX_BYTES;
    staged
        .iter()
        .map(|(meta, path)| {
            let size = usize::try_from(meta.size_bytes).map_err(|_| changed())?;
            budget = budget.checked_sub(size).ok_or_else(too_large)?;
            let data = local::read_local_image(path, size as u64).ok_or_else(changed)?;
            if data.len() != size || lan::sha256_hex(&data) != meta.sha256 {
                return Err(changed());
            }
            Ok(data)
        })
        .collect()
}

/// A menu is a display-only snapshot. Pairing credentials, device identifiers
/// and addresses never become GPUI row keys. Only the original confirmation
/// plan can turn the index back into a recipient.
pub struct MacHistoryRecipients {
    recipients: Vec<Recipient>,
    icons: Vec<&'static str>,
    sender: String,
    ids: Vec<String>,
    lease: u64,
    deadline: Instant,
}

const MENU_DEVICE_LIMIT: usize = 32;

fn recipients(lan: &LanRuntime, menu: bool) -> Result<Vec<Recipient>, String> {
    let mut peers = vec![];
    if lan.enabled {
        for (id, peer) in &lan.discovered {
            if !peer.trusted() || peer.is_pull() {
                continue;
            }
            if id != &peer.device_id
                || (menu && (peers.len() >= MENU_DEVICE_LIMIT || peer.alias.len() > 256))
            {
                return Err(changed());
            }
            peers.push(Recipient::of(peer)?);
        }
    }
    if peers.is_empty() {
        return Err(tr(
            "请先开启设备互传并配对一台支持接收消息的设备。",
            "Enable device sharing and pair a device that can receive messages first.",
        )
        .into());
    }
    peers.sort_by(|a, b| (!a.online, &a.alias, &a.id).cmp(&(!b.online, &b.alias, &b.id)));
    Ok(peers)
}

impl MacHistoryRecipients {
    fn capture(
        host: &HostState,
        page: &NativeClipboardActionRequest,
        lease: u64,
        ids: &[String],
    ) -> Option<Self> {
        if !(1..=100).contains(&ids.len())
            || ids.iter().any(|id| id.trim().is_empty())
            || ids.iter().collect::<HashSet<_>>().len() != ids.len()
        {
            return None;
        }
        let paths = {
            let inner = host.inner.try_lock()?;
            validate(host, &inner, page, lease, ids).ok()?;
            inner.paths.clone()
        };
        // No probing, database reads, attachment opens or waits on the menu
        // path. Contention and unusually large sets use the existing chooser.
        let lan = host.lan.try_lock()?;
        if lan.discovered.len() > 512 || lan.lan_root != paths.data_root.join("LanShare") {
            return None;
        }
        let recipients = recipients(&lan, true).ok()?;
        let mut names = HashSet::new();
        let mut icons = Vec::with_capacity(recipients.len());
        for p in &recipients {
            // The confirmation shows the first 40 characters plus the actual
            // device ID. Ambiguous labels must use that detailed chooser.
            if p.alias.trim() != p.alias || p.alias.chars().count() > 40
                || !names.insert(p.alias.to_lowercase())
            {
                return None;
            }
            let kind = lan.discovered.get(&p.id)?.device_kind;
            icons.push(lan.device_presentation.peer_display_kind(&p.id, kind).as_str());
        }
        Some(Self {
            recipients,
            icons,
            sender: lan.identity.device_id.clone(),
            ids: ids.to_vec(),
            lease,
            deadline: Instant::now() + Duration::from_secs(120),
        })
    }

    pub fn rows(&self) -> impl Iterator<Item = (&str, bool, &'static str)> {
        self.recipients.iter().zip(&self.icons).map(|(p, &icon)| (p.alias.as_str(), p.online, icon))
    }

    /// Index equal to the number of rows denotes an explicit "all" choice.
    /// Reject even a valid index if it could now point to another pairing.
    pub fn review_index(&self, plan: &MacHistoryShare, index: usize) -> Result<usize, String> {
        if self.lease != plan.lease || self.sender != plan.sender || self.ids != plan.ids
            || self.recipients != plan.recipients || Instant::now() >= self.deadline
            || (index == self.recipients.len() && !(2..=8).contains(&index))
        {
            return Err(changed());
        }
        plan.selected(index)?;
        Ok(index)
    }
}

pub struct MacHistoryShare {
    store: Arc<Mutex<AppStore>>,
    root: PathBuf,
    page: NativeClipboardActionRequest,
    lease: u64,
    deadline: Instant,
    ids: Vec<String>,
    revision: blake3::Hash,
    content: Content,
    recipients: Vec<Recipient>,
    sender: String,
}

fn validate(
    host: &HostState,
    inner: &HostInner,
    page: &NativeClipboardActionRequest,
    lease: u64,
    ids: &[String],
) -> Result<(), String> {
    host.verify_native_clipboard_action_locked(inner, page)
        .map_err(|_| changed())?;
    if inner.config.mask_sensitive_text {
        return Err(tr(
            "隐私遮罩开启时无法发送历史。",
            "History sharing is unavailable while sensitive content is masked.",
        )
        .into());
    }
    if inner.macos_isolated_core
        || host.keyboard_input_qa
        || !is_clipboard_chrome_route(&inner.ui.clipboard_route)
        || !inner
            .native_context_menu
            .is_some_and(|m| m.id == lease && m.owner == "clipboard")
        || ids.iter().any(|id| !macos_fifo::visible(inner, id))
    {
        return Err(changed());
    }
    Ok(())
}

impl MacHistoryShare {
    fn prepare(
        host: &HostState,
        ids: Vec<String>,
        page: NativeClipboardActionRequest,
        lease: u64,
    ) -> Result<Self, String> {
        if !(1..=100).contains(&ids.len())
            || ids.iter().any(|id| id.trim().is_empty())
            || ids.iter().collect::<HashSet<_>>().len() != ids.len()
        {
            return Err(changed());
        }
        let deadline = Instant::now() + Duration::from_secs(120);
        let (store, paths) = {
            let inner = host.inner.lock();
            validate(host, &inner, &page, lease, &ids)?;
            (inner.store.clone(), inner.paths.clone())
        };
        let (recipients, sender) = {
            let lan = host.lan.lock();
            (recipients(&lan, false)?, lan.identity.device_id.clone())
        };
        let mut files = vec![];
        let mut content = Content::default();
        let revision = read_selection(&store.lock(), &ids, |row| {
            content.collect(row, &paths, &mut files)
        })?;
        for (path, hash) in files {
            content.file(&path, hash.as_deref())?;
        }
        Ok(Self {
            store,
            root: paths.data_root,
            page,
            lease,
            deadline,
            ids,
            revision,
            content,
            recipients,
            sender,
        })
    }

    pub fn choices(&self) -> Vec<String> {
        let mut labels = self
            .recipients
            .iter()
            .map(Recipient::label)
            .collect::<Vec<_>>();
        if labels.len() > 1 && labels.len() <= 8 {
            labels.push(format!(
                "{} ({})",
                tr("全部已配对设备", "All paired devices"),
                labels.len()
            ));
        }
        labels
    }
    pub fn conversation_index(&self, conversation: &str) -> Result<usize, String> {
        if conversation == ALL_CONVERSATION_ID {
            if self.recipients.len() > 8 {
                return Err(tr(
                    "设备超过 8 台，请选择一个单独的会话。",
                    "Choose an individual conversation when more than eight devices are paired.",
                )
                .into());
            }
            return Ok(self.recipients.len());
        }
        let id = conversation.strip_prefix("dm:").ok_or_else(changed)?;
        self.recipients
            .iter()
            .position(|peer| peer.id == id)
            .ok_or_else(changed)
    }
    fn selected(&self, index: usize) -> Result<&[Recipient], String> {
        if index == self.recipients.len() && (1..=8).contains(&index) {
            Ok(&self.recipients)
        } else {
            self.recipients
                .get(index)
                .map(std::slice::from_ref)
                .ok_or_else(changed)
        }
    }

    pub fn review(&self, index: usize) -> Result<Vec<String>, String> {
        let selected = self.selected(index)?;
        let mut lines = selected.iter().map(Recipient::label).collect::<Vec<_>>();
        let n = self.ids.len();
        let size = self.content.text.len();
        let files = self.content.sources.len();
        let bytes = self.content.bytes;
        lines.push(crate::trf!(
            "\n共 {n} 条记录，纯文本 {size} 字节，附件 {files} 个（{bytes} 字节）。",
            "\n{n} items, {size} bytes of plain text, {files} attachments ({bytes} bytes)."
        ));
        if files > 0 {
            lines.push(
                tr(
                    "将发送原始文件，包括文件名和可能包含的位置等元数据。",
                    "Original files include names and may contain location or other metadata.",
                )
                .into(),
            );
        }
        lines.push(
            tr(
                "离线或失败时会在队列中自动重试。",
                "Queued transfers retry automatically if a device is offline or delivery fails.",
            )
            .into(),
        );
        let summary = lines.join("\n");
        let mut pages = vec![summary.clone()];
        let mut used = 0;
        for (i, source) in self.content.sources.iter().enumerate() {
            let name = format!("\n{}. {} ({} B)", i + 1, source.name, source.len);
            let width = name.chars().count();
            if i % 8 == 0 && i > 0 || used + width > 500 {
                pages.push(summary.clone());
                used = 0;
            }
            pages.last_mut().unwrap().push_str(&name);
            used += width;
        }
        Ok(pages)
    }

    fn current(
        &self,
        host: &HostState,
        inner: &HostInner,
        cancelled: &AtomicBool,
    ) -> Result<(), String> {
        validate(host, inner, &self.page, self.lease, &self.ids)?;
        if Instant::now() >= self.deadline
            || !Arc::ptr_eq(&inner.store, &self.store)
            || inner.paths.data_root != self.root
            || cancelled.load(Ordering::Acquire)
        {
            return Err(changed());
        }
        Ok(())
    }

    fn targets(&self, lan: &LanRuntime, index: usize) -> Result<Vec<Peer>, String> {
        let selected = self.selected(index)?;
        if !lan.enabled
            || lan.identity.device_id != self.sender
            || lan.lan_root != self.root.join("LanShare")
            || (index == self.recipients.len()
                && lan
                    .discovered
                    .values()
                    .filter(|p| p.trusted() && !p.is_pull())
                    .count()
                    != selected.len())
        {
            return Err(changed());
        }
        selected
            .iter()
            .map(|expected| {
                let peer = lan.discovered.get(&expected.id).ok_or_else(changed)?;
                if Recipient::of(peer)? != *expected {
                    return Err(changed());
                }
                Ok(peer.clone())
            })
            .collect()
    }

    fn persist(
        self,
        host: &HostState,
        index: usize,
        cancelled: &AtomicBool,
    ) -> Result<Value, String> {
        self.current(host, &host.inner.lock(), cancelled)?;
        self.targets(&host.lan.lock(), index)?;
        let id = Uuid::new_v4().simple().to_string();
        let folder = self.root.join("LanShare").join("Outbox").join(&id);
        let mut outbox = None;
        let mut attachments = vec![];
        if !self.content.sources.is_empty() {
            let mut stage = Outbox::create(&self.root, &id)?;
            for source in &self.content.sources {
                self.current(host, &host.inner.lock(), cancelled)?;
                attachments.push(stage.stage(&folder, source)?);
            }
            for source in &self.content.sources {
                source.stamp.verify(&source.path)?;
            }
            for asset in &stage.assets {
                asset.verify()?;
            }
            outbox = Some(stage);
        }
        // None of the file I/O above runs with the store or LAN lock held.
        let db = self.store.lock();
        if read_selection(&db, &self.ids, |_| Ok(()))? != self.revision {
            return Err(changed());
        }
        let inner = host.inner.try_lock().ok_or_else(changed)?;
        let lan = host.lan.try_lock().ok_or_else(changed)?;
        let targets = self.targets(&lan, index)?;
        let conversation = if index < self.recipients.len() {
            format!("dm:{}", targets[0].device_id)
        } else {
            ALL_CONVERSATION_ID.to_owned()
        };
        let mut payload = HostState::lan_outgoing(
            &lan,
            &id,
            &conversation,
            &self.content.text,
            attachments,
            &targets,
        );
        for (i, peer) in targets.iter().enumerate() {
            payload["deliveries"][i]["pairingBinding"] =
                json!(HostState::lan_pairing_binding(peer));
        }
        check_request(&payload)?;
        self.current(host, &inner, cancelled)?;
        db.insert_lan_message(&id, &conversation, &payload.to_string())
            .map_err(|_| changed())?;
        if let Some(stage) = &mut outbox {
            for asset in &mut stage.assets {
                asset.retain();
            }
            stage.retained = true;
        }
        Ok(payload)
    }
}

impl HostState {
    fn history_share_runtime_denied(&self) -> bool {
        cfg!(test)
            || crate::NATIVE_ACCEPTANCE_BUILD
            || crate::is_headless()
            || std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() == Ok("1")
            || self.keyboard_input_qa
    }

    pub fn macos_history_recipients(
        &self,
        page: &NativeClipboardActionRequest,
        lease: u64,
        ids: &[String],
    ) -> Option<MacHistoryRecipients> {
        if self.history_share_runtime_denied() || !self.lan.try_lock()?.enabled {
            return None;
        }
        let store = self.inner.try_lock()?.store.clone();
        if store.try_lock()?.is_core_store() {
            return None;
        }
        MacHistoryRecipients::capture(self, page, lease, ids)
    }

    fn permit_history_share(&self) -> Result<(), String> {
        if self.history_share_runtime_denied() {
            return Err(changed());
        }
        self.require_external_effects("share selected history")
    }

    pub fn macos_prepare_history_share(
        &self,
        ids: Vec<String>,
        page: NativeClipboardActionRequest,
        lease: u64,
    ) -> Result<MacHistoryShare, String> {
        self.permit_history_share()?;
        MacHistoryShare::prepare(self, ids, page, lease)
    }

    pub fn macos_queue_history_share(
        &self,
        plan: MacHistoryShare,
        index: usize,
        cancelled: &AtomicBool,
    ) -> Result<(), String> {
        self.permit_history_share()?;
        let payload = plan.persist(self, index, cancelled)?;
        self.notify_lan_outgoing(payload["id"].as_str().ok_or_else(changed)?, &payload);
        Ok(())
    }
}
