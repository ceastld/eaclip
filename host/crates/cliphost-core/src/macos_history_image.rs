//! A Finder history row is a reference. Only the explicit copy-to-history
//! command may read it, and a confirmation commits exactly the reviewed bytes.
use super::{local_image, Asset};
use crate::host::*;
use crate::macos_file_preview::{can_reveal_member, MAX_GROUP_FILES};

const MAX_IMAGES: usize = 20;
const MAX_BYTES: usize = 64 * 1024 * 1024;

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
    paths: Vec<String>,
    eligible: Vec<usize>,
    revision: [u8; 32],
}

pub struct MacHistoryImage {
    source: MacHistoryImageOffer,
    images: Vec<local_image::Import>,
    sheet: Option<Vec<u8>>,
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

    pub fn macos_history_image_group_offer(
        &self,
        id: &str,
        paths: &[String],
        lease: u64,
        ticket: &NativeClipboardActionRequest,
    ) -> Option<MacHistoryImageOffer> {
        self.allow_local_preview().ok()?;
        MacHistoryImageOffer::capture_group(self, id, paths, lease, ticket).ok()
    }
}

fn source_row(
    db: &AppStore,
    id: &str,
    expected: &[String],
) -> Result<(ClipRecord, [u8; 32]), String> {
    if db.is_core_store()
        || db.document_recovery_status().map_err(|_| failed())?["readOnly"] == true
    {
        return Err(failed());
    }
    let row = db.get_clip(id).map_err(|_| changed())?;
    if row.id != id
        || row.kind != ClipKind::FileClipItem
        || row.file_paths != expected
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
        Self::capture_paths(host, id, vec![path.to_owned()], vec![0], lease, ticket)
    }

    pub(super) fn capture_group(
        host: &HostState,
        id: &str,
        paths: &[String],
        lease: u64,
        ticket: &NativeClipboardActionRequest,
    ) -> Result<Self, String> {
        if !(2..=MAX_GROUP_FILES).contains(&paths.len()) {
            return Err(changed());
        }
        let eligible: Vec<_> = paths
            .iter()
            .enumerate()
            .filter(|(_, p)| can_reveal_member(p) && local_image::allowed_path(Path::new(p)))
            .map(|(index, _)| index)
            .collect();
        if eligible.is_empty() {
            return Err(changed());
        }
        Self::capture_paths(host, id, paths.to_owned(), eligible, lease, ticket)
    }

    fn capture_paths(
        host: &HostState,
        id: &str,
        paths: Vec<String>,
        eligible: Vec<usize>,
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
                paths,
                eligible,
                revision: [0; 32],
            }
        };
        offer.verify_page(host, &host.inner.lock())?;
        let (_, revision) = source_row(&offer.store.lock(), id, &offer.paths)?;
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

    fn verify_row(&self, db: &AppStore, count: usize) -> Result<(), String> {
        let (row, revision) = source_row(db, &self.id, &self.paths)?;
        if revision != self.revision {
            return Err(changed());
        }
        // Retention must not immediately evict the selected reference.
        // Count equal indexed timestamps conservatively at the boundary.
        let keep = self.limit - count as i32 + 1;
        if keep <= 0 {
            return Err(tr(
                "图片数量超过历史条数上限，请单独选择图片或提高上限。",
                "The batch exceeds the history limit. Choose one image or increase the limit.",
            )
            .into());
        }
        if !row.is_top
            && db.counts().map_err(|_| failed())?.0 >= keep
            && db
                .list_clip_keys()
                .map_err(|_| failed())?
                .into_iter()
                .filter(|item| !item.is_top && item.create_ms >= row.create_time.timestamp_millis())
                .take(keep as usize)
                .count()
                == keep as usize
        {
            return Err(tr(
                "保存副本会挤掉原记录。请先置顶原记录或提高历史条数上限。",
                "Saving a copy would remove the original entry. Pin it or increase the history limit first.",
            ).into());
        }
        Ok(())
    }

    fn verify(&self, host: &HostState, count: usize) -> Result<(), String> {
        self.verify_page(host, &host.inner.lock())?;
        self.verify_row(&self.store.lock(), count)?;
        self.verify_page(host, &host.inner.lock())
    }

    pub fn prepare(self, host: &HostState, clicked: Instant) -> Result<MacHistoryImage, String> {
        host.allow_local_preview().map_err(|_| changed())?;
        self.load(host, clicked)
    }

    pub fn group_choices(&self) -> Option<(&[String], &[usize], bool)> {
        (self.paths.len() > 1).then_some((
            &self.paths,
            &self.eligible,
            (2..=MAX_IMAGES).contains(&self.eligible.len()),
        ))
    }

    pub fn hold_menu(&self, host: &HostState) -> Result<NativeRevealRequest, String> {
        self.verify_page(host, &host.inner.lock())?;
        host.capture_macos_menu_reveal(self.page.clone())
            .map_err(|_| changed())
    }

    pub fn prepare_selection(
        self,
        host: &HostState,
        clicked: Instant,
        indices: &[usize],
    ) -> Result<MacHistoryImage, String> {
        host.allow_local_preview().map_err(|_| changed())?;
        self.load_selection(host, clicked, indices)
    }

    pub(super) fn load(
        self,
        host: &HostState,
        clicked: Instant,
    ) -> Result<MacHistoryImage, String> {
        if self.paths.len() != 1 {
            return Err(changed());
        }
        self.load_selection(host, clicked, &[0])
    }

    pub(super) fn load_selection(
        self,
        host: &HostState,
        clicked: Instant,
        indices: &[usize],
    ) -> Result<MacHistoryImage, String> {
        // A group grants one explicit choice or the exact ordered batch.
        // Never turn a filtered group into an implicit single-file read.
        match indices {
            [i] if self.eligible.contains(i) => {}
            all if (2..=MAX_IMAGES).contains(&all.len()) && all == self.eligible => {}
            _ => return Err(changed()),
        }
        let hold = self.hold_menu(host)?;
        self.verify(host, indices.len())?;
        if clicked < self.issued
            || !Instant::now()
                .checked_duration_since(clicked)
                .is_some_and(|age| age < Duration::from_secs(5))
        {
            return Err(changed());
        }
        let mut images = Vec::with_capacity(indices.len());
        let mut remaining = MAX_BYTES;
        for &index in indices {
            self.verify_page(host, &host.inner.lock())?;
            let image = local_image::Import::read(Path::new(&self.paths[index]))?;
            remaining = remaining.checked_sub(image.bytes().len()).ok_or_else(|| {
                tr(
                    "图片合计超过 64 MiB，请单独选择图片。",
                    "The images exceed 64 MiB in total. Choose one image.",
                )
                .to_owned()
            })?;
            images.push(image);
        }
        let sheet = (images.len() > 1)
            .then(|| contact_sheet(&images))
            .transpose()?;
        self.verify(host, images.len())?;
        Ok(MacHistoryImage {
            source: self,
            images,
            sheet,
            _hold: hold,
        })
    }
}

