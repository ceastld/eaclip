//! Read a committed import without re-submitting the image or following a
//! mutable favorite's path into another directory.
use super::{default_title, fingerprint, receipt_key, HostState, IMPORT};
use crate::{
    invocation::{self, FavoriteImageStatusRequest, MAX_FAVORITE_PNG},
    model::{sha256_hex, ClipKind},
    storage_core::resources,
    store::{AppStore, StoreError},
};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{path::Path, time::Duration};

#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum NotVerified {
    NotFound,
    Deleted,
    Changed,
    Unverified,
}

#[derive(PartialEq)]
struct Stored {
    fingerprint: String,
    title: String,
    parent_id: Option<String>,
}

struct Verified {
    digest: String,
    bytes: usize,
    width: u32,
    height: u32,
}

impl HostState {
    pub(crate) fn favorite_png_status(&self, payload: &Value) -> Result<Value, String> {
        let request = FavoriteImageStatusRequest::deserialize(payload)
            .map_err(|_| "invalid_favorite_image_status_request")?;
        request.validate()?;
        if request.test_profile != self.keyboard_input_qa
            || (request.test_profile && self.inner.lock().config.clip_monitor_on)
        {
            return Err("favorite_image_profile_mismatch".into());
        }
        let root = self.data_root();
        #[cfg(windows)]
        let _roots = (
            resources::hold_local_directory(&root)?,
            resources::hold_local_directory(&request.expected_data_root)?,
        );
        if !invocation::same_root(&request.expected_data_root, &root)? {
            return Err("favorite_image_profile_mismatch".into());
        }

        let id = invocation::favorite_image_id(&request.request_id);
        let mut result = json!({
            "schemaVersion": 1, "scope": "favorite_png_status", "requestId": request.request_id,
        });
        match self.verify_favorite_png(&request, &id) {
            Err(reason) => result["status"] = json!(reason),
            Ok(verified) => {
                result["status"] = json!("verified");
                result["favoriteId"] = json!(id);
                // An ID-only check never exposes the file, title, folder or digest.
                if request.sha256.is_some() {
                    result["sha256"] = json!(verified.digest);
                    result["parentId"] = json!(request.parent_id);
                    result["byteLength"] = json!(verified.bytes);
                    result["width"] = json!(verified.width);
                    result["height"] = json!(verified.height);
                }
            }
        }
        Ok(result)
    }

    fn verify_favorite_png(
        &self,
        request: &FavoriteImageStatusRequest,
        id: &str,
    ) -> Result<Verified, NotVerified> {
        use NotVerified::{Changed, Unverified};
        // A timed-out importer can still finish. Don't claim absence while
        // publication is in progress, or hold the UI lock while waiting.
        let _import = IMPORT
            .try_lock_for(Duration::from_millis(500))
            .ok_or(Unverified)?;
        let (library, store) = {
            let inner = self.inner.lock();
            (inner.paths.image_library.clone(), inner.store.clone())
        };
        let key = receipt_key(id);
        #[cfg(windows)]
        let (library, _held) = resources::hold_local_directory(&library).map_err(|_| Unverified)?;
        let path = library.join(format!("{id}.png"));
        let saved = snapshot(&store, &key, id, &path)?;
        if let Some(digest) = request.sha256.as_deref() {
            let title = request
                .title
                .clone()
                .unwrap_or_else(|| default_title(&request.request_id));
            if saved.fingerprint != fingerprint(digest, request.parent_id.as_deref(), &title) {
                return Err(Changed);
            }
        }

        // Import already decoded and validated the PNG before committing the
        // fingerprint. Re-read only the exact local file, with a bounded handle
        // that excludes writes/deletion on Windows until the second DB check.
        let (_file, bytes) =
            resources::read_pinned_local_file_bounded(&path, MAX_FAVORITE_PNG as u64)
                .map_err(|_| Unverified)?;
        let digest = sha256_hex(&bytes);
        if saved.fingerprint != fingerprint(&digest, saved.parent_id.as_deref(), &saved.title) {
            return Err(Changed);
        }
        let (width, height) =
            invocation::favorite_png_dimensions(&bytes).map_err(|_| Unverified)?;
        if saved != snapshot(&store, &key, id, &path)? {
            return Err(Changed);
        }
        Ok(Verified {
            digest,
            bytes: bytes.len(),
            width,
            height,
        })
    }
}

fn snapshot(
    store: &Mutex<AppStore>,
    key: &str,
    id: &str,
    path: &Path,
) -> Result<Stored, NotVerified> {
    use NotVerified::*;
    let db = store
        .try_lock_for(Duration::from_millis(250))
        .ok_or(Unverified)?;
    let receipt = db.kv_get(key).map_err(|_| Unverified)?;
    let record = db.get_favor(id);
    // An incomplete document projection is not evidence of user deletion.
    if db.document_recovery_status().map_err(|_| Unverified)?["readOnly"] == true {
        return Err(Unverified);
    }
    let (fingerprint, item) = match (receipt, record) {
        (None, Err(StoreError::NotFound(_))) => return Err(NotFound),
        (Some(_), Err(StoreError::NotFound(_))) => return Err(Deleted),
        (Some(receipt), Ok(item)) => (receipt, item),
        _ => return Err(Unverified),
    };
    if item.id != id
        || item.kind != ClipKind::ImageClipItem
        || item.is_folder
        || item.image_path.as_deref().map(Path::new) != Some(path)
    {
        return Err(Changed);
    }
    Ok(Stored {
        fingerprint,
        title: item.name,
        parent_id: item.parent_id,
    })
}
