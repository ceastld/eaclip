use super::*;
use std::{fs, os::unix::fs::symlink};

const LEASE: u64 = 519;
fn peer(id: &str) -> Peer {
    serde_json::from_value(json!({
        "deviceId":id, "alias":"Desktop", "baseUrl":"",
        "certificateFingerprint":"b".repeat(64),"pairedCertificateFingerprint":"b".repeat(64),
        "lastSeenAtUtc":Utc::now(),"pairingAvailable":false,"paired":true,"online":false,
        "token":"fixture-token"
    }))
    .unwrap()
}
fn fixture() -> (tempfile::TempDir, HostState, NativeClipboardActionRequest) {
    crate::clipboard::force_headless(true);
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .join(".tmp");
    fs::create_dir_all(&base).unwrap();
    let dir = tempfile::tempdir_in(base).unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 29065).unwrap();
    {
        let mut inner = host.inner.lock();
        inner.host_hwnd = 108;
        inner.window_runtime_ready = true;
        inner.window_visible = true;
        inner.clipboard_web_view_ready = true;
        inner.ui.clipboard_route = "/clipboard".into();
        inner.config.mask_sensitive_text = false;
    }
    {
        let mut lan = host.lan.lock();
        lan.enabled = true;
        lan.discovered.insert("desk".into(), peer("desk"));
    }
    assert!(host.acquire_native_context_menu(LEASE, "clipboard"));
    let page = host.capture_native_clipboard_action(None).unwrap();
    (dir, host, page)
}

fn file_record(path: &Path) -> ClipRecord {
    let mut row = ClipRecord::new_text("not a path note", "private source");
    row.kind = ClipKind::FileClipItem;
    row.file_paths = vec![path.to_str().unwrap().into()];
    row.content_hash = hash_files(&row.file_paths);
    row.body_text = None;
    row
}

#[test]
fn macos_history_share_reviews_order_and_persists_only_confirmed_snapshots() {
    fn send<T: Send>() {}
    send::<MacHistoryShare>();
    let (dir, host, page) = fixture();
    let path = dir.path().join("one.txt");
    fs::write(&path, b"example").unwrap();
    let mut file = file_record(&path);
    file.file_paths.push(file.file_paths[0].clone());
    let picture = host.inner.lock().paths.image_library.join("image.png");
    fs::write(&picture, b"pixels").unwrap();
    let mut image = ClipRecord::new_text("description", "fixture");
    image.kind = ClipKind::ImageClipItem;
    image.image_path = Some(picture.to_str().unwrap().into());
    image.content_hash = crate::model::sha256_hex(b"pixels");
    let rows = [
        ClipRecord::new_text("first", "fixture"),
        file,
        image,
        ClipRecord::new_text("second", "fixture"),
    ];
    for row in &rows {
        host.store().lock().insert_clip(row, true).unwrap();
    }
    let ids = [3, 1, 2, 0].map(|i| rows[i].id.clone()).to_vec();
    assert!(host
        .macos_prepare_history_share(ids.clone(), page.clone(), LEASE)
        .is_err());
    let plan = MacHistoryShare::prepare(&host, ids, page, LEASE).unwrap();
    assert_eq!(plan.choices().len(), 1);
    assert!(plan.review(2).is_err());
    assert_eq!(plan.conversation_index("dm:desk"), Ok(0));
    assert_eq!(plan.conversation_index(ALL_CONVERSATION_ID), Ok(1));
    assert!(plan.conversation_index("dm:missing").is_err());
    assert!(plan.conversation_index("").is_err());
    let review = plan.review(0).unwrap().join("\n");
    assert!(review.contains("one.txt") && review.contains("desk") && review.contains("image.png"));
    assert!(!review.contains("second") && !review.contains(dir.path().to_str().unwrap()));
    assert_eq!(plan.content.bytes, 13);
    let payload = plan.persist(&host, 0, &AtomicBool::new(false)).unwrap();
    assert_eq!(payload["conversationId"], "dm:desk");
    assert_eq!(payload["text"], "second\n\nfirst");
    assert_eq!(payload["deliveries"][0]["totalBytes"], 13);
    assert_eq!(
        payload["deliveries"][0]["pairingBinding"],
        HostState::lan_pairing_binding(&peer("desk"))
    );
    assert!(!payload.to_string().contains("fixture-token"));
    let mut escaped = payload.clone();
    escaped["text"] = json!("\\".repeat(800 * 1024));
    assert!(check_request(&escaped).is_err());
    assert!(host
        .store()
        .lock()
        .has_lan_message(payload["id"].as_str().unwrap())
        .unwrap());
    fs::remove_file(path).unwrap();
    let staged = restage_lan_attachments(&payload);
    assert_eq!(
        snapshots(&staged).unwrap(),
        vec![b"example".to_vec(), b"pixels".to_vec()]
    );
    fs::write(&staged[0].1, b"changed").unwrap();
    assert!(snapshots(&staged).is_err());
    fs::remove_file(&staged[0].1).unwrap();
    symlink(&picture, &staged[0].1).unwrap();
    assert!(snapshots(&staged).is_err());
}

