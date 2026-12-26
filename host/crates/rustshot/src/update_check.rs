//! 读取正式发布版本。网络请求在后台执行，结果由托盘和设置进程共享。
use crate::config_json::JsonFile;
use alinko_updater::{desktop, Manifest, Product, CHECK_INTERVAL};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    io::{self, Read},
    path::Path,
    sync::mpsc::{self, RecvTimeoutError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const MANIFEST_URL: &str = "https://update.alinko.cc/raishot/version.json";
const GITHUB_LATEST: &str = "https://api.github.com/repos/ceastld/raishot/releases/latest";
const RELEASE_ROOT: &str = "https://github.com/ceastld/raishot/releases";
const MAX_RESPONSE_BYTES: u64 = 256 * 1024;
const MAX_PACKAGE_BYTES: u64 = 512 * 1024 * 1024;
const START_DELAY: Duration = Duration::from_secs(10);
#[path = "update_versioned.rs"]
mod versioned;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub(crate) struct Version([u32; 3]);

impl Version {
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.');
        let mut version = [0; 3];
        for part in &mut version {
            let text = parts.next()?;
            if text.is_empty()
                || text.len() > 10
                || (text.len() > 1 && text.starts_with('0'))
                || !text.bytes().all(|byte| byte.is_ascii_digit())
            {
                return None;
            }
            *part = text.parse().ok()?;
        }
        parts.next().is_none().then_some(Self(version))
    }

    pub(crate) fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).expect("RaiShot uses a three-part version")
    }

    pub(crate) fn release_url(self) -> String {
        format!("{RELEASE_ROOT}/tag/v{self}")
    }

    fn download_url(self, name: &str) -> String {
        format!("{RELEASE_ROOT}/download/v{self}/{name}")
    }

    fn zip_name(self) -> String {
        format!("RaiShot.{self}.0.zip")
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

fn validated_version(manifest: &Manifest) -> Option<Version> {
    Product::RaiShot.validate(manifest).ok()?;
    Version::parse(&manifest.release)
}

fn select_install_manifest(
    target: Version,
    primary: Option<Manifest>,
    fallback: impl FnOnce(Version) -> crate::Result<Manifest>,
) -> crate::Result<Manifest> {
    if let Some(manifest) = primary {
        match validated_version(&manifest) {
            Some(version) if version == target => return Ok(manifest),
            Some(version) if version > target => return Err("Release changed, check again".into()),
            _ => {}
        }
    }
    fallback(target)
}

pub(crate) enum PreparedUpdate {
    InPlace(desktop::Permit),
    Versioned(versioned::Package),
}

impl PreparedUpdate {
    /// 在同一后台任务中退出和交接，避免 UI 被关闭后遗留没有托盘的会话。
    pub(crate) fn install(self) -> io::Result<bool> {
        if !crate::ui::exit_for_update() {
            return Ok(false);
        }
        let result = match self {
            Self::InPlace(permit) => permit.authorize(true),
            Self::Versioned(package) => package.restart(),
        };
        if let Err(error) = result {
            let exe = std::env::current_exe()?.with_file_name(crate::brand::RESIDENT_EXE);
            std::process::Command::new(exe).arg("--tray").spawn()?;
            return Err(error);
        }
        Ok(true)
    }
}

pub(crate) fn prepare_update(
    target: Version,
    progress: impl FnMut(u64, Option<u64>) -> io::Result<()>,
) -> crate::Result<PreparedUpdate> {
    if cfg!(debug_assertions) || target <= Version::current() {
        return Err("Not an installable update".into());
    }
    let primary = desktop::metadata(MANIFEST_URL, MAX_RESPONSE_BYTES)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let manifest = select_install_manifest(target, primary, github_manifest)?;
    let exe = std::env::current_exe()?;
    let root = exe.parent().ok_or("No program directory")?;
    if versioned::is_versioned(root)? {
        return Ok(PreparedUpdate::Versioned(versioned::prepare(
            root, target, &manifest, progress,
        )?));
    }
    Ok(PreparedUpdate::InPlace(desktop::prepare(
        Product::RaiShot,
        &manifest,
        env!("CARGO_PKG_VERSION"),
        None,
        progress,
    )?))
}

pub(crate) fn report_ready() {
    let Some(path) = std::env::var_os("RAISHOT_UPDATE_HEALTH") else {
        return;
    };
    std::env::remove_var("RAISHOT_UPDATE_HEALTH");
    let path = std::path::PathBuf::from(path);
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    write_ready(&exe, &path);
}

fn write_ready(exe: &Path, path: &Path) {
    if path.file_name().is_some_and(|name| name == "healthy")
        && path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|name| name.to_string_lossy().starts_with(".alinko-update-"))
        && path.parent().and_then(Path::parent) == exe.parent()
        && alinko_updater::transaction::plain(path).is_ok()
        && !path.exists()
    {
        let pending = path.with_file_name("healthy.tmp");
        if let Ok(mut file) = std::fs::File::create_new(&pending) {
            use std::io::Write;
            if file.write_all(env!("CARGO_PKG_VERSION").as_bytes()).is_ok() {
                drop(file);
                let _ = std::fs::rename(pending, path);
            }
        }
    }
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
    draft: bool,
    prerelease: bool,
    published_at: Option<String>,
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    state: String,
    size: u64,
    browser_download_url: String,
    digest: Option<String>,
}

