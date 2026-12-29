//! First install of the standalone Reflex Browser connector. The host package
//! is data here: setup never spawns the bundled executables or PowerShell.

use crate::storage_core::resources::{
    hold_local_directory, inspect_path, publish_bytes_once, read_local_file_bounded,
    validate_local_file,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Read},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    time::Duration,
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::{
            RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegGetValueW, RegSetValueExW, HKEY,
            HKEY_CURRENT_USER, KEY_SET_VALUE, REG_CREATED_NEW_KEY, REG_OPTION_NON_VOLATILE, REG_SZ,
            RRF_NOEXPAND, RRF_RT_REG_SZ,
        },
    },
};

// Pin all three to artifacts.connector in the release's release-manifest.json.
const URL: &str = "https://github.com/ceastld/omnitrigger-browser/releases/download/v0.1.9/OmniTrigger-Browser-Connector-0.1.9-windows-x86_64.zip";
const BYTES: usize = 548_698;
const SHA256: &str = "c7e8a3f28cdba82c793d1edb250602402c144c7238f63a4c0311c29aee278239";
const EXTENSION: &str = "ocebifdpabhodfndkajodapkkacfapcc";
const HOST: &str = "omnitrigger-browser-host.exe";
const MANIFEST: &str = "com.omnitrigger.browser.json";
const KEY: PCWSTR = w!(r"Software\Google\Chrome\NativeMessagingHosts\com.omnitrigger.browser");
const CONFLICT: &str = "检测到已有浏览器连接器或自定义配置，请从原安装位置启动或修复。";
const DOWNLOAD: &str = "下载浏览器连接器失败，请检查是否能访问 GitHub 后重试。";
const INVALID: &str = "浏览器连接器安装包校验失败，已取消安装。";
const WRITE: &str = "无法写入本机连接器目录，请检查目录权限和磁盘空间。";
const REGISTER: &str = "无法注册浏览器连接器，请检查当前用户的注册表权限。";

fn directory() -> Result<PathBuf, String> {
    if std::env::var_os("OMNITRIGGER_BROWSER_CONFIG").is_some()
        || std::env::var_os("OMNITRIGGER_BROWSER_PIPE").is_some()
    {
        return Err(CONFLICT.into());
    }
    let config = omnitrigger_browser::config_path();
    if !config.is_absolute() {
        return Err(WRITE.into());
    }
    Ok(config.parent().ok_or(WRITE)?.to_owned())
}

fn registered_manifest(root: HKEY) -> Result<Option<PathBuf>, String> {
    let mut buffer = vec![0_u16; 32_768];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: size is in bytes and the buffer is writable until the call returns.
    let status = unsafe {
        RegGetValueW(
            root,
            KEY,
            PCWSTR::null(),
            RRF_RT_REG_SZ | RRF_NOEXPAND,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
        return Ok(None);
    }
    if status != ERROR_SUCCESS || size < 4 || !size.is_multiple_of(2) {
        return Err(REGISTER.into());
    }
    let path = String::from_utf16(&buffer[..size as usize / 2 - 1]).map_err(|_| REGISTER)?;
    Ok(Some(path.into()))
}

fn read_json(path: &Path) -> Result<Value, String> {
    serde_json::from_slice(&read_local_file_bounded(path, 65_536)?).map_err(|_| INVALID.into())
}

fn matches_registration(dir: &Path, registered: &Path, pipe: &str) -> Result<bool, String> {
    let manifest = dir.join(MANIFEST);
    if !registered
        .as_os_str()
        .eq_ignore_ascii_case(manifest.as_os_str())
    {
        return Ok(false);
    }
    let _held = hold_local_directory(dir)?;
    validate_local_file(&dir.join(HOST))?;
    let native = read_json(&manifest)?;
    let config = read_json(&dir.join("connection.json"))?;
    let allows = |array: &Value, id: &str| {
        array
            .as_array()
            .is_some_and(|ids| ids.iter().any(|value| value == id))
    };
    Ok(native["name"] == "com.omnitrigger.browser"
        && native["type"] == "stdio"
        && native["path"].as_str().is_some_and(|path| {
            Path::new(path)
                .as_os_str()
                .eq_ignore_ascii_case(dir.join(HOST).as_os_str())
        })
        && allows(
            &native["allowed_origins"],
            &format!("chrome-extension://{EXTENSION}/"),
        )
        && config["pipe"] == pipe
        && allows(&config["extension_ids"], EXTENSION))
}

/// Only take over the broker for a standalone installation with the default
/// per-user pipe. A Reflex-managed installation owns its own broker lifecycle.
pub(super) fn is_registered() -> bool {
    let (Ok(dir), Ok(Some(manifest)), Ok(pipe)) = (
        directory(),
        registered_manifest(HKEY_CURRENT_USER),
        omnitrigger_browser::platform::default_pipe(),
    ) else {
        return false;
    };
    matches_registration(&dir, &manifest, &pipe).unwrap_or(false)
}

async fn download() -> Result<Vec<u8>, String> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| DOWNLOAD)?;
    // Retry a transient connection/server error once, never a rejected package.
    let mut result = client.get(URL).send().await;
    if match &result {
        Err(error) => error.is_connect() || error.is_timeout(),
        Ok(response) => response.status().is_server_error(),
    } {
        tokio::time::sleep(Duration::from_millis(500)).await;
        result = client.get(URL).send().await;
    }
    let mut response = result
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| DOWNLOAD)?;
    if response.content_length().is_some_and(|n| n != BYTES as u64) {
        return Err(INVALID.into());
    }
    let mut data = Vec::with_capacity(BYTES);
    while let Some(chunk) = response.chunk().await.map_err(|_| DOWNLOAD)? {
        if chunk.len() > BYTES - data.len() {
            return Err(INVALID.into());
        }
        data.extend_from_slice(&chunk);
    }
    verify(&data)?;
    Ok(data)
}

