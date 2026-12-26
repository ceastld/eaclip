//! 只读的存储统计。宿主在后台线程调用，不打开数据库，也不读取文件内容。
use crate::{storage_core::resources, AppPaths};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Usage {
    Bytes(u64),
    /// 遇到无法读取、非本机、链接或占位的条目，已知大小只是下限。
    Partial(u64),
    Missing,
    Unavailable,
    Shared,
}

fn local_root(path: &Path) -> bool {
    if !path.is_absolute()
        || path.parent().is_none()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return false;
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        use windows::{core::PCWSTR, Win32::Storage::FileSystem::GetDriveTypeW};
        let Some(Component::Prefix(prefix)) = path.components().next() else {
            return false;
        };
        let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
            return false;
        };
        let volume = [letter as u16, b':' as u16, b'\\' as u16, 0];
        // SAFETY: the supplied drive root is NUL-terminated and stays alive for this call.
        return matches!(unsafe { GetDriveTypeW(PCWSTR(volume.as_ptr())) }, 2 | 3 | 6);
    }
    #[cfg(not(windows))]
    true
}

#[derive(Default)]
struct Count {
    bytes: u64,
    entries: usize,
    partial: bool,
}

impl Count {
    fn add(&mut self, size: u64) {
        self.bytes = self.bytes.saturating_add(size);
    }

    fn finish(self) -> Usage {
        if self.partial {
            Usage::Partial(self.bytes)
        } else {
            Usage::Bytes(self.bytes)
        }
    }

    fn directory(&mut self, path: &Path, depth: usize) {
        // Directory names come from the filesystem. Recheck every parent before descending.
        if depth > 16 || !matches!(resources::inspect_path(path), Ok(Some(meta)) if meta.is_dir()) {
            self.partial = true;
            return;
        }
        #[cfg(windows)]
        let Ok(_held) = resources::hold_local_directory(path) else {
            self.partial = true;
            return;
        };
        let Ok(entries) = fs::read_dir(path) else {
            self.partial = true;
            return;
        };
        for entry in entries {
            if self.entries >= 200_000 {
                self.partial = true;
                break;
            }
            self.entries += 1;
            let Ok(entry) = entry else {
                self.partial = true;
                continue;
            };
            // DirEntry::metadata does not follow symbolic links. No file handles or bytes.
            let Ok(meta) = entry.metadata() else {
                self.partial = true;
                continue;
            };
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                // REPARSE_POINT, OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS.
                if meta.file_attributes() & (0x400 | 0x1000 | 0x40000 | 0x400000) != 0 {
                    self.partial = true;
                    continue;
                }
            }
            if meta.is_file() {
                self.add(meta.len());
            } else if meta.is_dir() {
                self.directory(&entry.path(), depth + 1);
            } else {
                self.partial = true;
            }
        }
    }
}

fn root_status(root: &Path) -> Result<(), Usage> {
    if !local_root(root) {
        return Err(Usage::Unavailable);
    }
    match resources::inspect_path(root) {
        Ok(Some(info)) if info.is_dir() => Ok(()),
        Ok(None) => Err(Usage::Missing),
        _ => Err(Usage::Unavailable),
    }
}

/// 自定义目录可能和其他应用共用，禁止统计整个 dataRoot。
pub fn clipboard_usage(root: &Path) -> Usage {
    if let Err(status) = root_status(root) {
        return status;
    }
    let paths = AppPaths::from_data_root(root.into());
    let mut count = Count::default();
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut path = paths.db.clone().into_os_string();
        path.push(suffix);
        match resources::inspect_path(Path::new(&path)) {
            Ok(Some(meta)) if meta.is_file() => count.add(meta.len()),
            Ok(None) if !suffix.is_empty() => (),
            _ => count.partial = true,
        }
    }
    for folder in [&paths.image_library, &paths.blobs] {
        match root_status(folder) {
            Ok(()) => count.directory(folder, 0),
            Err(Usage::Missing) => (),
            _ => count.partial = true,
        }
    }
    count.finish()
}

fn key(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let normalized = path.to_string_lossy().replace('/', "\\");
        PathBuf::from(normalized.trim_start_matches(r"\\?\").to_lowercase())
    }
    #[cfg(not(windows))]
    path.to_owned()
}

/// 截图、贴图和录屏目录互为同级。剪贴板数据如被手动迁到其中，不重复加总。
pub fn media_usage(root: &Path, clipboard: &Path) -> Usage {
    if let Err(status) = root_status(root) {
        return status;
    }
    let media = key(root);
    // Normalize after deriving the children: the image directory is named
    // "Image", even when the parent path has already been case-folded.
    let paths = AppPaths::from_data_root(clipboard.to_owned());
    if key(&paths.data_root).starts_with(&media)
        || media.starts_with(key(&paths.image_library))
        || media.starts_with(key(&paths.blobs))
    {
        return Usage::Shared;
    }
    let mut count = Count::default();
    count.directory(root, 0);
    count.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fusion_storage_clipboard_is_limited_to_store_and_images() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let paths = AppPaths::from_data_root(root.to_owned());
        paths.ensure().unwrap();
        fs::write(paths.db, b"store").unwrap();
        fs::write(root.join("userdata.db-wal"), b"wal").unwrap();
        fs::write(paths.image_thumbnails.join("test"), b"thumb").unwrap();
        fs::write(paths.blobs.join("test"), b"blob").unwrap();
        fs::write(root.join("unrelated"), b"ignored").unwrap();
        assert_eq!(clipboard_usage(root), Usage::Bytes(17));
        assert_eq!(media_usage(&paths.image_library, root), Usage::Shared);
        assert_eq!(media_usage(&paths.image_thumbnails, root), Usage::Shared);
        assert_eq!(media_usage(&paths.blobs, root), Usage::Shared);
    }

    #[test]
    fn fusion_storage_separates_missing_empty_cloud_and_partial() {
        let temp = tempfile::tempdir().unwrap();
        let clip = temp.path().join("clipboard");
        let root = temp.path().join("media");
        assert_eq!(media_usage(&root, &clip), Usage::Missing);
        assert!(!root.exists());
        fs::create_dir(&root).unwrap();
        assert_eq!(media_usage(&root, &clip), Usage::Bytes(0));
        fs::write(root.join("item"), b"data").unwrap();
        let cloud = root.join("OneDrive - Test");
        fs::create_dir(&cloud).unwrap();
        fs::write(cloud.join("ignored"), [0; 80]).unwrap();
        assert_eq!(media_usage(&cloud, &clip), Usage::Unavailable);
        assert_eq!(media_usage(&root, &clip), Usage::Partial(4));
        assert_eq!(media_usage(&root, &root.join("clip")), Usage::Shared);
        assert_eq!(
            media_usage(Path::new("../media"), &clip),
            Usage::Unavailable
        );
    }
}
