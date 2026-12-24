//! Received attachments remain private until commit. TempPath cleans them on
//! cancellation, failed writes/commit, duplicate uploads and receiver shutdown.
use super::{safe_identifier, LanReceiver};
use crate::storage_core::resources::inspect_path;
use std::{
    collections::HashSet,
    fs,
    io::{self, Write},
    path::Path,
    time::{Duration, Instant},
};

const IDLE: Duration = Duration::from_secs(24 * 60 * 60);
const SWEEP: Duration = Duration::from_secs(60 * 60);

pub(super) fn write_part(root: &Path, body: &[u8]) -> io::Result<tempfile::TempPath> {
    if !directory(root) {
        return Err(io::Error::other("LAN staging directory unavailable"));
    }
    let mut file = tempfile::Builder::new()
        .prefix("receive-")
        .rand_bytes(24)
        .suffix(".part")
        .tempfile_in(root)?;
    file.write_all(body)?;
    Ok(file.into_temp_path())
}

fn directory(path: &Path) -> bool {
    matches!(inspect_path(path), Ok(Some(m)) if m.is_dir())
}

fn expired(path: &Path) -> bool {
    matches!(inspect_path(path), Ok(Some(m)) if m.is_file()
        && m.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age >= IDLE))
}

fn identifier(entry: &fs::DirEntry) -> bool {
    entry
        .file_name()
        .to_str()
        .is_some_and(|name| safe_identifier(name).is_ok())
        && directory(&entry.path())
}

// Older receivers staged Temp/<peer>/<message>/<attachment>.part. Do not
// recurse further, touch unrelated files, or traverse links to other folders.
fn sweep_legacy(peer: &Path) {
    let Ok(messages) = fs::read_dir(peer) else {
        return;
    };
    let mut cleaned = false;
    for message in messages.flatten().filter(identifier) {
        let Ok(parts) = fs::read_dir(message.path()) else {
            continue;
        };
        let mut removed = false;
        for part in parts.flatten() {
            if part
                .file_name()
                .to_str()
                .and_then(|n| n.strip_suffix(".part"))
                .is_some_and(|id| safe_identifier(id).is_ok())
                && expired(&part.path())
            {
                removed |= fs::remove_file(part.path()).is_ok();
            }
        }
        if removed {
            cleaned |= fs::remove_dir(message.path()).is_ok();
        }
    }
    if cleaned {
        let _ = fs::remove_dir(peer);
    }
}

impl LanReceiver {
    pub(crate) fn sweep_inactive(&mut self) {
        self.sweep_inactive_at(Instant::now());
    }

    fn sweep_inactive_at(&mut self, now: Instant) {
        if self.last_sweep.is_some_and(|t| now.duration_since(t) < SWEEP) {
            return;
        }
        self.last_sweep = Some(now);
        self.sessions
            .retain(|_, s| now.duration_since(s.last_activity) < IDLE);
        let root = self.lan_root.join("Temp");
        if !directory(&root) {
            return;
        }
        let active: HashSet<&Path> = self
            .sessions
            .values()
            .flat_map(|s| s.uploaded.values().map(|part| part.as_ref().as_ref()))
            .collect();
        let Ok(entries) = fs::read_dir(root) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if identifier(&entry) {
                sweep_legacy(&path);
            } else if entry
                .file_name()
                .to_str()
                .and_then(|n| n.strip_prefix("receive-")?.strip_suffix(".part"))
                .is_some_and(|id| id.len() == 24 && id.bytes().all(|b| b.is_ascii_alphanumeric()))
                && !active.contains(path.as_path())
                && expired(&path)
            {
                let _ = fs::remove_file(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cancels_expires_and_replaces_only_owned_parts() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Temp");
        let mut receiver = LanReceiver::new(temp.path().into());
        let request = serde_json::from_value(json!({
            "id":"msg", "senderDeviceId":"peer", "createdAtUtc":chrono::Utc::now(),
            "attachments":[{"id":"file","name":"a","sizeBytes":5,"sha256":super::super::sha256_hex(b"hello")}]
        })).unwrap();
        receiver
            .prepare_inbound(request, "peer", false, 512)
            .unwrap();
        let upload = |r: &mut LanReceiver| {
            r.upload_inbound("peer", "msg", "file", b"hello", 5)
                .unwrap();
            r.sessions["peer:msg"].uploaded["file"].to_path_buf()
        };
        let old = upload(&mut receiver);
        let live = upload(&mut receiver);
        assert!(!old.exists());
        let legacy = root.join("peer/msg");
        fs::create_dir_all(&legacy).unwrap();
        fs::write(legacy.join("other"), "private").unwrap();
        fs::write(legacy.join("file.part"), "old").unwrap();
        let abandoned = write_part(&root, b"old").unwrap().keep().unwrap();
        for path in [&live, &abandoned, &legacy.join("file.part")] {
            fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(std::time::SystemTime::now() - IDLE)
                .unwrap();
        }
        receiver.sweep_inactive();
        assert!(live.exists() && legacy.join("other").exists());
        assert!(!abandoned.exists() && !legacy.join("file.part").exists());
        // Windows runners can have less than one day of uptime. Advance
        // the sweep clock to the expiration boundary instead of backdating it.
        let expires = receiver.sessions["peer:msg"].last_activity + IDLE;
        receiver.sweep_inactive_at(expires);
        assert!(!live.exists() && receiver.sessions.is_empty());
    }
}
