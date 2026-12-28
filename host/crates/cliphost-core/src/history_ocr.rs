//! Local file verification and commit boundary for the desktop OCR worker.
use super::{HostState, StoreError};
use crate::model::sha256_hex;
#[cfg(windows)]
use crate::storage_core::resources;
use crate::storage_core::resources::{LocatorBase, ResourceResolver};

const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;

impl HostState {
    #[cfg(windows)]
    pub fn pending_history_ocr_ids(&self) -> Result<Vec<String>, StoreError> {
        self.store().lock().pending_history_ocr()
    }

    #[cfg(target_os = "macos")]
    pub fn pending_macos_history_ocr_ids(&self, epoch: u64) -> Result<Vec<String>, StoreError> {
        let store = self.store();
        let db = store.lock();
        if !crate::clipboard::macos_history_ocr_current(epoch) {
            return Ok(Vec::new());
        }
        db.pending_history_ocr()
    }

    pub fn refresh_history_ocr_search(&self) {
        let inner = self.inner.lock();
        if inner.clipboard_search_active && inner.window_visible {
            inner.capture.push("clipChanged", super::clip_changed_ts());
        }
    }

    /// Called by a single blocking worker. No image IO or OCR on capture,
    /// search or UI threads, and no host/store locks across those operations.
    #[cfg(windows)]
    pub fn index_history_image(
        &self,
        id: &str,
        recognize: impl FnOnce(&[u8]) -> Option<String>,
    ) -> Result<bool, StoreError> {
        self.index_if_current(id, recognize, || true, || true)
    }

    #[cfg(target_os = "macos")]
    pub fn index_macos_history_image(
        &self,
        epoch: u64,
        id: &str,
        recognize: impl FnOnce(&[u8]) -> Option<String>,
    ) -> Result<bool, StoreError> {
        let current = || crate::clipboard::macos_history_ocr_current(epoch);
        // Probe only the already-authorized policy and change count. Never
        // request access or load current pasteboard data to index history.
        let authorized =
            || current() && crate::clipboard::macos_clipboard_version().is_some() && current();
        self.index_if_current(id, recognize, current, authorized)
    }

    fn index_if_current(
        &self,
        id: &str,
        recognize: impl FnOnce(&[u8]) -> Option<String>,
        current: impl Fn() -> bool,
        authorized: impl Fn() -> bool,
    ) -> Result<bool, StoreError> {
        if !current() {
            return Ok(false);
        }
        let (store, library) = {
            let inner = self.inner.lock();
            (inner.store.clone(), inner.paths.image_library.clone())
        };
        let Some(item) = store.lock().history_ocr_candidate(id)? else {
            return Ok(false);
        };
        let Some(path) = item.image_path.as_deref() else {
            return Ok(false);
        };
        if !authorized() {
            return Ok(false);
        }
        #[cfg(target_os = "macos")]
        if cloud_path(&library) {
            return Ok(false);
        }
        #[cfg(windows)]
        let Ok((library, _guards)) = resources::hold_local_directory(&library) else {
            return Ok(false);
        };
        let Ok(path) = ResourceResolver::new(&library, &[])
            .and_then(|resolver| resolver.resolve(path, LocatorBase::Absolute))
        else {
            return Ok(false);
        };
        #[cfg(windows)]
        let Ok(bytes) = resources::read_local_file_bounded(&path, MAX_FILE_BYTES) else {
            return Ok(false);
        };
        #[cfg(windows)]
        drop(_guards);
        #[cfg(target_os = "macos")]
        let Some(bytes) = read_local_image(&path) else {
            return Ok(false);
        };
        if !sha256_hex(&bytes).eq_ignore_ascii_case(&item.content_hash) || !authorized() {
            return Ok(false);
        }
        // Distinguish unavailable engines / decode errors from a real negative.
        // Leave failures eligible for another attempt on a subsequent launch.
        let Some(text) = recognize(&bytes) else {
            return Ok(false);
        };
        if !authorized() {
            return Ok(false);
        }
        #[cfg(target_os = "macos")]
        let saved = store
            .lock()
            .save_history_ocr_if_current(&item, &text, current)?;
        #[cfg(windows)]
        let saved = store.lock().save_history_ocr(&item, &text)?;
        Ok(saved)
    }
}

#[cfg(target_os = "macos")]
fn cloud_path(path: &std::path::Path) -> bool {
    path.components().any(|part| {
        let name = part.as_os_str().to_string_lossy().to_ascii_lowercase();
        matches!(name.as_str(), "cloudstorage" | "mobile documents")
            || name.starts_with("dropbox")
            || name.ends_with(".icloud")
    })
}

