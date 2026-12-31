use super::*;
use std::fs;

#[path = "local_history_exchange_tests.rs"]
mod exchange;

fn fixture() -> (tempfile::TempDir, HostState) {
    crate::clipboard::force_headless(true);
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .join(".tmp");
    fs::create_dir_all(&base).unwrap();
    let dir = tempfile::tempdir_in(base).unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 29066).unwrap();
    (dir, host)
}
fn put(host: &HostState, row: &ClipRecord) {
    host.store().lock().insert_clip(row, true).unwrap();
}
fn seed_picture(host: &HostState) -> PathBuf {
    let path = host.inner.lock().paths.image_library.join("original.png");
    image::RgbaImage::from_pixel(7, 3, image::Rgba([20u8, 130, 99, 200]))
        .save(&path)
        .unwrap();
    let mut row = ClipRecord::new_text("", "picture-source");
    row.kind = ClipKind::ImageClipItem;
    row.content_hash = crate::model::sha256_hex(&fs::read(&path).unwrap());
    row.image_path = Some(path.to_str().unwrap().to_owned());
    put(host, &row);
    path
}
fn seed_paths(host: &HostState, path: &Path) {
    let mut row = ClipRecord::new_text("", "files-source");
    row.kind = ClipKind::FileClipItem;
    row.file_paths = vec![path.to_str().unwrap().to_owned(); 2];
    row.content_hash = hash_files(&row.file_paths);
    row.body_text = None;
    put(host, &row);
}
fn export(host: &HostState, folder: &Path) -> PathBuf {
    let plan = host.plan_history_export(folder).unwrap();
    let path = plan.path().to_path_buf();
    assert!(!path.exists() && !plan.is_import());
    let size = plan.bytes;
    host.commit_history_transfer(plan, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(fs::metadata(&path).unwrap().len() as usize, size);
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
    }
    path
}