fn github_manifest(target: Version) -> crate::Result<Manifest> {
    let bytes = desktop::metadata(GITHUB_LATEST, MAX_RESPONSE_BYTES)?;
    let release: GithubRelease = serde_json::from_slice(&bytes)?;
    release
        .install_manifest(target)
        .ok_or_else(|| "Release changed or incomplete".into())
}

impl GithubRelease {
    fn install_manifest(&self, target: Version) -> Option<Manifest> {
        if self.validated_version()? != target {
            return None;
        }
        let name = target.zip_name();
        let asset = self.asset(target, &name)?;
        let manifest = Manifest {
            product: Product::RaiShot.id().into(),
            release: target.to_string(),
            version: format!("{target}.0"),
            download_url: asset.browser_download_url.clone(),
            sha256_url: Some(
                self.asset(target, &format!("{name}.sha256"))?
                    .browser_download_url
                    .clone(),
            ),
            sha256_sums_url: None,
            sha256: Some(asset.digest.as_deref()?.strip_prefix("sha256:")?.into()),
            size: Some(asset.size),
            notes: None,
        };
        validated_version(&manifest)?;
        Some(manifest)
    }

    fn validated_version(&self) -> Option<Version> {
        let version = Version::parse(self.tag_name.strip_prefix('v')?)?;
        if self.draft
            || self.prerelease
            || self.published_at.as_ref().is_none_or(String::is_empty)
            || self.html_url != version.release_url()
        {
            return None;
        }
        for name in [
            version.zip_name(),
            format!("RaiShot-{version}-setup-x64.exe"),
        ] {
            let package = self.asset(version, &name)?;
            self.asset(version, &format!("{name}.sha256"))?;
            if !is_sha256(package.digest.as_deref()?.strip_prefix("sha256:")?) {
                return None;
            }
        }
        Some(version)
    }