#[test]
fn macos_history_share_menu_binds_pairings_order_selection_and_mask() {
    let (_dir, host, page) = fixture();
    let row = ClipRecord::new_text("hello menu", "fixture");
    host.store().lock().insert_clip(&row, true).unwrap();
    let ids = vec![row.id.clone()];
    let capture = || MacHistoryRecipients::capture(&host, &page, LEASE, &ids);
    let plan = || MacHistoryShare::prepare(&host, ids.clone(), page.clone(), LEASE).unwrap();
    // Production entry points never expose the user's peers to a fixture.
    assert!(host.macos_history_recipients(&page, LEASE, &ids).is_none());
    let single = capture().unwrap();
    assert_eq!(single.review_index(&plan(), 0), Ok(0));
    assert!(single.review_index(&plan(), 1).is_err());
    let mut other = peer("second");
    other.alias = "Phone".into();
    other.device_kind = crate::lan_device::DeviceKind::Phone;
    other.online = true;
    host.lan.lock().discovered.insert(other.device_id.clone(), other);
    assert!(single.review_index(&plan(), 0).is_err());
    let menu = capture().unwrap();
    assert_eq!(menu.rows().next(), Some(("Phone", true, "phone")));
    assert_eq!(menu.review_index(&plan(), 1), Ok(1));
    assert_eq!(menu.review_index(&plan(), 2), Ok(2));
    assert!(menu.review_index(&plan(), 3).is_err());
    let mut wrong = plan();
    wrong.ids.push("other".into());
    assert!(menu.review_index(&wrong, 0).is_err());
    let mut wrong = plan();
    wrong.lease += 1;
    assert!(menu.review_index(&wrong, 0).is_err());
    host.lan.lock().discovered.get_mut("second").unwrap().online = false;
    assert!(menu.review_index(&plan(), 0).is_err());
    let menu = capture().unwrap();
    host.lan.lock().discovered.get_mut("second").unwrap().token = Some("new-fixture-token".into());
    assert!(menu.review_index(&plan(), 2).is_err());
    let mut menu = capture().unwrap();
    menu.deadline = Instant::now();
    assert!(menu.review_index(&plan(), 0).is_err());
    host.inner.lock().config.mask_sensitive_text = true;
    assert!(capture().is_none());
    host.inner.lock().config.mask_sensitive_text = false;
    assert!(host.release_native_context_menu(LEASE));
    assert!(capture().is_none());
}

#[test]
fn macos_history_share_menu_limits_group_and_uses_detailed_chooser_for_ambiguous_names() {
    let (_dir, host, page) = fixture();
    let row = ClipRecord::new_text("fixture", "fixture");
    host.store().lock().insert_clip(&row, true).unwrap();
    let ids = vec![row.id];
    let capture = || MacHistoryRecipients::capture(&host, &page, LEASE, &ids);
    let plan = || MacHistoryShare::prepare(&host, ids.clone(), page.clone(), LEASE).unwrap();
    host.lan.lock().discovered.insert("another".into(), peer("another"));
    assert!(capture().is_none());
    assert_eq!(plan().choices().len(), 3);
    for alias in ["desktop", " A", "foo\nbar", "a\u{202e}b", &"x".repeat(41)] {
        host.lan.lock().discovered.get_mut("another").unwrap().alias = alias.into();
        assert!(capture().is_none());
    }
    host.lan.lock().discovered.remove("another");
    for n in 2..=MENU_DEVICE_LIMIT + 1 {
        let id = format!("desk{n}");
        let mut p = peer(&id);
        p.alias = format!("Work {n}");
        host.lan.lock().discovered.insert(id, p);
        if n == 8 || n == 9 || n == MENU_DEVICE_LIMIT {
            let menu = capture().unwrap();
            assert_eq!(menu.rows().count(), n);
            assert_eq!(menu.review_index(&plan(), n - 1), Ok(n - 1));
            assert_eq!(menu.review_index(&plan(), n).is_ok(), n <= 8);
        }
    }
    assert!(capture().is_none());
    assert_eq!(plan().choices().len(), MENU_DEVICE_LIMIT + 1);
}

