//! Cache written by RustClipHostDependencyInstaller and Quicker's dependency
//! step. Quicker groups multiple four-component DLL builds under one version.
use crate::{
    cleanup::{entries, files, payload_file, remove_flat, KEEP_VERSIONS},
    package::{self, Version, EXE, MANIFEST},
    Result,
};
use serde::Deserialize;
use std::{collections::BTreeSet, fs, path::Path};
use uuid::Uuid;

#[cfg(windows)]
pub(crate) fn maintain(config: &crate::UpdateConfig) {
    use crate::platform::{quicker_packages, InstallGate};
    let Some(root) = quicker_packages() else {
        return;
    };
    let Ok(program) = fs::canonicalize(&config.executable) else {
        return;
    };
    let Ok(data) = fs::canonicalize(&config.data_root) else {
        return;
    };
    if entries(&root).is_err() {
        return;
    }
    let Ok(cache) = fs::canonicalize(&root) else {
        return;
    };
    if program.starts_with(&cache) || data.starts_with(&cache) {
        return;
    }
    for (architecture, name) in [
        ("x64", "cea.cliphost.rust"),
        ("arm64", "cea.cliphost.rust.arm64"),
    ] {
        if let Ok(_dependency) = InstallGate::try_dependency(architecture) {
            prune(&root, name, Some(architecture));
        }
    }
    for name in ["cea.clip.quicker.rust", "cea.clip.quicker.rust.net10"] {
        prune(&root, name, None);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Dependency {
    package_name: String,
    product: String,
    profile: String,
    executable: String,
    architecture: String,
    version: String,
    files: Vec<package::PayloadFile>,
}

// Pre-GPUI releases have no renderer. Check the dependency identity and exact
// file set independently of the much stricter *installation* policy.
fn host_package(
    dir: &Path,
    name: &str,
    arch: &str,
    version: Version,
    retain: bool,
) -> Result<bool> {
    let bytes = package::read_limited(&dir.join(MANIFEST), 1024 * 1024)?;
    let info: Dependency =
        serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))?;
    if info.package_name != name
        || info.product != "ClipHost Rust"
        || info.profile != "release"
        || info.executable != EXE
        || info.architecture != arch
        || Version::parse(&info.version)? != version
    {
        return Ok(false);
    }
    let actual = files(dir, payload_file)?;
    let mut expected = BTreeSet::new();
    for file in &info.files {
        if !package::safe_name(&file.name)
            || !expected.insert(file.name.as_str())
            || !package::valid_hash(&file.sha256)
            || file.size_bytes == 0
            || !actual.contains(&file.name)
            || fs::metadata(dir.join(&file.name))?.len() != file.size_bytes
        {
            return Ok(false);
        }
        // A damaged newer copy must not evict the last working offline package.
        if retain {
            package::verify_file(dir, file)?;
        }
    }
    Ok(expected.contains(EXE)
        && expected.contains("vcruntime140.dll")
        && actual
            .iter()
            .all(|n| package::METADATA.contains(&n.as_str()) || expected.contains(n.as_str())))
}

fn launcher_file(name: &str) -> bool {
    name == "Cea.LowLevelHook.dll" || dll_version(name).is_some()
}

fn dll_version(name: &str) -> Option<(&str, bool)> {
    let name = name.strip_prefix("IntelliTools.")?.strip_suffix(".dll")?;
    let (version, quicker) = name
        .strip_prefix("Quicker.")
        .map_or((name, false), |v| (v, true));
    (version.split('.').count() == 4 && Version::parse(version).is_ok())
        .then_some((version, quicker))
}

fn launcher(dir: &Path, folder: &str) -> Result<bool> {
    let mut main = BTreeSet::new();
    let mut entry = BTreeSet::new();
    let names = files(dir, launcher_file)?;
    for name in &names {
        if let Some((build, quicker)) = dll_version(name) {
            if !(build == folder
                || build
                    .rsplit_once('.')
                    .is_some_and(|(base, _)| base == folder))
                || fs::metadata(dir.join(name))?.len() == 0
            {
                return Ok(false);
            }
            if quicker {
                entry.insert(build);
            } else {
                main.insert(build);
            }
        }
    }
    Ok(!main.is_empty() && main == entry)
}

fn private_dir(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix)
        .is_some_and(|id| Uuid::parse_str(id).is_ok_and(|v| v.simple().to_string() == id))
}

