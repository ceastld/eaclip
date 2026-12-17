//! Locate the local standalone installation only. The manifest checks consistency,
//! not publisher identity. Keep the verified handles alive while the CLI uses its worker.
use crate::storage_core::resources::{hold_local_directory, open_local_read_only};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::File,
    io::Read,
    os::windows::io::AsRawHandle,
    path::{Component, Path, PathBuf, Prefix},
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, HANDLE},
        Storage::FileSystem::{
            GetDriveTypeW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        },
        System::{
            Com::CoTaskMemFree,
            Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_NOEXPAND, RRF_RT_REG_SZ},
        },
        UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath, KF_FLAG_DONT_VERIFY},
    },
};

const CLI: &str = "raishot-cli.exe";
const REQUIRED: [&str; 9] = [
    "raishot.exe",
    "raishot-gpui.exe",
    CLI,
    "vcruntime140.dll",
    "vcruntime140_1.dll",
    "msvcp140.dll",
    "msvcp140_1.dll",
    "onnxruntime.dll",
    "onnxruntime_providers_shared.dll",
];
const INVALID: &str = "RaiShot 安装清单或程序文件无效，请检查独立安装。";
const LOCATION: &str = "找不到安全的本机 RaiShot 安装目录。";

pub(super) struct Install {
    cli: PathBuf,
    _guards: Vec<File>,
}

impl Install {
    pub(super) fn cli(&self) -> &Path {
        &self.cli
    }
}

fn default_dir() -> Result<PathBuf, String> {
    // Do not follow a process-level LOCALAPPDATA override or probe a redirected share.
    let value = unsafe {
        SHGetKnownFolderPath(
            &FOLDERID_LocalAppData,
            KF_FLAG_DONT_VERIFY,
            HANDLE::default(),
        )
    }
    .map_err(|_| LOCATION)?;
    let decoded = unsafe { value.to_string() };
    unsafe { CoTaskMemFree(Some(value.0.cast())) };
    Ok(PathBuf::from(decoded.map_err(|_| LOCATION)?).join(r"Programs\RaiShot"))
}

fn registered_dir() -> Result<Option<PathBuf>, String> {
    let mut buffer = vec![0u16; 32_768];
    let mut bytes = (buffer.len() * 2) as u32;
    // The installer registers the resident EXE, not the console. Accept only a plain REG_SZ.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\App Paths\raishot.exe"),
            PCWSTR::null(),
            RRF_RT_REG_SZ | RRF_NOEXPAND,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
        return Ok(None);
    }
    if status != ERROR_SUCCESS || bytes < 4 || !bytes.is_multiple_of(2) {
        return Err(LOCATION.into());
    }
    let value = String::from_utf16(&buffer[..bytes as usize / 2 - 1]).map_err(|_| LOCATION)?;
    let path = Path::new(&value);
    if !path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("raishot.exe"))
    {
        return Err(LOCATION.into());
    }
    Ok(Some(path.parent().ok_or(LOCATION)?.to_owned()))
}

fn check_location(dir: &Path) -> Result<(), String> {
    let Some(Component::Prefix(prefix)) = dir.components().next() else {
        return Err(LOCATION.into());
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        return Err(LOCATION.into());
    };
    let raw = dir.to_str().ok_or(LOCATION)?;
    if !dir.is_absolute()
        || dir.parent().is_none()
        || raw[3..].split(['\\', '/']).any(|name| {
            let lower = name.to_ascii_lowercase();
            name.is_empty()
                || name.ends_with(['.', ' '])
                || lower.starts_with("onedrive")
                || lower.starts_with("icloud")
                || lower.starts_with("dropbox")
                || name
                    .chars()
                    .any(|ch| ch.is_control() || "<>:\"|?*".contains(ch))
        })
    {
        return Err(LOCATION.into());
    }
    let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
    const DRIVE_FIXED: u32 = 3;
    if unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) } != DRIVE_FIXED {
        return Err(LOCATION.into());
    }
    Ok(())
}

