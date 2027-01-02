//! Import an explicit static PNG as a managed favorite. This path never
//! consults the clipboard, current selection, foreground window or source file.
use crate::{
    clipboard_sync::validate_image,
    host::HostState,
    invocation::{self, FavoriteImageRequest, MAX_FAVORITE_PNG},
    model::{sha256_hex, ClipKind, ClipRecord, FavorRecord},
    storage_core::resources::{publish_bytes_once, read_local_file_bounded},
    store::StoreError,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{json, Value};

#[path = "favorite_image_status.rs"]
mod status;

// Serialize only this import path. The UI and normal history collection do
// not wait for decoding, file publication or readback under a database lock.
static IMPORT: Mutex<()> = Mutex::new(());

fn receipt_key(id: &str) -> String {
    format!("favorite-image.v1.{id}")
}

fn default_title(request_id: &str) -> String {
    // The wire contract validates a 32-character lowercase hex ID first.
    format!("PNG · {}", &request_id[..8])
}

fn fingerprint(sha256: &str, parent_id: Option<&str>, title: &str) -> String {
    sha256_hex(json!([sha256, parent_id, title]).to_string().as_bytes())
}

impl HostState {
    pub(crate) fn import_favorite_png(&self, payload: &Value) -> Result<Value, String> {
        let request = FavoriteImageRequest::<&str>::deserialize(payload)
            .map_err(|_| "invalid_favorite_image_request")?;
        invocation::validate_favorite_image_args(
            &request.request_id,
            &request.sha256,
            request.parent_id.as_deref(),
            request.title.as_deref(),
        )?;
        if request.schema_version != 1
            || request.test_profile != self.keyboard_input_qa
            || (request.test_profile && self.inner.lock().config.clip_monitor_on)
            || !invocation::same_root(&request.expected_data_root, &self.data_root())?
        {
            return Err("favorite_image_profile_mismatch".into());
        }
        if request.png_base64.len() > MAX_FAVORITE_PNG.div_ceil(3) * 4 {
            return Err("favorite_image_too_large".into());
        }

        let _import = IMPORT.lock();
        self.require_writable_document_view()?;
        let bytes = STANDARD
            .decode(request.png_base64)
            .map_err(|_| "invalid_favorite_png")?;
        let dimensions = invocation::favorite_png_dimensions(&bytes)?;
        if sha256_hex(&bytes) != request.sha256 {
            return Err("favorite_image_digest_mismatch".into());
        }
        let image = validate_image(&bytes).map_err(|_| "invalid_favorite_png")?;
        if image.mime_type != "image/png" || (image.width, image.height) != dimensions {
            return Err("invalid_favorite_image_dimensions".into());
        }
        let id = invocation::favorite_image_id(&request.request_id);
        let title = request
            .title
            .unwrap_or_else(|| default_title(&request.request_id));
        let library = self.inner.lock().paths.image_library.clone();
        let store = self.store();
        let key = receipt_key(&id);
        let fingerprint = fingerprint(&request.sha256, request.parent_id.as_deref(), &title);
        let existing = {
            let db = store.lock();
            (
                db.kv_get(&key)
                    .map_err(|_| "favorite_image_receipt_unavailable")?,
                db.get_favor(&id),
            )
        };
        let replayed = match existing {
            (Some(previous), Ok(_)) if previous == fingerprint => true,
            (None, Err(StoreError::NotFound(_))) => {
                if self
                    .resolve_optional_favor_parent(request.parent_id.as_deref())
                    .map_err(|_| "invalid_favorite_image_parent")?
                    != request.parent_id
                {
                    return Err("invalid_favorite_image_parent".into());
                }
                // Publish only verified bytes into the library. Never store the
                // caller's temporary path or synthesize a clipboard history row.
                let path = publish_bytes_once(&library, &format!("{id}.png"), &bytes)?;
                let mut clip = ClipRecord::new_text("", "eaclip-cli");
                clip.kind = ClipKind::ImageClipItem;
                clip.title = Some(title.clone());
                clip.body_text = None;
                clip.image_path = Some(path.to_str().ok_or("non_unicode_image_location")?.into());
                let mut favor = FavorRecord::from_clip(&clip, request.parent_id.clone());
                favor.id.clone_from(&id);
                favor.source_clip_id = None;
                store
                    .lock()
                    .insert_favorite_once(&favor, &key, &fingerprint)
                    .map_err(|_| "favorite_image_insert_failed")?;
                self.emit_favorites_changed(std::slice::from_ref(&id), &[]);
                false
            }
            (Some(_), Err(StoreError::NotFound(_))) => return Err("favorite_image_deleted".into()),
            (_, Ok(_)) => return Err("favorite_image_request_conflict".into()),
            (_, Err(_)) => return Err("favorite_image_lookup_failed".into()),
        };

        // A repeated request is only a success for the same content and
        // destination. Do not overwrite a renamed, moved or broken favorite.
        let path = self.hover_image_file(&id, true)?;
        if !invocation::same_root(path.parent().ok_or("missing_image_directory")?, &library)?
            || read_local_file_bounded(&path, MAX_FAVORITE_PNG as u64)? != bytes
        {
            return Err("favorite_image_readback_mismatch".into());
        }
        let saved = store
            .lock()
            .get_favor(&id)
            .map_err(|_| "favorite_image_readback_failed")?;
        if saved.kind != ClipKind::ImageClipItem
            || saved.is_folder
            || saved.parent_id != request.parent_id
            || saved.name != title
        {
            return Err("favorite_image_request_conflict".into());
        }
        if self.hover_image_file(&id, true)? != path {
            return Err("favorite_image_changed".into());
        }
        Ok(json!({
            "schemaVersion": 1, "scope": "favorite_png_verified",
            "requestId": request.request_id, "favoriteId": id, "parentId": request.parent_id,
            "sha256": request.sha256, "byteLength": bytes.len(), "width": image.width,
            "height": image.height, "replayed": replayed,
        }))
    }
}

#[cfg(all(windows, any(feature = "fusion", test)))]
fn favorite_capture_session(dir: &std::path::Path, id: &str) -> Result<std::path::PathBuf, String> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows::{core::PCWSTR, Win32::Storage::FileSystem::GetLongPathNameW};

    // TEMP can contain an 8.3 username. Expand the existing directory before
    // handing it to the worker so the PNG path matches the opened handle.
    // Unlike canonicalize, this keeps links visible to the resource checks.
    let wide: Vec<_> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut long = vec![0; 32768];
    // SAFETY: wide is NUL-terminated and the output slice is writable.
    let len = unsafe { GetLongPathNameW(PCWSTR(wide.as_ptr()), Some(&mut long)) } as usize;
    if len == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    if len >= long.len() {
        return Err("resource_path_too_long".into());
    }
    let base = std::path::PathBuf::from(std::ffi::OsString::from_wide(&long[..len]));
    Ok(base.join(format!("capture-{id}")))
}

