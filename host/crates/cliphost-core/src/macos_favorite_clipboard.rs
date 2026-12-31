//! Explicit one-shot media imports. Only clipboard imports read AppKit
//! contents. Checking and committing use workers and never start a monitor.
use super::macos_local_paths::Stamp;
use super::*;
use crate::clipboard::{FavoriteBoard, FavoriteMedia};
use std::{
    ffi::{c_char, CString},
    fs::File,
    io::Write,
    os::fd::{AsRawFd, FromRawFd},
};

#[path = "macos_favorite_image.rs"]
mod local_image;

#[path = "macos_history_image.rs"]
mod history_image;
pub use history_image::{MacHistoryImage, MacHistoryImageOffer};

#[path = "macos_favorite_capture.rs"]
mod capture;
pub use capture::MacFavoriteCapture;

#[cfg(test)]
#[path = "macos_favorite_clipboard_tests.rs"]
mod tests;

fn changed() -> String {
    tr(
        "剪贴板或收藏夹已变化，请重新选择。",
        "The clipboard or favorites changed. Select again.",
    )
    .into()
}

fn unsupported() -> String {
    tr(
        "请复制 1 到 20 张图片或 1 到 50 个本机文件或文件夹。受保护的内容无法收藏。",
        "Copy 1–20 images or 1–50 local files or folders. Protected content cannot be saved.",
    )
    .into()
}

fn failed() -> String {
    tr(
        "未能完整保存收藏，请检查数据目录和可用空间。",
        "Could not save all favorites. Check the data folder and available space.",
    )
    .into()
}

struct Selection {
    clipboard: Option<(FavoriteBoard, i64)>,
    capture: Option<capture::Binding>,
    page: NativeClipboardActionRequest,
    _hold: NativeRevealRequest,
    expires: Instant,
    blacklist: String,
    parent: Option<String>,
    revision: String,
}

enum Media {
    Raw(FavoriteMedia),
    Images(Vec<(bool, Vec<u8>)>),
    Files(Vec<String>, Vec<File>),
    LocalImage(local_image::Import),
}

/// Intentionally not cloneable. Dropping a confirmation releases the page
/// hold, pasteboard snapshot and file descriptors without writing anything.
pub struct MacClipboardFavorite {
    selection: Selection,
    media: Media,
}

impl MacClipboardFavorite {
    pub fn kind(&self) -> &'static str {
        match &self.media {
            Media::Raw(FavoriteMedia::Files(_)) | Media::Files(..) => "file",
            _ => "image",
        }
    }

    /// Only checked media is ready to present for confirmation.
    pub fn count(&self) -> usize {
        match &self.media {
            Media::Raw(_) => 0,
            Media::Images(items) => items.len(),
            Media::Files(paths, _) => paths.len(),
            Media::LocalImage(_) => 1,
        }
    }
}

impl HostState {
    /// A direct Mac launch can prefill one text draft. The sole route argument
    /// is its opaque ID. Saving still requires the usual Collect confirmation.
    pub fn macos_open_text_draft(&self, title: String, data: String) -> bool {
        if title.len().saturating_add(data.len()) > 128 * 1024
            || title.contains('\0')
            || data.contains('\0')
        {
            return false;
        }
        let mut item = FavorRecord::from_clip(&ClipRecord::new_text(data, ""), None);
        item.source_clip_id = None;
        item.name = if title.is_empty() {
            item.body_text.clone().unwrap_or_default()
        } else {
            title
        };
        let id = self.register_collect_draft(item);
        {
            let mut inner = self.inner.lock();
            // Two consecutive requests may arrive before GPUI next consumes
            // navigation. Never replace another draft or a pending tab change.
            if inner.ui.pending_nav.contains_key("clipboard") {
                drop(inner);
                let _ = self.collect_discard(&json!({"draftId":id}));
                return false;
            }
            inner
                .ui
                .pending_nav
                .insert("clipboard", format!("/favorites/new?draftId={id}"));
        }
        self.request_show();
        true
    }

    /// Call on the foreground thread with the menu event's changeCount.
    pub fn macos_prepare_clipboard_favorite(
        &self,
        parent: Option<&str>,
        revision: &str,
        expected: i64,
        ticket: &NativeClipboardActionRequest,
    ) -> Result<MacClipboardFavorite, String> {
        let board = FavoriteBoard::general().ok_or_else(changed)?;
        self.capture_favorite_media(board, parent, revision, expected, ticket)
    }

