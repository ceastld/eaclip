//! Explicit local favorites transfers. Planning does not create files, and
//! committing consumes the plan. Neither direction uses a sync apply path.
use super::favorite_transfer::{failed, insert_tree, Package, MAX_PACKAGE};
#[cfg(target_os = "macos")]
use super::favorites_drag::macos_drag_asset_path as asset_path;
#[cfg(target_os = "macos")]
use super::macos_favorite_clipboard::{root_order, Asset};
#[cfg(target_os = "macos")]
use super::macos_local_paths::{self as files, verify_pin as verify_directory, Stamp};
use super::*;
use std::fs::File;

// Share the platform-specific descriptor, staging and publication code.
#[path = "local_history_transfer.rs"]
mod history;
pub use history::{HistoryScope, LocalHistoryTransfer};

#[cfg(windows)]
#[path = "windows_favorite_transfer.rs"]
mod files;
#[cfg(windows)]
use files::{asset_path, root_order, verify_directory, Asset, Directory, Stamp};

#[cfg(target_os = "macos")]
type Directory = File;
#[cfg(target_os = "macos")]
pub type MacFavoriteTransfer = LocalFavoriteTransfer;
#[cfg(target_os = "macos")]
#[path = "macos_selection_export.rs"]
mod selection;
#[cfg(target_os = "macos")]
pub use selection::MacSelectionExport;

#[cfg(test)]
#[path = "macos_favorite_transfer_tests.rs"]
mod tests;

fn changed() -> String {
    tr(
        "收藏或所选文件已更改，也可能已取消操作。请重新选择并核对。",
        "Favorites or the selected file changed, or the transfer was cancelled. Select and review again.",
    ).into()
}

fn local() -> String {
    tr(
        "请使用本机普通目录和完整的 .eaclip-favorites 文件。不能使用链接、云盘或离线文件，文件最大 128 MiB。",
        "Use a regular local folder and a complete .eaclip-favorites file up to 128 MiB. Links, cloud storage and offline files are unsupported.",
    ).into()
}

fn snapshot(
    db: &AppStore,
    paths: &AppPaths,
) -> Result<(Vec<FavorRecord>, Vec<String>, String), String> {
    if db.is_core_store()
        || favorites_drag::has_pending_recovery(paths)
        || db.document_recovery_status().map_err(|_| failed())?["readOnly"] == true
    {
        return Err(failed());
    }
    let roots = root_order(paths)?;
    let items = db.list_favors().map_err(|_| failed())?;
    let revision = favorites_drag::snapshot_revision(&items, &roots).map_err(|_| failed())?;
    Ok((items, roots, revision))
}

enum Direction {
    Export {
        bytes: Vec<u8>,
        directory: Option<Arc<Directory>>,
        sources: Vec<(PathBuf, Stamp)>,
    },
    Import {
        package: Package,
        source: File,
        stamp: Stamp,
    },
}

/// Display counts are independent of file paths and refer only to the
/// contents. The synthetic enclosing folder is not counted as an input.
pub struct LocalFavoriteTransfer {
    pub folders: usize,
    /// Includes links, portable HTML and entries reduced to plain text.
    pub texts: usize,
    pub links: usize,
    pub rich_texts: usize,
    pub flattened: usize,
    pub images: usize,
    pub skipped: usize,
    pub bytes: usize,
    path: PathBuf,
    store: Arc<Mutex<AppStore>>,
    paths: AppPaths,
    revision: String,
    #[cfg(target_os = "macos")]
    selection: Option<selection::Scope>,
    direction: Direction,
}