fn selected_dir(default: PathBuf, registered: Option<PathBuf>) -> Result<PathBuf, String> {
    let Some(registered) = registered else {
        return Ok(default);
    };
    check_location(&registered)?;
    check_location(&default)?;
    if !registered
        .as_os_str()
        .eq_ignore_ascii_case(default.as_os_str())
    {
        match open_local_read_only(&default.join("manifest.json")) {
            Err(reason) if reason == "resource_missing" => {}
            _ => return Err("检测到不同的 RaiShot 安装路径，请先确认安装。".into()),
        }
    }
    Ok(registered)
}

fn pin_file(path: &Path) -> Result<File, String> {
    let file = open_local_read_only(path).map_err(|_| INVALID)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }
        .map_err(|_| INVALID)?;
    if info.nNumberOfLinks != 1 {
        return Err(INVALID.into());
    }
    Ok(file)
}

#[derive(Deserialize)]
struct Manifest {
    schema_version: u32,
    package_name: String,
    package_version: String,
    product_version: String,
    architecture: String,
    files: Vec<Member>,
}

#[derive(Deserialize)]
struct Member {
    path: String,
    bytes: u64,
    sha256: String,
}

fn read_manifest(file: &File) -> Result<Manifest, String> {
    let mut bytes = Vec::new();
    file.take(65_537)
        .read_to_end(&mut bytes)
        .map_err(|_| INVALID)?;
    if bytes.len() > 65_536 {
        return Err(INVALID.into());
    }
    let manifest: Manifest = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
    let patch = manifest
        .product_version
        .strip_prefix("0.4.")
        .ok_or(INVALID)?;
    if manifest.schema_version != 1
        || manifest.package_name != "rustshot"
        || manifest.architecture != "windows-x64"
        || manifest.package_version != manifest.product_version
        || !patch
            .parse::<u16>()
            .is_ok_and(|n| n >= 18 && n.to_string() == patch)
    {
        return Err(INVALID.into());
    }
    let mut names = HashSet::new();
    for member in &manifest.files {
        let lower = member.path.to_ascii_lowercase();
        if member.path.is_empty()
            || member.path.ends_with('.')
            || !member
                .path
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            || ((lower.ends_with(".exe") || lower.ends_with(".dll"))
                && !REQUIRED.contains(&member.path.as_str()))
            || !names.insert(lower)
            || !(1..=256 * 1024 * 1024).contains(&member.bytes)
            || member.sha256.len() != 64
            || !member.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(INVALID.into());
        }
    }
    Ok(manifest)
}

fn inspect(dir: &Path, verify_bytes: bool) -> Result<Install, String> {
    check_location(dir)?;
    let (dir, mut guards) = hold_local_directory(dir).map_err(|_| LOCATION)?;
    let manifest_file = pin_file(&dir.join("manifest.json"))?;
    let manifest = read_manifest(&manifest_file)?;
    guards.push(manifest_file);
    // Only constant leaf names reach filesystem APIs, never strings supplied by a manifest.
    for name in REQUIRED {
        let record = manifest
            .files
            .iter()
            .find(|f| f.path == name)
            .ok_or(INVALID)?;
        let mut file = pin_file(&dir.join(name))?;
        if file.metadata().map_err(|_| INVALID)?.len() != record.bytes {
            return Err(INVALID.into());
        }
        if verify_bytes {
            let mut hash = Sha256::new();
            let count = std::io::copy(&mut file, &mut hash).map_err(|_| INVALID)?;
            if count != record.bytes
                || !format!("{:x}", hash.finalize()).eq_ignore_ascii_case(&record.sha256)
            {
                return Err(INVALID.into());
            }
        }
        guards.push(file);
    }
    Ok(Install {
        cli: dir.join(CLI),
        _guards: guards,
    })
}

fn locate() -> Result<PathBuf, String> {
    selected_dir(default_dir()?, registered_dir()?)
}

/// Background menu availability only. Always acquire again before launching.
pub(super) fn available() -> bool {
    locate().and_then(|dir| inspect(&dir, false)).is_ok()
}

