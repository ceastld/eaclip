//! PNG imports use caller-owned bytes, never a host-side file path or clipboard operation.
use crate::invocation;
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub struct FavoriteImage {
    pub path: PathBuf,
    pub expected_host_pid: Option<u32>,
    pub request_id: String,
    pub sha256: String,
    pub parent_id: Option<String>,
    pub title: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct FavoriteImageStatus {
    pub expected_host_pid: Option<u32>,
    pub request_id: String,
    pub sha256: Option<String>,
    pub parent_id: Option<String>,
    pub title: Option<String>,
}

#[cfg(any(windows, test))]
pub fn verify_host_pid(expected: Option<u32>, pid: u32) -> Result<(), crate::Failure> {
    if expected.is_some_and(|expected| expected != pid) {
        return Err(crate::Failure::new(
            "host_changed",
            "EaClip changed since the status check. Verify the running host again.",
            6,
        ));
    }
    Ok(())
}

pub fn validate_path(path: &Path) -> Result<(), String> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
    {
        return Err("A PNG file is required.".into());
    }
    validate_spelling(path)
}

pub fn validate_spelling(path: &Path) -> Result<(), String> {
    invocation::validate_root_spelling(path)?;
    let raw = path.to_str().ok_or("Invalid local path.")?;
    let plain = raw.strip_prefix(r"\\?\").unwrap_or(raw);
    #[cfg(windows)]
    if !plain
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphabetic)
        || plain.as_bytes().get(1) != Some(&b':')
        || !matches!(plain.as_bytes().get(2), Some(b'\\' | b'/'))
    {
        return Err("An absolute local drive path is required.".into());
    }
    let rest = if plain.as_bytes().get(1) == Some(&b':') {
        &plain[2..]
    } else {
        plain
    };
    if rest.contains(':')
        || rest.starts_with("//")
        || rest.starts_with(r"\\")
        || rest.split(['/', '\\']).any(|part| {
            let stem = part
                .split('.')
                .next()
                .unwrap_or_default()
                .trim_end()
                .to_ascii_uppercase();
            part.ends_with([' ', '.'])
                || part.chars().any(char::is_control)
                || part.to_ascii_lowercase().starts_with("google drive")
                || matches!(
                    stem.as_str(),
                    "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                )
                || stem
                    .strip_prefix("COM")
                    .or_else(|| stem.strip_prefix("LPT"))
                    .is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n))
        })
    {
        return Err(
            "Local paths must not contain devices, streams or ambiguous components.".into(),
        );
    }
    Ok(())
}

#[cfg(windows)]
pub fn check_volume(path: &Path) -> Result<(), crate::Failure> {
    use std::path::{Component, Prefix};
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    validate_spelling(path).map_err(invalid)?;
    if let Some(Component::Prefix(prefix)) = path.components().next() {
        if let Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) = prefix.kind() {
            let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
            // Only local removable, fixed and RAM volumes. A mapped drive can be remote.
            if matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 6) {
                return Ok(());
            }
        }
    }
    Err(invalid("A local drive is required."))
}

