//! Reviewed local history backups for the native Windows and macOS data page.
//! The immutable plan owns the source and its destination. Only the selected
//! commit path can create files. Neither path captures or syncs a clipboard.
use super::{asset_path, files, verify_directory, Asset, Directory, Stamp, *};
use crate::host::favorite_transfer::{picture, Picture};
use std::fs::File;

#[path = "history_archive.rs"]
mod archive;
#[cfg(test)]
#[path = "local_history_transfer_tests.rs"]
mod tests;

/// The same selection is bound to preview and commit. File groups are
/// classified before any conversion to path text on the destination.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryScope {
    pub text: bool,
    pub images: bool,
    pub files: bool,
}

impl HistoryScope {
    pub const ALL: Self = Self {
        text: true,
        images: true,
        files: true,
    };

    fn check(self) -> Result<(), String> {
        if self.text || self.images || self.files {
            Ok(())
        } else {
            Err(tr(
                "请至少选择一类历史记录。",
                "Select at least one history type.",
            )
            .to_owned())
        }
    }

    fn includes(self, kind: ClipKind) -> bool {
        match kind {
            ClipKind::ImageClipItem => self.images,
            ClipKind::FileClipItem => self.files,
            kind if kind.is_text_like() => self.text,
            // Unsupported records are always counted as skipped.
            _ => true,
        }
    }
}

const MAX_ROWS: usize = 50_000;
const MAX_BYTES: usize = 512 * 1024 * 1024;
const MAX_REFERENCES: usize = 128;

fn changed() -> String {
    tr("历史、设置或所选文件已变化，或操作已取消。请重新选择并核对。","History, settings or the selected file changed, or the transfer was cancelled. Review again.").into()
}
fn limit() -> String {
    tr("历史备份超出限制。最多 5 万条、10 万条路径、512 MiB，单条说明和文本合计最多 16 MiB，图片总像素也有限制。",
       "History backups support 50,000 items, 100,000 file paths, 512 MiB and 16 MiB of text and metadata per item. Total image pixels are also limited.").into()
}
fn local_only() -> String {
    tr("请使用本机普通目录或完整的 .eaclip-history 文件。不支持链接、云盘、离线文件或超过 512 MiB 的备份。",
       "Use a regular local folder or a complete .eaclip-history file up to 512 MiB. Links, cloud storage and offline files are unsupported.").into()
}
fn unavailable() -> String {
    tr(
        "当前历史不可读写。请先完成清空或数据恢复操作。",
        "History is unavailable. Finish any pending clear or data recovery first.",
    )
    .into()
}
fn write_failed() -> String {
    tr(
        "未能保存历史备份或导入记录。请检查权限和可用空间。",
        "Could not save the backup or import history. Check permissions and available space.",
    )
    .into()
}
fn missing_file() -> String {
    tr("原文件缺失或不是普通本机文件。未导入任何记录，可改用路径文本。","Some original files are missing or not regular local files. Nothing was imported. Try importing paths as text.").into()
}

fn check_db(db: &AppStore) -> Result<(), String> {
    if db.is_core_store()
        || db.document_recovery_status().map_err(|_| unavailable())?["readOnly"] == true
    {
        return Err(unavailable());
    }
    Ok(())
}

// Bound both row count and bytes before decoding. Keep database locks out
// of image validation and file reads. Retain rowid order for equal times.
fn export_index(db: &AppStore) -> Result<Vec<Vec<String>>, String> {
    check_db(db)?;
    let mut stmt = db
        .connection()
        .prepare(
            "SELECT id,length(CAST(extra_json AS BLOB)) FROM clip_item
         ORDER BY is_top DESC,create_time DESC,rowid ASC",
        )
        .map_err(|_| unavailable())?;
    let index = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, usize>(1)?)))
        .map_err(|_| unavailable())?;
    let mut batches = vec![];
    let mut batch = vec![];
    let mut bytes = 0;
    for (i, record) in index.enumerate() {
        let (id, size) = record.map_err(|_| unavailable())?;
        if i >= MAX_ROWS || size > 32 * 1024 * 1024 || id.len() > 4096 {
            return Err(limit());
        }
        if !batch.is_empty() && (batch.len() >= 256 || bytes + size > 4 * 1024 * 1024) {
            batches.push(std::mem::take(&mut batch));
            bytes = 0;
        }
        batch.push(id);
        bytes += size;
    }
    if !batch.is_empty() {
        batches.push(batch);
    }
    Ok(batches)
}

