//! Local search index only. Keep OCR out of clipboard payloads and legacy documents.
use super::{AppStore, ClipKind, ClipRecord, HashMap, StoreError};
use serde::{Deserialize, Serialize};

// Bump when changing eligibility or recognition rules. Empty entries include
// images that were deliberately skipped at this version's size limit.
const PREFIX: &str = "history-ocr:v1:";

pub(super) fn key(id: &str) -> String {
    format!("{PREFIX}{id}")
}

#[derive(Serialize, Deserialize)]
struct Entry {
    hash: String,
    path: String,
    // A successful recognition with no text is also a completed job.
    text: String,
}

impl Entry {
    fn belongs_to(&self, item: &ClipRecord) -> bool {
        item.kind == ClipKind::ImageClipItem
            && item.content_hash == self.hash
            && item.image_path.as_deref() == Some(self.path.as_str())
    }
}

impl AppStore {
    pub(crate) fn history_ocr_texts<'a>(
        &self,
        items: impl IntoIterator<Item = &'a ClipRecord>,
    ) -> Result<HashMap<String, String>, StoreError> {
        let mut texts = HashMap::new();
        if self.is_core_store() {
            return Ok(texts);
        }
        let images: HashMap<_, _> = items
            .into_iter()
            .filter(|item| item.kind == ClipKind::ImageClipItem)
            .map(|item| (key(&item.id), item))
            .collect();
        let keys = images.keys().collect::<Vec<_>>();
        for batch in keys.chunks(256) {
            let marks = vec!["?"; batch.len()].join(",");
            let mut query = self
                .conn
                .prepare(&format!("SELECT key,value FROM kv WHERE key IN ({marks})"))?;
            let mut rows = query.query(rusqlite::params_from_iter(batch))?;
            while let Some(row) = rows.next()? {
                let name = row.get::<_, String>(0)?;
                let Some(item) = images.get(&name) else {
                    continue;
                };
                let Ok(entry) = serde_json::from_str::<Entry>(&row.get::<_, String>(1)?) else {
                    continue;
                };
                if entry.belongs_to(item) && !entry.text.is_empty() {
                    texts.insert(item.id.clone(), entry.text);
                }
            }
        }
        Ok(texts)
    }
}

