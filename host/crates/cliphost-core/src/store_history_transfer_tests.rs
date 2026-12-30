use super::*;
use chrono::{DateTime, Duration, Utc};
use rusqlite::Connection;
use std::{cell::Cell, path::PathBuf};

fn fixture(document: bool) -> (tempfile::TempDir, PathBuf, AppStore) {
    let parent = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .join(".tmp");
    std::fs::create_dir_all(&parent).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("macos-history-transfer-")
        .tempdir_in(parent)
        .unwrap();
    let path = dir.path().join("userdata.db");
    if document {
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "CREATE TABLE clip_item(Id TEXT PRIMARY KEY,Data,RowToken);
             CREATE TABLE favor_item(Id TEXT PRIMARY KEY,Data,RowToken);
             CREATE TABLE UsageInfo(Id TEXT PRIMARY KEY,Data,RowToken);",
            )
            .unwrap();
    }
    let db = AppStore::open(&path).unwrap();
    assert_eq!(db.is_document_store(), document);
    (dir, path, db)
}

fn text(body: &str) -> ClipRecord {
    let mut item = ClipRecord::new_text(body, "source");
    item.create_time = "2026-10-17T03:12:34.123456789Z".parse().unwrap();
    item.update_time = item.create_time + Duration::minutes(2);
    item
}

fn image() -> ClipRecord {
    let mut item = text("caption");
    item.description = "description".into();
    item.kind = ClipKind::ImageClipItem;
    item.content_hash = crate::model::sha256_hex(b"verified bytes").to_uppercase();
    item.perceptual_hash = "10".repeat(32);
    item
}

#[test]
fn macos_history_transfer_restores_missing_occurrences_without_touching_existing_rows() {
    for document in [false, true] {
        let (_dir, path, db) = fixture(document);
        let mut existing = text("same");
        existing.is_top = true;
        existing.title = Some("local edit".into());
        existing.sub_index = 3;
        db.insert_clip(&existing, true).unwrap();
        let before = db.get_clip(&existing.id).unwrap();

        let mut copy = existing.clone();
        copy.title = Some("package title".into());
        copy.is_top = false;
        copy.usage_count = 8;
        let used: DateTime<Utc> = "2026-10-18T04:01:00.456Z".parse().unwrap();
        copy.last_access = Some(used);
        copy.content_hash = "not a trusted identity".into();
        let mut different_source = copy.clone();
        different_source.source_process_name = "another source".into();
        let mut earlier_index = copy.clone();
        earlier_index.sub_index = 2;
        let mut recent = copy.clone();
        recent.create_time += Duration::nanoseconds(1);
        let rows = [copy.clone(), copy, different_source, earlier_index, recent];
        let expected = [false, true, true, true, true];
        assert_eq!(db.history_transfer_candidates(&rows).unwrap(), expected);
        let ids = db
            .append_history_transfer(&rows, &expected, 4, || true)
            .unwrap();
        assert!(ids[0].is_none());
        let added: Vec<&str> = ids.iter().filter_map(Option::as_deref).collect();
        assert_eq!(added.len(), 4);
        assert!(added.iter().all(|id| *id != existing.id.as_str()));
        assert_eq!(db.source_clip_count().unwrap(), 5);
        drop(db);

        let db = AppStore::open(&path).unwrap();
        let old = db.get_clip(&existing.id).unwrap();
        assert_eq!(old.storage_revision, before.storage_revision);
        assert_eq!(
            serde_json::to_value(old).unwrap(),
            serde_json::to_value(before).unwrap()
        );
        let restored = db.get_clip(added[0]).unwrap();
        assert_eq!(restored.usage_count, 8);
        assert_eq!(restored.last_access, Some(used));
        assert_eq!(restored.update_time, existing.update_time);
        assert_eq!(restored.content_hash, hash_text("same"));
        let order = [existing.id.as_str(), added[3], added[2], added[0], added[1]];
        assert_eq!(
            db.list_clips()
                .unwrap()
                .iter()
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>(),
            order
        );
        assert_eq!(
            db.list_clip_keys()
                .unwrap()
                .iter()
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>(),
            order
        );
        assert_eq!(db.history_transfer_candidates(&rows).unwrap(), [false; 5]);
        assert_eq!(
            db.append_history_transfer(&rows, &[false; 5], 1, || true)
                .unwrap(),
            vec![None; 5]
        );
        assert_eq!(db.counts().unwrap(), (4, 1));
    }
}