fn export_batch(db: &AppStore, ids: &[String]) -> Result<Vec<ClipRecord>, String> {
    let keys = ids.iter().map(String::as_str).collect::<Vec<_>>();
    let mut batch = db.list_clips_by_ids(&keys).map_err(|_| unavailable())?;
    ids.iter()
        .map(|id| batch.remove(id).ok_or_else(changed))
        .collect()
}

fn hash_row(hash: &mut blake3::Hasher, row: &ClipRecord) -> Result<(), String> {
    crate::clipboard_payload::require_output_projection(row)?;
    serde_json::to_writer(hash, &(row, &row.storage_revision)).map_err(|_| unavailable())
}

fn revision(db: &AppStore) -> Result<blake3::Hash, String> {
    let before = db.change_stamp().map_err(|_| unavailable())?;
    let mut hash = blake3::Hasher::new();
    for ids in export_index(db)? {
        for row in export_batch(db, &ids)? {
            hash_row(&mut hash, &row)?;
        }
    }
    if db.change_stamp().map_err(|_| unavailable())? != before {
        return Err(changed());
    }
    Ok(hash.finalize())
}

struct Target {
    store: Arc<Mutex<AppStore>>,
    paths: AppPaths,
    limit: i32,
}
impl Target {
    fn capture(host: &HostState) -> Result<Self, String> {
        host.require_external_effects("transfer local history")
            .map_err(|_| unavailable())?;
        let inner = host.inner.lock();
        let target = Self {
            store: inner.store.clone(),
            paths: inner.paths.clone(),
            limit: inner.config.max_item_size,
        };
        target.check(&inner)?;
        Ok(target)
    }
    fn check(&self, inner: &HostInner) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        if inner.macos_isolated_core {
            return Err(unavailable());
        }
        if inner.pending_clear.is_some()
            || inner.cleanup_busy
            || !inner
                .deferred_hidden
                .try_lock()
                .is_some_and(|hidden| hidden.is_empty())
        {
            return Err(unavailable());
        }
        if !Arc::ptr_eq(&inner.store, &self.store)
            || inner.paths.data_root != self.paths.data_root
            || inner.paths.image_library != self.paths.image_library
            || self.limit != inner.config.max_item_size
        {
            return Err(changed());
        }
        Ok(())
    }
    fn gate(&self, host: &HostState, cancelled: &AtomicBool) -> Result<(), String> {
        if cancelled.load(Ordering::Acquire) || host.keyboard_input_qa {
            return Err(changed());
        }
        let inner = host.inner.try_lock().ok_or_else(changed)?;
        self.check(&inner)
    }
}

struct Export {
    directory: Arc<Directory>,
    bytes: Vec<u8>,
    revision: blake3::Hash,
    images: Vec<(PathBuf, Stamp)>,
}

