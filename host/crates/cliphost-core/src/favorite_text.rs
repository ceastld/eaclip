//! Explicit text imports use a durable receipt. A status query never returns the body.
use crate::{
    host::HostState,
    invocation::{self, FavoriteTextRequest, FavoriteTextStatusRequest},
    model::{sha256_hex, ClipKind, ClipRecord, FavorRecord},
    store::{AppStore, StoreError},
};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;

static IMPORT: Mutex<()> = Mutex::new(());
const INVALID: &str = "invalid_favorite_text_request";
const MISMATCH: &str = "favorite_text_profile_mismatch";

fn fingerprint(text: &str, parent: Option<&str>) -> String {
    sha256_hex(
        json!([sha256_hex(text.as_bytes()), parent])
            .to_string()
            .as_bytes(),
    )
}

enum State {
    Absent,
    Deleted,
    Changed,
    Verified(String),
}

fn inspect(db: &AppStore, id: &str, key: &str) -> Result<State, String> {
    let receipt = db.kv_get(key).map_err(|_| "favorite_text_lookup_failed")?;
    Ok(match db.get_favor(id) {
        Err(StoreError::NotFound(_)) if receipt.is_none() => State::Absent,
        Err(StoreError::NotFound(_)) => State::Deleted,
        Err(_) => return Err("favorite_text_lookup_failed".into()),
        Ok(row) if !row.is_folder && row.kind == ClipKind::TextClipItem => {
            let Some(text) = row.body_text.as_deref() else {
                return Ok(State::Changed);
            };
            let actual = fingerprint(text, row.parent_id.as_deref());
            if receipt.as_ref() == Some(&actual) {
                State::Verified(actual)
            } else {
                State::Changed
            }
        }
        Ok(_) => State::Changed,
    })
}

impl HostState {
    fn check_text_profile(&self, root: &Path, test: bool) -> Result<(), String> {
        if test != self.keyboard_input_qa
            || (test && self.inner.lock().config.clip_monitor_on)
            || !invocation::same_root(root, &self.data_root()).map_err(|_| MISMATCH)?
        {
            return Err(MISMATCH.into());
        }
        Ok(())
    }

    pub(crate) fn import_favorite_text(&self, payload: &Value) -> Result<Value, String> {
        let request = FavoriteTextRequest::deserialize(payload).map_err(|_| INVALID)?;
        request.validate().map_err(|_| INVALID)?;
        self.check_text_profile(&request.expected_data_root, request.test_profile)?;
        let _import = IMPORT.lock();
        self.require_writable_document_view()
            .map_err(|_| "favorite_text_read_only")?;
        let id = invocation::favorite_text_id(&request.request_id);
        let key = format!("favorite-text.v1.{id}");
        let expected = fingerprint(&request.text, request.parent_id.as_deref());
        let store = self.store();
        let existing = inspect(&store.lock(), &id, &key)?;
        let replayed = match existing {
            State::Absent => {
                if self
                    .resolve_optional_favor_parent(request.parent_id.as_deref())
                    .map_err(|_| "invalid_favorite_text_parent")?
                    != request.parent_id
                {
                    return Err("invalid_favorite_text_parent".into());
                }
                let clip = ClipRecord::new_text(request.text, "eaclip-cli");
                let mut row = FavorRecord::from_clip(&clip, request.parent_id);
                row.source_clip_id = None;
                row.id.clone_from(&id);
                store
                    .lock()
                    .insert_favorite_once(&row, &key, &expected)
                    .map_err(|_| "favorite_text_insert_failed")?;
                self.emit_favorites_changed(std::slice::from_ref(&id), &[]);
                if !matches!(inspect(&store.lock(), &id, &key)?, State::Verified(actual) if actual == expected)
                {
                    return Err("favorite_text_readback_failed".into());
                }
                false
            }
            State::Verified(actual) if actual == expected => true,
            State::Deleted => return Err("favorite_text_deleted".into()),
            _ => return Err("favorite_text_request_conflict".into()),
        };
        Ok(
            json!({"schemaVersion":1,"scope":"favorite_text","requestId":request.request_id,
            "favoriteId":id,"replayed":replayed,"status":"verified"}),
        )
    }