fn verify(data: &[u8]) -> Result<(), String> {
    if data.len() != BYTES || format!("{:x}", Sha256::digest(data)) != SHA256 {
        return Err(INVALID.into());
    }
    Ok(())
}

fn unpack(data: &[u8], stage: &Path) -> Result<Vec<String>, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(data)).map_err(|_| INVALID)?;
    let mut budget = 2 * 1024 * 1024_u64;
    let mut names = Vec::new();
    for index in 0..zip.len() {
        let mut file = zip.by_index(index).map_err(|_| INVALID)?;
        let name = file.name().to_owned();
        if !file.is_file()
            || file.enclosed_name().is_none()
            || name.contains(['\\', ':'])
            || name
                .split('/')
                .any(|part| part.is_empty() || part == ".." || part == ".")
        {
            return Err(INVALID.into());
        }
        budget = budget.checked_sub(file.size()).ok_or(INVALID)?;
        let (parent, base) = name.rsplit_once('/').unwrap_or(("", &name));
        let mut contents = Vec::new();
        let size = file.size();
        file.by_ref()
            .take(size + 1)
            .read_to_end(&mut contents)
            .map_err(|_| INVALID)?;
        if contents.len() as u64 != size {
            return Err(INVALID.into());
        }
        publish_bytes_once(&stage.join(parent), base, &contents).map_err(|_| WRITE)?;
        names.push(name);
    }
    Ok(names)
}

// Match the official standalone installer's layout, including the file list
// consumed by installer/uninstall.ps1. The staged manifest targets the final path.
fn prepare(data: &[u8], stage: &Path, dir: &Path, pipe: &str) -> Result<(), String> {
    let files = unpack(data, stage)?;
    let write = |name: &str, value: Value| {
        publish_bytes_once(stage, name, value.to_string().as_bytes()).map_err(|_| WRITE)
    };
    write("installation-files.json", json!(files))?;
    write(
        "connection.json",
        json!({"pipe": pipe, "extension_ids": [EXTENSION]}),
    )?;
    write(
        MANIFEST,
        json!({
            "name": "com.omnitrigger.browser", "description": "Reflex Browser Native Messaging Host",
            "type": "stdio", "path": dir.join(HOST),
            "allowed_origins": [format!("chrome-extension://{EXTENSION}/")],
        }),
    )?;
    Ok(())
}