    fn asset(&self, version: Version, name: &str) -> Option<&GithubAsset> {
        let mut matching = self.assets.iter().filter(|asset| asset.name == name);
        let asset = matching.next()?;
        (matching.next().is_none()
            && asset.state == "uploaded"
            && (1..=MAX_PACKAGE_BYTES).contains(&asset.size)
            && asset.browser_download_url == version.download_url(name))
        .then_some(asset)
    }
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn get_json<T: serde::de::DeserializeOwned>(agent: &ureq::Agent, url: &str) -> crate::Result<T> {
    let response = agent
        .get(url)
        .set("Accept", "application/json")
        .set("User-Agent", crate::brand::USER_AGENT)
        .call()
        .map_err(Box::new)?;
    let mut body = Vec::new();
    response
        .into_reader()
        .take(MAX_RESPONSE_BYTES + 1)
        .read_to_end(&mut body)?;
    if body.len() as u64 > MAX_RESPONSE_BYTES {
        return Err("Update metadata exceeds its size limit".into());
    }
    Ok(serde_json::from_slice(&body)?)
}

fn choose_release(
    current: Version,
    manifest: Option<Version>,
    github: impl FnOnce() -> crate::Result<Version>,
) -> crate::Result<Version> {
    // 同版本或更旧的清单可能还在等待同步，继续查询正式发布页。
    if let Some(version) = manifest.filter(|version| *version > current) {
        return Ok(version);
    }
    github().or_else(|error| manifest.ok_or(error))
}

pub(crate) fn check() -> crate::Result<Version> {
    let started_ms = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64;
    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(true)
        .timeout(Duration::from_secs(10))
        .redirects(0)
        .build();
    let manifest = get_json::<Manifest>(&agent, MANIFEST_URL)
        .ok()
        .and_then(|manifest| validated_version(&manifest));
    let latest = choose_release(Version::current(), manifest, || {
        get_json::<GithubRelease>(&agent, GITHUB_LATEST)?
            .validated_version()
            .ok_or_else(|| "GitHub has no complete stable RaiShot release".into())
    })?;
    Ok(save_cache(started_ms, latest).unwrap_or(latest))
}

#[derive(Default, Deserialize, Serialize)]
struct Cache {
    started_ms: u64,
    latest: Option<Version>,
}

fn cache_file(path: &Path) -> JsonFile<'_, Cache> {
    JsonFile {
        path,
        max_bytes: 4096,
        schema_version: 1,
        legacy: |_| Cache::default(),
    }
}

pub(crate) fn cached_release() -> Option<Version> {
    cache_file(&crate::preferences::data_dir().join("update-check.json"))
        .load()
        .ok()??
        .latest
}

fn save_cache(started_ms: u64, latest: Version) -> io::Result<Version> {
    let path = crate::preferences::data_dir().join("update-check.json");
    let file = cache_file(&path);
    let _lock = file.lock()?;
    // 设置的手动检查可能与托盘的自动检查交错，较早发出的请求不能覆盖较新的回执。
    if let Some(cache) = file.read_locked()? {
        if cache.started_ms > started_ms {
            return Ok(cache.latest.unwrap_or(latest));
        }
    }
    file.write_locked(&Cache {
        started_ms,
        latest: Some(latest),
    })?;
    Ok(latest)
}