    fn capture_favorite_media(
        &self,
        board: FavoriteBoard,
        parent: Option<&str>,
        revision: &str,
        expected: i64,
        ticket: &NativeClipboardActionRequest,
    ) -> Result<MacClipboardFavorite, String> {
        if expected < 0 {
            return Err(changed());
        }
        let mut selection = Selection::capture(self, parent, revision, ticket)?;
        let data = board
            .read(expected, &selection.blacklist)
            .map_err(|status| match status {
                -2 => changed(),
                -1 => tr(
                    "无法读取剪贴板，请检查 macOS 粘贴权限。",
                    "Could not read the clipboard. Check macOS paste permissions.",
                )
                .to_owned(),
                _ => unsupported(),
            })?;
        selection.clipboard = Some((board, expected));
        selection.verify(self)?;
        Ok(MacClipboardFavorite {
            selection,
            media: Media::Raw(data),
        })
    }

    /// On a worker, validate all images in memory or pin only the metadata
    /// of Finder references. No new image, folder or database row yet.
    pub fn macos_check_clipboard_favorite(
        &self,
        prepared: MacClipboardFavorite,
    ) -> Result<MacClipboardFavorite, String> {
        let MacClipboardFavorite { selection, media } = prepared;
        selection.verify(self)?;
        let media = match media {
            Media::Raw(FavoriteMedia::Files(paths)) => {
                if paths.iter().any(|path| {
                    path.len() > 4096
                        || path.contains("//")
                        || path.split('/').any(|part| matches!(part, "." | ".."))
                }) {
                    return Err(unsupported());
                }
                let pins = macos_local_paths::pin_paths(&paths, None).map_err(|_| unsupported())?;
                Media::Files(paths, pins)
            }
            Media::Raw(FavoriteMedia::Images(images)) => {
                let images = images.normalized().ok_or_else(unsupported)?;
                let mut budget = crate::image_gif::snapshot::GIF_PIXEL_BUDGET;
                for (gif, bytes) in &images {
                    if *gif {
                        crate::image_gif::snapshot::validate_animation(bytes, &mut budget)
                            .map_err(|_| unsupported())?;
                    }
                }
                Media::Images(images)
            }
            _ => return Err(changed()),
        };
        {
            let _operation = self.settings_operation.lock();
            let paths = self.inner.lock().paths.clone();
            selection.destination(&self.store().lock(), &paths)?;
        }
        selection.verify(self)?;
        Ok(MacClipboardFavorite { selection, media })
    }

    /// Consume the confirmation exactly once. No history capture, clipboard
    /// write, simulated input or program launch is part of this operation.
    pub fn macos_commit_clipboard_favorite(
        &self,
        prepared: MacClipboardFavorite,
    ) -> Result<Value, String> {
        if matches!(&prepared.media, Media::LocalImage(_)) && !self.native_path_dialogs_enabled() {
            return Err(changed());
        }
        prepared.save(self, || {})
    }
}

impl Selection {
    fn capture(
        host: &HostState,
        parent: Option<&str>,
        revision: &str,
        ticket: &NativeClipboardActionRequest,
    ) -> Result<Self, String> {
        Self::bind(host, parent, revision, ticket, None)
    }

    fn bind(
        host: &HostState,
        parent: Option<&str>,
        revision: &str,
        ticket: &NativeClipboardActionRequest,
        capture: Option<capture::Binding>,
    ) -> Result<Self, String> {
        if host.keyboard_input_qa
            || revision.is_empty()
            || parent.is_some_and(|id| {
                id.trim().is_empty()
                    || crate::panel::is_root_folder_id(id)
                    || crate::panel::is_orphans_folder_id(id)
            })
        {
            return Err(changed());
        }
        let selection = Self {
            clipboard: None,
            capture,
            page: ticket.clone(),
            _hold: host
                .hold_native_reveal(ticket.clone(), None)
                .map_err(|_| changed())?,
            expires: Instant::now() + Duration::from_secs(120),
            blacklist: host.inner.lock().config.black_list.clone(),
            parent: parent.map(str::to_owned),
            revision: revision.to_owned(),
        };
        selection.verify_page(host, &host.inner.lock())?;
        Ok(selection)
    }

    fn clipboard_current(&self) -> bool {
        self.clipboard
            .as_ref()
            .is_none_or(|(board, version)| board.current(*version))
    }

    fn verify_page(&self, host: &HostState, inner: &HostInner) -> Result<(), String> {
        let route = match &self.capture {
            Some(capture) => capture.verify(inner)?,
            None => "/favorites",
        };
        if Instant::now() >= self.expires
            || inner.macos_isolated_core
            || inner.ui.clipboard_route.split(['?', '#']).next() != Some(route)
            || inner.config.black_list != self.blacklist
        {
            return Err(changed());
        }
        host.verify_native_clipboard_action_locked(inner, &self.page)
            .map_err(|_| changed())
    }

