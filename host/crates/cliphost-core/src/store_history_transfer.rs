//! Explicit history restore. No capture merge, trimming, network outbox or
//! file access. The caller owns checked files until this transaction succeeds.
use super::{clip_usage_key, AppStore, ClipKind, ClipRecord, StoreError};
use crate::model::{hash_files, hash_text};
use rusqlite::{params, params_from_iter};
use std::{cmp::Reverse, collections::HashMap, path::Path};

#[cfg(test)]
#[path = "store_history_transfer_tests.rs"]
mod tests;

fn invalid() -> StoreError {
    StoreError::Core("Invalid history transfer record.".into())
}

fn changed() -> StoreError {
    StoreError::Core("History transfer selection changed or was cancelled.".into())
}

// The host validates the archive, content and local paths before calling us.
// Do not allow a mismatched payload to be stored under a copy-only kind.
fn validate(item: &ClipRecord, publishing: bool) -> Result<(), StoreError> {
    use ClipKind::*;
    let body = item.body_text.as_deref().unwrap_or_default();
    let html = item.html_data.as_deref().unwrap_or_default();
    let qq = item.qq_rich_text.as_deref().unwrap_or_default();
    let source = item.html_source_url.as_deref().unwrap_or_default();
    let path = item.image_path.as_deref().unwrap_or_default();
    let local = |s: &str| Path::new(s).is_absolute() && !s.contains('\0');
    let rich = matches!(item.kind, HtmlClipItem | QQRichTextItem);
    if !item.execute_param.is_empty()
        || item.usage_count < 0
        || (item.usage_count > 0 && item.last_access.is_none())
        || item
            .storage_revision
            .as_deref()
            .is_some_and(|r| r.starts_with("core2:"))
        || (!rich && (!html.is_empty() || !source.is_empty()))
        || (item.kind != QQRichTextItem && !qq.is_empty())
        || (item.kind != ImageClipItem && !path.is_empty())
        || (item.kind != FileClipItem && !item.file_paths.is_empty())
        || [
            body,
            html,
            qq,
            source,
            &item.description,
            &item.source_process_name,
            &item.perceptual_hash,
            item.title.as_deref().unwrap_or_default(),
        ]
        .iter()
        .any(|s| s.contains('\0'))
    {
        return Err(invalid());
    }
    let valid = match item.kind {
        TextClipItem => !body.is_empty(),
        LinkClipItem => !body.trim().is_empty(),
        HtmlClipItem => !body.is_empty() && !html.trim().is_empty(),
        QQRichTextItem => !body.is_empty() && !qq.trim().is_empty(),
        ImageClipItem => {
            item.content_hash.len() == 64
                && item.content_hash.bytes().all(|c| c.is_ascii_hexdigit())
                && ((!publishing && path.is_empty()) || local(path))
        }
        FileClipItem => {
            body.is_empty()
                && !item.file_paths.is_empty()
                && item.file_paths.iter().all(|p| local(p))
        }
        _ => false,
    };
    valid.then_some(()).ok_or_else(invalid)
}

// Native and C# projection rows share these fields. Preserve genuinely
// repeated copies even when separated by less than an indexed millisecond.
// Ignore local IDs, usage, pins, edits to metadata and staged image names.
fn identity(item: &ClipRecord) -> Result<Option<blake3::Hash>, StoreError> {
    use ClipKind::*;
    let mut digest = blake3::Hasher::new();
    serde_json::to_writer(
        &mut digest,
        &(
            item.kind,
            item.create_time,
            item.sub_index,
            &item.source_process_name,
        ),
    )?;
    match item.kind {
        TextClipItem => serde_json::to_writer(&mut digest, &item.body_text)?,
        LinkClipItem => serde_json::to_writer(
            &mut digest,
            &(&item.body_text, item.title.as_deref().unwrap_or_default()),
        )?,
        HtmlClipItem | QQRichTextItem => {
            let html = item.html_data.as_deref().unwrap_or_default();
            // Reopening a document can backfill SourceURL from CF_HTML.
            let source = item
                .html_source_url
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .or_else(|| crate::cf_html::try_parse_source_url(html));
            serde_json::to_writer(
                &mut digest,
                &(
                    &item.body_text,
                    html,
                    source,
                    item.qq_rich_text.as_deref().unwrap_or_default(),
                ),
            )?;
        }
        ImageClipItem => {
            serde_json::to_writer(&mut digest, &item.content_hash.to_ascii_lowercase())?
        }
        FileClipItem => serde_json::to_writer(&mut digest, &item.file_paths)?,
        _ => return Ok(None),
    }
    Ok(Some(digest.finalize()))
}

