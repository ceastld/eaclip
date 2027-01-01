//! Mac local file access. Finder selection itself only stores references.
//! Reading a preview requires a separate action and the original metadata pin.
use super::{
    favor_from_path_kind, tr, HostState, NativeClipboardActionRequest, NativePickerWindowRequest,
};
use crate::{model::FavorRecord, AppStore, StoreError};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    ffi::{c_char, CString},
    fs::File,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{ffi::OsStrExt, fs::MetadataExt},
    },
    path::{Component, Path},
};

unsafe extern "C" {
    fn eaclip_history_leaf_presence(parent: i32, name: *const c_char) -> i32;
    fn eaclip_open_local_child(
        parent: i32,
        name: *const c_char,
        file: bool,
        metadata_only: bool,
    ) -> i32;
}

/// Reopen a staged child by its generated leaf, even if the parent directory
/// has since moved. Only for checking identity before rollback.
pub(super) fn staged_child(parent: &File, name: &std::ffi::CStr) -> Option<File> {
    if name.to_bytes().contains(&b'/') {
        return None;
    }
    let fd = unsafe { eaclip_open_local_child(parent.as_raw_fd(), name.as_ptr(), true, true) };
    (fd >= 0).then(|| unsafe { File::from_raw_fd(fd) })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stamp {
    identity: (u64, u64),
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Stamp {
    pub(super) fn read(file: &File) -> Result<Self, String> {
        let m = file.metadata().map_err(|_| unavailable())?;
        Ok(Self {
            identity: (m.dev(), m.ino()),
            size: m.len(),
            modified: (m.mtime(), m.mtime_nsec()),
            changed: (m.ctime(), m.ctime_nsec()),
        })
    }

    pub(super) fn verify(&self, path: &Path) -> Result<(), String> {
        let file = open_for_reveal(path, true).ok_or_else(unavailable)?;
        if *self != Self::read(&file)? {
            return Err(unavailable());
        }
        Ok(())
    }

    // A successful rename can change ctime, never identity, size or mtime.
    pub(super) fn renamed(&self, file: &File) -> Result<Self, String> {
        let new = Self::read(file)?;
        if new.identity != self.identity || new.size != self.size || new.modified != self.modified {
            return Err(unavailable());
        }
        Ok(new)
    }
}

pub(super) fn cloud_path(path: &Path) -> bool {
    path.components().any(|part| {
        let name = part.as_os_str().to_string_lossy().to_ascii_lowercase();
        matches!(name.as_str(), "cloudstorage" | "mobile documents")
            || name.starts_with("onedrive")
            || name.starts_with("icloud")
            || name.starts_with("dropbox")
            || name.ends_with(".icloud")
    })
}

pub(super) fn open_local(path: &Path, directory: bool, metadata_only: bool) -> Option<File> {
    if !path.is_absolute()
        || path.file_name().is_none()
        || cloud_path(path)
        || path
            .components()
            .any(|part| !matches!(part, Component::RootDir | Component::Normal(_)))
    {
        return None;
    }
    let mut parts = path.components().peekable();
    let mut parent: Option<File> = None;
    while let Some(part) = parts.next() {
        let name = CString::new(part.as_os_str().as_bytes()).ok()?;
        let dir = parent.as_ref().map_or(-1, AsRawFd::as_raw_fd);
        let last = parts.peek().is_none();
        let fd = unsafe {
            eaclip_open_local_child(
                dir,
                name.as_ptr(),
                last && !directory,
                last && metadata_only,
            )
        };
        if fd < 0 {
            return None;
        }
        // Each successful open transfers a fresh descriptor to Rust.
        parent = Some(unsafe { File::from_raw_fd(fd) });
    }
    parent
}

/// History checks are passive. Avoid even walking known mount points and
/// cloud paths. If the parent disappeared, the entire mount may be offline.
pub(crate) fn macos_history_presence(path: &Path) -> crate::file_history::Presence {
    use crate::file_history::Presence;
    if !["/Users", "/private/var", "/private/tmp"]
        .iter()
        .any(|root| path.starts_with(root))
        || cloud_path(path)
    {
        return Presence::Unknown;
    }
    let Some(name) = path
        .file_name()
        .and_then(|s| CString::new(s.as_bytes()).ok())
    else {
        return Presence::Unknown;
    };
    let Some(parent) = path.parent().and_then(|p| open_local(p, true, true)) else {
        return Presence::Unknown;
    };
    match unsafe { eaclip_history_leaf_presence(parent.as_raw_fd(), name.as_ptr()) } {
        1 => Presence::Present,
        0 => Presence::Missing,
        _ => Presence::Unknown,
    }
}

pub(super) fn open_image_library(path: &Path) -> Option<File> {
    open_local(path, true, false)
}

pub(super) fn read_local_image(path: &Path, limit: u64) -> Option<Vec<u8>> {
    read_snapshot(path, limit, None)
}

pub(super) fn read_pinned_preview(path: &Path, pin: &File, limit: usize) -> Option<Vec<u8>> {
    read_snapshot(path, limit as u64, Some(pin))
}

fn read_snapshot(path: &Path, limit: u64, pin: Option<&File>) -> Option<Vec<u8>> {
    use std::io::Read;
    let file = open_local(path, false, false)?;
    let before = file.metadata().ok()?;
    // Do not read even a prefix if a different file won the race between
    // the menu's metadata check and opening a read-capable descriptor.
    if let Some(pin) = pin {
        let held = pin.metadata().ok()?;
        if (before.dev(), before.ino()) != (held.dev(), held.ino()) {
            return None;
        }
    }
    let size = before.len();
    if size == 0 || size > limit {
        return None;
    }
    let mut bytes = Vec::with_capacity(usize::try_from(size).ok()?);
    (&file).take(size).read_to_end(&mut bytes).ok()?;
    let after = open_local(path, false, true)?.metadata().ok()?;
    (bytes.len() as u64 == size
        && after.len() == size
        && before.dev() == after.dev()
        && before.ino() == after.ino()
        && before.mtime() == after.mtime()
        && before.mtime_nsec() == after.mtime_nsec())
    .then_some(bytes)
}

impl HostState {
    /// Queue and aggregate search use the same local image and copy policies.
    /// Only history has a stored digest of the encoded image.
    pub(super) fn prepare_macos_record(
        &self,
        item: &crate::model::ClipRecord,
        history_digest: Option<&str>,
    ) -> Result<crate::clipboard_payload::PreparedClipboard, String> {
        crate::clipboard_payload::require_output_projection(item)?;
        if item.kind != crate::model::ClipKind::ImageClipItem {
            return crate::paste::prepare_copy_record(item, &self.paste_options());
        }
        crate::clipboard_payload::prepare_managed_image(
            self.read_macos_managed_image(item, history_digest)?,
        )
    }

    pub(super) fn read_macos_managed_image(
        &self,
        item: &crate::model::ClipRecord,
        history_digest: Option<&str>,
    ) -> Result<Vec<u8>, String> {
        crate::clipboard_payload::require_output_projection(item)?;
        if item.kind != crate::model::ClipKind::ImageClipItem {
            return Err(tr("找不到原图。", "The original image could not be found.").into());
        }
        let paths = self.inner.lock().paths.clone();
        let path = Path::new(
            item.image_path
                .as_deref()
                .ok_or(tr("找不到原图。", "The original image could not be found."))?,
        );
        if !path.starts_with(&paths.image_library) || !paths.is_allowed_image_content_file(path) {
            return Err(tr(
                "请使用图片库里的图片。",
                "Choose an image from the library.",
            )
            .into());
        }
        let bytes =
            read_local_image(path, crate::clipboard_sync::MAX_IMAGE_BYTES as u64).ok_or(tr(
                "请确认受管图片仍可访问且未超过 32 MiB。",
                "Check that the managed image is still available and no larger than 32 MiB.",
            ))?;
        if history_digest
            .is_some_and(|digest| !crate::model::sha256_hex(&bytes).eq_ignore_ascii_case(digest))
        {
            return Err(tr(
                "原图已更改，请重新选择。",
                "The original image changed. Select it again.",
            )
            .into());
        }
        Ok(bytes)
    }
}

/// Finder accepts real directories and regular files. Managed image records
/// must refer to files. Neither case requires access to the file contents.
pub(super) fn open_for_reveal(path: &Path, image: bool) -> Option<File> {
    open_local(path, false, true).or_else(|| {
        if image {
            None
        } else {
            open_local(path, true, true)
        }
    })
}

fn unavailable() -> String {
    tr(
        "所选路径已变化或不是可用的本地文件或文件夹。请重新选择。",
        "A selected path changed or is not an available local file or folder. Select again.",
    )
    .to_owned()
}

pub(super) const MAX_PATHS: usize = 50;

/// A picker fixes one type. Finder drops may mix real files and directories.
pub(super) fn pin_paths(paths: &[String], directory: Option<bool>) -> Result<Vec<File>, String> {
    if paths.is_empty() || paths.len() > MAX_PATHS {
        return Err(unavailable());
    }
    let mut seen = HashSet::new();
    let mut handles = Vec::with_capacity(paths.len());
    for raw in paths {
        // Preserve the exact spelling. A.txt and a.txt can be different files
        // on APFS. Reject duplicate entries instead of dropping one.
        if raw.trim() != raw || raw.contains('\0') || raw.starts_with("//") || !seen.insert(raw) {
            return Err(unavailable());
        }
        let path = Path::new(raw);
        let handle = match directory {
            Some(directory) => open_local(path, directory, true),
            None => open_for_reveal(path, false),
        }
        .ok_or_else(unavailable)?;
        // Path::components strips a trailing slash, but "file/" must never
        // be stored as an alias of a regular file.
        if raw.ends_with('/') && !handle.metadata().is_ok_and(|m| m.is_dir()) {
            return Err(unavailable());
        }
        handles.push(handle);
    }
    Ok(handles)
}

pub(super) fn verify_pin(path: &str, handle: &File) -> Result<(), StoreError> {
    let a = handle.metadata()?;
    let current = open_local(Path::new(path), a.is_dir(), true)
        .ok_or_else(|| StoreError::Core(unavailable()))?;
    let b = current.metadata()?;
    if (a.dev(), a.ino()) != (b.dev(), b.ino()) {
        return Err(StoreError::Core(unavailable()));
    }
    Ok(())
}

struct Selection {
    items: Vec<FavorRecord>,
    handles: Vec<File>,
}

impl Selection {
    fn prepare(paths: &[String], directory: bool, parent: Option<String>) -> Result<Self, String> {
        if directory && paths.len() != 1 {
            return Err(unavailable());
        }
        let handles = pin_paths(paths, Some(directory))?;
        let items = paths
            .iter()
            .map(|path| favor_from_path_kind(path, parent.clone(), true))
            .collect();
        Ok(Self { items, handles })
    }

    fn save(&self, db: &AppStore) -> Result<(), StoreError> {
        db.insert_macos_favorite_paths(&self.items, || {
            // A rename, deletion or replacement while waiting for SQLite
            // should roll back the entire batch, including the parent links.
            for (item, handle) in self.items.iter().zip(&self.handles) {
                verify_pin(&item.file_paths[0], handle)?;
            }
            Ok(())
        })
    }
}

impl HostState {
    pub fn macos_favorite_add_paths(
        &self,
        paths: &[String],
        directory: bool,
        parent: Option<&str>,
        revision: &str,
        ticket: &NativeClipboardActionRequest,
    ) -> Result<Value, String> {
        self.macos_add_picked_paths(paths, directory, parent, revision, || {
            self.is_native_clipboard_action_current(ticket)
        })
    }

    /// The detached panel has its own presentation. Opening the system sheet
    /// can change focus without invalidating the panel or its destination.
    pub fn macos_panel_add_paths(
        &self,
        paths: &[String],
        directory: bool,
        parent: &str,
        revision: &str,
        ticket: &NativePickerWindowRequest,
    ) -> Result<Value, String> {
        self.macos_add_picked_paths(paths, directory, Some(parent), revision, || {
            !parent.is_empty()
                && parent.trim() == parent
                && !revision.is_empty()
                && self.native_picker_window_is_current(ticket)
        })
    }

    fn macos_add_picked_paths(
        &self,
        paths: &[String],
        directory: bool,
        parent: Option<&str>,
        revision: &str,
        current: impl Fn() -> bool,
    ) -> Result<Value, String> {
        let changed = || {
            tr(
                "收藏列表已变化，请重新选择。",
                "Favorites changed. Select the files again.",
            )
            .to_owned()
        };
        if crate::NATIVE_ACCEPTANCE_BUILD
            || !self.native_path_dialogs_enabled()
            || std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() == Ok("1")
            || !current()
        {
            return Err(changed());
        }
        self.require_writable_document_view()?;
        let selected = Selection::prepare(
            paths,
            directory,
            self.resolve_optional_favor_parent(parent)?,
        )?;
        if self.favorite_drag_revision()? != revision || !current() {
            return Err(changed());
        }
        selected
            .save(&self.store().lock())
            .map_err(|error| error.to_string())?;
        let ids: Vec<_> = selected.items.into_iter().map(|item| item.id).collect();
        self.emit_favorites_changed(&ids, &[]);
        Ok(json!({"ok":true, "count":ids.len(), "createdIds":ids}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ClipKind;
    use std::{fs, os::unix::fs::symlink};

    fn scratch() -> tempfile::TempDir {
        // Avoid the /var symlink used by the system temporary directory.
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .unwrap()
            .join(".tmp");
        fs::create_dir_all(&root).unwrap();
        tempfile::tempdir_in(root).unwrap()
    }

    #[test]
    fn macos_history_probe_requires_local_parent_and_never_follows_links() {
        use crate::file_history::{local_presence, Presence};
        let root = tempfile::tempdir_in("/private/tmp").unwrap();
        let file = root.path().join("local.txt");
        assert_eq!(local_presence(&file), Presence::Missing);
        fs::write(&file, b"local").unwrap();
        assert_eq!(local_presence(&file), Presence::Present);
        let link = root.path().join("redirect");
        symlink(root.path(), &link).unwrap();
        for path in [
            link.join("missing"),
            link,
            root.path().join("gone/missing"),
            root.path().join(".hidden.icloud"),
            root.path().join("Library/CloudStorage/drive/missing"),
            root.path().join("Library/Mobile Documents/file"),
            "/System/Volumes/Data/Volumes/disk/offline".into(),
            "/Volumes/disk/offline".into(),
            "/Network/Home/offline".into(),
            "/net/server/offline".into(),
        ] {
            assert_eq!(local_presence(&path), Presence::Unknown, "{path:?}");
        }
    }

    #[test]
    fn macos_image_reads_respect_limits_and_refuse_cloud_paths_and_links() {
        let root = scratch();
        let path = root.path().join("image.png");
        fs::write(&path, []).unwrap();
        assert!(read_local_image(&path, 3).is_none());
        fs::write(&path, b"abc").unwrap();
        assert!(read_local_image(&path, 2).is_none());
        assert_eq!(read_local_image(&path, 3).unwrap(), b"abc");
        let link = root.path().join("link.png");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(read_local_image(&link, 3).is_none());
        fs::hard_link(&path, root.path().join("alias.png")).unwrap();
        assert!(read_local_image(&path, 3).is_none());
        let cloud = root.path().join("CloudStorage");
        fs::create_dir(&cloud).unwrap();
        fs::write(cloud.join("image.png"), b"abc").unwrap();
        assert!(read_local_image(&cloud.join("image.png"), 3).is_none());
    }

    #[test]
    fn macos_favorite_paths_preserve_case_and_picker_type() {
        let root = scratch();
        let db = AppStore::open(&root.path().join("userdata.db")).unwrap();
        let paths = ["A.txt", "a.txt"].map(|name| {
            let path = root.path().join(name);
            fs::write(&path, b"fixture").unwrap();
            path.to_str().unwrap().to_owned()
        });
        // Case-insensitive test volumes may resolve both spellings to one
        // inode. The selected strings must still survive as two references.
        let picked = Selection::prepare(&paths, false, None).unwrap();
        picked.save(&db).unwrap();
        assert_eq!(db.list_favors().unwrap().len(), 2);
        for (entry, path) in picked.items.iter().zip(&paths) {
            let saved = db.get_favor(&entry.id).unwrap();
            assert_eq!(saved.kind, ClipKind::FileClipItem);
            assert_eq!(saved.file_paths, [path.as_str()]);
        }
        let directory = [root.path().to_str().unwrap().to_owned()];
        assert!(Selection::prepare(&directory, false, None).is_err());
        assert!(Selection::prepare(&paths, true, None).is_err());
        assert!(Selection::prepare(&[paths[0].clone(), paths[0].clone()], false, None).is_err());
        assert!(Selection::prepare(&vec![paths[0].clone(); 51], false, None).is_err());
        Selection::prepare(&directory, true, None)
            .unwrap()
            .save(&db)
            .unwrap();
        assert_eq!(db.list_favors().unwrap().len(), 3);
    }

    #[test]
    fn macos_panel_picker_accepts_only_one_folder_and_stores_an_orphan_reference() {
        let root = scratch();
        let db = AppStore::open(&root.path().join("userdata.db")).unwrap();
        let children = ["first", "second"].map(|name| {
            let path = root.path().join(name);
            fs::create_dir(&path).unwrap();
            path.to_str().unwrap().to_owned()
        });
        assert!(Selection::prepare(&children, true, None).is_err());
        assert!(Selection::prepare(&children[..1], false, None).is_err());
        let one = Selection::prepare(&children[..1], true, None).unwrap();
        one.save(&db).unwrap();
        let stored = db.get_favor(&one.items[0].id).unwrap();
        assert_eq!(stored.parent_id, None);
        assert_eq!(stored.file_paths.as_slice(), &children[..1]);
        assert_eq!(db.list_favors().unwrap().len(), 1);
    }

    #[test]
    fn macos_favorite_paths_roll_back_missing_or_replaced_entries() {
        let root = scratch();
        let db = AppStore::open(&root.path().join("userdata.db")).unwrap();
        let paths = ["first.txt", "second.txt"]
            .map(|name| root.path().join(name).to_str().unwrap().to_owned());
        fs::write(&paths[0], b"first").unwrap();
        assert!(Selection::prepare(&paths, false, None).is_err());
        for replace in [false, true] {
            fs::write(&paths[1], b"second").unwrap();
            let batch = Selection::prepare(&paths, false, None).unwrap();
            fs::remove_file(&paths[1]).unwrap();
            if replace {
                fs::write(&paths[1], b"changed").unwrap();
            }
            assert!(batch.save(&db).is_err());
            assert!(db.list_favors().unwrap().is_empty());
        }
    }

    #[test]
    fn macos_favorite_paths_skip_links_and_cloud_containers() {
        let root = scratch();
        let child = root.path().join("child");
        fs::create_dir(&child).unwrap();
        let file = child.join("file");
        fs::write(&file, b"test").unwrap();
        symlink(&file, root.path().join("indirect")).unwrap();
        symlink(&child, root.path().join("alias")).unwrap();
        fs::hard_link(&file, root.path().join("hardlink")).unwrap();
        for relative in ["indirect", "alias/file", "hardlink", "child/../indirect"] {
            let path = root.path().join(relative).to_str().unwrap().to_owned();
            assert!(Selection::prepare(&[path], false, None).is_err());
        }
        for name in [
            "OneDrive - Foo",
            "Dropbox-user",
            "iCloud Drive",
            "CloudStorage",
            "Mobile Documents",
            ".foo.icloud",
        ] {
            assert!(cloud_path(&root.path().join(name)));
        }
    }
}