    fn verify(&self, host: &HostState) -> Result<(), String> {
        if !self.clipboard_current() {
            return Err(changed());
        }
        self.verify_page(host, &host.inner.lock())
    }

    fn destination(&self, db: &AppStore, paths: &AppPaths) -> Result<Vec<String>, String> {
        if db.is_core_store()
            || favorites_drag::has_pending_recovery(paths)
            || db.document_recovery_status().map_err(|_| failed())?["readOnly"] == true
        {
            return Err(failed());
        }
        let roots = root_order(paths)?;
        let rows = db.list_favors().map_err(|_| failed())?;
        if favorites_drag::snapshot_revision(&rows, &roots).map_err(|_| failed())? != self.revision
            || self
                .parent
                .as_ref()
                .is_some_and(|id| !rows.iter().any(|row| row.id == *id && row.is_folder))
        {
            return Err(changed());
        }
        if let Some(capture) = &self.capture {
            capture.verify_folder(&rows, self.parent.as_deref())?;
        }
        Ok(roots)
    }
}

pub(super) fn root_order(paths: &AppPaths) -> Result<Vec<String>, String> {
    let config: crate::extra_settings::FavorSettings =
        crate::config_compat::load(&paths.configs.join("FavorConfig.json"))
            .map_err(|_| failed())?;
    Ok(config.root_children)
}

impl MacClipboardFavorite {
    fn save(self, host: &HostState, before_commit: impl FnOnce()) -> Result<Value, String> {
        let selection = &self.selection;
        selection.verify(host)?;
        let paths = host.inner.lock().paths.clone();
        let mut images = Vec::new();
        let mut rows = Vec::with_capacity(self.count());
        match &self.media {
            Media::Raw(_) => return Err(changed()),
            Media::LocalImage(source) => {
                source.verify()?;
                let asset = source.publish(&paths.image_library)?;
                let title = tr("导入的图片", "Imported image").to_owned();
                rows.push(image_row(&asset, title, selection));
                images.push(asset);
            }
            Media::Files(names, _) => {
                for name in names {
                    rows.push(favor_from_path_kind(name, selection.parent.clone(), true));
                }
            }
            Media::Images(items) => {
                let directory = Arc::new(
                    macos_local_paths::open_image_library(&paths.image_library)
                        .ok_or_else(failed)?,
                );
                for (gif, bytes) in items {
                    selection.verify(host)?;
                    let asset =
                        Asset::publish(directory.clone(), &paths.image_library, *gif, bytes)?;
                    let title = if selection.capture.is_some() {
                        format!(
                            "{} {}",
                            tr("截图", "Screenshot"),
                            chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
                        )
                    } else {
                        format!("{} {}", tr("剪贴板图片", "Clipboard image"), rows.len() + 1)
                    };
                    rows.push(image_row(&asset, title, selection));
                    images.push(asset);
                }
            }
        }
        let ids: Vec<_> = rows.iter().map(|row| row.id.clone()).collect();
        {
            let _operation = host.settings_operation.lock();
            selection.verify(host)?;
            let store = host.store();
            let db = store.lock();
            let tx = db
                .connection()
                .unchecked_transaction()
                .map_err(|_| failed())?;
            let roots = selection.destination(&db, &paths)?;
            for (index, row) in rows.iter_mut().enumerate() {
                row.sub_index = index as i32;
                db.insert_favor_at(row, -1).map_err(|_| failed())?;
            }
            db.validate_favorite_graph().map_err(|_| failed())?;
            before_commit();
            if let Media::Files(names, pins) = &self.media {
                for (name, pin) in names.iter().zip(pins) {
                    macos_local_paths::verify_pin(name, pin).map_err(|_| changed())?;
                }
            }
            for image in &images {
                image.verify()?;
            }
            if let Media::LocalImage(source) = &self.media {
                source.verify()?;
            }
            if root_order(&paths)? != roots || !selection.clipboard_current() {
                return Err(changed());
            }
            // Do not wait for a window lock while holding SQLite.
            let inner = host.inner.try_lock().ok_or_else(changed)?;
            selection.verify_page(host, &inner)?;
            tx.commit().map_err(|_| failed())?;
            for image in &mut images {
                image.committed = true;
            }
        }
        host.emit_favorites_changed(&ids, &[]);
        Ok(json!({"ok":true,"count":ids.len(),"createdIds":ids}))
    }
}

