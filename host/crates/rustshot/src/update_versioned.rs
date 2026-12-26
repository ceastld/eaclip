//! 版本目录由启动动作按版本号选择。新包在原目录内准备，校验完再一次性
//! 发布到同级目录；不改写原包，也不覆盖已经存在的其它版本。
use super::{desktop, Manifest, Version};
use crate::brand::{CLI_EXE, GPUI_EXE, RESIDENT_EXE};
use alinko_updater::transaction::plain;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const PACKAGE: &str = "cea.rustshot";
const FILES: &[&str] = &[
    RESIDENT_EXE,
    GPUI_EXE,
    CLI_EXE,
    "vcruntime140.dll",
    "vcruntime140_1.dll",
    "msvcp140.dll",
    "msvcp140_1.dll",
    "onnxruntime.dll",
    "onnxruntime_providers_shared.dll",
    "LICENSE-ONNXRuntime.txt",
    "THIRD-PARTY-ONNXRuntime.txt",
    "LICENSE",
    "THIRD_PARTY_NOTICES.md",
    "LICENSE-GPUI-APACHE.txt",
    "LICENSE-OmniTrigger.txt",
    "README.txt",
];

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid versioned package")
}

fn read_manifest(root: &Path) -> io::Result<serde_json::Value> {
    let path = root.join("manifest.json");
    plain(&path)?;
    let file = File::open(path)?;
    if file.metadata()?.len() > 1024 * 1024 {
        return Err(invalid());
    }
    Ok(serde_json::from_reader(file)?)
}

pub(super) fn is_versioned(root: &Path) -> io::Result<bool> {
    let named = root.parent().is_some_and(|p| p.ends_with(PACKAGE));
    let manifest = read_manifest(root)?;
    if !named && manifest["package_name"] == "rustshot" {
        return Ok(false);
    }
    let current = Version::current().to_string();
    if !named
        || !root.ends_with(&current)
        || manifest["package_name"] != PACKAGE
        || manifest["package_version"] != current
        || manifest["product_version"] != current
        || manifest["architecture"] != "windows-x64"
    {
        return Err(invalid());
    }
    Ok(true)
}

/// 首个地址已由产品清单校验。仅允许跳到发行附件的 HTTPS 下载域名。
fn fetch(url: &str) -> crate::Result<Box<dyn Read + Send + Sync>> {
    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(true)
        .timeout(Duration::from_secs(180))
        .redirects(0)
        .build();
    let mut response = agent
        .get(url)
        .set("User-Agent", crate::brand::USER_AGENT)
        .call()
        .map_err(Box::new)?;
    for _ in 0..5 {
        if response.status() == 200 {
            return Ok(response.into_reader());
        }
        if !(300..400).contains(&response.status()) {
            break;
        }
        let location = response.header("Location").ok_or_else(invalid)?.to_owned();
        if ![
            "https://release-assets.githubusercontent.com/",
            "https://objects.githubusercontent.com/",
        ]
        .iter()
        .any(|host| location.starts_with(host))
        {
            return Err(invalid().into());
        }
        response = agent
            .get(&location)
            .set("User-Agent", crate::brand::USER_AGENT)
            .call()
            .map_err(Box::new)?;
    }
    Err(invalid().into())
}

pub(crate) struct Package {
    stage: PathBuf,
    destination: PathBuf,
    version: Version,
}

impl Drop for Package {
    fn drop(&mut self) {
        if plain(&self.stage).is_ok() {
            let _ = fs::remove_dir_all(&self.stage);
        }
    }
}

