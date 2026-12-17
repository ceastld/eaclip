//! Lightweight explicit invocation contract shared by the CLI and Rust host.
//! No clipboard, database, GUI or implicit data-location selection.
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

pub const INFO_METHOD: &str = "cliphost.getInvocationInfoV1";
pub const RUN_METHOD: &str = "cliphost.runVerbWithTargetV1";
pub const FAVORITE_IMAGE_METHOD: &str = "cliphost.importFavoritePngV1";
pub const FAVORITE_IMAGE_STATUS_METHOD: &str = "cliphost.getFavoritePngStatusV1";
pub const FAVORITE_IMAGE_REJECTED: &str = "favorite_image_rejected";
pub const MAX_FAVORITE_PNG: usize = 32 * 1024 * 1024;
pub const FAVORITE_TEXT_METHOD: &str = "cliphost.importFavoriteTextV1";
pub const FAVORITE_TEXT_STATUS_METHOD: &str = "cliphost.getFavoriteTextStatusV1";
pub const FAVORITE_TEXT_REJECTED: &str = "favorite_text_rejected";
pub const MAX_FAVORITE_TEXT: usize = 32 * 1024;
// 允许一份正文完全使用 JSON 转义表示，但不允许无限制地从标准输入读取。
pub const MAX_FAVORITE_TEXT_INPUT: usize = 256 * 1024;
pub const TEST_PIPE_PREFIX: &str = "IntelliTools_ClipHost_ScriptTest_";
pub const MAX_TARGET_AGE_MS: u64 = 30_000;

fn favorite_id(domain: &str, request_id: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("{domain}:{request_id}"));
    format!("{digest:x}")[..32].to_owned()
}

pub fn favorite_image_id(request_id: &str) -> String {
    favorite_id("eaclip.favorite-image.v1", request_id)
}

pub fn favorite_text_id(request_id: &str) -> String {
    favorite_id("eaclip.favorite-text.v1", request_id)
}

fn lower_hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn invalid_label(value: &str) -> bool {
    value.is_empty() || value.trim() != value || value.chars().any(char::is_control)
}

pub fn validate_favorite_text_args(request_id: &str, parent_id: Option<&str>) -> Result<(), String> {
    if !lower_hex(request_id, 32) || parent_id.is_some_and(|s| invalid_label(s) || s.len() > 128) {
        return Err("invalid_favorite_text_arguments".into());
    }
    Ok(())
}

