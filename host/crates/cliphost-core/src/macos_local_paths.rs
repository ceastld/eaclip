//! Local file access for Mac history OCR and explicit Finder selections.
//! A selected path is a reference. Never read its contents or convert a
//! missing file into a text favorite.
use super::{favor_from_path_kind, tr, HostState, NativeClipboardActionRequest};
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
    fn eaclip_open_local_child(
        parent: i32,
        name: *const c_char,
        file: bool,
        metadata_only: bool,
    ) -> i32;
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

fn open_local(path: &Path, directory: bool, metadata_only: bool) -> Option<File> {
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

pub(super) fn open_ocr_image(path: &Path) -> Option<File> {
    open_local(path, false, false)
}

fn unavailable() -> String {
    tr(
        "所选路径已变化或不是可用的本地文件或文件夹。请重新选择。",
        "A selected path changed or is not an available local file or folder. Select again.",
    )
    .to_owned()
}

struct Selection {
    items: Vec<FavorRecord>,
    handles: Vec<File>,
    directory: bool,
}

impl Selection {
    fn prepare(paths: &[String], directory: bool, parent: Option<String>) -> Result<Self, String> {
        if paths.is_empty() || paths.len() > 50 {
            return Err(unavailable());
        }
        let mut seen = HashSet::new();
        let mut items = Vec::with_capacity(paths.len());
        let mut handles = Vec::with_capacity(paths.len());
        for path in paths {
            // Preserve the exact spelling. A.txt and a.txt can be different
            // files on APFS. Reject duplicate entries instead of dropping one.
            if path.trim() != path
                || path.contains('\0')
                || path.starts_with("//")
                || !seen.insert(path)
            {
                return Err(unavailable());
            }
            handles.push(open_local(Path::new(path), directory, true).ok_or_else(unavailable)?);
            items.push(favor_from_path_kind(path, parent.clone(), true));
        }
        Ok(Self {
            items,
            handles,
            directory,
        })
    }

    fn save(&self, db: &AppStore) -> Result<(), StoreError> {
        db.insert_macos_favorite_paths(&self.items, || {
            // A rename, deletion or replacement while waiting for SQLite
            // should roll back the entire batch, including the parent links.
            for (item, handle) in self.items.iter().zip(&self.handles) {
                let path = Path::new(&item.file_paths[0]);
                let current = open_local(path, self.directory, true)
                    .ok_or_else(|| StoreError::Core(unavailable()))?;
                let a = handle.metadata()?;
                let b = current.metadata()?;
                if (a.dev(), a.ino()) != (b.dev(), b.ino()) {
                    return Err(StoreError::Core(unavailable()));
                }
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
            || !self.is_native_clipboard_action_current(ticket)
        {
            return Err(changed());
        }
        self.require_writable_document_view()?;
        let selected = Selection::prepare(
            paths,
            directory,
            self.resolve_optional_favor_parent(parent)?,
        )?;
        if self.favorite_drag_revision()? != revision
            || !self.is_native_clipboard_action_current(ticket)
        {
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