fn register(root: HKEY, manifest: &Path) -> Result<(), String> {
    let mut key = Default::default();
    let mut disposition = Default::default();
    // SAFETY: KEY is a constant terminated string. Both out parameters live
    // through the call and we close the returned handle exactly once.
    let status = unsafe {
        RegCreateKeyExW(
            root,
            KEY,
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            Some(&mut disposition),
        )
    };
    if status != ERROR_SUCCESS {
        return Err(REGISTER.into());
    }
    // A concurrent install may have won the race while we downloaded.
    if disposition != REG_CREATED_NEW_KEY {
        unsafe {
            let _ = RegCloseKey(key);
        }
        return Err(CONFLICT.into());
    }
    let value: Vec<u8> = manifest
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    // SAFETY: the newly created key is open for writing and value is UTF-16LE
    // including the terminating NUL. Remove only our empty key on failure.
    unsafe {
        let status = RegSetValueExW(key, PCWSTR::null(), 0, REG_SZ, Some(&value));
        let _ = RegCloseKey(key);
        if status != ERROR_SUCCESS {
            let _ = RegDeleteKeyW(root, KEY);
            return Err(REGISTER.into());
        }
    }
    Ok(())
}

/// The official uninstaller removes the indexed files, leaving an empty root.
/// Never reuse a directory containing someone else's files, including hidden ones.
fn check_destination(dir: &Path) -> Result<bool, String> {
    let Some(metadata) = inspect_path(dir).map_err(|_| CONFLICT)? else {
        return Ok(false);
    };
    if !metadata.is_dir() || fs::read_dir(dir).map_err(|_| CONFLICT)?.next().is_some() {
        return Err(CONFLICT.into());
    }
    Ok(true)
}