// 标准输入和宿主帧都验原文。保留首尾空白、换行和 Unicode 字符，不以调试格式输出正文。
fn validate_text_body(text: &str, sha256: &str) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    if text.len() > MAX_FAVORITE_TEXT
        || text.contains('\0')
        || !text.chars().any(|c| {
            !c.is_whitespace()
                && !c.is_control()
                && !matches!(c, '\u{00ad}' | '\u{061c}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
                    | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        })
    {
        return Err("invalid_favorite_text_body".into());
    }
    if !lower_hex(sha256, 64) || format!("{:x}", Sha256::digest(text.as_bytes())) != sha256 {
        return Err("favorite_text_digest_mismatch".into());
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FavoriteTextInput {
    pub text: String,
    pub sha256: String,
}

impl FavoriteTextInput {
    pub fn validate(&self) -> Result<(), String> {
        validate_text_body(&self.text, &self.sha256)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FavoriteTextRequest {
    pub schema_version: u32,
    pub expected_data_root: PathBuf,
    pub test_profile: bool,
    pub request_id: String,
    pub parent_id: Option<String>,
    pub sha256: String,
    pub text: String,
}

impl FavoriteTextRequest {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != 1 {
            return Err("invalid_favorite_text_version".into());
        }
        validate_favorite_text_args(&self.request_id, self.parent_id.as_deref())?;
        validate_text_body(&self.text, &self.sha256)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FavoriteTextStatusRequest {
    pub schema_version: u32,
    pub expected_data_root: PathBuf,
    pub test_profile: bool,
    pub request_id: String,
}

impl FavoriteTextStatusRequest {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != 1 {
            return Err("invalid_favorite_text_status_version".into());
        }
        validate_favorite_text_args(&self.request_id, None)
    }
}

// The caller owns file access. A host accepts bytes, never a path or an instruction to delete the source.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FavoriteImageRequest<T = String> {
    pub schema_version: u32,
    pub expected_data_root: PathBuf,
    pub test_profile: bool,
    pub request_id: String,
    pub sha256: String,
    pub parent_id: Option<String>,
    pub title: Option<String>,
    pub png_base64: T,
}

// A status request can identify an import without its temporary source file.
// Supplying a digest binds the lookup to the original destination and title.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FavoriteImageStatusRequest {
    pub schema_version: u32,
    pub expected_data_root: PathBuf,
    pub test_profile: bool,
    pub request_id: String,
    pub sha256: Option<String>,
    pub parent_id: Option<String>,
    pub title: Option<String>,
}

impl FavoriteImageStatusRequest {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != 1 {
            return Err("invalid_favorite_image_status_version".into());
        }
        validate_favorite_image_status_args(
            &self.request_id,
            self.sha256.as_deref(),
            self.parent_id.as_deref(),
            self.title.as_deref(),
        )
    }
}

// Cheap envelope check on both sides, before the host's full static PNG decode.
pub fn favorite_png_dimensions(bytes: &[u8]) -> Result<(u32, u32), String> {
    if bytes.len() < 45
        || bytes.len() > MAX_FAVORITE_PNG
        || !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        || !bytes.ends_with(b"\0\0\0\0IEND\xaeB\x60\x82")
    {
        return Err("invalid_favorite_png".into());
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    if !(1..=65535).contains(&width)
        || !(1..=65535).contains(&height)
        || u64::from(width) * u64::from(height) > 32_000_000
    {
        return Err("invalid_favorite_image_dimensions".into());
    }
    // The decoder may stop at the first IEND. Walk actual chunk boundaries so
    // trailing payloads and a second image cannot be stored as part of the PNG.
    let mut offset = 33; // signature + IHDR
    let mut has_data = false;
    while offset + 12 <= bytes.len() {
        let length = u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
        if length > bytes.len() - offset - 12 {
            break;
        }
        let tag = &bytes[offset + 4..offset + 8];
        offset += 12 + length;
        match tag {
            b"IDAT" => has_data = true,
            b"IEND" if length == 0 && has_data && offset == bytes.len() => {
                return Ok((width, height));
            }
            b"IEND" | b"IHDR" | b"acTL" | b"fcTL" | b"fdAT" => break,
            _ => (),
        }
    }
    Err("invalid_favorite_png".into())
}

pub fn validate_favorite_image_args(
    request_id: &str,
    sha256: &str,
    parent_id: Option<&str>,
    title: Option<&str>,
) -> Result<(), String> {
    validate_favorite_image_status_args(request_id, Some(sha256), parent_id, title)
}

pub fn validate_favorite_image_status_args(
    request_id: &str,
    sha256: Option<&str>,
    parent_id: Option<&str>,
    title: Option<&str>,
) -> Result<(), String> {
    if !lower_hex(request_id, 32) || sha256.is_some_and(|value| !lower_hex(value, 64)) {
        return Err("invalid_favorite_image_id_or_digest".into());
    }
    if sha256.is_none() && (parent_id.is_some() || title.is_some()) {
        return Err("favorite_image_status_digest_required".into());
    }
    if parent_id.is_some_and(|s| invalid_label(s) || s.len() > 128)
        || title.is_some_and(|s| invalid_label(s) || s.chars().count() > 200)
    {
        return Err("invalid_favorite_image_parent_or_title".into());
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetSnapshot {
    pub window_handle: String,
    pub process_id: u32,
    pub thread_id: u32,
    pub process_created_file_time: String,
    pub expires_at_unix_ms: u64,
}

fn decimal(value: &str) -> Result<u64, String> {
    if value.is_empty()
        || value.len() > 20
        || value.starts_with('0')
        || !value.bytes().all(|b| b.is_ascii_digit())
    {
        return Err("invalid_target_decimal".into());
    }
    value.parse().map_err(|_| "invalid_target_decimal".into())
}

impl TargetSnapshot {
    pub fn validate_at(&self, now: u64) -> Result<(i64, u64), String> {
        let hwnd = decimal(&self.window_handle)?;
        let created = decimal(&self.process_created_file_time)?;
        if hwnd > i64::MAX as u64
            || self.process_id == 0
            || self.thread_id == 0
            || self.expires_at_unix_ms <= now
            || self.expires_at_unix_ms - now > MAX_TARGET_AGE_MS
        {
            return Err("invalid_or_expired_target".into());
        }
        Ok((hwnd as i64, created))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoundVerb {
    pub schema_version: u32,
    pub expected_data_root: PathBuf,
    pub command: String,
    pub target: TargetSnapshot,
}

/// Both peers accept only local search sources. Reject a stale source even if a later option overrides it.
pub fn local_search_source<'a>(
    mut args: impl Iterator<Item = &'a str>,
) -> Result<&'static str, &'static str> {
    let mut source = "all";
    while let Some(arg) = args.next() {
        let scope = match arg {
            "--focus-search" => continue,
            "--source" | "-t" | "--tab" => args.next().ok_or("search source is required")?,
            other => other,
        };
        source = match scope.to_ascii_lowercase().as_str() {
            "all" => "all",
            "clip" | "clipboard" => "clipboard",
            "favor" | "favorite" | "favorites" => "favorite",
            _ => return Err("unknown search source: use all, clipboard or favorite"),
        };
    }
    Ok(source)
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u64::MAX as u128) as u64)
        .unwrap_or(0)
}

pub fn validate_root_spelling(path: &Path) -> Result<(), String> {
    let spelling = path.to_str().ok_or("non_unicode_data_root")?;
    let without_verbatim = spelling.strip_prefix(r"\\?\").unwrap_or(spelling);
    let local_verbatim = spelling.starts_with(r"\\?\")
        && without_verbatim.as_bytes().get(1) == Some(&b':')
        && without_verbatim
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic);
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        || spelling.starts_with(r"\\") && !local_verbatim
        || spelling.contains('\0')
        || spelling.split(['\\', '/']).any(|part| part == "..")
        || spelling.split(['\\', '/']).any(|part| {
            let name = part.to_lowercase();
            name.starts_with("onedrive") || name == "dropbox" || name.starts_with("icloud")
        })
    {
        return Err("explicit_plain_local_data_root_required".into());
    }
    Ok(())
}

/// Normalize only an explicitly supplied root. Inspect ancestors before any
/// canonicalization; never fall back to the product's saved or personal root.
pub fn checked_root(path: &Path) -> Result<PathBuf, String> {
    validate_root_spelling(path)?;
    let mut cursor = PathBuf::new();
    let mut existing = None;
    let mut suffix = PathBuf::new();
    let mut missing = false;
    for component in path.components() {
        cursor.push(component.as_os_str());
        // A verbatim drive prefix (\\?\D:) is a volume designator until the
        // root separator is appended. Query only the complete filesystem root.
        if matches!(component, Component::Prefix(_)) || !cursor.has_root() {
            continue;
        }
        if missing {
            suffix.push(component.as_os_str());
            continue;
        }
        match std::fs::symlink_metadata(&cursor) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    return Err("linked_data_root".into());
                }
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    if metadata.file_attributes() & 0x441400 != 0 {
                        return Err("offline_or_linked_data_root".into());
                    }
                }
                if !metadata.is_dir() {
                    return Err("data_root_is_not_directory".into());
                }
                existing = Some(cursor.clone());
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                missing = true;
                suffix.push(component.as_os_str());
            }
            Err(error) => return Err(error.to_string()),
        }
    }
    let mut result = existing
        .ok_or("invalid_data_root")?
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if !suffix.as_os_str().is_empty() {
        result.push(suffix);
    }
    Ok(result)
}