#[test]
fn macos_history_transfer_rich_sources_image_hashes_and_ordered_paths_survive_reopen() {
    for document in [false, true] {
        let (dir, path, db) = fixture(document);
        let mut html = text("plain");
        html.kind = ClipKind::HtmlClipItem;
        html.html_data =
            Some("Version:1.0\r\nSourceURL:https://example.org/\r\n<b>plain</b>".into());
        let mut qq = html.clone();
        qq.kind = ClipKind::QQRichTextItem;
        qq.qq_rich_text = Some("<QQRichEditFormat/>".into());
        let mut link = text("https://example.org/");
        link.kind = ClipKind::LinkClipItem;
        link.title = Some("site".into());
        let mut files = text("");
        files.kind = ClipKind::FileClipItem;
        files.body_text = None;
        files.file_paths = ["a", "b"]
            .map(|name| dir.path().join(name).display().to_string())
            .to_vec();
        let mut rows = [html, qq, link, files, image()];
        let selected = db.history_transfer_candidates(&rows).unwrap();
        assert_eq!(selected, [true; 5]);
        rows[4].is_top = true;
        rows[4].image_path = Some(dir.path().join("copy.png").display().to_string());
        let ids = db
            .append_history_transfer(&rows, &selected, 4, || true)
            .unwrap();
        drop(db);
        let db = AppStore::open(&path).unwrap();
        let restored = db.get_clip(ids[4].as_deref().unwrap()).unwrap();
        assert!(restored.is_top);
        assert_eq!(restored.image_path, rows[4].image_path);
        assert_eq!(
            restored.content_hash,
            rows[4].content_hash.to_ascii_lowercase()
        );
        assert_eq!(restored.perceptual_hash, rows[4].perceptual_hash);
        if document {
            assert!(restored.body_text.is_none());
            assert_eq!(restored.description, "description\ncaption");
        } else {
            assert_eq!(restored.body_text.as_deref(), Some("caption"));
            assert_eq!(restored.description, "description");
        }
        assert_eq!(
            db.get_clip(ids[1].as_deref().unwrap())
                .unwrap()
                .content_hash,
            hash_text("qq:<QQRichEditFormat/>")
        );
        rows[4].image_path = None;
        assert_eq!(db.history_transfer_candidates(&rows).unwrap(), [false; 5]);
        rows[0].html_source_url = Some("https://different.example/".into());
        rows[1].qq_rich_text = Some("<QQRichEditFormat version='2'/>".into());
        rows[2].title = Some("other site".into());
        rows[3].file_paths.reverse();
        rows[4].content_hash = crate::model::sha256_hex(b"different");
        assert_eq!(db.history_transfer_candidates(&rows).unwrap(), [true; 5]);
    }
}

#[test]
fn macos_history_transfer_image_notes_are_merged_once_only_in_document_storage() {
    for document in [false, true] {
        let (dir, path, db) = fixture(document);
        let cases = [
            (None, "description", "description"),
            (Some(""), "description", "description"),
            (Some("note"), "", "note"),
            (Some("note"), "note", "note"),
            (Some("note"), "other\nnote", "other\nnote"),
            (Some("note"), "other\n", "other\nnote"),
        ];
        let rows: Vec<_> = cases
            .iter()
            .enumerate()
            .map(|(i, (body, description, _))| {
                let mut row = image();
                row.sub_index = i as i32;
                row.body_text = body.map(str::to_owned);
                row.description = (*description).into();
                row.image_path = Some(dir.path().join(format!("{i}.png")).display().to_string());
                row
            })
            .collect();
        let ids = db
            .append_history_transfer(&rows, &[true; 6], 6, || true)
            .unwrap();
        drop(db);
        let db = AppStore::open(&path).unwrap();
        for (id, (body, description, merged)) in ids.iter().zip(cases) {
            let stored = db.get_clip(id.as_deref().unwrap()).unwrap();
            assert_eq!(
                stored.body_text.as_deref(),
                if document { None } else { body }
            );
            assert_eq!(
                stored.description,
                if document { merged } else { description }
            );
        }
        assert_eq!(db.history_transfer_candidates(&rows).unwrap(), [false; 6]);
    }
}