fn fresh(item: &ClipRecord, document: bool) -> ClipRecord {
    let mut row = item.clone();
    row.id = uuid::Uuid::new_v4().simple().to_string();
    row.storage_revision = None;
    if document && row.kind == ClipKind::ImageClipItem {
        // Legacy image documents have Description but no separate body. Keep
        // both notes in that field and project the same value before reopen.
        if let Some(caption) = row.body_text.take().filter(|s| !s.is_empty()) {
            if row.description != caption && !row.description.lines().any(|line| line == caption) {
                if !row.description.is_empty() && !row.description.ends_with('\n') {
                    row.description.push('\n');
                }
                row.description.push_str(&caption);
            }
        }
    }
    let body = row.body_text.as_deref().unwrap_or_default();
    row.content_hash = match row.kind {
        ClipKind::ImageClipItem => row.content_hash.to_ascii_lowercase(),
        ClipKind::FileClipItem => hash_files(&row.file_paths),
        ClipKind::QQRichTextItem => hash_text(&format!(
            "qq:{}",
            row.qq_rich_text.as_deref().unwrap_or_default()
        )),
        _ => hash_text(body),
    };
    row
}

impl AppStore {
    // Called inside the same snapshot as the capacity check and inserts.
    fn transfer_candidates_in_snapshot(
        &self,
        rows: &[impl std::borrow::Borrow<ClipRecord>],
    ) -> Result<Vec<bool>, StoreError> {
        if self.is_core_store() || self.document_recovery_status()?["readOnly"] == true {
            return Err(StoreError::Core(
                "History restore requires a writable production store.".into(),
            ));
        }
        let mut keys = Vec::with_capacity(rows.len());
        let mut counts = HashMap::<blake3::Hash, usize>::new();
        let mut times = Vec::with_capacity(rows.len());
        for item in rows {
            let item: &ClipRecord = item.borrow();
            validate(item, false)?;
            let key = identity(item)?.ok_or_else(invalid)?;
            keys.push(key);
            counts.insert(key, 0);
            times.push(item.create_time.timestamp_millis());
        }

        // Restrict the query to indexed time buckets, stream the results, and
        // only retain counts for identities in the package.
        times.sort_unstable();
        times.dedup();
        for group in times.chunks(256) {
            let placeholders = vec!["?"; group.len()].join(",");
            let mut statement = self.conn.prepare(&format!(
                "SELECT extra_json FROM clip_item WHERE create_time IN ({placeholders})"
            ))?;
            let mut existing = statement.query(params_from_iter(group.iter()))?;
            while let Some(row) = existing.next()? {
                let json = row.get_ref(0)?.as_str().map_err(|_| invalid())?;
                let record = serde_json::from_str(json)?;
                if let Some(n) = identity(&record)?.and_then(|key| counts.get_mut(&key)) {
                    *n += 1;
                }
            }
        }
        Ok(keys
            .into_iter()
            .map(|key| {
                let n = counts.entry(key).or_default();
                let append = *n == 0;
                *n = n.saturating_sub(1);
                append
            })
            .collect())
    }

    /// True means this occurrence is missing. Preview images need only their
    /// verified file hash. The host can stage just the selected assets.
    pub(crate) fn history_transfer_candidates(
        &self,
        rows: &[impl std::borrow::Borrow<ClipRecord>],
    ) -> Result<Vec<bool>, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let selected = self.transfer_candidates_in_snapshot(rows)?;
        tx.commit()?;
        Ok(selected)
    }

    /// The returned IDs align with the original package order. An existing
    /// occurrence is None and remains byte-for-byte untouched.
    pub(crate) fn append_history_transfer(
        &self,
        rows: &[ClipRecord],
        selected: &[bool],
        limit: i32,
        allowed: impl Fn() -> bool,
    ) -> Result<Vec<Option<String>>, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        if selected.len() != rows.len() || self.transfer_candidates_in_snapshot(rows)? != selected {
            return Err(changed());
        }
        let mut additions: Vec<_> = rows
            .iter()
            .enumerate()
            .filter(|(i, _)| selected[*i])
            .collect();
        let unpinned = additions.iter().filter(|(_, item)| !item.is_top).count();
        if unpinned > 0
            && i32::try_from(unpinned).map_err(|_| invalid())? > limit.max(1) - self.counts()?.0
        {
            return Err(StoreError::Core(
                "History restore exceeds the unpinned limit.".into(),
            ));
        }
        // The list index uses rowid to resolve millisecond ties. Insert in
        // the same stable order as list_clips without resequencing old rows.
        additions.sort_by_key(|(_, item)| (Reverse(item.create_time), item.sub_index));
        let mut ids = vec![None; rows.len()];
        for (index, item) in additions {
            validate(item, true)?;
            let row = fresh(item, self.is_document_store());
            self.insert_clip(&row, true)?;
            if let Some(last) = row.last_access {
                self.conn.execute(
                    "INSERT INTO usage_info(id,last_use_time,usage_count) VALUES(?1,?2,?3)",
                    params![
                        clip_usage_key(&row.id),
                        last.timestamp_millis(),
                        row.usage_count
                    ],
                )?;
            }
            ids[index] = Some(row.id);
        }
        if !allowed() {
            return Err(changed());
        }
        tx.commit()?;
        Ok(ids)
    }
}