/// 发送端随常驻消息循环退出而释放，唤醒等待中的检查线程。
pub(crate) fn start_automatic() -> io::Result<mpsc::Sender<()>> {
    let (stop, idle) = mpsc::channel();
    std::thread::Builder::new()
        .name("update-check".into())
        .spawn(move || {
            let mut delay = START_DELAY;
            while idle.recv_timeout(delay) == Err(RecvTimeoutError::Timeout) {
                match check() {
                    Ok(_) => crate::settings_view::SettingsView::notify_update_check(),
                    Err(error) => eprintln!("Update check: {error}"),
                }
                delay = CHECK_INTERVAL;
            }
        })?;
    Ok(stop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_versions_use_numeric_order() {
        assert!(Version::parse("0.4.19").unwrap() > Version::parse("0.4.9").unwrap());
        for bad in [
            "v0.4.19",
            "0.4.019",
            "0.4.19.0",
            "0.4.19-beta",
            "+0.4.19",
            "4294967296.0.0",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn manifest_must_match_product_version_and_known_asset() {
        let version = Version::parse("0.4.19").unwrap();
        let mut manifest = Manifest {
            product: "raishot".into(),
            release: version.to_string(),
            version: format!("{version}.0"),
            download_url: version.download_url(&version.zip_name()),
            sha256_url: Some(version.download_url(&format!("{}.sha256", version.zip_name()))),
            sha256_sums_url: None,
            notes: None,
            sha256: Some("a".repeat(64)),
            size: Some(29_000_000),
        };
        assert_eq!(validated_version(&manifest), Some(version));
        let fallback = manifest.clone();
        let mut bad = manifest.clone();
        bad.product = "other".into();
        let selected = select_install_manifest(version, Some(bad), |requested| {
            assert_eq!(requested, version);
            Ok(fallback)
        })
        .unwrap();
        assert_eq!(validated_version(&selected), Some(version));
        let earlier = Version::parse("0.4.18").unwrap();
        assert!(
            select_install_manifest(earlier, Some(manifest.clone()), |_| panic!(
                "changed release"
            ))
            .is_err()
        );
        manifest.download_url.push_str("?unknown=1");
        assert_eq!(validated_version(&manifest), None);
        manifest.download_url = version.download_url(&version.zip_name());
        manifest.sha256 = None;
        assert_eq!(validated_version(&manifest), None);
    }

    #[test]
    fn update_health_only_acknowledges_this_installation() {
        let root = crate::config_json::TestDir::new("update-health");
        let exe = root.join(crate::brand::RESIDENT_EXE);
        let stage = root.join(".alinko-update-123");
        std::fs::create_dir(&stage).unwrap();
        let health = stage.join("healthy");
        write_ready(&root.join("other/raishot.exe"), &health);
        write_ready(&exe, &root.join("healthy"));
        write_ready(&exe, &stage.join("unexpected"));
        assert!(
            !health.exists()
                && !root.join("healthy").exists()
                && !stage.join("unexpected").exists()
        );
        write_ready(&exe, &health);
        assert_eq!(
            std::fs::read_to_string(&health).unwrap(),
            env!("CARGO_PKG_VERSION")
        );
        assert!(!stage.join("healthy.tmp").exists());
        std::fs::write(&health, "existing").unwrap();
        write_ready(&exe, &health);
        assert_eq!(std::fs::read_to_string(&health).unwrap(), "existing");
    }

    #[test]
    fn github_requires_complete_official_packages() {
        let version = Version::parse("0.4.19").unwrap();
        let release = GithubRelease {
            tag_name: format!("v{version}"),
            html_url: version.release_url(),
            draft: false,
            prerelease: false,
            published_at: Some("2026-12-10T01:00:00Z".into()),
            assets: [
                version.zip_name(),
                format!("RaiShot-{version}-setup-x64.exe"),
            ]
            .into_iter()
            .flat_map(|name| [format!("{name}.sha256"), name])
            .map(|name| GithubAsset {
                browser_download_url: version.download_url(&name),
                name,
                state: "uploaded".into(),
                size: 96,
                digest: Some(format!("sha256:{}", "a".repeat(64))),
            })
            .collect(),
        };
        assert_eq!(release.validated_version(), Some(version));
        let manifest = release.install_manifest(version).unwrap();
        assert_eq!(validated_version(&manifest), Some(version));
        assert_eq!(manifest.sha256, Some("a".repeat(64)));
        assert!(release
            .install_manifest(Version::parse("0.4.18").unwrap())
            .is_none());
        let mut release = release;
        release.assets.pop();
        assert_eq!(release.validated_version(), None);
        release.assets.clear();
        release.prerelease = true;
        assert_eq!(release.validated_version(), None);
    }

    #[test]
    fn lagging_or_missing_manifest_checks_github_and_all_sources_can_fail() {
        let current = Version::parse("0.4.19").unwrap();
        let newer = Version::parse("0.4.20").unwrap();
        assert_eq!(
            choose_release(current, Some(current), || Ok(newer)).unwrap(),
            newer
        );
        assert_eq!(choose_release(current, None, || Ok(newer)).unwrap(), newer);
        assert_eq!(
            choose_release(current, Some(newer), || panic!("unexpected fallback")).unwrap(),
            newer
        );
        assert_eq!(
            choose_release(current, Some(current), || Err("offline".into())).unwrap(),
            current
        );
        assert!(choose_release(current, None, || Err("offline".into())).is_err());
    }
}