pub(super) fn acquire() -> Result<Install, String> {
    use crate::i18n::tr;
    let dir = locate().map_err(|_| {
        tr(
            "请确认 RaiShot 的本机独立安装位置。",
            "Check the location of the local RaiShot installation.",
        )
    })?;
    inspect(&dir, true).map_err(|_| {
        tr(
            "RaiShot 安装文件校验未通过，请检查安装或更新状态。",
            "RaiShot files could not be verified. Check the installation or update status.",
        )
        .to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::fs::{self, OpenOptions};

    fn fixture() -> (tempfile::TempDir, Value) {
        let dir = tempfile::tempdir().unwrap();
        let files: Vec<_> = REQUIRED.iter().map(|&name| {
            fs::write(dir.path().join(name), name).unwrap();
            json!({"path":name,"bytes":name.len(),"sha256":format!("{:x}", Sha256::digest(name.as_bytes()))})
        }).collect();
        let manifest = json!({
            "schema_version":1, "package_name":"rustshot", "architecture":"windows-x64",
            "package_version":"0.4.19", "product_version":"0.4.19", "files":files
        });
        write_manifest(dir.path(), &manifest);
        (dir, manifest)
    }

    fn write_manifest(dir: &Path, manifest: &Value) {
        fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    }

    #[test]
    fn locks_programs_until_drop_and_rechecks_after_availability() {
        let (dir, _) = fixture();
        let install = inspect(dir.path(), true).unwrap();
        assert_eq!(install.cli(), dir.path().join(CLI));
        for name in [CLI, "raishot-gpui.exe", "onnxruntime.dll", "manifest.json"] {
            assert!(OpenOptions::new()
                .write(true)
                .open(dir.path().join(name))
                .is_err());
        }
        drop(install);
        let worker = "raishot-gpui.exe";
        fs::write(dir.path().join(worker), vec![0; worker.len()]).unwrap();
        assert!(inspect(dir.path(), false).is_ok());
        assert!(inspect(dir.path(), true).is_err());
        fs::write(dir.path().join(worker), b"short").unwrap();
        assert!(inspect(dir.path(), false).is_err());
    }

    #[test]
    fn rejects_non_standalone_and_ambiguous_manifests() {
        let (dir, manifest) = fixture();
        for (key, value) in [
            ("schema_version", json!(2)),
            ("architecture", json!("windows-arm64")),
            ("package_name", json!("cea.rustshot")),
            ("product_version", json!("0.4.20")),
        ] {
            let mut bad = manifest.clone();
            bad[key] = value;
            write_manifest(dir.path(), &bad);
            assert!(inspect(dir.path(), false).is_err());
        }
        for version in ["0.4.17", "0.4.019", "0.4.19.0", "0.5.0"] {
            let mut bad = manifest.clone();
            bad["package_version"] = json!(version);
            bad["product_version"] = json!(version);
            write_manifest(dir.path(), &bad);
            assert!(inspect(dir.path(), false).is_err());
        }
        for name in ["RAISHOT.EXE", "raishot.exe", "../other.dll", "foreign.dll"] {
            let mut bad = manifest.clone();
            let mut extra = bad["files"][0].clone();
            extra["path"] = json!(name);
            bad["files"].as_array_mut().unwrap().push(extra);
            write_manifest(dir.path(), &bad);
            assert!(inspect(dir.path(), false).is_err());
        }
        let mut missing = manifest;
        missing["files"].as_array_mut().unwrap().pop();
        write_manifest(dir.path(), &missing);
        assert!(inspect(dir.path(), false).is_err());
    }

    #[test]
    fn refuses_unsafe_paths_hardlinks_and_multiple_installs() {
        for path in [
            r"relative",
            r"\\server\share\RaiShot",
            r"\\?\C:\RaiShot",
            r"C:\OneDrive - Test\RaiShot",
            r"C:\a\..\RaiShot",
            r"C:\RaiShot:ads",
        ] {
            assert!(check_location(Path::new(path)).is_err());
        }
        let (one, _) = fixture();
        let (two, _) = fixture();
        assert!(selected_dir(one.path().into(), Some(two.path().into())).is_err());
        fs::hard_link(one.path().join(CLI), one.path().join("alias")).unwrap();
        assert!(inspect(one.path(), true).is_err());
    }

    #[test]
    #[ignore = "explicit read-only check of the installed RaiShot files, never launches a process"]
    fn verifies_default_raishot_installation() {
        let dir = default_dir().unwrap();
        assert!(available());
        let install = acquire().unwrap();
        assert_eq!(install.cli(), dir.join(CLI));
    }
}
