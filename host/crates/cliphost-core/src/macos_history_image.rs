//! A Finder history row is a reference. Only the explicit copy-to-history
//! command may read it, and a confirmation commits exactly the reviewed bytes.
use super::{local_image, Asset};
use crate::host::*;

fn changed() -> String {
    tr(
        "记录、文件或窗口已变化，请重新选择。",
        "The item, file or window changed. Select it again.",
    )
    .into()
}

fn failed() -> String {
    tr(
        "未能保存图片副本，请检查历史数据目录和可用空间。",
        "Could not save the image copy. Check the history data folder and available space.",
    )
    .into()
}

pub struct MacHistoryImageOffer {
    page: NativeClipboardActionRequest,
    lease: u64,
    issued: Instant,
    store: Arc<Mutex<AppStore>>,
    directory: PathBuf,
    mask_epoch: u64,
    limit: i32,
    id: String,
    path: String,
    revision: [u8; 32],
}

pub struct MacHistoryImage {
    source: MacHistoryImageOffer,
    image: local_image::Import,
    _hold: NativeRevealRequest,
}

impl HostState {
    /// Worker only. Check the database, never the filesystem or pasteboard,
    /// while presenting the menu. A filtered group is not a single file.
    pub fn macos_history_image_offer(
        &self,
        id: &str,
        path: &str,
        lease: u64,
        ticket: &NativeClipboardActionRequest,
    ) -> Option<MacHistoryImageOffer> {
        if !local_image::allowed_path(Path::new(path)) || self.allow_local_preview().is_err() {
            return None;
        }
        MacHistoryImageOffer::capture(self, id, path, lease, ticket).ok()
    }
}

fn source_row(db: &AppStore, id: &str, expected: &str) -> Result<(ClipRecord, [u8; 32]), String> {
    if db.is_core_store()
        || db.document_recovery_status().map_err(|_| failed())?["readOnly"] == true
    {
        return Err(failed());
    }
    let row = db.get_clip(id).map_err(|_| changed())?;
    if row.id != id
        || row.kind != ClipKind::FileClipItem
        || !matches!(row.file_paths.as_slice(), [path] if path == expected)
        || crate::clipboard_payload::require_output_projection(&row).is_err()
    {
        return Err(changed());
    }
    let revision = crate::ceabox::revision(&(&row, &row.storage_revision)).ok_or_else(changed)?;
    Ok((row, revision))
}

impl MacHistoryImageOffer {
    pub(super) fn capture(
        host: &HostState,
        id: &str,
        path: &str,
        lease: u64,
        ticket: &NativeClipboardActionRequest,
    ) -> Result<Self, String> {
        let mut offer = {
            let inner = host.inner.lock();
            Self {
                page: ticket.clone(),
                lease,
                issued: Instant::now(),
                store: inner.store.clone(),
                directory: inner.paths.image_temp.clone(),
                mask_epoch: inner.macos_mask_epoch,
                limit: inner.config.max_item_size,
                id: id.to_owned(),
                path: path.to_owned(),
                revision: [0; 32],
            }
        };
        offer.verify_page(host, &host.inner.lock())?;
        let (row, revision) = source_row(&offer.store.lock(), id, path)?;
        offer.path = row.file_paths.into_iter().next().ok_or_else(changed)?;
        offer.revision = revision;
        offer.verify_page(host, &host.inner.lock())?;
        Ok(offer)
    }

    fn verify_page(&self, host: &HostState, inner: &HostInner) -> Result<(), String> {
        if self.id.is_empty()
            || self.lease == 0
            || self.issued.elapsed() >= Duration::from_secs(120)
            || host.keyboard_input_qa
            || inner.macos_isolated_core
            || inner.config.mask_sensitive_text
            || inner.macos_mask_epoch != self.mask_epoch
            || self.limit < 1
            || self.limit != inner.config.max_item_size
            || inner.paths.image_temp != self.directory
            || !Arc::ptr_eq(&inner.store, &self.store)
            || !inner
                .native_context_menu
                .is_some_and(|menu| menu.id == self.lease && menu.owner == "clipboard")
            || !is_clipboard_chrome_route(&inner.ui.clipboard_route)
            || inner.spa_overlay_open
            || inner.has_open_host_overlay
            || inner.ole_drag_active
            || !macos_fifo::visible(inner, &self.id)
        {
            return Err(changed());
        }
        host.verify_native_clipboard_action_locked(inner, &self.page)
            .map_err(|_| changed())
    }