impl Export {
    fn publish(
        self,
        host: &HostState,
        target: &Target,
        path: &Path,
        cancelled: &AtomicBool,
        before: impl FnOnce(),
    ) -> Result<(), String> {
        let parent = path.parent().ok_or_else(local_only)?;
        let raw = parent.to_str().ok_or_else(local_only)?;
        let leaf = path
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or_else(local_only)?;
        verify_directory(raw, &self.directory).map_err(|_| changed())?;
        let temp = format!(".eaclip-{}.part", Uuid::new_v4().simple());
        let asset = Asset::write_new(self.directory.clone(), parent, &temp, &self.bytes)
            .map_err(|_| write_failed())?;
        drop(self.bytes);
        before();
        let _operation = host.history_operation.lock();
        let db = target.store.lock();
        if revision(&db)? != self.revision {
            return Err(changed());
        }
        // Windows must retain handles without FILE_SHARE_WRITE/DELETE until publish.
        #[cfg(windows)]
        let _held = self
            .images
            .iter()
            .map(|(path, stamp)| stamp.hold_verified(path))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| changed())?;
        #[cfg(target_os = "macos")]
        for (path, stamp) in &self.images {
            stamp.verify(path).map_err(|_| changed())?;
        }
        verify_directory(raw, &self.directory).map_err(|_| changed())?;
        target.gate(host, cancelled)?;
        asset.finish_as(leaf).map_err(|_| write_failed())
    }
}

// Purely lexical. Never probe a filename from an untrusted backup to preview
// it. Reopening local references requires a separate explicit confirmation.
fn reference_allowed(raw: &str) -> bool {
    use std::path::Component;
    let path = Path::new(raw);
    if !path.is_absolute() || path.file_name().is_none()
        || raw.chars().any(|c| c.is_control() || matches!(c,'\u{061c}'|'\u{200e}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{feff}'))
        || path.components().any(|part|matches!(part,Component::ParentDir|Component::CurDir)){
        return false;
    }
    #[cfg(target_os = "macos")]
    if files::cloud_path(path) {
        return false;
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        if !matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)))
            || raw[2..].contains(':')
        {
            return false;
        }
    }
    true
}

struct Preview {
    selected: Vec<bool>,
    duplicates: usize,
    required: Option<usize>,
}
impl Preview {
    fn read(db: &AppStore, rows: &[ClipRecord], limit: i32) -> Result<Self, String> {
        let selected = db
            .history_transfer_candidates(rows)
            .map_err(|_| unavailable())?;
        if selected.len() != rows.len() {
            return Err(changed());
        }
        let duplicates = selected.iter().filter(|&&yes| !yes).count();
        let additional = rows
            .iter()
            .zip(&selected)
            .filter(|(row, yes)| **yes && !row.is_top)
            .count();
        let total = db.counts().map_err(|_| unavailable())?.0.max(0) as usize + additional;
        let required = (additional > 0 && total > limit.max(1) as usize).then_some(total);
        Ok(Self {
            selected,
            duplicates,
            required,
        })
    }
}

struct Import {
    source: File,
    stamp: Stamp,
    rows: Vec<ClipRecord>,
    pictures: Vec<(usize, Picture)>,
    paths: Vec<(usize, Vec<String>)>,
    plain: Preview,
    references: Option<Preview>,
}

impl Import {
    fn prepare(
        target: &Target,
        source: File,
        stamp: Stamp,
        mut data: archive::Archive,
    ) -> Result<Self, String> {
        let db = target.store.lock();
        check_db(&db)?;
        let before = db.change_stamp().map_err(|_| unavailable())?;
        let n = data.rows.iter().map(|r| r.file_paths.len()).sum::<usize>();
        let references = if data.same_platform
            && (1..=MAX_REFERENCES).contains(&n)
            && data
                .rows
                .iter()
                .flat_map(|r| r.file_paths.iter())
                .all(|p| reference_allowed(p))
        {
            Some(Preview::read(&db, &data.rows, target.limit)?)
        } else {
            None
        };
        // Eligibility for restoring references must not affect detection of
        // file groups that are already in this library.
        let mut present = HashSet::new();
        if data.same_platform && n != 0 && references.is_none() {
            let (indexes, groups): (Vec<_>, Vec<_>) = data
                .rows
                .iter()
                .enumerate()
                .filter(|(_, row)| {
                    row.kind == ClipKind::FileClipItem
                        && row.file_paths.iter().all(|p| Path::new(p).is_absolute())
                })
                .unzip();
            if !groups.is_empty() {
                let selected = db
                    .history_transfer_candidates(&groups)
                    .map_err(|_| unavailable())?;
                present.extend(
                    indexes
                        .into_iter()
                        .zip(selected)
                        .filter_map(|(i, append)| (!append).then_some(i)),
                );
            }
        }
        let mut paths = vec![];
        for (i, row) in data
            .rows
            .iter_mut()
            .enumerate()
            .filter(|(_, row)| row.kind == ClipKind::FileClipItem)
        {
            // A native file group already present on this machine must not
            // also generate a second history item containing path text.
            if present.contains(&i) {
                continue;
            }
            if references.as_ref().is_some_and(|p| !p.selected[i]) {
                paths.push((i, row.file_paths.clone()));
                continue;
            }
            let originals = std::mem::take(&mut row.file_paths);
            row.kind = ClipKind::TextClipItem;
            row.body_text = Some(originals.join("\n"));
            if references.is_some() {
                paths.push((i, originals));
            }
        }
        let plain = Preview::read(&db, &data.rows, target.limit)?;
        if db.change_stamp().map_err(|_| unavailable())? != before {
            return Err(changed());
        }
        Ok(Self {
            source,
            stamp,
            rows: data.rows,
            pictures: data.pictures,
            paths,
            plain,
            references,
        })
    }