pub(super) fn prepare(
    root: &Path,
    version: Version,
    manifest: &Manifest,
    progress: impl FnMut(u64, Option<u64>) -> io::Result<()>,
) -> crate::Result<Package> {
    let destination = root.parent().ok_or_else(invalid)?.join(version.to_string());
    plain(&destination)?;
    if destination.try_exists()? {
        return Err("Target version directory already exists".into());
    }
    let hash = manifest.sha256.as_deref().ok_or_else(invalid)?;
    let sums = desktop::metadata(manifest.sha256_url.as_deref().ok_or_else(invalid)?, 65536)?;
    let sums = std::str::from_utf8(&sums)?.trim_start_matches('\u{feff}');
    let mut parts = sums.split_whitespace();
    if !parts.next().is_some_and(|h| h.eq_ignore_ascii_case(hash))
        || !parts
            .next()
            .is_some_and(|s| s.trim_start_matches('*') == version.zip_name())
        || parts.next().is_some()
    {
        return Err(invalid().into());
    }
    let stage = root.join(format!(
        ".alinko-update-{}-{}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    ));
    fs::create_dir(&stage)?;
    let package = Package {
        stage,
        destination,
        version,
    };
    let zip = package.stage.join("package.zip");
    alinko_updater::download(
        fetch(&manifest.download_url)?,
        &zip,
        manifest.size,
        hash,
        progress,
    )?;
    unpack(&zip, &package.stage.join("payload"), version)?;
    Ok(package)
}

fn unpack(zip: &Path, payload: &Path, version: Version) -> io::Result<()> {
    let mut archive = zip::ZipArchive::new(File::open(zip)?)?;
    if archive.len() != FILES.len() + 1 {
        return Err(invalid());
    }
    fs::create_dir(payload)?;
    let mut remaining = alinko_updater::MAX_BYTES;
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        let name = entry.name();
        if entry.is_symlink() || (name != "manifest.json" && !FILES.contains(&name)) {
            return Err(invalid());
        }
        let size = entry.size();
        remaining = remaining.checked_sub(size).ok_or_else(invalid)?;
        let mut out = File::create_new(payload.join(name))?;
        if io::copy(&mut entry.take(size + 1), &mut out)? != size {
            return Err(invalid());
        }
        out.sync_all()?;
    }
    let mut m = read_manifest(payload)?;
    let v = version.to_string();
    if m["schema_version"] != 1
        || m["architecture"] != "windows-x64"
        || m["package_name"] != "rustshot"
        || m["product_version"] != v
        || m["package_version"] != v
    {
        return Err(invalid());
    }
    let files = m["files"].as_array().ok_or_else(invalid)?;
    if files.len() != FILES.len() {
        return Err(invalid());
    }
    for &name in FILES {
        let record = files
            .iter()
            .find(|f| f["path"] == name)
            .ok_or_else(invalid)?;
        let mut hash = Sha256::new();
        let bytes = io::copy(&mut File::open(payload.join(name))?, &mut hash)?;
        if bytes == 0
            || record["bytes"] != bytes
            || record["sha256"] != format!("{:x}", hash.finalize())
        {
            return Err(invalid());
        }
    }
    m["package_name"] = PACKAGE.into();
    fs::write(
        payload.join("manifest.json"),
        serde_json::to_vec_pretty(&m)?,
    )?;
    Ok(())
}

impl Package {
    pub(super) fn restart(self) -> io::Result<()> {
        let exe = self.publish(|exe, health| self.start_and_wait(exe, health))?;
        if let Err(error) = crate::autostart::follow_update(&exe) {
            eprintln!("Update autostart: {error}");
        }
        Ok(())
    }

    fn publish(&self, start: impl FnOnce(&Path, &Path) -> io::Result<()>) -> io::Result<PathBuf> {
        let payload = self.stage.join("payload");
        let receipt = ".alinko-update-start";
        fs::create_dir(payload.join(receipt))?;
        // Windows 不允许 rename 覆盖已有目录。并发准备相同版本时只会发布一份。
        fs::rename(&payload, &self.destination)?;
        let exe = self.destination.join(RESIDENT_EXE);
        let health = self.destination.join(receipt).join("healthy");
        if let Err(error) = start(&exe, &health) {
            fs::rename(&self.destination, &payload)?;
            return Err(error);
        }
        let _ = fs::remove_file(&health);
        let _ = fs::remove_dir(self.destination.join(receipt));
        Ok(exe)
    }

    fn start_and_wait(&self, exe: &Path, health: &Path) -> io::Result<()> {
        let mut child = Command::new(exe)
            .current_dir(&self.destination)
            .arg("--tray")
            .env("RAISHOT_UPDATE_HEALTH", health)
            .spawn()?;
        let version = self.version.to_string();
        let deadline = Instant::now() + Duration::from_secs(45);
        loop {
            if child.try_wait()?.is_some() {
                return Err(io::Error::other("New tray quit before startup"));
            }
            if fs::read_to_string(health).is_ok_and(|s| s == version) && child.try_wait()?.is_none()
            {
                return Ok(());
            }
            if Instant::now() >= deadline {
                child.kill()?;
                child.wait()?;
                return Err(io::ErrorKind::TimedOut.into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config_json::TestDir;
    use std::io::Write;

    fn sample(dir: &TestDir, damaged: bool) -> Package {
        let stage = dir.join(".alinko-update-test");
        fs::create_dir(&stage).unwrap();
        let mut writer = zip::ZipWriter::new(File::create(stage.join("package.zip")).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        let mut entries = Vec::new();
        for &name in FILES {
            writer.start_file(name, options).unwrap();
            writer.write_all(name.as_bytes()).unwrap();
            entries.push(serde_json::json!({
                "path": name, "bytes": name.len(), "sha256": format!("{:x}", Sha256::digest(name.as_bytes()))
            }));
        }
        if damaged {
            entries[0]["sha256"] = "0".repeat(64).into();
        }
        writer.start_file("manifest.json", options).unwrap();
        let version = Version::current();
        serde_json::to_writer(&mut writer, &serde_json::json!({
            "schema_version": 1, "package_name": "rustshot", "package_version": version.to_string(),
            "product_version": version.to_string(), "architecture": "windows-x64", "files": entries
        })).unwrap();
        writer.finish().unwrap();
        let parent = dir.join(PACKAGE);
        fs::create_dir(&parent).unwrap();
        Package {
            stage,
            version,
            destination: parent.join(version.to_string()),
        }
    }

    fn extract(package: &Package) -> io::Result<()> {
        unpack(
            &package.stage.join("package.zip"),
            &package.stage.join("payload"),
            package.version,
        )
    }

    #[test]
    #[ignore = "联网校验正式包，仅解压到临时目录，不启动或安装"]
    fn update_public_package_download_and_verify() {
        let bytes = desktop::metadata(super::super::MANIFEST_URL, super::super::MAX_RESPONSE_BYTES)
            .unwrap();
        let manifest: Manifest = serde_json::from_slice(&bytes).unwrap();
        let version = super::super::validated_version(&manifest).unwrap();
        let dir = TestDir::new("update-download");
        let root = dir.join("old");
        fs::create_dir(&root).unwrap();
        let mut downloaded = 0;
        let package = prepare(&root, version, &manifest, |n, _| {
            downloaded = n;
            Ok(())
        })
        .unwrap();
        assert_eq!(Some(downloaded), manifest.size);
        assert!(!package.destination.exists());
        let result = read_manifest(&package.stage.join("payload")).unwrap();
        assert_eq!(result["package_name"], PACKAGE);
        assert_eq!(result["product_version"], manifest.release);
    }

    #[test]
    fn update_versioned_keeps_action_identity_and_confirms_startup() {
        let dir = TestDir::new("update-versioned");
        let package = sample(&dir, false);
        extract(&package).unwrap();
        assert!(!package.destination.exists());
        let exe = package
            .publish(|exe, health| {
                assert!(is_versioned(exe.parent().unwrap())?);
                assert_eq!(fs::read(exe)?, RESIDENT_EXE.as_bytes());
                super::super::write_ready(exe, health);
                assert_eq!(fs::read_to_string(health)?, Version::current().to_string());
                Ok(())
            })
            .unwrap();
        drop(package);
        assert!(exe.exists());
        assert!(!exe.parent().unwrap().join(".alinko-update-start").exists());
    }

    #[test]
    fn update_versioned_rejects_corruption_and_removes_cancelled_stage() {
        let dir = TestDir::new("update-corrupt");
        let package = sample(&dir, true);
        assert!(extract(&package).is_err());
        assert!(!package.destination.exists());
        drop(package);
        assert!(!dir.join(".alinko-update-test").exists());
    }

    #[test]
    fn update_versioned_rollback_and_concurrent_install_leave_existing_files() {
        for conflict in [false, true] {
            let dir = TestDir::new("update-rollback");
            let package = sample(&dir, false);
            extract(&package).unwrap();
            let old = package.destination.parent().unwrap().join("0.0.1");
            fs::create_dir(&old).unwrap();
            fs::write(old.join(RESIDENT_EXE), b"original").unwrap();
            if conflict {
                fs::create_dir(&package.destination).unwrap();
                fs::write(package.destination.join(RESIDENT_EXE), b"already installed").unwrap();
            }
            assert!(package
                .publish(|_, _| {
                    assert!(!conflict);
                    Err(io::ErrorKind::TimedOut.into())
                })
                .is_err());
            assert_eq!(fs::read(old.join(RESIDENT_EXE)).unwrap(), b"original");
            if conflict {
                assert_eq!(
                    fs::read(package.destination.join(RESIDENT_EXE)).unwrap(),
                    b"already installed"
                );
            } else {
                assert!(!package.destination.exists());
            }
        }
    }
}