#[cfg(all(windows, feature = "fusion"))]
impl HostState {
    /// Capture into a caller-owned PNG and save to the folder selected at launch.
    /// The screenshot worker never touches the clipboard or capture history.
    pub fn capture_favorite_png(&self, parent: &str, source: crate::fusion::CaptureSource) -> Result<bool, String> {
        use std::{fs, os::windows::process::CommandExt, process::Command, time::{SystemTime, UNIX_EPOCH}};
        use crate::i18n::tr;
        static CAPTURE: Mutex<()> = Mutex::new(());
        let _capture = CAPTURE.try_lock().ok_or_else(|| tr("已在截图收藏，请先完成", "Finish the current favorite capture first").to_string())?;
        if !self.capture_enabled() || crate::clipboard::is_headless() {
            return Err(tr("截图功能未启用", "Screen capture is unavailable").into());
        }
        self.require_writable_document_view()?;
        let parent = self.resolve_optional_favor_parent(Some(parent))?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        let dir = tempfile::Builder::new().prefix("eaclip-favorite-").tempdir().map_err(|e| e.to_string())?;
        let session = favorite_capture_session(dir.path(), &id)?;
        fs::create_dir(&session).map_err(|e| e.to_string())?;
        // Dismiss only the favorite button owner before capture.
        let guard = self.prepare_capture_from(source)?;
        let output = (|| -> Result<std::process::Output, String> {
            let deadline = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e| e.to_string())?
                .as_millis() + 30_000;
            Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
                .args([crate::fusion::WORKER_ARG, "--capture-result-json", "--request-id", &id, "--session-dir"])
                .arg(&session).args(["--deadline-ms", &deadline.to_string()])
                .creation_flags(0x0800_0000)
                .output().map_err(|e| e.to_string())
        })();
        self.finish_capture_visibility_preservation(guard);
        let output = output?;
        let report: Value = serde_json::from_slice(&output.stdout).map_err(|_| tr("未获得截图结果", "No capture result returned").to_string())?;
        if report["protocol"] != "raishot.capture-result-json" || report["version"] != 1
            || report["request_id"] != id {
            return Err(tr("截图回执不匹配", "Capture receipt mismatch").into());
        }
        if report["status"] == "cancelled" { return Ok(false); }
        if !output.status.success() {
            return Err(tr("截图未完成", "Capture did not complete").into());
        }
        let bytes = read_local_file_bounded(&session.join("image.png"), MAX_FAVORITE_PNG as u64)?;
        self.import_captured_favorite_png(&report, &id, parent, &bytes)?;
        self.show_host_toast(tr("已添加截图到收藏夹", "Screenshot added to favorites"), "success", None, Some(2300), None);
        Ok(true)
    }
}