impl LocalFavoriteTransfer {
    pub fn is_import(&self) -> bool {
        matches!(self.direction, Direction::Import { .. })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn current(
        &self,
        host: &HostState,
        inner: &HostInner,
        cancelled: &AtomicBool,
    ) -> Result<(), String> {
        if host.keyboard_input_qa || cancelled.load(Ordering::Acquire) {
            return Err(changed());
        }
        #[cfg(target_os = "macos")]
        if inner.macos_isolated_core {
            return Err(changed());
        }
        if !Arc::ptr_eq(&self.store, &inner.store)
            || inner.paths.data_root != self.paths.data_root
            || inner.paths.image_library != self.paths.image_library
        {
            return Err(changed());
        }
        #[cfg(target_os = "macos")]
        if let Some(scope) = &self.selection {
            scope.verify(host, inner)?;
        }
        Ok(())
    }

    fn check_source(&self) -> Result<Vec<File>, String> {
        match &self.direction {
            Direction::Import { source, stamp, .. } => {
                files::verify_pin(self.path.to_str().ok_or_else(local)?, source)
                    .map_err(|_| changed())?;
                stamp.verify(&self.path)?;
                Ok(Vec::new())
            }
            Direction::Export {
                directory, sources, ..
            } => {
                let parent = self
                    .path
                    .parent()
                    .and_then(Path::to_str)
                    .ok_or_else(local)?;
                let directory = directory.as_ref().ok_or_else(local)?;
                verify_directory(parent, directory).map_err(|_| changed())?;
                #[cfg(windows)]
                {
                    // Keep earlier images read-only while checking the rest
                    // and atomically publishing the completed package.
                    sources
                        .iter()
                        .map(|(path, stamp)| stamp.hold_verified(path))
                        .collect()
                }
                #[cfg(target_os = "macos")]
                {
                    for (path, stamp) in sources {
                        stamp.verify(path)?;
                    }
                    Ok(Vec::new())
                }
            }
        }
    }

    fn check_favorites(&self, db: &AppStore) -> Result<Vec<String>, String> {
        #[cfg(target_os = "macos")]
        if let Some(scope) = &self.selection {
            if let Some(revision) = scope.history_revision(db)? {
                if revision != self.revision {
                    return Err(changed());
                }
                return Ok(Vec::new());
            }
        }
        let (_, roots, revision) = snapshot(db, &self.paths)?;
        if revision != self.revision {
            return Err(changed());
        }
        Ok(roots)
    }

    fn commit(
        self,
        host: &HostState,
        cancelled: &AtomicBool,
        before_commit: impl FnOnce(),
    ) -> Result<(), String> {
        self.current(host, &host.inner.lock(), cancelled)?;
        // The final gate runs under a database lock, so only that check
        // must avoid waiting for the host. Ordinary reads can run during I/O.
        let gate = || {
            let inner = host.inner.try_lock().ok_or_else(changed)?;
            self.current(host, &inner, cancelled)
        };
        self.check_source()?;
        match &self.direction {
            Direction::Export {
                bytes, directory, ..
            } => {
                let parent = self.path.parent().ok_or_else(local)?;
                let leaf = self
                    .path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .ok_or_else(local)?;
                let temp = format!(".eaclip-{}.part", Uuid::new_v4().simple());
                let file =
                    Asset::write_new(directory.clone().ok_or_else(local)?, parent, &temp, bytes)?;
                before_commit();
                let _operation = host.settings_operation.lock();
                let db = self.store.lock();
                self.check_favorites(&db)?;
                let _images = self.check_source()?;
                gate()?;
                file.finish_as(leaf)
            }
            Direction::Import { package, .. } => {
                let mut assets = Vec::new();
                let library = &self.paths.image_library;
                let directory = if package.counts().2 > 0 {
                    Some(Arc::new(
                        files::open_image_library(library).ok_or_else(failed)?,
                    ))
                } else {
                    None
                };
                let rows = package.materialize(|image| {
                    self.current(host, &host.inner.lock(), cancelled)?;
                    let leaf = format!("favorite-{}.{}", Uuid::new_v4().simple(), image.extension);
                    let asset = Asset::write_new(
                        directory.clone().ok_or_else(failed)?,
                        library,
                        &leaf,
                        &image.bytes,
                    )?;
                    #[cfg(target_os = "macos")]
                    let asset = {
                        let mut asset = asset;
                        asset.release_handle();
                        asset
                    };
                    let path = asset.path().to_owned();
                    assets.push(asset);
                    Ok(path)
                })?;
                let ids: Vec<_> = rows.iter().map(|r| r.id.clone()).collect();
                {
                    let _operation = host.settings_operation.lock();
                    let db = self.store.lock();
                    let tx = db
                        .connection()
                        .unchecked_transaction()
                        .map_err(|_| failed())?;
                    let roots = self.check_favorites(&db)?;
                    insert_tree(&db, &rows)?;
                    before_commit();
                    for file in &assets {
                        file.verify()?;
                    }
                    self.check_source()?;
                    if root_order(&self.paths)? != roots {
                        return Err(changed());
                    }
                    gate()?;
                    tx.commit().map_err(|_| failed())?;
                    for file in &mut assets {
                        file.retain();
                    }
                    // Release exclusive Windows handles before another reader
                    // can see the new rows or receive a favoritesChanged event.
                    drop(assets);
                }
                host.emit_favorites_changed(&ids, &[]);
                Ok(())
            }
        }
    }
}

impl HostState {
    fn favorite_transfer_target(&self) -> Result<(Arc<Mutex<AppStore>>, AppPaths), String> {
        self.require_external_effects("transfer local favorites")
            .map_err(|_| failed())?;
        let inner = self.inner.lock();
        Ok((inner.store.clone(), inner.paths.clone()))
    }

    pub fn plan_favorites_export(&self, directory: &Path) -> Result<LocalFavoriteTransfer, String> {
        let (store, paths) = self.favorite_transfer_target()?;
        let handle = files::open_image_library(directory).ok_or_else(local)?;
        let (items, roots, revision) = {
            let _operation = self.settings_operation.lock();
            let db = store.lock();
            snapshot(&db, &paths)?
        };
        Self::prepare_export(
            store,
            paths,
            &items,
            &roots,
            revision,
            #[cfg(target_os = "macos")]
            None,
            Some((directory, handle)),
        )
    }