#[test]
fn macos_history_transfer_rolls_back_late_cancellation_and_missing_staged_image() {
    for document in [false, true] {
        let (_dir, path, db) = fixture(document);
        let mut first = text("first");
        first.last_access = Some(first.create_time);
        first.usage_count = 2;
        let canceled = Cell::new(false);
        let rows = [first.clone(), text("second")];
        assert!(db
            .append_history_transfer(&rows, &[true, true], 2, || {
                assert_eq!(db.source_clip_count().unwrap(), 2);
                assert_eq!(db.usage_map_by_prefix("clip_item_").unwrap().len(), 1);
                canceled.set(true);
                false
            })
            .is_err());
        assert!(canceled.get());
        assert!(db
            .append_history_transfer(&[first, image()], &[true, true], 2, || panic!())
            .is_err());
        assert!(db.list_clips().unwrap().is_empty());
        assert!(db.usage_map_by_prefix("clip_item_").unwrap().is_empty());
        drop(db);
        let reopened = AppStore::open(&path).unwrap();
        assert_eq!(reopened.source_clip_count().unwrap(), 0);
        assert!(reopened
            .usage_map_by_prefix("clip_item_")
            .unwrap()
            .is_empty());
    }
}

#[test]
fn macos_history_transfer_rechecks_preview_and_capacity_without_trimming() {
    for document in [false, true] {
        let (_dir, path, db) = fixture(document);
        let mut pin = text("pin");
        pin.is_top = true;
        let batch = [text("first"), pin, text("second")];
        let flags = db.history_transfer_candidates(&batch).unwrap();
        let other = AppStore::open(&path).unwrap();
        other.insert_clip(&batch[0], true).unwrap();
        drop(other);
        assert!(db
            .append_history_transfer(&batch, &flags, 20, || panic!())
            .is_err());
        let current = db.history_transfer_candidates(&batch).unwrap();
        assert_eq!(current, [false, true, true]);
        assert!(db
            .append_history_transfer(&batch, &current, 0, || panic!())
            .is_err());
        assert_eq!(db.counts().unwrap(), (1, 0));
        db.insert_clip(&text("existing"), true).unwrap();
        db.append_history_transfer(&batch[1..2], &[true], 1, || true)
            .unwrap();
        assert_eq!(db.counts().unwrap(), (2, 1));
        assert_eq!(
            db.get_clip(&batch[0].id).unwrap().body_text,
            batch[0].body_text
        );
    }
}

#[test]
fn macos_history_transfer_rejects_unsafe_shapes_and_partial_document_projection() {
    let (_dir, path, db) = fixture(true);
    let mut bad = text("not an action");
    for kind in [
        ClipKind::CmdClipItem,
        ClipKind::StepClipItem,
        ClipKind::ActionClipItem,
        ClipKind::FavoriteClipItem,
        ClipKind::HtmlClipItem,
        ClipKind::QQRichTextItem,
    ] {
        bad.kind = kind;
        assert!(db.history_transfer_candidates(&[bad.clone()]).is_err());
    }
    let mut malformed = [text("x"), text("y"), text("z"), text("k"), image()];
    malformed[0].execute_param = "command".into();
    malformed[1].file_paths = vec!["hidden-path".into()];
    malformed[2].storage_revision = Some("core2:unprojected".into());
    malformed[3].usage_count = 2;
    malformed[4].content_hash.clear();
    for item in malformed {
        assert!(db.history_transfer_candidates(&[item]).is_err());
    }
    drop(db);
    Connection::open(&path)
        .unwrap()
        .execute("INSERT INTO clip_item(Id,Data) VALUES('broken','{bad')", [])
        .unwrap();
    let db = AppStore::open(&path).unwrap();
    assert_eq!(db.document_recovery_status().unwrap()["readOnly"], true);
    let row = [text("proposed")];
    assert!(db.history_transfer_candidates(&row).is_err());
    assert!(db
        .append_history_transfer(&row, &[true], 5, || panic!())
        .is_err());
    assert_eq!(db.source_clip_count().unwrap(), 1);
}
