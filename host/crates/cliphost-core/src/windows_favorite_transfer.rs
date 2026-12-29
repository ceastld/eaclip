//! Windows file handles for the same local package used on macOS.
//! Keep new files exclusively open until publication or transaction rollback.
use super::{changed, failed, local, AppPaths};
use crate::storage_core::resources::{self, LocatorBase, ResourceResolver};
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::mem::{offset_of, size_of};
use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use windows::Win32::{
    Foundation::{BOOLEAN, HANDLE},
    Storage::FileSystem::{
        FileBasicInfo, FileDispositionInfo, FileRenameInfo, GetFileInformationByHandle,
        GetFileInformationByHandleEx, SetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        FILE_BASIC_INFO, FILE_DISPOSITION_INFO, FILE_RENAME_INFO,
    },
};

pub(super) fn root_order(paths: &AppPaths) -> Result<Vec<String>, String> {
    let config: crate::extra_settings::FavorSettings =
        crate::config_compat::load(&paths.configs.join("FavorConfig.json"))
            .map_err(|_| failed())?;
    Ok(config.root_children)
}

pub(super) fn asset_path(locator: &str, library: &Path) -> Result<PathBuf, String> {
    let (root, _held) = resources::hold_local_directory(library)?;
    ResourceResolver::new(&root, &[])?.resolve(locator, LocatorBase::DataRoot)
}

pub(super) struct Directory {
    path: PathBuf,
    _held: Vec<File>,
}

pub(super) fn open_image_library(path: &Path) -> Option<Directory> {
    let (path, _held) = resources::hold_local_directory(path).ok()?;
    Some(Directory { path, _held })
}

pub(super) fn verify_directory(raw: &str, directory: &Directory) -> Result<(), String> {
    // Every ancestor is still held without FILE_SHARE_DELETE.
    let (path, _held) = resources::hold_local_directory(Path::new(raw)).map_err(|_| changed())?;
    if directory.path != path {
        return Err(changed());
    }
    Ok(())
}

fn handle(file: &File) -> HANDLE {
    HANDLE(file.as_raw_handle())
}

#[derive(PartialEq, Eq)]
pub(super) struct Stamp {
    identity: (u32, u32, u32),
    size: (u32, u32),
    modified: i64,
    changed: i64,
}

impl Stamp {
    pub(super) fn read(file: &File) -> Result<Self, String> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        let mut basic = FILE_BASIC_INFO::default();
        // SAFETY: the borrowed handle lives through both calls and both outputs
        // have the layout and size required by their information classes.
        unsafe {
            GetFileInformationByHandle(handle(file), &mut info).map_err(|_| local())?;
            GetFileInformationByHandleEx(
                handle(file),
                FileBasicInfo,
                std::ptr::from_mut(&mut basic).cast(),
                size_of::<FILE_BASIC_INFO>() as u32,
            )
            .map_err(|_| local())?;
        }
        if info.nNumberOfLinks != 1 {
            return Err(local());
        }
        Ok(Self {
            identity: (
                info.dwVolumeSerialNumber,
                info.nFileIndexHigh,
                info.nFileIndexLow,
            ),
            size: (info.nFileSizeHigh, info.nFileSizeLow),
            modified: basic.LastWriteTime,
            changed: basic.ChangeTime,
        })
    }

    pub(super) fn hold_verified(&self, path: &Path) -> Result<File, String> {
        let file = open_for_reveal(path, true).ok_or_else(changed)?;
        if Self::read(&file)? != *self {
            return Err(changed());
        }
        Ok(file)
    }

    pub(super) fn verify(&self, path: &Path) -> Result<(), String> {
        self.hold_verified(path).map(drop)
    }
}

pub(super) fn open_for_reveal(path: &Path, regular: bool) -> Option<File> {
    if !regular {
        return None;
    }
    let _held = resources::hold_local_directory(path.parent()?).ok()?;
    let file = resources::open_local_read_only(path).ok()?;
    Stamp::read(&file).ok()?;
    Some(file)
}