    fn prepare_export(
        store: Arc<Mutex<AppStore>>,
        paths: AppPaths,
        items: &[FavorRecord],
        roots: &[String],
        revision: String,
        #[cfg(target_os = "macos")] selection: Option<selection::Scope>,
        directory: Option<(&Path, Directory)>,
    ) -> Result<LocalFavoriteTransfer, String> {
        let name = format!(
            "EaClip-{}-{}.eaclip-favorites",
            Local::now().format("%Y%m%d-%H%M%S"),
            Uuid::new_v4().simple()
        );
        let (path, directory) = match directory {
            Some((directory, handle)) => (directory.join(name), Some(Arc::new(handle))),
            None => (PathBuf::from(name), None),
        };
        path.to_str().ok_or_else(local)?;
        let mut sources = Vec::new();
        let (package, skipped) = Package::collect(items, roots, |locator| {
            let Ok(path) = asset_path(locator, &paths.image_library) else {
                return Ok(None);
            };
            let Some(file) = files::open_for_reveal(&path, true) else {
                return Ok(None);
            };
            let stamp = Stamp::read(&file)?;
            let Some(bytes) =
                files::read_pinned_preview(&path, &file, crate::clipboard_sync::MAX_IMAGE_BYTES)
            else {
                return Ok(None);
            };
            stamp.verify(&path)?;
            #[cfg(target_os = "macos")]
            if let Some(scope) = &selection {
                scope.verify_image(locator, &bytes)?;
            }
            if !matches!(
                image::guess_format(&bytes),
                Ok(image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::Gif)
            ) {
                return Ok(None);
            }
            sources.push((path, stamp));
            Ok(Some(bytes))
        })?;
        #[cfg(target_os = "macos")]
        if skipped != 0 && selection.as_ref().is_some_and(|scope| !scope.folder) {
            return Err(selection::unsupported());
        }
        let (folders, texts, images) = package.counts();
        let (links, rich_texts) = package.formats();
        let bytes = package.encode()?;
        Ok(LocalFavoriteTransfer {
            folders,
            texts,
            links,
            rich_texts,
            flattened: package.flattened,
            images,
            skipped,
            bytes: bytes.len(),
            path,
            store,
            paths,
            revision,
            #[cfg(target_os = "macos")]
            selection,
            direction: Direction::Export {
                bytes,
                directory,
                sources,
            },
        })
    }

    pub fn plan_favorites_import(&self, file: &Path) -> Result<LocalFavoriteTransfer, String> {
        let (store, paths) = self.favorite_transfer_target()?;
        if !file
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("eaclip-favorites"))
        {
            return Err(local());
        }
        let source = files::open_for_reveal(file, true).ok_or_else(local)?;
        let stamp = Stamp::read(&source)?;
        let bytes = files::read_pinned_preview(file, &source, MAX_PACKAGE).ok_or_else(local)?;
        stamp.verify(file)?;
        let package = Package::decode(&bytes)?;
        let (folders, texts, images) = package.counts();
        let (links, rich_texts) = package.formats();
        let revision = {
            let _operation = self.settings_operation.lock();
            snapshot(&store.lock(), &paths)?.2
        };
        Ok(LocalFavoriteTransfer {
            folders,
            texts,
            links,
            rich_texts,
            flattened: 0,
            images,
            skipped: 0,
            bytes: bytes.len(),
            path: file.to_owned(),
            store,
            paths,
            revision,
            #[cfg(target_os = "macos")]
            selection: None,
            direction: Direction::Import {
                package,
                source,
                stamp,
            },
        })
    }

    pub fn commit_favorites_transfer(
        &self,
        plan: LocalFavoriteTransfer,
        cancelled: &AtomicBool,
    ) -> Result<(), String> {
        self.require_external_effects("transfer local favorites")
            .map_err(|_| failed())?;
        plan.commit(self, cancelled, || {})
    }
}

#[cfg(target_os = "macos")]
impl HostState {
    pub fn macos_plan_favorites_export(
        &self,
        directory: &Path,
    ) -> Result<MacFavoriteTransfer, String> {
        self.plan_favorites_export(directory)
    }

    pub fn macos_plan_favorites_import(&self, file: &Path) -> Result<MacFavoriteTransfer, String> {
        self.plan_favorites_import(file)
    }

    pub fn macos_commit_favorites_transfer(
        &self,
        plan: MacFavoriteTransfer,
        cancelled: &AtomicBool,
    ) -> Result<(), String> {
        self.commit_favorites_transfer(plan, cancelled)
    }
}