// Decode only the sanitized, orientation-corrected thumbnails. The fixed
// canvas fits the confirmation view at 2x and stays below its 2 MiB limit.
fn contact_sheet(images: &[local_image::Import]) -> Result<Vec<u8>, String> {
    let columns = match images.len() {
        2..=4 => 2,
        5..=9 => 3,
        10..=16 => 4,
        _ => 5,
    };
    let rows = (images.len() as u32).div_ceil(columns);
    let (width, height) = (640 / columns, 420 / rows);
    let mut canvas = image::RgbaImage::new(640, 420);
    for (index, import) in images.iter().enumerate() {
        let thumb =
            image::load_from_memory_with_format(import.preview().0, image::ImageFormat::Png)
                .map_err(|_| failed())?
                .thumbnail(width - 8, height - 8)
                .into_rgba8();
        let x = index as u32 % columns * width + (width - thumb.width()) / 2;
        let y = index as u32 / columns * height + (height - thumb.height()) / 2;
        image::imageops::replace(&mut canvas, &thumb, i64::from(x), i64::from(y));
    }
    let mut bytes = std::io::Cursor::new(Vec::new());
    canvas
        .write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(|_| failed())?;
    Ok(bytes.into_inner())
}

impl MacHistoryImage {
    pub fn image_count(&self) -> usize {
        self.images.len()
    }

    /// The single-image preview describes its original. The group preview
    /// describes the sheet and reports the total size of the originals.
    pub fn preview(&self) -> (&[u8], &'static str, u32, u32, usize) {
        match &self.sheet {
            Some(png) => (
                png,
                "png",
                640,
                420,
                self.images.iter().map(|i| i.bytes().len()).sum(),
            ),
            None => self.images[0].preview(),
        }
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
        let count = self.images.len();
        source.verify(host, count)?;
        let mut items = Vec::with_capacity(count);
        for image in &self.images {
            image.verify().map_err(|_| changed())?;
            let bytes = image.bytes();
            let mut item = ClipRecord::new_text("", "manual");
            item.kind = ClipKind::ImageClipItem;
            item.body_text = None;
            item.content_hash = crate::model::sha256_hex(bytes);
            if image.preview().1 == "png" {
                item.perceptual_hash = crate::model::perceptual_hash_png(bytes).unwrap_or_default();
            }
            items.push(item);
        }
        {
            let _operation = host.history_operation.lock();
            source.verify(host, count)?;
            let dir = Arc::new(
                macos_local_paths::open_image_library(&source.directory).ok_or_else(failed)?,
            );
            // Keep all assets rollback-capable until the single DB commit.
            let mut assets = Vec::with_capacity(count);
            for (item, image) in items.iter_mut().zip(&self.images) {
                let leaf = format!("clipboard-{}.{}", item.id, image.preview().1);
                let asset = Asset::write_new(dir.clone(), &source.directory, &leaf, image.bytes())
                    .map_err(|_| failed())?;
                item.image_path = Some(asset.path().into());
                assets.push(asset);
            }
            let db = source.store.lock();
            let tx = db
                .connection()
                .unchecked_transaction()
                .map_err(|_| failed())?;
            source.verify_row(&db, count)?;
            // History sorts by milliseconds descending. Preserve Finder order
            // even for identical images added in the same clock tick.
            let now = chrono::Utc::now();
            for (index, item) in items.iter_mut().enumerate() {
                item.create_time = now - chrono::Duration::milliseconds(index as i64);
                item.update_time = item.create_time;
                db.insert_clip(item, true)
                    .map_err(|_| failed())?
                    .ok_or_else(failed)?;
            }
            before_commit();
            for (image, asset) in self.images.iter().zip(&assets) {
                image.verify().map_err(|_| changed())?;
                asset.verify().map_err(|_| failed())?;
            }
            let inner = host.inner.try_lock().ok_or_else(changed)?;
            source.verify_page(host, &inner)?;
            tx.commit().map_err(|_| failed())?;
            for asset in &mut assets {
                asset.retain();
            }
        }
        host.emit_clip_changed(&items, &[]);
        host.trigger_cleanup();
        host.on_new_clip_added();
        Ok(())
    }
}