    fn append(
        mut self,
        host: &HostState,
        target: &Target,
        path: &Path,
        restore: bool,
        cancelled: &AtomicBool,
        before: impl FnOnce(),
    ) -> Result<(), String> {
        let preview = if restore {
            self.references.as_ref().ok_or_else(missing_file)?
        } else {
            &self.plain
        };
        if let Some(n) = preview.required {
            return Err(crate::trf!(
                "请将记录历史条目上限提高到至少 {n} 后重试。",
                "Raise the history limit to at least {n} and try again."
            ));
        }
        if !preview.selected.contains(&true) {
            return Err(tr(
                "这些历史记录已存在。",
                "All these history items already exist.",
            )
            .into());
        }
        let mut pins = Vec::new();
        if restore {
            for (i, paths) in self.paths {
                let row = &mut self.rows[i];
                row.kind = ClipKind::FileClipItem;
                row.body_text = None;
                for raw in &paths {
                    let file =
                        files::open_for_reveal(Path::new(raw), true).ok_or_else(missing_file)?;
                    let stamp = Stamp::read(&file).map_err(|_| missing_file())?;
                    pins.push((raw.clone(), file, stamp));
                }
                row.file_paths = paths;
            }
        }
        let source_ok = || {
            path.to_str()
                .is_some_and(|raw| files::verify_pin(raw, &self.source).is_ok())
                && self.stamp.verify(path).is_ok()
        };
        if !source_ok() {
            return Err(changed());
        }
        let library = &target.paths.image_library;
        let mut directory = None;
        let mut assets = vec![];
        for (i, pic) in self.pictures {
            if !preview.selected[i] {
                continue;
            }
            if cancelled.load(Ordering::Acquire) {
                return Err(changed());
            }
            target.check(&host.inner.lock())?;
            if directory.is_none() {
                directory = Some(Arc::new(
                    files::open_image_library(library).ok_or_else(write_failed)?,
                ));
            }
            let leaf = format!("history-{}.{}", Uuid::new_v4().simple(), pic.extension);
            let asset = Asset::write_new(
                directory.clone().ok_or_else(write_failed)?,
                library,
                &leaf,
                &pic.bytes,
            )
            .map_err(|_| write_failed())?;
            #[cfg(target_os = "macos")]
            let asset = {
                let mut asset = asset;
                asset.release_handle();
                asset
            };
            self.rows[i].image_path = Some(asset.path().to_owned());
            self.rows[i].perceptual_hash =
                crate::model::perceptual_hash_png(&pic.bytes).unwrap_or_default();
            assets.push(asset);
        }
        before();
        {
            let _operation = host.history_operation.lock();
            let db = target.store.lock();
            target.gate(host, cancelled)?;
            let allowed = || {
                source_ok()
                    && assets.iter().all(|a| a.verify().is_ok())
                    && pins.iter().all(|(raw, file, stamp)| {
                        files::verify_pin(raw, file).is_ok() && stamp.verify(Path::new(raw)).is_ok()
                    })
                    && target.gate(host, cancelled).is_ok()
            };
            db.append_history_transfer(&self.rows, &preview.selected, target.limit, allowed)
                .map_err(|_| changed())?;
            for asset in &mut assets {
                asset.retain();
            }
            drop(assets);
        }
        // Invalidate the native list once, without a new capture, payload
        // broadcast, usage event, system clipboard write or sync enqueue.
        host.push_event("clipChanged", clip_changed_ts());
        Ok(())
    }
}