#[cfg(any(test, all(any(windows, target_os = "macos"), feature = "fusion")))]
impl AppStore {
    /// Only queue identifiers. The worker re-reads each current record before
    /// opening a file, and never holds this connection during recognition.
    pub(crate) fn pending_history_ocr(&self) -> Result<Vec<String>, StoreError> {
        if self.is_core_store() || self.document_recovery_status()?["readOnly"] == true {
            return Ok(Vec::new());
        }
        let mut query = self.conn.prepare(
            "SELECT c.id FROM clip_item c LEFT JOIN kv k ON k.key = ?1 || c.id
             WHERE c.kind = 'ImageClipItem' AND length(c.content_hash) = 64
               AND c.image_path IS NOT NULL
               AND CASE WHEN json_valid(k.value) THEN
                   json_extract(k.value,'$.hash') IS NOT c.content_hash OR
                   json_extract(k.value,'$.path') IS NOT c.image_path OR
                   json_type(k.value,'$.text') IS NOT 'text'
               ELSE 1 END
             ORDER BY c.create_time DESC",
        )?;
        let rows = query.query_map([PREFIX], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub(crate) fn history_ocr_candidate(&self, id: &str) -> Result<Option<ClipRecord>, StoreError> {
        if self.is_core_store() || self.document_recovery_status()?["readOnly"] == true {
            return Ok(None);
        }
        let item = match self.get_clip(id) {
            Ok(item) => item,
            Err(StoreError::NotFound(_)) => return Ok(None),
            Err(error) => return Err(error),
        };
        if item.kind != ClipKind::ImageClipItem
            || item.content_hash.len() != 64
            || !item.content_hash.bytes().all(|b| b.is_ascii_hexdigit())
            || self
                .kv_get(&key(id))?
                .and_then(|s| serde_json::from_str::<Entry>(&s).ok())
                .is_some_and(|entry| entry.belongs_to(&item))
        {
            return Ok(None);
        }
        Ok(Some(item))
    }

    #[cfg(any(test, windows))]
    pub(crate) fn save_history_ocr(
        &self,
        item: &ClipRecord,
        text: &str,
    ) -> Result<bool, StoreError> {
        self.save_history_ocr_if_current(item, text, || true)
    }

    pub(crate) fn save_history_ocr_if_current(
        &self,
        item: &ClipRecord,
        text: &str,
        allowed: impl Fn() -> bool,
    ) -> Result<bool, StoreError> {
        if self.is_core_store() || item.kind != ClipKind::ImageClipItem || text.len() > 64 * 1024 {
            return Ok(false);
        }
        let Some(path) = item.image_path.as_ref() else {
            return Ok(false);
        };
        let entry = Entry {
            hash: item.content_hash.clone(),
            path: path.clone(),
            text: text.to_owned(),
        };
        let transaction = self.conn.unchecked_transaction()?;
        let Some(current) = self.history_ocr_candidate(&item.id)? else {
            return Ok(false);
        };
        if !entry.belongs_to(&current) || !allowed() {
            return Ok(false);
        }
        self.kv_set(&key(&item.id), &serde_json::to_string(&entry)?)?;
        // A slow SQLite write can outlive the user's recording session.
        // Only check local state here. Never call AppKit with a DB lock.
        if !allowed() {
            return Ok(false);
        }
        transaction.commit()?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_ocr_persists_empty_results_and_rejects_stale_writes() {
        for documents in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let path = root.path().join("userdata.db");
            if documents {
                rusqlite::Connection::open(&path).unwrap().execute_batch(
                    "CREATE TABLE clip_item (Id TEXT PRIMARY KEY, Data TEXT NOT NULL, ObjectType TEXT, CreatedTime TEXT, UpdateTime TEXT, RowToken TEXT);
                     CREATE TABLE favor_item (Id TEXT PRIMARY KEY, Data TEXT NOT NULL, ObjectType TEXT, CreatedTime TEXT, UpdateTime TEXT, RowToken TEXT);
                     CREATE TABLE UsageInfo (Id TEXT PRIMARY KEY, Data TEXT NOT NULL, ObjectType TEXT, CreatedTime TEXT, UpdateTime TEXT, RowToken TEXT);"
                ).unwrap();
            }
            let db = AppStore::open(&path).unwrap();
            let mut item = ClipRecord::new_text("", "test");
            item.kind = ClipKind::ImageClipItem;
            item.image_path = Some(
                root.path()
                    .join("Image/Temp/1.png")
                    .to_string_lossy()
                    .into_owned(),
            );
            item.content_hash = crate::model::sha256_hex(b"old");
            db.insert_clip(&item, true).unwrap();
            let id = &item.id;
            assert_eq!(db.pending_history_ocr().unwrap(), [id.as_str()]);
            let first = std::cell::Cell::new(true);
            assert!(!db
                .save_history_ocr_if_current(&item, "cancelled", || first.replace(false))
                .unwrap());
            assert!(db.kv_get(&key(id)).unwrap().is_none());
            assert!(db.save_history_ocr(&item, "索引").unwrap());
            drop(db);

            let db = AppStore::open(&path).unwrap();
            assert!(db.pending_history_ocr().unwrap().is_empty());
            let mut changed = db.get_clip(id).unwrap();
            assert_eq!(db.history_ocr_texts([&changed]).unwrap()[id], "索引");
            changed.content_hash = crate::model::sha256_hex(b"changed");
            db.save_clip(&changed).unwrap();
            assert!(db.history_ocr_texts([&changed]).unwrap().is_empty());
            assert!(!db.save_history_ocr(&item, "stale").unwrap());
            assert_eq!(db.pending_history_ocr().unwrap(), [id.as_str()]);
            assert!(db.save_history_ocr(&changed, "").unwrap());
            assert!(db.pending_history_ocr().unwrap().is_empty());
            assert!(db.history_ocr_candidate(id).unwrap().is_none());
            db.delete_clip(id).unwrap();
            assert!(db.kv_get(&key(id)).unwrap().is_none());
            assert!(!db.save_history_ocr(&changed, "deleted").unwrap());
        }
    }
}