#[test]
fn macos_history_transfer_round_trips_rich_text_images_order_and_metadata() {
    fn send<T: Send>() {}
    send::<LocalHistoryTransfer>();
    let (dir, source) = fixture();
    let mut top = ClipRecord::new_text("hello\nworld", "测试 app");
    top.is_top = true;
    top.title = Some("keep this".into());
    top.description = "note".into();
    top.sub_index = 5;
    top.usage_count = 4;
    top.last_access = Some(Utc::now());
    let mut rich = ClipRecord::new_text("加粗", "html");
    rich.kind = ClipKind::HtmlClipItem;
    rich.html_data = Some("<p><b>加粗</b></p>".into());
    rich.html_source_url = Some("https://example.test/editor".into());
    let mut chat = ClipRecord::new_text("chat text", "QQ");
    chat.kind = ClipKind::QQRichTextItem;
    chat.qq_rich_text=Some(r#"<QQRichEditFormat><Info version="1001"/><EditElement type="0"><![CDATA[chat text]]></EditElement></QQRichEditFormat>"#.into());
    let mut link = ClipRecord::new_text("https://example.test/", "browser");
    link.kind = ClipKind::LinkClipItem;
    link.title = Some("Site".into());
    for row in [&top, &rich, &chat, &link] {
        put(&source, row);
    }
    let image = seed_picture(&source);
    let bytes = fs::read(&image).unwrap();
    let archive = export(&source, dir.path());
    let raw = fs::read(&archive).unwrap();
    let visible = String::from_utf8_lossy(&raw);
    assert!(!visible.contains(&top.id) && !visible.contains("original.png"));
    fs::remove_file(&image).unwrap();
    let (_target, host) = fixture();
    let plan = host.plan_history_import(&archive).unwrap();
    assert!(plan.is_import());
    assert_eq!(
        (
            plan.texts,
            plan.images,
            plan.files,
            plan.pinned,
            plan.duplicates,
            plan.plain_fallbacks
        ),
        (4, 1, 0, 1, 0, 0)
    );
    assert_eq!(plan.required_limit(false), None);
    assert!(host.store().lock().list_clips().unwrap().is_empty());
    host.drain_push_events();
    host.commit_history_transfer(plan, &AtomicBool::new(false))
        .unwrap();
    let events = host.drain_push_events();
    let delta = events
        .iter()
        .filter(|(name, _)| name == "clipChanged")
        .collect::<Vec<_>>();
    assert_eq!(delta.len(), 1);
    assert!(delta[0].1.get("ts").is_some());
    assert!(!delta[0].1.to_string().contains("hello"));
    let rows = host.store().lock().list_clips().unwrap();
    assert_eq!(rows.len(), 5);
    let restored = &rows[0];
    assert!(restored.is_top && restored.id != top.id);
    assert_eq!(restored.create_time, top.create_time);
    assert_eq!(restored.sub_index, 5);
    assert_eq!(restored.title, top.title);
    assert_eq!(restored.description, top.description);
    assert_eq!(restored.source_process_name, top.source_process_name);
    assert_eq!(restored.usage_count, 4);
    let get = |kind| rows.iter().find(|r| r.kind == kind).unwrap();
    assert_eq!(get(ClipKind::HtmlClipItem).html_data, rich.html_data);
    assert_eq!(
        get(ClipKind::HtmlClipItem).html_source_url,
        rich.html_source_url
    );
    assert_eq!(get(ClipKind::LinkClipItem).title, link.title);
    assert_eq!(
        get(ClipKind::QQRichTextItem).qq_rich_text,
        chat.qq_rich_text
    );
    let imported = get(ClipKind::ImageClipItem);
    let new_path = Path::new(imported.image_path.as_deref().unwrap());
    assert!(new_path.starts_with(&host.inner.lock().paths.image_library));
    assert_eq!(fs::read(new_path).unwrap(), bytes);
    assert_eq!(imported.content_hash, crate::model::sha256_hex(&bytes));
    let again = host.plan_history_import(&archive).unwrap();
    assert_eq!(again.duplicates, 5);
    assert!(host
        .commit_history_transfer(again, &AtomicBool::new(false))
        .is_err());
    assert_eq!(host.store().lock().list_clips().unwrap().len(), 5);
}

#[test]
fn macos_history_transfer_requires_explicit_local_references_and_never_embeds_files() {
    let (dir, source) = fixture();
    let path = dir.path().join("only a reference.txt");
    fs::write(&path, b"these bytes must never enter the archive").unwrap();
    seed_paths(&source, &path);
    let archive = export(&source, dir.path());
    let contents = fs::read(&archive).unwrap();
    assert!(!String::from_utf8_lossy(&contents).contains("these bytes"));
    let (_dest, host) = fixture();
    let plan = host.plan_history_import(&archive).unwrap();
    assert!(plan.can_restore_file_references());
    assert_eq!(plan.reference_count(), 2);
    assert_eq!(
        plan.reference_paths().collect::<Vec<_>>(),
        [path.to_str().unwrap(); 2]
    );
    let no = AtomicBool::new(false);
    host.commit_history_transfer_with_references(plan, &no)
        .unwrap();
    let item = host.store().lock().list_clips().unwrap().remove(0);
    assert_eq!(item.kind, ClipKind::FileClipItem);
    assert_eq!(item.file_paths, vec![path.to_str().unwrap(); 2]);
    let again = host.plan_history_import(&archive).unwrap();
    assert_eq!(again.reference_duplicates(), 1);
    assert_eq!(again.duplicates, 1);
    drop(again);
    let (_dest2, other) = fixture();
    fs::remove_file(&path).unwrap();
    let missing = other.plan_history_import(&archive).unwrap();
    assert!(other
        .commit_history_transfer_with_references(missing, &no)
        .is_err());
    assert!(other.store().lock().list_clips().unwrap().is_empty());
    let copy = other.plan_history_import(&archive).unwrap();
    other.commit_history_transfer(copy, &no).unwrap();
    let text = other.store().lock().list_clips().unwrap().remove(0);
    assert_eq!(text.kind, ClipKind::TextClipItem);
    assert_eq!(text.body_text, Some(item.file_paths.join("\n")));
    assert!(text.file_paths.is_empty());
    let mut body = contents[..contents.len() - 64].to_vec();
    let split = body.iter().position(|&b| b == b'\n').unwrap() + 1;
    let second = split + body[split..].iter().position(|&b| b == b'\n').unwrap() + 1;
    body.splice(
        split..second,
        if cfg!(windows) {
            b"macos\n".as_slice()
        } else {
            b"windows\n".as_slice()
        }
        .iter()
        .copied(),
    );
    let foreign = dir.path().join("foreign.eaclip-history");
    fs::write(&foreign, seal(body)).unwrap();
    let foreign = host.plan_history_import(&foreign).unwrap();
    assert!(!foreign.can_restore_file_references());
    assert!(host
        .commit_history_transfer_with_references(foreign, &no)
        .is_err());
}

#[test]
fn macos_history_transfer_large_file_groups_match_before_plain_text_conversion() {
    let (dir, host) = fixture();
    let mut files = ClipRecord::new_text("", "files");
    files.kind = ClipKind::FileClipItem;
    files.body_text = None;
    files.file_paths = (0..129)
        .map(|n| {
            dir.path()
                .join(format!("missing-{n}"))
                .to_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    files.content_hash = hash_files(&files.file_paths);
    put(&host, &files);
    let archive = export(&host, dir.path());
    let same = host.plan_history_import(&archive).unwrap();
    assert!(!same.can_restore_file_references());
    assert_eq!(same.duplicates, 1);
    assert!(host
        .commit_history_transfer(same, &AtomicBool::new(false))
        .is_err());
    assert_eq!(host.store().lock().list_clips().unwrap().len(), 1);
    let (_target, other) = fixture();
    let new = other.plan_history_import(&archive).unwrap();
    assert!(!new.can_restore_file_references());
    other
        .commit_history_transfer(new, &AtomicBool::new(false))
        .unwrap();
    let row = other.store().lock().list_clips().unwrap().remove(0);
    assert_eq!(row.kind, ClipKind::TextClipItem);
    assert_eq!(row.body_text, Some(files.file_paths.join("\n")));
    let mut group = files;
    group.file_paths = vec!["x".into(); 4096];
    assert!(archive::encode(
        HistoryScope::ALL,
        (0..25).map(|_| Ok(group.clone())),
        |_| unreachable!()
    )
    .is_err());
}

fn seal(mut body: Vec<u8>) -> Vec<u8> {
    body.extend_from_slice(crate::model::sha256_hex(&body).as_bytes());
    body
}

#[test]
fn macos_history_transfer_batches_recheck_late_changes_and_keep_duplicate_order() {
    let (dir, host) = fixture();
    let now = Utc::now();
    let mut rows = (0..270)
        .map(|n| {
            let mut row = ClipRecord::new_text(format!("line {n}"), "fixture");
            row.create_time = now;
            row.is_top = true;
            row
        })
        .collect::<Vec<_>>();
    host.store().lock().insert_clips(&rows).unwrap();
    let batches = export_index(&host.store().lock()).unwrap();
    assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), [256, 14]);
    let stale = host.plan_history_export(dir.path()).unwrap();
    let last = rows.last_mut().unwrap();
    last.description = "edited in the last batch".into();
    host.store().lock().save_clip(last).unwrap();
    let no = AtomicBool::new(false);
    assert!(host.commit_history_transfer(stale, &no).is_err());
    let file = export(&host, dir.path());
    let (_other_dir, other) = fixture();
    let plan = other.plan_history_import(&file).unwrap();
    assert_eq!((plan.texts, plan.pinned, plan.duplicates), (270, 270, 0));
    other.commit_history_transfer(plan, &no).unwrap();
    let restored = other.store().lock().list_clips().unwrap();
    assert_eq!(restored.len(), rows.len());
    for (new, old) in restored.iter().zip(rows) {
        assert_eq!(new.body_text, old.body_text);
        assert_eq!(new.description, old.description);
    }
}

#[test]
fn macos_history_transfer_validates_frames_and_downgrades_unsafe_rich_text() {
    let text = ClipRecord::new_text("visible", "fixture");
    let mut html = ClipRecord::new_text("safe plain fallback", "fixture");
    html.kind = ClipKind::HtmlClipItem;
    html.html_data =
        Some(r#"<div><img src="file:///private/example"><script>alert(1)</script></div>"#.into());
    let mut chat = ClipRecord::new_text("chat summary", "fixture");
    chat.kind = ClipKind::QQRichTextItem;
    chat.qq_rich_text=Some(r#"<QQRichEditFormat><EditElement type="3" filepath="/private/example"/></QQRichEditFormat>"#.into());
    let mut action = ClipRecord::new_text("must never run", "fixture");
    action.kind = ClipKind::ActionClipItem;
    action.execute_param = "not exported".into();
    let mut blank = html.clone();
    blank.html_data = Some("  ".into());
    let mut header = html.clone();
    header.html_data = Some(crate::cf_html::build_clipboard_html(
        "<b>visible</b>",
        Some("file:///private/example"),
    ));
    let mut nested = chat.clone();
    nested.qq_rich_text=Some(r#"<QQRichEditFormat><EditElement type="0"><EditElement type="3" filepath="/private/example"/></EditElement></QQRichEditFormat>"#.into());
    let encoded = archive::encode(
        HistoryScope::ALL,
        vec![text, html, chat, action, blank, nested, header]
            .into_iter()
            .map(Ok),
        |_| panic!("No image reads expected"),
    )
    .unwrap();
    assert_eq!(encoded.counts.skipped, 1);
    assert_eq!(encoded.counts.plain_fallbacks, 5);
    let bytes = encoded.bytes;
    let rows = archive::decode(HistoryScope::ALL, &bytes).unwrap().rows;
    assert_eq!(rows.len(), 6);
    assert!(rows
        .iter()
        .all(|r| r.kind == ClipKind::TextClipItem && r.execute_param.is_empty()));
    let raw = String::from_utf8(bytes[..bytes.len() - 64].to_owned()).unwrap();
    for secret in [
        "must never run",
        "not exported",
        "private/example",
        "alert(1)",
    ] {
        assert!(!raw.contains(secret));
    }
    for n in [0, 1, 63, 64, bytes.len() - 1] {
        assert!(archive::decode(HistoryScope::ALL, &bytes[..n]).is_err());
    }
    let mut bad = bytes.clone();
    bad[32] ^= 1;
    assert!(archive::decode(HistoryScope::ALL, &bad).is_err());
    for corrupt in [
        raw.replacen("History 1", "History 2", 1),
        raw.replacen("text\"", "command\"", 1),
        raw.replacen("\"title\":", r#""id":"external","title":"#, 1),
        raw.replacen("visible", r#"visible\u0000"#, 1),
        format!("{raw}invalid\n"),
    ] {
        assert_ne!(raw, corrupt);
        assert!(archive::decode(HistoryScope::ALL, &seal(corrupt.into_bytes())).is_err());
    }
}

#[test]
fn macos_history_transfer_rejects_stale_export_cancelled_import_and_capacity_loss() {
    let (dir, host) = fixture();
    let p = seed_picture(&host);
    let no = AtomicBool::new(false);
    let stale = host.plan_history_export(dir.path()).unwrap();
    let path = stale.path().to_path_buf();
    put(&host, &ClipRecord::new_text("new", "fixture"));
    assert!(host.commit_history_transfer(stale, &no).is_err());
    assert!(!path.exists());
    let collision = host.plan_history_export(dir.path()).unwrap();
    let path = collision.path().to_path_buf();
    fs::write(&path, b"already here").unwrap();
    assert!(host.commit_history_transfer(collision, &no).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"already here");
    let file = export(&host, dir.path());
    let (_other_dir, other) = fixture();
    let library = other.inner.lock().paths.image_library.clone();
    let count = || fs::read_dir(&library).unwrap().count();
    let initial = count();
    let plan = other.plan_history_import(&file).unwrap();
    assert!(host.commit_history_transfer(plan, &no).is_err());
    let cancelled = AtomicBool::new(false);
    let plan = other.plan_history_import(&file).unwrap();
    assert!(plan
        .commit(&other, &cancelled, false, || {
            assert_eq!(count(), initial + 1);
            cancelled.store(true, Ordering::Release);
        })
        .is_err());
    assert_eq!(count(), initial);
    assert!(other.store().lock().list_clips().unwrap().is_empty());
    other.inner.lock().config.max_item_size = 1;
    let plan = other.plan_history_import(&file).unwrap();
    assert_eq!(plan.required_limit(false), Some(2));
    assert!(other.commit_history_transfer(plan, &no).is_err());
    assert_eq!(count(), initial);
    other.inner.lock().config.max_item_size = 2;
    let changed = other.plan_history_import(&file).unwrap();
    let existing = ClipRecord::new_text("do not remove", "fixture");
    put(&other, &existing);
    assert!(other.commit_history_transfer(changed, &no).is_err());
    assert_eq!(count(), initial);
    let kept = other.store().lock().list_clips().unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].id, existing.id);
    let stale = host.plan_history_export(dir.path()).unwrap();
    fs::write(p, b"not the same image").unwrap();
    assert!(host.commit_history_transfer(stale, &no).is_err());
    let skipped = host.plan_history_export(dir.path()).unwrap();
    assert_eq!((skipped.texts, skipped.images, skipped.skipped), (1, 0, 1));
    assert!(!fs::read_dir(dir.path()).unwrap().any(|v| v
        .unwrap()
        .path()
        .extension()
        .is_some_and(|e| e == "part")));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_history_transfer_refuses_redirected_files_and_unreviewed_directories() {
    use std::os::unix::fs::symlink;
    let (dir, source) = fixture();
    let (_target, host) = fixture();
    put(&source, &ClipRecord::new_text("local", "fixture"));
    let file = export(&source, dir.path());
    let link = dir.path().join("link.eaclip-history");
    symlink(&file, &link).unwrap();
    assert!(host.plan_history_import(&link).is_err());
    let cloud = dir.path().join("CloudStorage");
    fs::create_dir(&cloud).unwrap();
    assert!(source.plan_history_export(&cloud).is_err());
    let replaced = host.plan_history_import(&file).unwrap();
    fs::rename(&file, dir.path().join("old")).unwrap();
    fs::write(&file, b"new").unwrap();
    assert!(host
        .commit_history_transfer(replaced, &AtomicBool::new(false))
        .is_err());
    assert!(host.store().lock().list_clips().unwrap().is_empty());
    let folder = dir.path().join("reviewed");
    fs::create_dir(&folder).unwrap();
    let destination = source.plan_history_export(&folder).unwrap();
    fs::rename(&folder, dir.path().join("moved")).unwrap();
    fs::create_dir(&folder).unwrap();
    assert!(source
        .commit_history_transfer(destination, &AtomicBool::new(false))
        .is_err());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    assert_eq!(fs::read_dir(dir.path().join("moved")).unwrap().count(), 0);
}