enum Transfer {
    Export(Export),
    Import(Import),
}

/// Public counts are for display only. The reviewed rows and target stay
/// private, so an import cannot be redirected or augmented after approval.
pub struct LocalHistoryTransfer {
    pub texts: usize,
    pub images: usize,
    pub files: usize,
    pub pinned: usize,
    pub plain_fallbacks: usize,
    pub skipped: usize,
    pub excluded: usize,
    pub copied: Option<(DateTime<Utc>, DateTime<Utc>)>,
    pub source_platform: &'static str,
    pub duplicates: usize,
    pub bytes: usize,
    path: PathBuf,
    target: Target,
    transfer: Transfer,
}
impl LocalHistoryTransfer {
    fn new(
        counts: archive::Counts,
        bytes: usize,
        path: PathBuf,
        target: Target,
        transfer: Transfer,
    ) -> Self {
        let duplicates = match &transfer {
            Transfer::Import(plan) => plan.plain.duplicates,
            _ => 0,
        };
        Self {
            texts: counts.texts,
            images: counts.images,
            files: counts.files,
            pinned: counts.pinned,
            plain_fallbacks: counts.plain_fallbacks,
            skipped: counts.skipped,
            excluded: counts.excluded,
            copied: counts.copied,
            source_platform: counts.source_platform,
            duplicates,
            bytes,
            path,
            target,
            transfer,
        }
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn is_import(&self) -> bool {
        matches!(&self.transfer, Transfer::Import(_))
    }
    fn preview(&self, original: bool) -> Option<&Preview> {
        let Transfer::Import(plan) = &self.transfer else {
            return None;
        };
        if original {
            plan.references.as_ref()
        } else {
            Some(&plan.plain)
        }
    }
    pub fn required_limit(&self, original: bool) -> Option<usize> {
        self.preview(original).and_then(|p| p.required)
    }
    pub fn reference_duplicates(&self) -> usize {
        self.preview(true).map_or(0, |p| p.duplicates)
    }
    pub fn can_restore_file_references(&self) -> bool {
        self.preview(true).is_some()
    }
    pub fn reference_paths(&self) -> impl Iterator<Item = &str> {
        let groups = match &self.transfer {
            Transfer::Import(plan) => plan.paths.as_slice(),
            _ => &[],
        };
        groups
            .iter()
            .flat_map(|(_, paths)| paths.iter().map(String::as_str))
    }
    pub fn reference_count(&self) -> usize {
        self.reference_paths().count()
    }

    fn commit(
        self,
        host: &HostState,
        cancelled: &AtomicBool,
        restore: bool,
        before: impl FnOnce(),
    ) -> Result<(), String> {
        host.require_external_effects("transfer local history")
            .map_err(|_| unavailable())?;
        if cancelled.load(Ordering::Acquire) {
            return Err(changed());
        }
        self.target.check(&host.inner.lock())?;
        match self.transfer {
            Transfer::Export(export) if !restore => {
                export.publish(host, &self.target, &self.path, cancelled, before)
            }
            Transfer::Export(_) => Err(changed()),
            Transfer::Import(import) => {
                import.append(host, &self.target, &self.path, restore, cancelled, before)
            }
        }
    }
}
impl HostState {
    pub fn plan_history_export(&self, directory: &Path) -> Result<LocalHistoryTransfer, String> {
        self.plan_history_export_scope(directory, HistoryScope::ALL)
    }