    pub(crate) fn favorite_text_status(&self, payload: &Value) -> Result<Value, String> {
        let request = FavoriteTextStatusRequest::deserialize(payload).map_err(|_| INVALID)?;
        request.validate().map_err(|_| INVALID)?;
        self.check_text_profile(&request.expected_data_root, request.test_profile)?;
        let id = invocation::favorite_text_id(&request.request_id);
        let mut reply = json!({"schemaVersion":1,"scope":"favorite_text_status","requestId":request.request_id});
        let _import = IMPORT.lock();
        let state = inspect(&self.store().lock(), &id, &format!("favorite-text.v1.{id}"))?;
        reply["status"] = match state {
            State::Absent => json!("not_found"),
            State::Deleted => json!("deleted"),
            State::Changed => json!("changed"),
            State::Verified(_) => {
                reply["favoriteId"] = json!(id);
                json!("verified")
            }
        };
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;

    const REQUEST: &str = "0123456789abcdef0123456789abcdef";
    const TEXT: &str = "  测试 🦀\r\nSecond line \n";

    fn fixture() -> (HostState, tempfile::TempDir) {
        crate::clipboard::force_headless(true);
        let base = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .unwrap()
            .join(".tmp");
        std::fs::create_dir_all(&base).unwrap();
        let tmp = tempfile::tempdir_in(base).unwrap();
        let root = tmp.path().join("profile");
        std::fs::create_dir(&root).unwrap();
        let host = HostState::open_isolated_visual(AppPaths::from_data_root(root), 29065).unwrap();
        (host, tmp)
    }

    #[test]
    fn text_receipt_is_private_idempotent_and_survives_deletion() {
        let (host, _dir) = fixture();
        let query = json!({"schema_version":1,"expected_data_root":host.data_root(),
            "test_profile":true,"request_id":REQUEST});
        let mut data = query.clone();
        data["text"] = json!(TEXT);
        data["sha256"] = json!(sha256_hex(TEXT.as_bytes()));
        let mut wrong = data.clone();
        wrong["test_profile"] = json!(false);
        assert_eq!(host.import_favorite_text(&wrong).unwrap_err(), MISMATCH);
        wrong["test_profile"] = json!(true);
        wrong["text"] = json!("changed");
        assert_eq!(host.import_favorite_text(&wrong).unwrap_err(), INVALID);
        assert!(host.favorite_text_status(&data).is_err());
        assert_eq!(
            host.favorite_text_status(&query).unwrap()["status"],
            "not_found"
        );
        let history = host.store().lock().list_clips().unwrap().len();
        assert_eq!(host.import_favorite_text(&data).unwrap()["replayed"], false);
        assert_eq!(host.import_favorite_text(&data).unwrap()["replayed"], true);
        assert_eq!(host.store().lock().list_clips().unwrap().len(), history);
        let id = invocation::favorite_text_id(REQUEST);
        let row = host.store().lock().get_favor(&id).unwrap();
        assert_eq!(row.body_text.as_deref(), Some(TEXT));
        let status = host.favorite_text_status(&query).unwrap();
        assert_eq!(status["status"], "verified");
        assert!(!status.to_string().contains("Second line"));
        wrong["sha256"] = json!(sha256_hex(b"changed"));
        assert_eq!(
            host.import_favorite_text(&wrong).unwrap_err(),
            "favorite_text_request_conflict"
        );
        host.favor_delete(&json!({"id":id})).unwrap();
        assert_eq!(
            host.favorite_text_status(&query).unwrap()["status"],
            "deleted"
        );
        assert_eq!(
            host.import_favorite_text(&data).unwrap_err(),
            "favorite_text_deleted"
        );
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires EACLIP_TEST_CLI and CLIPHOST_TAURI_VERB_PIPE=1"]
    fn favorite_text_real_cli_roundtrip() {
        use std::{
            io::Write,
            process::{Command, Stdio},
        };
        let (host, _dir) = fixture();
        host.start_script_test_rpc().unwrap();
        let invoke = |status: bool| {
            let mut cmd = Command::new(std::env::var_os("EACLIP_TEST_CLI").unwrap());
            if status {
                cmd.arg("favorite-text-status");
            } else {
                cmd.args(["favorite-text", "--stdin-json"])
                    .stdin(Stdio::piped());
            }
            let mut child = cmd
                .args(["--json", "--request-id", REQUEST, "--expected-host-pid"])
                .arg(std::process::id().to_string())
                .arg("--host")
                .arg(std::env::current_exe().unwrap())
                .arg("--test-data-root")
                .arg(host.data_root())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            if let Some(mut input) = child.stdin.take() {
                write!(
                    input,
                    "{}",
                    json!({"text":TEXT,"sha256":sha256_hex(TEXT.as_bytes())})
                )
                .unwrap();
            }
            let out = child.wait_with_output().unwrap();
            let result: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert!(out.status.success(), "{result}");
            assert!(!result.to_string().contains("Second line"));
            result
        };
        assert_eq!(invoke(true)["result"]["status"], "not_found");
        assert_eq!(invoke(false)["result"]["replayed"], false);
        assert_eq!(invoke(false)["result"]["replayed"], true);
        assert_eq!(invoke(true)["result"]["status"], "verified");
    }
}