    fn verify_row(&self, db: &AppStore) -> Result<(), String> {
        let (row, revision) = source_row(db, &self.id, &self.path)?;
        if revision != self.revision {
            return Err(changed());
        }
        // Retention must not immediately evict the selected reference.
        // Count equal indexed timestamps conservatively at the boundary.
        if !row.is_top
            && db.counts().map_err(|_| failed())?.0 >= self.limit
            && db
                .list_clip_keys()
                .map_err(|_| failed())?
                .into_iter()
                .filter(|item| !item.is_top && item.create_ms >= row.create_time.timestamp_millis())
                .take(self.limit as usize)
                .count()
                == self.limit as usize
        {
            return Err(tr(
                "保存副本会挤掉原记录。请先置顶原记录或提高历史条数上限。",
                "Saving a copy would remove the original entry. Pin it or increase the history limit first.",
            ).into());
        }
        Ok(())
    }

    fn verify(&self, host: &HostState) -> Result<(), String> {
        self.verify_page(host, &host.inner.lock())?;
        self.verify_row(&self.store.lock())?;
        self.verify_page(host, &host.inner.lock())
    }

    pub fn prepare(self, host: &HostState, clicked: Instant) -> Result<MacHistoryImage, String> {
        host.allow_local_preview().map_err(|_| changed())?;
        self.load(host, clicked)
    }

    pub(super) fn load(
        self,
        host: &HostState,
        clicked: Instant,
    ) -> Result<MacHistoryImage, String> {
        let hold = host
            .capture_macos_menu_reveal(self.page.clone())
            .map_err(|_| changed())?;
        self.verify(host)?;
        if clicked < self.issued
            || !Instant::now()
                .checked_duration_since(clicked)
                .is_some_and(|age| age < Duration::from_secs(5))
        {
            return Err(changed());
        }
        let image = local_image::Import::read(Path::new(&self.path))?;
        self.verify(host)?;
        Ok(MacHistoryImage {
            source: self,
            image,
            _hold: hold,
        })
    }
}

impl MacHistoryImage {
    /// Only the sanitized thumbnail and dimensions may cross into AppKit.
    pub fn preview(&self) -> (&[u8], &'static str, u32, u32, usize) {
        self.image.preview()
    }

    pub fn current(&self, host: &HostState) -> bool {
        self.source.verify_page(host, &host.inner.lock()).is_ok()
    }

    /// Worker only, after an explicit approval. Cancellation drops this plan.
    pub fn commit(self, host: &HostState) -> Result<(), String> {
        host.allow_local_preview().map_err(|_| changed())?;
        self.save(host, || {})
    }

    pub(super) fn save(self, host: &HostState, before_commit: impl FnOnce()) -> Result<(), String> {
        let source = &self.source;
        source.verify(host)?;
        self.image.verify().map_err(|_| changed())?;
        let bytes = self.image.bytes();
        let extension = self.image.preview().1;
        let mut item = ClipRecord::new_text("", "manual");
        item.kind = ClipKind::ImageClipItem;
        item.body_text = None;
        item.content_hash = crate::model::sha256_hex(bytes);
        if extension == "png" {
            item.perceptual_hash = crate::model::perceptual_hash_png(bytes).unwrap_or_default();
        }
        {
            let _operation = host.history_operation.lock();
            source.verify(host)?;
            let dir =
                macos_local_paths::open_image_library(&source.directory).ok_or_else(failed)?;
            let leaf = format!("clipboard-{}.{extension}", item.id);
            let mut asset = Asset::write_new(Arc::new(dir), &source.directory, &leaf, bytes)
                .map_err(|_| failed())?;
            item.image_path = Some(asset.path().into());
            let db = source.store.lock();
            let tx = db
                .connection()
                .unchecked_transaction()
                .map_err(|_| failed())?;
            source.verify_row(&db)?;
            // Explicit Add, like a Finder drop, never merges or replaces rows.
            db.insert_clip(&item, true)
                .map_err(|_| failed())?
                .ok_or_else(failed)?;
            before_commit();
            self.image.verify().map_err(|_| changed())?;
            asset.verify().map_err(|_| failed())?;
            let inner = host.inner.try_lock().ok_or_else(changed)?;
            source.verify_page(host, &inner)?;
            tx.commit().map_err(|_| failed())?;
            asset.retain();
        }
        host.emit_clip_changed(&[item], &[]);
        host.trigger_cleanup();
        host.on_new_clip_added();
        Ok(())
    }
}