#[cfg(any(test, all(windows, feature = "fusion")))]
impl HostState {
    fn import_captured_favorite_png(&self, report: &Value, id: &str, parent: Option<String>, bytes: &[u8]) -> Result<Value, String> {
        verify_capture_png(report, id, bytes)?;
        let title = format!("{} {}", crate::i18n::tr("截图", "Screenshot"), chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
        let payload = json!({
            "schema_version": 1, "expected_data_root": self.data_root(), "test_profile": self.keyboard_input_qa,
            "request_id": id, "sha256": sha256_hex(bytes), "png_base64": STANDARD.encode(bytes),
            "parent_id": parent, "title": title,
        });
        self.import_favorite_png(&payload)
    }
}

#[cfg(any(test, all(windows, feature = "fusion")))]
fn verify_capture_png(report: &Value, id: &str, bytes: &[u8]) -> Result<(), String> {
    let image = &report["image"];
    let (width, height) = invocation::favorite_png_dimensions(bytes)?;
    if report["protocol"] != "raishot.capture-result-json" || report["version"] != 1
        || report["request_id"] != id || report["status"] != "completed"
        || report["completion_scope"] != "png_file_only"
        || report["automatic_clipboard_written"] != false || report["automatic_history_added"] != false
        || image["file_name"] != "image.png" || image["format"] != "png"
        || image["byte_length"].as_str().and_then(|v| v.parse::<usize>().ok()) != Some(bytes.len())
        || image["sha256"] != sha256_hex(bytes)
        || image["width"].as_u64() != Some(u64::from(width))
        || image["height"].as_u64() != Some(u64::from(height))
    {
        return Err("favorite_capture_receipt_mismatch".into());
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;
    use crate::pipe_rpc::dispatch;
    use std::{fs, io::Cursor, path::Path};

    const REQUEST: &str = "0123456789abcdef0123456789abcdef";

    fn fixture() -> (HostState, tempfile::TempDir) {
        crate::clipboard::force_headless(true);
        let base = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .unwrap()
            .join(".tmp");
        fs::create_dir_all(&base).unwrap();
        let tmp = tempfile::Builder::new()
            .prefix("favorite-png-")
            .tempdir_in(base)
            .unwrap();
        let root = tmp.path().join("profile");
        fs::create_dir(&root).unwrap();
        let state = HostState::open_isolated_visual(AppPaths::from_data_root(root), 29065).unwrap();
        (state, tmp)
    }

    fn png(red: u8) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(3, 2, image::Rgba([red, 34, 56, 90]))
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[cfg(windows)]
    #[test]
    fn favorite_capture_reads_png_with_short_temp_path() {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        use windows::{core::PCWSTR, Win32::Storage::FileSystem::GetShortPathNameW};

        let dir = tempfile::Builder::new().prefix("eaclip-favorite-").tempdir().unwrap();
        let wide: Vec<_> = dir.path().as_os_str().encode_wide().chain(Some(0)).collect();
        let mut short = vec![0; 32768];
        // SAFETY: wide is NUL-terminated and the output slice is writable.
        let len = unsafe { GetShortPathNameW(PCWSTR(wide.as_ptr()), Some(&mut short)) } as usize;
        assert!(len > 0 && len < short.len());
        // Volumes with 8.3 names disabled return the original long path.
        let alias = std::path::PathBuf::from(std::ffi::OsString::from_wide(&short[..len]));
        let session = favorite_capture_session(&alias, REQUEST).unwrap();
        fs::create_dir(&session).unwrap();
        let bytes = png(8);
        let output = session.join("image.png");
        fs::write(&output, &bytes).unwrap();
        assert_eq!(read_local_file_bounded(&output, MAX_FAVORITE_PNG as u64).unwrap(), bytes);
    }

    #[test]
    fn favorite_capture_requires_verified_receipt_and_never_accepts_cancelled_output() {
        let bytes = png(8);
        let mut report = json!({
            "protocol":"raishot.capture-result-json", "version":1, "request_id":REQUEST,
            "status":"completed", "completion_scope":"png_file_only",
            "automatic_clipboard_written":false, "automatic_history_added":false,
            "image":{"file_name":"image.png", "format":"png", "width":3, "height":2,
                "byte_length":bytes.len().to_string(), "sha256":sha256_hex(&bytes)}
        });
        assert!(verify_capture_png(&report, REQUEST, &bytes).is_ok());
        assert!(verify_capture_png(&report, REQUEST, &png(9)).is_err());
        let (host, _temp) = fixture();
        let folder = host.favor_folder_create(&json!({"name":"Capture target"})).unwrap();
        let parent = folder["id"].as_str().unwrap().to_owned();
        let before = host.store().lock().list_clips().unwrap().len();
        let receipt = host.import_captured_favorite_png(&report, REQUEST, Some(parent.clone()), &bytes).unwrap();
        let id = receipt["favoriteId"].as_str().unwrap();
        assert_eq!(host.store().lock().get_favor(id).unwrap().parent_id.as_deref(), Some(parent.as_str()));
        assert_eq!(host.favor_image_bytes(id).unwrap().0, bytes);
        assert_eq!(host.store().lock().list_clips().unwrap().len(), before);
        let count = host.store().lock().list_favors().unwrap().len();
        report["status"] = json!("cancelled");
        assert!(host.import_captured_favorite_png(&report, REQUEST, Some(parent), &bytes).is_err());
        assert_eq!(host.store().lock().list_favors().unwrap().len(), count);
        assert!(verify_capture_png(&report, REQUEST, &bytes).is_err());
        report["status"] = json!("completed");
        report["automatic_clipboard_written"] = json!(true);
        assert!(verify_capture_png(&report, REQUEST, &bytes).is_err());
    }

    fn input(host: &HostState, bytes: &[u8]) -> Value {
        json!({"schema_version":1, "expected_data_root":host.data_root(), "test_profile":true,
            "request_id": REQUEST, "sha256":sha256_hex(bytes), "png_base64":STANDARD.encode(bytes),
            "parent_id":null, "title":"RaiShot 图片"})
    }

    fn send(host: &HostState, body: &Value) -> Result<Value, String> {
        dispatch(host, invocation::FAVORITE_IMAGE_METHOD, body)
    }

    fn query_for(request: &Value, bound: bool) -> Value {
        let mut query = request.clone();
        let fields = query.as_object_mut().unwrap();
        fields.remove("png_base64");
        if !bound {
            fields.remove("sha256");
            fields.remove("title");
            fields.remove("parent_id");
        }
        query
    }

    fn query(host: &HostState, body: &Value) -> Value {
        dispatch(host, invocation::FAVORITE_IMAGE_STATUS_METHOD, body).unwrap()
    }

    #[test]
    fn favorite_image_status_reopens_and_checks_bytes_without_exposing_or_writing_content() {
        let (host, temp) = fixture();
        let request = input(&host, &png(8));
        let by_id = query_for(&request, false);
        let bound = query_for(&request, true);
        let missing = query(&host, &by_id);
        assert_eq!(
            missing,
            json!({"schemaVersion":1, "scope":"favorite_png_status",
            "requestId":REQUEST, "status":"not_found"})
        );
        let saved = send(&host, &request).unwrap();
        drop(host);
        let host = HostState::open_isolated_visual(
            AppPaths::from_data_root(temp.path().join("profile")),
            29065,
        )
        .unwrap();
        let store = host.store();
        let before = store.lock().change_stamp().unwrap();
        host.drain_push_events();
        let minimal = query(&host, &by_id);
        assert_eq!(
            minimal,
            json!({"schemaVersion":1, "scope":"favorite_png_status",
            "requestId":REQUEST, "status":"verified", "favoriteId":saved["favoriteId"]})
        );
        let checked = query(&host, &bound);
        assert_eq!(checked["status"], "verified");
        for field in [
            "requestId",
            "favoriteId",
            "sha256",
            "parentId",
            "width",
            "height",
            "byteLength",
        ] {
            assert_eq!(checked[field], saved[field], "{field}");
        }
        assert_eq!(checked.as_object().unwrap().len(), 10);
        assert_eq!(store.lock().change_stamp().unwrap(), before);
        assert!(host.drain_push_events().is_empty());
    }

    #[test]
    fn favorite_image_status_requires_bound_profile_and_never_accepts_a_payload_or_source_path() {
        let (host, temp) = fixture();
        let request = input(&host, &png(45));
        let check = |body: &Value| dispatch(&host, invocation::FAVORITE_IMAGE_STATUS_METHOD, body);
        assert!(check(&request).is_err());
        let by_id = query_for(&request, false);
        for (name, value) in [
            ("request_id", json!("../invalid")),
            ("schema_version", json!(2)),
            ("expected_data_root", json!(temp.path())),
            ("test_profile", json!(false)),
            ("path", json!("image.png")),
            ("title", json!("without digest")),
            ("parent_id", json!("without digest")),
            ("sha256", json!("not a digest")),
        ] {
            let mut invalid = by_id.clone();
            invalid[name] = value;
            assert!(check(&invalid).is_err(), "{name}");
        }
        assert_eq!(query(&host, &by_id)["status"], "not_found");
    }

    #[test]
    fn favorite_image_status_never_recovers_an_uncommitted_or_changed_favorite() {
        let (host, _temp) = fixture();
        let mut request = input(&host, &png(39));
        request["title"] = Value::Null;
        let by_id = query_for(&request, false);
        let bound = query_for(&request, true);
        let saved = send(&host, &request).unwrap();
        let id = saved["favoriteId"].as_str().unwrap();
        assert_eq!(query(&host, &bound)["status"], "verified");
        for (name, value) in [
            ("title", json!("other")),
            ("parent_id", json!("other")),
            ("sha256", json!("a".repeat(64))),
        ] {
            let mut changed = bound.clone();
            changed[name] = value;
            let answer = query(&host, &changed);
            assert_eq!(answer["status"], "changed", "{name}");
            assert_eq!(answer.as_object().unwrap().len(), 4);
        }
        let store = host.store();
        let original = store.lock().get_favor(id).unwrap();
        let mut changed = original.clone();
        changed.name = "new title".to_owned();
        store.lock().save_favor(&changed).unwrap();
        assert_eq!(query(&host, &by_id)["status"], "changed");
        changed.name = original.name.clone();
        let folder = host
            .favor_folder_create(&json!({"name":"移至其他文件夹"}))
            .unwrap();
        changed.parent_id = Some(folder["id"].as_str().unwrap().to_owned());
        store.lock().save_favor(&changed).unwrap();
        assert_eq!(query(&host, &by_id)["status"], "changed");
        changed.parent_id = original.parent_id.clone();
        changed.image_path = Some("elsewhere.png".into());
        store.lock().save_favor(&changed).unwrap();
        assert_ne!(query(&host, &by_id)["status"], "verified");
        store.lock().save_favor(&original).unwrap();
        let path = host.hover_image_file(id, true).unwrap();
        // A copied record with identical pixels but no matching local import
        // receipt cannot establish that this host accepted the request.
        let key = receipt_key(id);
        let original_receipt = store.lock().kv_get(&key).unwrap().unwrap();
        let legacy = sha256_hex(
            json!([request["sha256"], null, format!("PNG · {}", &REQUEST[..8])])
                .to_string()
                .as_bytes(),
        );
        assert_eq!(original_receipt, legacy);
        store.lock().kv_set(&key, &"0".repeat(64)).unwrap();
        assert_eq!(query(&host, &by_id)["status"], "changed");
        store.lock().kv_set(&key, &legacy).unwrap();
        assert_eq!(query(&host, &bound)["status"], "verified");
        fs::write(&path, png(40)).unwrap();
        assert_eq!(query(&host, &by_id)["status"], "changed");
        assert_eq!(fs::read(&path).unwrap(), png(40));
        fs::remove_file(&path).unwrap();
        assert_eq!(query(&host, &bound)["status"], "unverified");
        assert!(!path.exists());
        host.favor_delete(&json!({"id":id})).unwrap();
        assert_eq!(query(&host, &by_id)["status"], "deleted");
        assert!(matches!(
            store.lock().get_favor(id),
            Err(StoreError::NotFound(_))
        ));
    }

    #[test]
    fn favorite_image_persists_pixels_without_a_history_row_and_replays_after_reopen() {
        let (host, temp) = fixture();
        let bytes = png(9);
        let req = input(&host, &bytes);
        let before = host.store().lock().list_clips().unwrap().len();
        let receipt = send(&host, &req).unwrap();
        assert_eq!(receipt["replayed"], false);
        assert_eq!(receipt["width"], 3);
        assert_eq!(receipt["height"], 2);
        assert_eq!(receipt["parentId"], Value::Null);
        let id = receipt["favoriteId"].as_str().unwrap();
        let saved = host.store().lock().get_favor(id).unwrap();
        assert_eq!(saved.kind, ClipKind::ImageClipItem);
        assert!(saved.source_clip_id.is_none() && saved.file_paths.is_empty());
        assert_eq!(host.store().lock().list_clips().unwrap().len(), before);
        assert_eq!(host.favor_image_bytes(id).unwrap().0, bytes);
        drop(host);
        let reopened = HostState::open_isolated_visual(
            AppPaths::from_data_root(temp.path().join("profile")),
            29065,
        )
        .unwrap();
        let again = send(&reopened, &req).unwrap();
        assert_eq!(again["replayed"], true);
        assert_eq!(again["favoriteId"], id);
        assert!(send(&reopened, &input(&reopened, &png(1))).is_err());
        assert_eq!(reopened.favor_image_bytes(id).unwrap().0, bytes);
        assert_eq!(
            reopened
                .store()
                .lock()
                .list_favors()
                .unwrap()
                .iter()
                .filter(|r| r.id == id)
                .count(),
            1
        );
    }

    #[test]
    fn favorite_image_checks_parent_and_never_replaces_modified_images() {
        let (host, _temp) = fixture();
        let folder = host.favor_folder_create(&json!({"name":"截图"})).unwrap();
        let mut req = input(&host, &png(12));
        req["parent_id"] = folder["id"].clone();
        let receipt = send(&host, &req).unwrap();
        let id = receipt["favoriteId"].as_str().unwrap();
        let parent = folder["id"].as_str().unwrap();
        assert_eq!(receipt["parentId"], parent);
        let children = host.store().lock().get_favor(parent).unwrap().children;
        assert_eq!(children, [id]);
        let mut other = req.clone();
        other["parent_id"] = Value::Null;
        assert!(send(&host, &other).is_err());
        let mut renamed = req.clone();
        renamed["title"] = json!("改名");
        assert!(send(&host, &renamed).is_err());
        let path = host.hover_image_file(id, true).unwrap();
        fs::write(&path, png(99)).unwrap();
        assert!(send(&host, &req).is_err());
        assert_eq!(fs::read(path).unwrap(), png(99));
    }

    #[test]
    fn favorite_image_receipt_rolls_back_if_parent_disappears() {
        let (host, _temp) = fixture();
        let key = "favorite-image.v1.rollback";
        let clip = ClipRecord::new_text("", "eaclip-cli");
        let favor = FavorRecord::from_clip(&clip, Some("unavailable".into()));
        let store = host.store();
        let db = store.lock();
        assert!(db.insert_favorite_once(&favor, key, "test").is_err());
        assert!(db.kv_get(key).unwrap().is_none());
        assert!(matches!(
            db.get_favor(&favor.id),
            Err(StoreError::NotFound(_))
        ));
    }

    #[test]
    fn favorite_image_deleted_by_user_stays_deleted_after_cleanup() {
        let (host, _temp) = fixture();
        let req = input(&host, &png(13));
        let receipt = send(&host, &req).unwrap();
        let id = receipt["favoriteId"].as_str().unwrap();
        let path = host.hover_image_file(id, true).unwrap();
        host.favor_delete(&json!({"id":id})).unwrap();
        if path.exists() {
            fs::remove_file(&path).unwrap();
        }
        for replay in [&req, &input(&host, &png(14))] {
            assert_eq!(send(&host, replay).unwrap_err(), "favorite_image_deleted");
        }
        assert!(!path.exists());
        assert!(matches!(
            host.store().lock().get_favor(id),
            Err(StoreError::NotFound(_))
        ));
    }

    #[test]
    fn favorite_image_uncommitted_resource_is_never_replaced_or_duplicated() {
        let (host, _temp) = fixture();
        let id = invocation::favorite_image_id(REQUEST);
        let library = host.inner.lock().paths.image_library.clone();
        let path = publish_bytes_once(&library, &format!("{id}.png"), &png(42)).unwrap();
        assert_eq!(
            query(&host, &query_for(&input(&host, &png(42)), true))["status"],
            "not_found"
        );
        let before = fs::read_dir(&library).unwrap().count();
        for red in [42, 31] {
            assert!(send(&host, &input(&host, &png(red))).is_err());
        }
        assert_eq!(fs::read_dir(library).unwrap().count(), before);
        assert_eq!(fs::read(path).unwrap(), png(42));
        assert!(matches!(
            host.store().lock().get_favor(&id),
            Err(StoreError::NotFound(_))
        ));
    }

    #[test]
    fn favorite_image_rejects_wrong_identity_or_invalid_bytes_before_publication() {
        let (host, temp) = fixture();
        let mut bytes = png(11);
        let req = input(&host, &bytes);
        let count = || host.store().lock().list_favors().unwrap().len();
        let files = || {
            fs::read_dir(host.data_root().join("Image"))
                .unwrap()
                .count()
        };
        let before = (count(), files());
        for (key, val) in [
            ("expected_data_root", json!(temp.path())),
            ("test_profile", json!(false)),
            ("request_id", json!("bad")),
            ("schema_version", json!(2)),
            ("sha256", json!("0".repeat(64))),
            ("parent_id", json!("missing")),
            ("parent_id", json!(" ")),
            ("title", json!("a\nb")),
            ("png_base64", json!("!")),
            ("path", json!("image.png")),
        ] {
            let mut bad = req.clone();
            bad[key] = val;
            assert!(send(&host, &bad).is_err(), "{key}");
        }
        bytes[30] ^= 1; // Bad IHDR CRC but correct file digest.
        assert!(send(&host, &input(&host, &bytes)).is_err());
        assert!(send(&host, &input(&host, b"not a PNG")).is_err());
        let mut animated = png(12);
        animated.splice(33..33, *b"\0\0\0\0acTL\0\0\0\0");
        assert!(send(&host, &input(&host, &animated)).is_err());
        let mut trailing = png(9);
        trailing.extend_from_slice(b"\0\0\0\0IEND\xaeB\x60\x82");
        assert!(send(&host, &input(&host, &trailing)).is_err());
        assert_eq!((count(), files()), before);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires EACLIP_TEST_CLI and CLIPHOST_TAURI_VERB_PIPE=1, run in a dedicated process"]
    fn favorite_image_real_cli_roundtrip() {
        let (host, temp) = fixture();
        let cli = std::path::PathBuf::from(std::env::var_os("EACLIP_TEST_CLI").unwrap());
        assert!(cli.is_absolute() && cli.is_file());
        let image = match std::env::var_os("EACLIP_TEST_PNG") {
            Some(p) => read_local_file_bounded(Path::new(&p), MAX_FAVORITE_PNG as u64).unwrap(),
            None => png(23),
        };
        let source = temp.path().join("临时截图 测试.png");
        let digest = sha256_hex(&image);
        let history = host.store().lock().list_clips().unwrap().len();
        host.start_script_test_rpc().unwrap();
        let invoke = |request: &str, hash: &str, extra: &[&str]| {
            let out = std::process::Command::new(&cli)
                .arg("favorite-image")
                .arg(&source)
                .args([
                    "--request-id",
                    request,
                    "--sha256",
                    hash,
                    "--title",
                    "RaiShot 图片",
                    "--host",
                ])
                .arg(std::env::current_exe().unwrap())
                .arg("--test-data-root")
                .arg(host.data_root())
                .args(["--json", "--no-start"])
                .args(extra)
                .output()
                .unwrap();
            let result: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(out.status.success(), result["ok"] == true);
            if result["error"]["code"] == "host_changed" {
                assert_eq!(out.status.code(), Some(6));
            }
            result
        };
        // 用真实测试管道和同一个数据根，只改变预检的进程号。文件还不存在时
        // 也应先发现实例变化，随后再用有效 PNG 验证没有任何持久化副作用。
        let pid = std::process::id();
        let stale = if pid == 1 { "2" } else { "1" };
        let check = |extra: &[&str], expected_exit: i32| {
            let out = std::process::Command::new(&cli)
                .args(["favorite-image-status", "--request-id", REQUEST, "--host"])
                .arg(std::env::current_exe().unwrap())
                .arg("--test-data-root")
                .arg(host.data_root())
                .arg("--json")
                .args(extra)
                .output()
                .unwrap();
            let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(out.status.code(), Some(expected_exit), "{reply}");
            assert_eq!(reply["submitted"], false, "{reply}");
            if expected_exit == 0 {
                assert_eq!(reply["state"], "checked");
                assert_eq!(reply["result"]["processId"], pid);
                assert_eq!(reply["result"]["favoriteImageStatusVersion"], 1);
                assert_eq!(reply["result"]["scope"], "favorite_png_status");
            }
            reply
        };
        let library = host.data_root().join("Image");
        let counts = || {
            let store = host.store();
            let store = store.lock();
            (
                store.list_favors().unwrap().len(),
                store.list_clips().unwrap().len(),
                fs::read_dir(&library).unwrap().count(),
            )
        };
        let before = counts();
        assert_eq!(check(&[], 0)["result"]["status"], "not_found");
        assert_eq!(
            check(&["--expected-host-pid", stale], 6)["error"]["code"],
            "host_changed"
        );
        assert_eq!(counts(), before);
        for exists in [false, true] {
            if exists {
                fs::write(&source, &image).unwrap();
            }
            let result = invoke(REQUEST, &digest, &["--expected-host-pid", stale]);
            assert_eq!(result["state"], "failed", "{result}");
            assert_eq!(result["submitted"], false, "{result}");
            assert_eq!(result["error"]["code"], "host_changed", "{result}");
            assert_eq!(counts(), before);
        }
        assert_eq!(fs::read(&source).unwrap(), image);
        let rejected = invoke(REQUEST, &"0".repeat(64), &[]);
        assert_eq!(rejected["submitted"], false, "{rejected}");
        let missing = invoke(REQUEST, &digest, &["--parent-id", "missing"]);
        assert_eq!(missing["submitted"], true, "{missing}");
        assert_eq!(missing["state"], "failed", "{missing}");
        assert_eq!(
            missing["error"]["code"],
            invocation::FAVORITE_IMAGE_REJECTED
        );
        let first = invoke(REQUEST, &digest, &["--expected-host-pid", &pid.to_string()]);
        assert_eq!(first["state"], "confirmed", "{first}");
        assert_eq!(first["result"]["processId"], pid);
        assert_eq!(first["result"]["replayed"], false);
        let second = invoke(REQUEST, &digest, &[]);
        assert_eq!(second["result"]["replayed"], true, "{second}");
        assert_eq!(
            first["result"]["favoriteId"],
            second["result"]["favoriteId"]
        );
        fs::remove_file(&source).unwrap();
        let id = first["result"]["favoriteId"].as_str().unwrap();
        assert_eq!(host.favor_image_bytes(id).unwrap().0, image);
        // 独立命令不需要原图。用请求号检查时不能泄漏图库路径、标题、摘要或父目录。
        let count_after_save = counts();
        let status = check(&[], 0);
        assert_eq!(status["result"]["status"], "verified");
        assert_eq!(status["result"]["favoriteId"], id);
        for field in [
            "sha256",
            "title",
            "parentId",
            "imagePath",
            "byteLength",
            "replayed",
        ] {
            assert!(status["result"].get(field).is_none());
        }
        let bound = check(&["--sha256", &digest, "--title", "RaiShot 图片"], 0);
        assert_eq!(bound["result"]["status"], "verified");
        assert_eq!(bound["result"]["sha256"], digest);
        assert_eq!(bound["result"]["byteLength"], image.len());
        assert_eq!(
            check(&["--sha256", &digest], 0)["result"]["status"],
            "changed"
        );
        assert_eq!(counts(), count_after_save);
        assert!(!source.exists());
        // A noisy, noncompressible image crosses the ordinary 1 MiB client
        // frame boundary. Use a different request so the host must persist it.
        let mut seed = 17u32;
        let pixels = image::RgbaImage::from_fn(640, 480, |_, _| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            image::Rgba(seed.to_le_bytes())
        });
        let mut buffer = Cursor::new(Vec::new());
        pixels
            .write_to(&mut buffer, image::ImageFormat::Png)
            .unwrap();
        let large = buffer.into_inner();
        assert!(large.len() > 1024 * 1024);
        fs::write(&source, &large).unwrap();
        let large_result = invoke("fedcba9876543210fedcba9876543210", &sha256_hex(&large), &[]);
        assert_eq!(large_result["state"], "confirmed", "{large_result}");
        assert_eq!(large_result["result"]["byteLength"], large.len());
        fs::remove_file(&source).unwrap();
        let other = large_result["result"]["favoriteId"].as_str().unwrap();
        assert_ne!(other, id);
        assert_eq!(host.favor_image_bytes(other).unwrap().0, large);
        println!("large PNG verified {} bytes", large.len());
        assert_eq!(host.store().lock().list_clips().unwrap().len(), history);
        host.stop_verb_rpc();
        println!(
            "verified {id}: {} bytes, sha256={digest}, replay=true, source_removed=true",
            image.len()
        );
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires EACLIP_TEST_CLI, EACLIP_TEST_ADAPTER and a dedicated script-test process"]
    fn favorite_image_node_adapter_roundtrip() {
        let (host, _temp) = fixture();
        let adapter = std::path::PathBuf::from(std::env::var_os("EACLIP_TEST_ADAPTER").unwrap());
        assert!(adapter.is_absolute() && adapter.is_file());
        let history = host.store().lock().list_clips().unwrap().len();
        let before = host.store().lock().list_favors().unwrap().len();
        host.start_script_test_rpc().unwrap();
        let out = std::process::Command::new("node")
            .arg(adapter)
            .env("EACLIP_TEST_HOST", std::env::current_exe().unwrap())
            .env("EACLIP_TEST_ROOT", host.data_root())
            .output()
            .unwrap();
        host.stop_verb_rpc();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let receipt: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(receipt["ok"], true);
        assert_eq!(receipt["staleHost"], "host_changed");
        assert_eq!(receipt["replayed"], json!([false, true]));
        assert_eq!(receipt["sourceRemoved"], true);
        let id = receipt["favoriteId"].as_str().unwrap();
        let bytes = host.favor_image_bytes(id).unwrap().0;
        assert_eq!(receipt["sha256"], sha256_hex(&bytes));
        assert_eq!(receipt["byteLength"], bytes.len());
        assert_eq!(host.store().lock().list_clips().unwrap().len(), history);
        assert_eq!(host.store().lock().list_favors().unwrap().len(), before + 1);
        println!("adapter verified {receipt}");
    }
}