pub(super) fn verify_pin(raw: &str, file: &File) -> Result<(), String> {
    Stamp::read(file)?.verify(Path::new(raw))
}

pub(super) fn read_pinned_preview(path: &Path, file: &File, limit: usize) -> Option<Vec<u8>> {
    let size = file.metadata().ok()?.len();
    if size > limit as u64 {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes).ok()?;
    verify_pin(path.to_str()?, file).ok()?;
    (bytes.len() as u64 == size).then_some(bytes)
}

pub(super) struct Asset {
    file: File,
    directory: Arc<Directory>,
    path: String,
    committed: bool,
}

fn destination(dir: &Directory, leaf: &str) -> Result<PathBuf, String> {
    if leaf.is_empty()
        || leaf == "."
        || leaf == ".."
        || !leaf
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.'))
    {
        return Err(failed());
    }
    Ok(dir.path.join(leaf))
}

impl Asset {
    pub(super) fn write_new(
        directory: Arc<Directory>,
        library: &Path,
        leaf: &str,
        bytes: &[u8],
    ) -> Result<Self, String> {
        verify_directory(library.to_str().ok_or_else(local)?, &directory)?;
        let path = destination(&directory, leaf)?
            .into_os_string()
            .into_string()
            .map_err(|_| local())?;
        let file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .access_mode(0xC001_0000) // GENERIC_READ | GENERIC_WRITE | DELETE
            .custom_flags(0x0020_0000) // FILE_FLAG_OPEN_REPARSE_POINT
            .share_mode(0)
            .open(&path)
            .map_err(|_| failed())?;
        let mut asset = Self {
            file,
            directory,
            path,
            committed: false,
        };
        let file = &mut asset.file;
        file.write_all(bytes).map_err(|_| failed())?;
        file.sync_all().map_err(|_| failed())?;
        file.rewind().map_err(|_| failed())?;
        let mut buffer = [0; 16 * 1024];
        for part in bytes.chunks(buffer.len()) {
            file.read_exact(&mut buffer[..part.len()])
                .map_err(|_| failed())?;
            if &buffer[..part.len()] != part {
                return Err(failed());
            }
        }
        asset.verify()?;
        Ok(asset)
    }

    pub(super) fn path(&self) -> &str {
        &self.path
    }

    pub(super) fn verify(&self) -> Result<(), String> {
        Stamp::read(&self.file).map(|_| ())
    }

    pub(super) fn retain(&mut self) {
        self.committed = true;
    }

    pub(super) fn finish_as(mut self, leaf: &str) -> Result<(), String> {
        self.verify()?;
        let target = destination(&self.directory, leaf)?;
        let name: Vec<u16> = target.as_os_str().encode_wide().collect();
        let offset = offset_of!(FILE_RENAME_INFO, FileName);
        let bytes = name.len() * size_of::<u16>();
        let size = size_of::<FILE_RENAME_INFO>() + bytes;
        let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
        let raw = buffer.as_mut_ptr().cast::<u8>();
        // SAFETY: usize provides handle alignment. The buffer includes the
        // fixed header plus the full UTF-16 tail. Zeroed ReplaceIfExists and
        // RootDirectory select an absolute rename that cannot overwrite.
        unsafe {
            (*raw.cast::<FILE_RENAME_INFO>()).FileNameLength = bytes as u32;
            std::ptr::copy_nonoverlapping(name.as_ptr().cast::<u8>(), raw.add(offset), bytes);
            SetFileInformationByHandle(handle(&self.file), FileRenameInfo, raw.cast(), size as u32)
                .map_err(|_| failed())?;
        }
        self.retain();
        Ok(())
    }
}

impl Drop for Asset {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        let info = FILE_DISPOSITION_INFO {
            DeleteFile: BOOLEAN(1),
        };
        // SAFETY: mark only the exclusively held new file for deletion on
        // close. Never resolve a path a second time during rollback.
        unsafe {
            let _ = SetFileInformationByHandle(
                handle(&self.file),
                FileDispositionInfo,
                std::ptr::from_ref(&info).cast(),
                size_of::<FILE_DISPOSITION_INFO>() as u32,
            );
        }
    }
}