    pub fn plan_history_export_scope(
        &self,
        directory: &Path,
        scope: HistoryScope,
    ) -> Result<LocalHistoryTransfer, String> {
        scope.check()?;
        let target = Target::capture(self)?;
        let handle = files::open_image_library(directory).ok_or_else(local_only)?;
        let path = directory.join(format!(
            "EaClip-{}-{}.eaclip-history",
            Local::now().format("%Y%m%d-%H%M%S"),
            Uuid::new_v4().simple()
        ));
        path.to_str().ok_or_else(local_only)?;
        let batches = export_index(&target.store.lock())?;
        let mut hash = blake3::Hasher::new();
        let rows = batches
            .into_iter()
            .flat_map(|ids| match export_batch(&target.store.lock(), &ids) {
                Ok(records) => records.into_iter().map(Ok).collect::<Vec<_>>(),
                Err(error) => vec![Err(error)],
            })
            .map(|item| {
                let row = item?;
                hash_row(&mut hash, &row)?;
                Ok(row)
            });
        let mut images = Vec::new();
        let backup = archive::encode(scope, rows, |row| {
            let Some(locator) = row.image_path.as_deref() else {
                return Ok(None);
            };
            let Ok(path) = asset_path(locator, &target.paths.image_library) else {
                return Ok(None);
            };
            let Some(file) = files::open_for_reveal(&path, true) else {
                return Ok(None);
            };
            let stamp = Stamp::read(&file).map_err(|_| changed())?;
            let Some(bytes) =
                files::read_pinned_preview(&path, &file, crate::clipboard_sync::MAX_IMAGE_BYTES)
            else {
                return Ok(None);
            };
            stamp.verify(&path).map_err(|_| changed())?;
            images.push((path, stamp));
            Ok(Some(bytes))
        })?;
        let size = backup.bytes.len();
        let export = Export {
            directory: Arc::new(handle),
            bytes: backup.bytes,
            revision: hash.finalize(),
            images,
        };
        Ok(LocalHistoryTransfer::new(
            backup.counts,
            size,
            path,
            target,
            Transfer::Export(export),
        ))
    }

    pub fn plan_history_import(&self, path: &Path) -> Result<LocalHistoryTransfer, String> {
        self.plan_history_import_scope(path, HistoryScope::ALL)
    }

    pub fn plan_history_import_scope(
        &self,
        path: &Path,
        scope: HistoryScope,
    ) -> Result<LocalHistoryTransfer, String> {
        scope.check()?;
        let target = Target::capture(self)?;
        if !path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("eaclip-history"))
        {
            return Err(local_only());
        }
        let file = files::open_for_reveal(path, true).ok_or_else(local_only)?;
        let stamp = Stamp::read(&file).map_err(|_| local_only())?;
        let bytes = files::read_pinned_preview(path, &file, MAX_BYTES).ok_or_else(local_only)?;
        stamp.verify(path).map_err(|_| changed())?;
        let size = bytes.len();
        let mut data = archive::decode(scope, &bytes)?;
        drop(bytes);
        let counts = std::mem::take(&mut data.counts);
        let import = Import::prepare(&target, file, stamp, data)?;
        Ok(LocalHistoryTransfer::new(
            counts,
            size,
            path.to_owned(),
            target,
            Transfer::Import(import),
        ))
    }

    pub fn commit_history_transfer(
        &self,
        plan: LocalHistoryTransfer,
        cancelled: &AtomicBool,
    ) -> Result<(), String> {
        plan.commit(self, cancelled, false, || {})
    }

    /// The UI offers this only after showing every path on a second review.
    pub fn commit_history_transfer_with_references(
        &self,
        plan: LocalHistoryTransfer,
        cancelled: &AtomicBool,
    ) -> Result<(), String> {
        plan.commit(self, cancelled, true, || {})
    }
}