fn prune(root: &Path, name: &str, architecture: Option<&str>) {
    let parent = root.join(name);
    let Ok(children) = entries(&parent) else {
        return;
    };
    let allowed = if architecture.is_some() {
        payload_file
    } else {
        launcher_file
    };
    let mut versions = Vec::new();
    for child in children.flatten() {
        let dir = child.path();
        let folder = child.file_name();
        let Some(folder) = folder.to_str() else {
            continue;
        };
        if !child.file_type().is_ok_and(|t| t.is_dir()) || package::reject_links(&dir).is_err() {
            continue;
        }
        if private_dir(folder, ".eaclip-clean-")
            || (architecture.is_some() && private_dir(folder, ".incomplete-"))
        {
            let _ = remove_flat(&dir, allowed);
        } else if architecture.is_some() && private_dir(folder, ".download-") {
            // The corresponding per-architecture downloader mutex is held.
            let _ = remove_flat(&dir.join("payload"), payload_file);
            let _ = remove_flat(&dir, |n| n == "package.zip");
        } else if let Ok(version) = Version::parse(folder) {
            versions.push((version, dir, folder.to_owned()));
        }
    }
    if versions.len() <= KEEP_VERSIONS {
        return;
    }
    versions.sort_unstable_by(|a, b| b.cmp(a));
    let mut kept = BTreeSet::new();
    for (version, dir, folder) in versions {
        let retain = kept.len() < KEEP_VERSIONS && !kept.contains(&version);
        let known = match architecture {
            Some(arch) => host_package(&dir, name, arch, version, retain),
            None => launcher(&dir, &folder),
        };
        if !matches!(known, Ok(true)) {
            continue;
        }
        if retain {
            kept.insert(version);
            continue;
        }
        // Unpublish the whole package first. A partial delete must not leave
        // a version that Quicker would treat as an installed dependency.
        let trash = parent.join(format!(".eaclip-clean-{}", Uuid::new_v4().simple()));
        if idle(&dir, allowed).is_ok() && fs::rename(&dir, &trash).is_ok() {
            let _ = remove_flat(&trash, allowed);
        }
    }
}

fn idle(dir: &Path, allowed: fn(&str) -> bool) -> Result<()> {
    for name in files(dir, allowed)? {
        let mut options = fs::OpenOptions::new();
        options.read(true).write(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0);
        }
        options.open(dir.join(name))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{make_package, temporary};

    #[test]
    fn prunes_numeric_versions_including_pre_gpui_and_interrupted_downloads() {
        let temp = temporary();
        let root = temp.path();
        let name = "cea.cliphost.rust";
        let cache = root.join(name);
        for version in [
            "0.30.1", "0.30.9", "0.30.10", "0.30.11", "0.30.12", "0.30.13",
        ] {
            let dir = cache.join(version);
            let mut manifest =
                serde_json::to_value(make_package(&dir, &format!("{version}.0"), 1)).unwrap();
            manifest.as_object_mut().unwrap().remove("renderer");
            manifest["packageName"] = if version == "0.30.12" { "other" } else { name }.into();
            fs::write(dir.join(MANIFEST), serde_json::to_vec(&manifest).unwrap()).unwrap();
        }
        fs::write(cache.join("0.30.11/userdata.db"), "foreign").unwrap();
        fs::write(cache.join("0.30.13").join(EXE), crate::tests::fake_pe(3)).unwrap();
        let work = cache.join(format!(".download-{}", Uuid::new_v4().simple()));
        make_package(&work.join("payload"), "1.2.3", 1);
        fs::write(work.join("package.zip"), "partial").unwrap();
        let incomplete = cache.join(format!(".incomplete-{}", Uuid::new_v4().simple()));
        fs::create_dir(&incomplete).unwrap();
        fs::write(incomplete.join(EXE), "incomplete").unwrap();
        fs::create_dir(cache.join(".download-other")).unwrap();
        for _ in 0..2 {
            prune(root, name, Some("x64"));
            assert!(!cache.join("0.30.1").exists());
            assert!(!work.exists() && !incomplete.exists());
            assert!(cache.join(".download-other").exists());
            for ver in ["0.30.9", "0.30.10", "0.30.11", "0.30.12", "0.30.13"] {
                assert!(cache.join(ver).join(EXE).exists());
            }
        }
    }

    #[test]
    fn launcher_keeps_revision_pairs_and_skips_unrelated_or_busy_folders() {
        let temp = temporary();
        let root = temp.path();
        let name = "cea.clip.quicker.rust.net10";
        let cache = root.join(name);
        for v in ["0.1.1", "0.1.2", "0.1.3", "0.1.4"] {
            let dir = cache.join(v);
            fs::create_dir_all(&dir).unwrap();
            for revision in 0..=1 {
                for prefix in ["IntelliTools", "IntelliTools.Quicker"] {
                    fs::write(dir.join(format!("{prefix}.{v}.{revision}.dll")), "binary").unwrap();
                }
            }
        }
        fs::write(cache.join("0.1.4/notes.txt"), "unrelated").unwrap();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let _open = fs::File::options()
                .read(true)
                .share_mode(0)
                .open(cache.join("0.1.1/IntelliTools.0.1.1.0.dll"))
                .unwrap();
            prune(root, name, None);
            assert!(cache
                .join("0.1.1/IntelliTools.Quicker.0.1.1.0.dll")
                .exists());
        }
        prune(root, name, None);
        assert!(!cache.join("0.1.1").exists());
        assert!(cache
            .join("0.1.2/IntelliTools.Quicker.0.1.2.1.dll")
            .exists());
        assert!(cache.join("0.1.3").exists());
        assert!(cache.join("0.1.4/notes.txt").exists());
    }
}