pub fn same_root(a: &Path, b: &Path) -> Result<bool, String> {
    let (a, b) = (checked_root(a)?, checked_root(b)?);
    #[cfg(windows)]
    {
        Ok(a.as_os_str().eq_ignore_ascii_case(b.as_os_str()))
    }
    #[cfg(not(windows))]
    {
        Ok(a == b)
    }
}

pub fn test_pipe_name(root: &Path) -> Result<String, String> {
    let root = checked_root(root)?;
    let digest = blake3::hash(root.to_string_lossy().to_lowercase().as_bytes());
    Ok(format!("{TEST_PIPE_PREFIX}{}", &digest.to_hex()[..16]))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn favorite_text_preserves_utf8_and_separates_identity_from_images() {
        use sha2::{Digest, Sha256};
        let digest = |s: &str| format!("{:x}", Sha256::digest(s.as_bytes()));
        let id = "a".repeat(32);
        let raw = "  第一行 🧪\r\n\t第二行\n ";
        let input = FavoriteTextInput { text: raw.to_owned(), sha256: digest(raw) };
        input.validate().unwrap();
        let encoded = serde_json::to_string(&input).unwrap();
        let decoded: FavoriteTextInput = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.text, raw);
        assert!(validate_text_body(raw.trim(), &input.sha256).is_err());
        assert!(validate_text_body(&raw.replace("\r\n", "\n"), &input.sha256).is_err());
        assert_ne!(favorite_text_id(&id), favorite_image_id(&id));
        assert_eq!(favorite_image_id(&id), &digest(&format!("eaclip.favorite-image.v1:{id}"))[..32]);
        assert_eq!(favorite_text_id(&id), &digest(&format!("eaclip.favorite-text.v1:{id}"))[..32]);
        for bad in ["", "\t\r\n", "\u{200b}\u{feff}", "a\0b"] {
            assert!(validate_text_body(bad, &digest(bad)).is_err());
        }
        let full = "🧪".repeat(MAX_FAVORITE_TEXT / 4);
        validate_text_body(&full, &digest(&full)).unwrap();
        let extra = full + "!";
        assert!(validate_text_body(&extra, &digest(&extra)).is_err());
        assert!(validate_favorite_text_args(&id.to_uppercase(), None).is_err());
        assert!(validate_favorite_text_args(&id, Some(" folder")).is_err());
        assert!(validate_favorite_text_args(&id, Some(&"中".repeat(43))).is_err());
        for bad in [
            r#"{"text":"one","text":"two","sha256":"bad"}"#,
            r#"{"text":"one","sha256":"bad","path":"bad"}"#,
        ] {
            assert!(serde_json::from_str::<FavoriteTextInput>(bad).is_err());
        }
    }

    #[cfg(windows)]
    #[test]
    fn canonical_root_round_trip_and_pipe_identity_are_stable() {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .unwrap();
        let root = workspace
            .join(".tmp")
            .join(format!("invocation-roundtrip-{}", std::process::id()));
        let canonical = checked_root(&root).unwrap();
        assert_eq!(checked_root(&canonical).unwrap(), canonical);
        assert!(same_root(&root, &canonical).unwrap());
        assert_eq!(
            test_pipe_name(&root).unwrap(),
            test_pipe_name(&canonical).unwrap()
        );
    }
    #[test]
    fn root_creation_preserves_canonical_spelling_and_pipe_identity() {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .unwrap();
        let root = workspace.join(".tmp").join(format!(
            "invocation-create-{}-{}",
            std::process::id(),
            now_ms()
        ));
        assert!(!root.exists());
        let before = checked_root(&root).unwrap();
        let pipe_before = test_pipe_name(&root).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        let after = checked_root(&root).unwrap();
        let pipe_after = test_pipe_name(&root).unwrap();
        std::fs::remove_dir(&root).unwrap();
        assert_eq!(before.as_os_str(), after.as_os_str());
        assert_eq!(pipe_before, pipe_after);
    }
    fn target() -> TargetSnapshot {
        TargetSnapshot {
            window_handle: "9223372036854775000".into(),
            process_id: 2,
            thread_id: 3,
            process_created_file_time: "18446744073709550000".into(),
            expires_at_unix_ms: 2000,
        }
    }
    #[test]
    fn explicit_target_precision_expiry_and_missing_fields() {
        let value = target();
        assert_eq!(
            value.validate_at(1000).unwrap(),
            (9223372036854775000, 18446744073709550000)
        );
        assert!(value.validate_at(2000).is_err());
        assert!(value.validate_at(0).is_ok());
        let mut future = value.clone();
        future.expires_at_unix_ms = 31_001;
        assert!(future.validate_at(1000).is_err());
        for field in [
            "window_handle",
            "process_id",
            "thread_id",
            "process_created_file_time",
            "expires_at_unix_ms",
        ] {
            let mut json = serde_json::to_value(&value).unwrap();
            json.as_object_mut().unwrap().remove(field);
            assert!(
                serde_json::from_value::<TargetSnapshot>(json).is_err(),
                "{field}"
            );
        }
        let mut zero = value;
        zero.process_created_file_time = "0".into();
        assert!(zero.validate_at(1000).is_err());
    }
    #[test]
    fn root_spelling_never_allows_relative_parent_or_cloud_fallback() {
        assert!(validate_root_spelling(Path::new("relative")).is_err());
        let root = std::env::temp_dir();
        assert!(validate_root_spelling(&root.join("safe/../other")).is_err());
        assert!(validate_root_spelling(&root.join("OneDrive-test/data")).is_err());
        assert_ne!(
            test_pipe_name(&root.join("script-root-a")).unwrap(),
            test_pipe_name(&root.join("script-root-b")).unwrap()
        );
    }
}