/// Runs on the caller's background thread, outside any Tokio runtime.
pub(super) fn install() -> Result<(), String> {
    let dir = directory()?;
    let parent = dir.parent().ok_or(WRITE)?;
    let _held = hold_local_directory(parent).map_err(|_| WRITE)?;
    if registered_manifest(HKEY_CURRENT_USER)?.is_some() {
        return Err("浏览器连接器已有注册。请在 Reflex 的扩展中启动连接器，或修复原安装。".into());
    }
    let empty = check_destination(&dir)?;
    let pipe = omnitrigger_browser::platform::default_pipe().map_err(|_| REGISTER)?;
    let data = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| DOWNLOAD)?
        .block_on(download())?;
    let stage = tempfile::tempdir_in(parent).map_err(|_| WRITE)?;
    prepare(&data, stage.path(), &dir, &pipe)?;
    if empty {
        // Non-recursive removal also fails if another installer added files.
        fs::remove_dir(&dir).map_err(|_| CONFLICT)?;
    }
    // Windows does not replace an existing directory when renaming a directory.
    fs::rename(stage.path(), &dir).map_err(|_| CONFLICT)?;
    if let Err(error) = register(HKEY_CURRENT_USER, &dir.join(MANIFEST)) {
        fs::rename(&dir, stage.path()).map_err(|_| "连接器注册失败，请检查独立安装目录。")?;
        return Err(error);
    }
    let _ = stage.keep();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn registration_round_trips_in_a_private_hive_and_never_overwrites() {
        use windows::Win32::System::Registry::{
            RegLoadAppKeyW, KEY_READ, KEY_WRITE, REG_PROCESS_APPKEY,
        };

        // Keep every read and write inside a disposable, process-private hive.
        // In particular this does not override the registry seen by other tests.
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("fixture.hiv");
        let file: Vec<u16> = file.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut root = HKEY::default();
        // SAFETY: the UTF-16 file name and handle live through the call.
        let status = unsafe {
            RegLoadAppKeyW(
                PCWSTR(file.as_ptr()),
                &mut root,
                (KEY_READ | KEY_WRITE).0,
                REG_PROCESS_APPKEY,
                0,
            )
        };
        assert_eq!(status, ERROR_SUCCESS);
        let manifest = temp.path().join("模拟 用户").join(MANIFEST);
        assert_eq!(registered_manifest(root).unwrap(), None);
        register(root, &manifest).unwrap();
        assert!(register(root, &temp.path().join("other.json")).is_err());
        let actual = registered_manifest(root);
        // SAFETY: this is the only handle retained from RegLoadAppKeyW.
        assert_eq!(unsafe { RegCloseKey(root) }, ERROR_SUCCESS);
        assert_eq!(actual.unwrap(), Some(manifest));
    }

    /// Verify the public release without touching the registry or executing it.
    #[tokio::test]
    #[ignore = "requires GitHub release download"]
    async fn pinned_release_layout() {
        let data = download().await.unwrap();
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let pipe = r"\\.\pipe\isolated";
        prepare(&data, dir, dir, pipe).unwrap();
        let metadata = read_json(&dir.join("connector.json")).unwrap();
        assert_eq!(metadata["version"], "0.1.9");
        assert_eq!(metadata["extensionId"], EXTENSION);
        assert_eq!(metadata["entrypoints"]["nativeHost"], HOST);
        assert_eq!(metadata["entrypoints"]["cli"], "omnitrigger-browser.exe");
        assert!(matches_registration(dir, &dir.join(MANIFEST), pipe).unwrap());
        let files = read_json(&dir.join("installation-files.json")).unwrap();
        for file in [
            "installer/uninstall.ps1",
            "omnitrigger-browser.exe",
            HOST,
            "LICENSE",
        ] {
            assert!(files.as_array().unwrap().iter().any(|name| name == file));
            validate_local_file(&dir.join(file)).unwrap();
        }
    }

    fn archive(name: &str, bytes: &[u8]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(bytes).unwrap();
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn refuses_corrupt_and_oversized_payloads() {
        assert!(verify(&[]).is_err());
        assert!(verify(&vec![0; BYTES]).is_err());
        let stage = tempfile::tempdir().unwrap();
        let large = archive(HOST, &vec![0; 2 * 1024 * 1024 + 1]);
        assert!(unpack(&large, stage.path()).is_err());
        assert!(!stage.path().join(HOST).exists());
    }

    #[test]
    fn archive_cannot_escape_or_overwrite() {
        let temp = tempfile::tempdir().unwrap();
        let stage = tempfile::tempdir_in(temp.path()).unwrap();
        for path in [
            "../outside",
            "a/../smuggled",
            "a/b:stream",
            r"..\outside",
            "/root",
        ] {
            assert!(
                unpack(&archive(path, b"x"), stage.path()).is_err(),
                "{path}"
            );
        }
        assert!(!temp.path().join("outside").exists());
        let package = archive("installer/install.ps1", b"example");
        unpack(&package, stage.path()).unwrap();
        let replacement = archive("installer/install.ps1", b"changed");
        assert!(unpack(&replacement, stage.path()).is_err());
        assert_eq!(
            fs::read(stage.path().join("installer/install.ps1")).unwrap(),
            b"example"
        );
    }

    #[test]
    fn an_uninstalled_empty_directory_is_vacant_but_occupied_targets_are_refused() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("OmniTriggerBrowser");
        assert!(!check_destination(&dir).unwrap());
        fs::create_dir(&dir).unwrap();
        assert!(check_destination(&dir).unwrap());
        let existing = dir.join("connection.json");
        fs::write(&existing, b"user").unwrap();
        assert!(check_destination(&dir).is_err());
        assert!(check_destination(&existing).is_err());
        assert_eq!(fs::read(&existing).unwrap(), b"user");
    }

    #[test]
    fn only_reuses_matching_standalone_host_and_pipe() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("测试 用户").join("OmniTriggerBrowser");
        let dir = path.as_path();
        let manifest = dir.join(MANIFEST);
        let pipe = r"\\.\pipe\isolated";
        prepare(&archive(HOST, b"fixture"), dir, dir, pipe).unwrap();
        assert!(matches_registration(dir, &manifest, pipe).unwrap());
        assert!(!matches_registration(dir, &manifest, "another").unwrap());
        assert!(!matches_registration(dir, &dir.join("reflex").join(MANIFEST), pipe).unwrap());
        let mut native = read_json(&manifest).unwrap();
        // Existing 0.1.8 installs can still allow the former unpacked ID.
        let legacy = "amgcemaohhmiopijabpaooapbkfokkjb";
        native["description"] = json!("OmniTrigger Browser Native Messaging Host");
        native["allowed_origins"]
            .as_array_mut()
            .unwrap()
            .push(json!(format!("chrome-extension://{legacy}/")));
        fs::write(&manifest, native.to_string()).unwrap();
        let config = json!({"pipe": pipe, "extension_ids": [legacy, EXTENSION]});
        fs::write(dir.join("connection.json"), config.to_string()).unwrap();
        assert!(matches_registration(dir, &manifest, pipe).unwrap());
        native["allowed_origins"] = json!([]);
        fs::write(&manifest, native.to_string()).unwrap();
        assert!(!matches_registration(dir, &manifest, pipe).unwrap());
    }
}