#[test]
fn macos_history_share_rechecks_device_set_pairing_mask_and_lease() {
    let (_dir, host, page) = fixture();
    let row = ClipRecord::new_text("fixture", "fixture");
    host.store().lock().insert_clip(&row, true).unwrap();
    let plan = || MacHistoryShare::prepare(&host, vec![row.id.clone()], page.clone(), LEASE);
    assert!(MacHistoryShare::prepare(&host, vec![row.id.clone(); 2], page.clone(), LEASE).is_err());
    let cancelled = AtomicBool::new(true);
    assert!(plan().unwrap().persist(&host, 0, &cancelled).is_err());
    let no = AtomicBool::new(false);
    let mut stale = plan().unwrap();
    stale.deadline = Instant::now();
    assert!(stale.persist(&host, 0, &no).is_err());
    let stale = plan().unwrap();
    host.lan.lock().discovered.get_mut("desk").unwrap().token = Some("another-token".into());
    assert!(stale.persist(&host, 0, &no).is_err());
    host.lan
        .lock()
        .discovered
        .insert("second".into(), peer("second"));
    let all = plan().unwrap();
    assert_eq!(all.choices().len(), 3);
    assert_ne!(all.choices()[0], all.choices()[1]);
    assert_eq!(all.targets(&host.lan.lock(), 2).unwrap().len(), 2);
    host.lan
        .lock()
        .discovered
        .insert("third".into(), peer("third"));
    assert!(all.persist(&host, 2, &no).is_err());
    let stale = plan().unwrap();
    host.lan.lock().enabled = false;
    assert!(stale.persist(&host, 0, &no).is_err());
    assert!(plan().is_err());
    host.lan.lock().enabled = true;
    let stale = plan().unwrap();
    host.inner.lock().config.mask_sensitive_text = true;
    assert!(stale.persist(&host, 0, &no).is_err());
    host.inner.lock().config.mask_sensitive_text = false;
    let stale = plan().unwrap();
    host.release_native_context_menu(LEASE);
    assert!(stale.persist(&host, 0, &no).is_err());
}

#[test]
fn macos_history_share_rejects_partial_batches_and_rolls_back_staging() {
    let (dir, host, page) = fixture();
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    fs::write(&a, b"one").unwrap();
    fs::write(&b, b"two").unwrap();
    let link = dir.path().join("link");
    symlink(&a, &link).unwrap();
    let cloud = dir.path().join("CloudStorage");
    fs::create_dir(&cloud).unwrap();
    fs::write(cloud.join("local"), b"no").unwrap();
    let mut row = file_record(&a);
    row.file_paths.push(b.to_str().unwrap().into());
    for n in 3..=10 {
        let path = dir.path().join(format!("file-{n}.txt"));
        fs::write(&path, b"data").unwrap();
        row.file_paths.push(path.to_str().unwrap().into());
    }
    host.store().lock().insert_clip(&row, true).unwrap();
    let ids = vec![row.id.clone()];
    let plan = || MacHistoryShare::prepare(&host, ids.clone(), page.clone(), LEASE);
    let no = AtomicBool::new(false);
    let outbox = host.lan.lock().lan_root.join("Outbox");
    let stale = plan().unwrap();
    let pages = stale.review(0).unwrap();
    assert_eq!(pages.len(), 2);
    assert!(pages[1].contains("file-10.txt"));
    fs::remove_file(&b).unwrap();
    fs::write(&b, b"new").unwrap();
    assert!(stale.persist(&host, 0, &no).is_err());
    assert_eq!(fs::read_dir(&outbox).unwrap().count(), 0);
    let stale = plan().unwrap();
    row.description = "updated".into();
    host.store().lock().save_clip(&row).unwrap();
    assert!(stale.persist(&host, 0, &no).is_err());
    assert_eq!(fs::read_dir(&outbox).unwrap().count(), 0);
    for invalid in [
        link,
        cloud.join("local"),
        dir.path().into(),
        dir.path().join("missing"),
    ] {
        row.file_paths[1] = invalid.to_str().unwrap().into();
        host.store().lock().save_clip(&row).unwrap();
        assert!(plan().is_err());
    }
    assert_eq!(fs::read_dir(&outbox).unwrap().count(), 0);
}