fn image_row(asset: &Asset, title: String, selection: &Selection) -> FavorRecord {
    let mut clip = ClipRecord::new_text("", "");
    clip.kind = ClipKind::ImageClipItem;
    clip.body_text = None;
    clip.image_path = Some(asset.path.clone());
    clip.title = Some(title);
    let mut row = FavorRecord::from_clip(&clip, selection.parent.clone());
    row.source_clip_id = None;
    row
}

unsafe extern "C" {
    fn eaclip_favorite_image_create(directory: i32, name: *const c_char) -> i32;
    fn eaclip_favorite_image_discard(directory: i32, name: *const c_char, file: i32);
    fn eaclip_favorite_publish_file(
        directory: i32,
        name: *const c_char,
        file: i32,
        destination: *const c_char,
    ) -> bool;
}

pub(super) struct Asset {
    directory: Arc<File>,
    name: CString,
    file: Option<File>,
    path: String,
    committed: bool,
    stamp: Option<Stamp>,
}

impl Asset {
    fn publish(
        directory: Arc<File>,
        library: &Path,
        gif: bool,
        bytes: &[u8],
    ) -> Result<Self, String> {
        let extension = if gif { "gif" } else { "png" };
        let leaf = format!("favorite-{}.{extension}", Uuid::new_v4().simple());
        Self::write_new(directory, library, &leaf, bytes)
    }

    pub(super) fn write_new(
        directory: Arc<File>,
        library: &Path,
        leaf: &str,
        bytes: &[u8],
    ) -> Result<Self, String> {
        let path = library
            .join(leaf)
            .into_os_string()
            .into_string()
            .map_err(|_| failed())?;
        let name = CString::new(leaf).map_err(|_| failed())?;
        let fd = unsafe { eaclip_favorite_image_create(directory.as_raw_fd(), name.as_ptr()) };
        if fd < 0 {
            return Err(failed());
        }
        let mut asset = Self {
            directory,
            name,
            file: Some(unsafe { File::from_raw_fd(fd) }),
            path,
            committed: false,
            stamp: None,
        };
        let file = asset.file.as_mut().ok_or_else(failed)?;
        file.write_all(bytes).map_err(|_| failed())?;
        file.sync_all().map_err(|_| failed())?;
        asset.stamp = Some(Stamp::read(file)?);
        let actual =
            macos_local_paths::read_pinned_preview(Path::new(&asset.path), file, bytes.len());
        if actual.as_deref() != Some(bytes) {
            return Err(failed());
        }
        Ok(asset)
    }

    /// A large import keeps one directory handle plus per-file metadata.
    pub(super) fn release_handle(&mut self) {
        self.file = None;
    }

    pub(super) fn path(&self) -> &str {
        &self.path
    }

    pub(super) fn retain(&mut self) {
        self.committed = true;
    }

    // Only expose a complete package. Both names are relative to the same
    // pinned directory, and a competing writer's file can never be replaced.
    pub(super) fn finish_as(mut self, leaf: &str) -> Result<(), String> {
        let name = CString::new(leaf).map_err(|_| failed())?;
        let path = Path::new(&self.path)
            .with_file_name(leaf)
            .into_os_string()
            .into_string()
            .map_err(|_| failed())?;
        self.verify()?;
        let file = self.file.as_ref().ok_or_else(failed)?;
        if !unsafe {
            eaclip_favorite_publish_file(
                self.directory.as_raw_fd(),
                self.name.as_ptr(),
                file.as_raw_fd(),
                name.as_ptr(),
            )
        } {
            return Err(failed());
        }
        self.name = name;
        self.path = path;
        self.stamp = Some(self.stamp.as_ref().ok_or_else(failed)?.renamed(file)?);
        self.verify()?;
        self.retain();
        Ok(())
    }

    pub(super) fn verify(&self) -> Result<(), String> {
        self.stamp
            .as_ref()
            .ok_or_else(changed)?
            .verify(Path::new(&self.path))
            .map_err(|_| changed())
    }
}

impl Drop for Asset {
    fn drop(&mut self) {
        if !self.committed {
            let held = self.file.take().or_else(|| {
                let file = macos_local_paths::staged_child(&self.directory, &self.name)?;
                (self.stamp.as_ref()? == &Stamp::read(&file).ok()?).then_some(file)
            });
            let Some(file) = held else { return };
            unsafe {
                eaclip_favorite_image_discard(
                    self.directory.as_raw_fd(),
                    self.name.as_ptr(),
                    file.as_raw_fd(),
                );
            }
        }
    }
}