#[cfg(target_os = "macos")]
fn read_local_image(path: &std::path::Path) -> Option<Vec<u8>> {
    use std::{
        ffi::{c_char, CString},
        fs::File,
        io::Read,
        os::fd::{AsRawFd, FromRawFd},
        os::unix::ffi::OsStrExt,
        path::Component,
    };
    unsafe extern "C" {
        fn eaclip_ocr_open_child(parent: i32, name: *const c_char, leaf: bool) -> i32;
    }
    // ResourceResolver already checked the absolute Image root, traversal,
    // and ordinary cloud names. Also exclude Apple File Provider containers.
    if !path.is_absolute() || cloud_path(path) {
        return None;
    }
    let mut parts = path.components().peekable();
    let mut parent: Option<File> = None;
    while let Some(part) = parts.next() {
        if !matches!(part, Component::RootDir | Component::Normal(_)) {
            return None;
        }
        let name = CString::new(part.as_os_str().as_bytes()).ok()?;
        let dir = parent.as_ref().map_or(-1, AsRawFd::as_raw_fd);
        let fd = unsafe { eaclip_ocr_open_child(dir, name.as_ptr(), parts.peek().is_none()) };
        if fd < 0 {
            return None;
        }
        // Each successful open transfers a fresh descriptor to Rust.
        parent = Some(unsafe { File::from_raw_fd(fd) });
    }
    let file = parent?;
    let size = file.metadata().ok()?.len();
    if size == 0 || size > MAX_FILE_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 == size).then_some(bytes)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use crate::{
        model::{ClipKind, ClipRecord},
        paths::AppPaths,
        AppStore,
    };
    use std::{
        cell::Cell,
        fs,
        os::unix::fs::symlink,
        path::{Path, PathBuf},
    };

    #[test]
    fn macos_history_ocr_reads_only_managed_verified_images_and_caches_results() {
        crate::clipboard::force_headless(true);
        // The system's /var temporary directory can be a symlink. Use the
        // host's ordinary, verified workspace fixture boundary instead.
        let scratch = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .unwrap()
            .join(".tmp");
        fs::create_dir_all(&scratch).unwrap();
        let root = tempfile::tempdir_in(scratch).unwrap();
        let paths = AppPaths::from_data_root(root.path().to_owned());
        paths.ensure().unwrap();
        drop(AppStore::open(&paths.db).unwrap());
        let host = HostState::open_isolated_visual(paths.clone(), 29065).unwrap();
        let store = host.store();
        let bytes = b"fixture only";
        let insert = |path: PathBuf, hash: &str| {
            let mut image = ClipRecord::new_text("", "fixture");
            image.kind = ClipKind::ImageClipItem;
            image.image_path = Some(path.to_string_lossy().into_owned());
            image.content_hash = hash.to_owned();
            store.lock().insert_clip(&image, true).unwrap();
            image.id
        };
        let file = paths.image_temp.join("managed.png");
        let external = root.path().join("outside.png");
        let link = paths.image_temp.join("indirect.png");
        let hard_link = paths.image_temp.join("alias.png");
        for path in [&file, &external] {
            fs::write(path, bytes).unwrap();
        }
        symlink(&external, &link).unwrap();
        fs::hard_link(&external, &hard_link).unwrap();
        let hash = sha256_hex(bytes);
        let good = insert(file.clone(), &hash);
        for invalid in [
            insert(file, &sha256_hex(b"changed")),
            insert(external, &hash),
            insert(link, &hash),
            insert(hard_link, &hash),
        ] {
            assert!(!host
                .index_if_current(&invalid, |_| panic!("unsafe OCR"), || true, || true)
                .unwrap());
        }
        assert!(host.pending_macos_history_ocr_ids(99).unwrap().is_empty());
        assert!(!host
            .index_macos_history_image(99, &good, |_| panic!("no grant"))
            .unwrap());
        let epoch = Cell::new(1);
        let current = || epoch.get() == 1;
        assert!(!host
            .index_if_current(
                &good,
                |_| {
                    epoch.set(2); // paused and re-enabled while the engine was working
                    Some("stale".into())
                },
                current,
                current
            )
            .unwrap());
        assert!(!host
            .index_if_current(&good, |_| None, || true, || true)
            .unwrap());
        assert!(store.lock().pending_history_ocr().unwrap().contains(&good));
        assert!(host
            .index_if_current(
                &good,
                |input| {
                    assert_eq!(input, bytes);
                    Some("图 片 测 试".into())
                },
                || true,
                || true
            )
            .unwrap());
        assert!(!host
            .index_if_current(&good, |_| panic!("repeated OCR"), || true, || true)
            .unwrap());
        let page = host
            .search_items(&serde_json::json!({"webSessionId":"test", "query":"图片测试"}))
            .unwrap();
        assert_eq!(page["items"][0]["id"], good);
        assert!(store
            .lock()
            .get_clip(&good)
            .unwrap()
            .body_text
            .unwrap_or_default()
            .is_empty());
    }
}