#[cfg(windows)]
fn open_png(path: &Path) -> Result<std::fs::File, crate::Failure> {
    use std::os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileType, GetFinalPathNameByHandleW, FILE_FLAG_OPEN_NO_RECALL,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_TYPE_DISK,
    };
    validate_path(path).map_err(invalid)?;
    check_volume(path)?;
    if !crate::windows::plain_file(path) {
        return Err(invalid("PNG must be an existing plain local file."));
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_OPEN_NO_RECALL)
        .open(path)
        .map_err(invalid)?;
    let metadata = file.metadata().map_err(invalid)?;
    let handle = file.as_raw_handle();
    if !metadata.is_file()
        || metadata.file_attributes() & 0x441400 != 0
        || unsafe { GetFileType(handle) } != FILE_TYPE_DISK
    {
        return Err(invalid("PNG handle is not a plain local file."));
    }
    // Compare the resolved handle name before reading. Reject aliases rather than
    // following them into a different directory, including a cloud sync root.
    let mut name = vec![0u16; 32768];
    let n = unsafe { GetFinalPathNameByHandleW(handle, name.as_mut_ptr(), name.len() as u32, 0) }
        as usize;
    if n == 0 || n >= name.len() {
        return Err(invalid("Cannot verify the opened PNG path."));
    }
    let actual = String::from_utf16(&name[..n]).map_err(invalid)?;
    validate_path(Path::new(&actual)).map_err(invalid)?;
    if !crate::windows_path::matches_existing(path, |candidate| {
        candidate.to_str().is_some_and(|name| {
            actual.trim_start_matches(r"\\?\")
                .eq_ignore_ascii_case(name.replace('/', "\\").trim_start_matches(r"\\?\"))
        })
    }) {
        return Err(invalid(
            "Opened PNG path does not match the requested file.",
        ));
    }
    Ok(file)
}

#[cfg(all(test, windows))]
#[test]
fn open_png_accepts_short_file_name() {
    let path = std::env::temp_dir().join(format!("eaclip cli test {}.png", std::process::id()));
    drop(std::fs::File::create_new(&path).unwrap());
    let result = open_png(&crate::windows_path::short_path(&path).unwrap());
    let error = result.err();
    std::fs::remove_file(path).unwrap();
    assert!(error.is_none(), "{error:?}");
}

#[cfg(any(windows, test))]
fn invalid(reason: impl ToString) -> crate::Failure {
    crate::Failure::new("invalid_image", reason, 2)
}

#[cfg(windows)]
pub use transfer::inspect;

#[cfg(not(windows))]
pub fn inspect(_: &Path) -> Result<serde_json::Value, crate::Failure> {
    Err(crate::Failure::new(
        "unsupported_platform",
        "Image inspection currently supports Windows.",
        6,
    ))
}

#[cfg(any(windows, test))]
mod transfer {
    use super::*;
    use crate::{
        invocation::{FavoriteImageRequest, FAVORITE_IMAGE_METHOD, MAX_FAVORITE_PNG},
        Failure,
    };
    use base64::{display::Base64Display, engine::general_purpose::STANDARD};
    use serde::{Serialize, Serializer};
    use serde_json::{json, Value};
    use sha2::{Digest, Sha256};
    use std::io::Read;

    const MAX_REQUEST: usize = 45 * 1024 * 1024;

    pub struct ImageInfo {
        bytes: usize,
        width: u32,
        height: u32,
        sha256: String,
    }

    fn inspect_png(mut reader: impl Read, size: u64) -> Result<(Vec<u8>, ImageInfo), Failure> {
        if !(1..=MAX_FAVORITE_PNG as u64).contains(&size) {
            return Err(invalid("PNG must be nonempty and at most 32 MiB."));
        }
        let mut bytes = vec![0u8; size as usize];
        reader.read_exact(&mut bytes).map_err(invalid)?;
        if reader.read(&mut [0]).map_err(invalid)? != 0 {
            return Err(invalid("PNG changed while reading."));
        }
        let (width, height) = invocation::favorite_png_dimensions(&bytes).map_err(invalid)?;
        let sha256 = format!("{:x}", Sha256::digest(&bytes));
        Ok((
            bytes,
            ImageInfo {
                bytes: size as usize,
                width,
                height,
                sha256,
            },
        ))
    }

    // Import always opens the file again and checks the caller's original digest.
    fn read_png(
        reader: impl Read,
        size: u64,
        sha256: &str,
    ) -> Result<(Vec<u8>, ImageInfo), Failure> {
        let (bytes, info) = inspect_png(reader, size)?;
        if info.sha256 != sha256 {
            return Err(invalid("PNG does not match --sha256."));
        }
        Ok((bytes, info))
    }

    #[cfg(windows)]
    fn inspection_result(info: ImageInfo) -> Result<Value, Failure> {
        use windows_sys::Win32::Security::Cryptography::{
            BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        };
        let mut random = [0u8; 16];
        // The system RNG takes a null algorithm handle and fills exactly this buffer.
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                random.as_mut_ptr(),
                random.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if status < 0 {
            return Err(Failure::new(
                "random_failed",
                "Cannot create a request ID.",
                6,
            ));
        }
        Ok(json!({
            "ok":true, "state":"inspected", "submitted":false,
            "result":{
                "scope":"local_png", "schemaVersion":1,
                "requestId":format!("{:032x}", u128::from_le_bytes(random)),
                "sha256":info.sha256, "byteLength":info.bytes, "width":info.width, "height":info.height,
            }
        }))
    }

    #[cfg(windows)]
    pub fn inspect(path: &Path) -> Result<Value, Failure> {
        let file = open_png(path)?;
        let len = file.metadata().map_err(invalid)?.len();
        let (_, info) = inspect_png(file, len)?;
        inspection_result(info)
    }

    // Serialize directly from the source buffer into a single length-prefixed
    // frame. Never put base64 in a Value, diagnostic or command line.
    struct InlinePng<'a>(&'a [u8]);
    impl Serialize for InlinePng<'_> {
        fn serialize<S: Serializer>(&self, writer: S) -> Result<S::Ok, S::Error> {
            writer.collect_str(&Base64Display::new(self.0, &STANDARD))
        }
    }

    #[derive(Serialize)]
    #[serde(rename_all = "PascalCase")]
    struct Frame<'a> {
        version: u32,
        #[serde(rename = "Type")]
        kind: &'static str,
        id: i64,
        method: &'static str,
        payload: FavoriteImageRequest<InlinePng<'a>>,
    }

    impl FavoriteImageStatus {
        pub fn payload(&self, root: &Path, test: bool) -> Result<Value, Failure> {
            let request = invocation::FavoriteImageStatusRequest {
                schema_version: 1,
                expected_data_root: root.to_owned(),
                test_profile: test,
                request_id: self.request_id.clone(),
                sha256: self.sha256.clone(),
                parent_id: self.parent_id.clone(),
                title: self.title.clone(),
            };
            request.validate().map_err(invalid)?;
            serde_json::to_value(request).map_err(invalid)
        }

        pub fn receipt(
            &self,
            value: Value,
        ) -> Result<(serde_json::Map<String, Value>, &'static str), Failure> {
            let bad = || {
                Failure::new(
                    "unverified_receipt",
                    "EaClip returned an invalid favorite image status.",
                    6,
                )
            };
            let Value::Object(fields) = value else {
                return Err(bad());
            };
            if fields.get("schemaVersion") != Some(&json!(1))
                || fields.get("scope") != Some(&json!("favorite_png_status"))
                || fields.get("requestId") != Some(&json!(self.request_id))
            {
                return Err(bad());
            }
            let status = fields.get("status").and_then(Value::as_str);
            let message = match status {
                Some("verified") => {
                    if fields.get("favoriteId")
                        != Some(&json!(invocation::favorite_image_id(&self.request_id)))
                    {
                        return Err(bad());
                    }
                    if let Some(sha256) = &self.sha256 {
                        let number = |key: &str| fields.get(key).and_then(Value::as_u64);
                        let width = number("width").ok_or_else(bad)?;
                        let height = number("height").ok_or_else(bad)?;
                        let bytes = number("byteLength").ok_or_else(bad)?;
                        if fields.len() != 10
                            || fields.get("sha256") != Some(&json!(sha256))
                            || fields.get("parentId") != Some(&json!(self.parent_id))
                            || !(1..=65535).contains(&width)
                            || !(1..=65535).contains(&height)
                            || width * height > 32_000_000
                            || !(45..=MAX_FAVORITE_PNG as u64).contains(&bytes)
                        {
                            return Err(bad());
                        }
                    } else if fields.len() != 5 {
                        return Err(bad());
                    }
                    "Favorite image verified."
                }
                Some("not_found") if fields.len() == 4 => "Favorite image request not found.",
                Some("deleted") if fields.len() == 4 => "Favorite image was deleted.",
                Some("changed") if fields.len() == 4 => "Favorite image or request has changed.",
                Some("unverified") if fields.len() == 4 => "Favorite image could not be verified.",
                _ => return Err(bad()),
            };
            Ok((fields, message))
        }
    }

    impl FavoriteImage {
        #[cfg(windows)]
        pub fn prepare(
            &self,
            root: &Path,
            test: bool,
            id: i64,
        ) -> Result<(Vec<u8>, ImageInfo), Failure> {
            let file = open_png(&self.path)?;
            let len = file.metadata().map_err(invalid)?.len();
            let (bytes, info) = read_png(file, len, &self.sha256)?;
            Ok((self.frame(root, test, id, &bytes)?, info))
        }

        fn frame(
            &self,
            root: &Path,
            test: bool,
            id: i64,
            bytes: &[u8],
        ) -> Result<Vec<u8>, Failure> {
            let request = Frame {
                version: 1,
                kind: "request",
                id,
                method: FAVORITE_IMAGE_METHOD,
                payload: FavoriteImageRequest {
                    schema_version: 1,
                    expected_data_root: root.to_owned(),
                    test_profile: test,
                    request_id: self.request_id.clone(),
                    sha256: self.sha256.clone(),
                    parent_id: self.parent_id.clone(),
                    title: self.title.clone(),
                    png_base64: InlinePng(bytes),
                },
            };
            let mut frame = Vec::with_capacity(4096 + bytes.len().div_ceil(3) * 4);
            frame.extend_from_slice(&[0; 4]);
            serde_json::to_writer(&mut frame, &request).map_err(invalid)?;
            let len = frame.len() - 4;
            if len > MAX_REQUEST {
                return Err(invalid("PNG import frame exceeds 45 MiB."));
            }
            frame[..4].copy_from_slice(&(len as u32).to_le_bytes());
            Ok(frame)
        }

        pub fn receipt(
            &self,
            info: &ImageInfo,
            value: Value,
        ) -> Result<serde_json::Map<String, Value>, Failure> {
            let bad = || {
                Failure::new(
                    "unverified_receipt",
                    "EaClip did not confirm the requested favorite image.",
                    6,
                )
            };
            if value["schemaVersion"] != 1
                || value["scope"] != "favorite_png_verified"
                || value["requestId"] != self.request_id
                || value["sha256"] != self.sha256
                || value["byteLength"] != info.bytes
                || value["width"] != info.width
                || value["height"] != info.height
                || value.get("parentId") != Some(&json!(self.parent_id))
                || !value["replayed"].is_boolean()
                || value["favoriteId"] != invocation::favorite_image_id(&self.request_id)
            {
                return Err(bad());
            }
            match value {
                Value::Object(fields) if fields.len() == 10 => Ok(fields),
                _ => Err(bad()),
            }
        }
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        use base64::Engine;

        fn fixture() -> (FavoriteImage, Vec<u8>) {
            let png = STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=").unwrap();
            (
                FavoriteImage {
                    path: PathBuf::from("not-sent.png"),
                    expected_host_pid: Some(12345),
                    request_id: "a".repeat(32),
                    sha256: format!("{:x}", Sha256::digest(&png)),
                    parent_id: None,
                    title: Some("示例".into()),
                },
                png,
            )
        }

        #[test]
        #[cfg(windows)]
        fn inspect_image_returns_only_local_metadata_and_fresh_request_ids() {
            let (args, png) = fixture();
            let size = png.len() as u64;
            let inspect = || {
                let (_, info) = inspect_png(png.as_slice(), size).unwrap();
                inspection_result(info).unwrap()
            };
            let inspected = inspect();
            let id = inspected["result"]["requestId"].as_str().unwrap();
            invocation::validate_favorite_image_args(id, &args.sha256, None, None).unwrap();
            assert_ne!(inspect()["result"]["requestId"], id);
            assert_eq!(
                inspected,
                json!({
                    "ok":true, "state":"inspected", "submitted":false,
                    "result":{"scope":"local_png", "schemaVersion":1, "requestId":id,
                        "sha256":args.sha256, "width":1, "height":1, "byteLength":size}
                })
            );
            // A same-sized replacement still passes the structural check but cannot be imported.
            let mut replaced = png.clone();
            replaced[19] = 2;
            let digest = inspected["result"]["sha256"].as_str().unwrap();
            assert!(inspect_png(replaced.as_slice(), size).is_ok());
            assert!(read_png(replaced.as_slice(), size, digest).is_err());
            assert!(read_png(png.as_slice(), size, digest).is_ok());
        }

        #[test]
        fn png_size_header_digest_and_read_length_are_checked_before_submit() {
            let (args, png) = fixture();
            let size = png.len() as u64;
            for len in [
                0,
                32,
                size - 1,
                size + 1,
                MAX_FAVORITE_PNG as u64 + 1,
                u64::MAX,
            ] {
                assert!(read_png(png.as_slice(), len, &args.sha256).is_err());
            }
            assert!(read_png(png.as_slice(), size, &"0".repeat(64)).is_err());
            for index in [0, 11, 12, 19, 23, png.len() - 1] {
                let mut bytes = png.clone();
                bytes[index] = 0;
                let digest = format!("{:x}", Sha256::digest(&bytes));
                assert!(read_png(bytes.as_slice(), size, &digest).is_err());
            }
            for (width, height) in [(65536u32, 1u32), (1, 65536), (8000, 4001)] {
                let mut bytes = png.clone();
                bytes[16..20].copy_from_slice(&width.to_be_bytes());
                bytes[20..24].copy_from_slice(&height.to_be_bytes());
                let digest = format!("{:x}", Sha256::digest(&bytes));
                assert!(read_png(bytes.as_slice(), size, &digest).is_err());
            }
        }

        #[test]
        fn favorite_image_status_limits_receipts_to_the_requested_identity() {
            let mut query = FavoriteImageStatus {
                expected_host_pid: Some(12345),
                request_id: "a".repeat(32),
                sha256: None,
                parent_id: None,
                title: None,
            };
            let root = if cfg!(windows) {
                Path::new(r"C:\Test")
            } else {
                Path::new("/Test")
            };
            let payload = query.payload(root, true).unwrap();
            assert_eq!(
                payload,
                json!({"schema_version":1, "expected_data_root":root, "test_profile":true,
                    "request_id":query.request_id, "sha256":null, "parent_id":null, "title":null})
            );
            let minimal = json!({"schemaVersion":1, "scope":"favorite_png_status",
                "requestId":query.request_id, "status":"verified",
                "favoriteId":invocation::favorite_image_id(&query.request_id)});
            let (fields, _) = query.receipt(minimal.clone()).unwrap();
            assert_eq!(Value::Object(fields), minimal);
            let mut detailed = minimal.clone();
            detailed["sha256"] = json!("b".repeat(64));
            detailed["parentId"] = Value::Null;
            detailed["width"] = json!(8000);
            detailed["height"] = json!(4000);
            detailed["byteLength"] = json!(MAX_FAVORITE_PNG);
            assert!(query.receipt(detailed.clone()).is_err());
            query.sha256 = Some("b".repeat(64));
            assert!(query.receipt(minimal).is_err());
            assert!(query.receipt(detailed.clone()).is_ok());
            query.parent_id = Some("folder".into());
            query.title = Some("PRIVATE".into());
            assert!(query.receipt(detailed.clone()).is_err());
            detailed["parentId"] = json!("folder");
            let (fields, message) = query.receipt(detailed.clone()).unwrap();
            assert_eq!(Value::Object(fields), detailed);
            assert!(!message.contains("PRIVATE"));
            for (key, value) in [
                ("schemaVersion", json!(2)),
                ("scope", json!("favorite_png_verified")),
                ("requestId", json!("c".repeat(32))),
                ("status", json!("not_found")),
                ("favoriteId", json!("c".repeat(32))),
                ("sha256", json!("c".repeat(64))),
                ("parentId", json!("other")),
                ("height", json!(4001)),
                ("height", json!(0)),
                ("width", json!(u64::MAX)),
                ("width", json!(1.5)),
                ("byteLength", json!(44)),
                ("byteLength", json!(MAX_FAVORITE_PNG + 1)),
                ("title", json!("PRIVATE")),
                ("processId", json!(678)),
            ] {
                let mut invalid = detailed.clone();
                invalid[key] = value;
                let error = query.receipt(invalid).unwrap_err();
                assert_eq!(error.code, "unverified_receipt");
                assert!(!error.submitted && !error.message.contains("PRIVATE"));
            }
        }

        #[test]
        fn favorite_image_status_negative_results_have_no_image_fields() {
            let mut query = FavoriteImageStatus {
                expected_host_pid: None,
                request_id: "a".repeat(32),
                sha256: None,
                parent_id: None,
                title: None,
            };
            for hash in [None, Some("b".repeat(64))] {
                query.sha256 = hash;
                for status in ["not_found", "deleted", "changed", "unverified"] {
                    let mut reply = json!({"schemaVersion":1, "scope":"favorite_png_status",
                        "requestId":query.request_id, "status":status});
                    let (fields, message) = query.receipt(reply.clone()).unwrap();
                    assert_eq!(Value::Object(fields), reply);
                    assert!(!message.to_lowercase().contains("retry"));
                    reply["favoriteId"] = json!(invocation::favorite_image_id(&query.request_id));
                    assert!(query.receipt(reply).is_err());
                }
            }
            for status in ["unknown", "verified", ""] {
                assert!(query
                    .receipt(json!({"schemaVersion":1, "scope":"favorite_png_status",
                        "requestId":query.request_id, "status":status}))
                    .is_err());
            }
        }

        #[test]
        fn favorite_image_rejects_changed_peer_without_submission() {
            verify_host_pid(Some(12345), 12345).unwrap();
            let error = verify_host_pid(Some(12345), 678).unwrap_err();
            assert_eq!(error.code, "host_changed");
            assert_eq!(error.exit_code, 6);
            assert!(!error.submitted);
            assert!(!error.message.contains("12345") && !error.message.contains("678"));
            verify_host_pid(None, 678).unwrap();
        }

        #[test]
        fn favorite_image_frame_has_expected_length_and_no_source_path() {
            let (args, png) = fixture();
            let frame = args
                .frame(Path::new("fixture-root"), true, 3, &png)
                .unwrap();
            assert_eq!(
                u32::from_le_bytes(frame[..4].try_into().unwrap()) as usize,
                frame.len() - 4
            );
            let wire: Value = serde_json::from_slice(&frame[4..]).unwrap();
            assert_eq!(wire["Method"], FAVORITE_IMAGE_METHOD);
            assert_eq!(wire["Id"], 3);
            assert_eq!(
                wire["Payload"],
                json!({"schema_version":1,"test_profile":true,
                "expected_data_root":"fixture-root","request_id":args.request_id,"sha256":args.sha256,
                "parent_id":null,"title":"示例","png_base64":STANDARD.encode(&png)})
            );
            // Normal requests stay small. Only this method can carry larger frames.
            let large = args
                .frame(Path::new("fixture-root"), false, 3, &vec![0; 800 * 1024])
                .unwrap();
            assert!(large.len() > 1024 * 1024);
            assert!(MAX_FAVORITE_PNG.div_ceil(3) * 4 + 65536 < MAX_REQUEST);
        }

        #[test]
        fn receipt_must_verify_every_field_even_for_replay() {
            let (mut args, png) = fixture();
            let size = png.len() as u64;
            let (_, info) = read_png(png.as_slice(), size, &args.sha256).unwrap();
            let mut receipt = json!({"schemaVersion":1,"scope":"favorite_png_verified","requestId":args.request_id,
                "favoriteId":invocation::favorite_image_id(&args.request_id),"sha256":args.sha256,"byteLength":size,"width":1,
                "height":1,"parentId":null,"replayed":false});
            assert!(args.receipt(&info, receipt.clone()).is_ok());
            for key in receipt.as_object().unwrap().keys() {
                let mut altered = receipt.clone();
                altered.as_object_mut().unwrap().remove(key);
                assert!(args.receipt(&info, altered).is_err(), "{key}");
            }
            for (key, value) in [
                ("schemaVersion", json!(2)),
                ("scope", json!("accepted")),
                ("requestId", json!("b".repeat(32))),
                ("favoriteId", json!(" ")),
                ("favoriteId", json!("a".repeat(32))),
                ("sha256", json!("0".repeat(64))),
                ("byteLength", json!(size + 1)),
                ("width", json!(2)),
                ("height", json!(2)),
                ("parentId", json!("other")),
                ("replayed", json!(0)),
                ("processId", json!(42)),
            ] {
                let mut altered = receipt.clone();
                altered[key] = value;
                assert!(args.receipt(&info, altered).is_err(), "{key}");
            }
            args.parent_id = Some("folder".into());
            assert!(args.receipt(&info, receipt.clone()).is_err());
            receipt["parentId"] = json!("folder");
            receipt["replayed"] = json!(true);
            assert!(args.receipt(&info, receipt).is_ok());
        }
    }
}
