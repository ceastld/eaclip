use super::*;

fn fixture() -> (tempfile::TempDir, HostState) {
    crate::clipboard::force_headless(true);
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.tmp/lan-received-history-tests");
    std::fs::create_dir_all(&root).unwrap();
    let directory = tempfile::tempdir_in(root).unwrap();
    let host = HostState::open(
        AppPaths::from_data_root(directory.path().join("host")),
        28965,
    )
    .unwrap();
    (directory, host)
}

fn prepare(host: &HostState, id: &str, files: &[(&str, &[u8])]) -> Value {
    let attachments: Vec<_> = files.iter().enumerate().map(|(index, (name, bytes))| json!({
        "id":format!("attachment{index}"), "name":name, "mimeType":"application/octet-stream",
        "sizeBytes":bytes.len(), "sha256":crate::lan::sha256_hex(bytes),
    })).collect();
    let request = json!({
        "id":id, "senderDeviceId":"peer", "senderAlias":"Laptop", "targetKind":"direct",
        "text":"", "createdAtUtc":Utc::now(), "attachments":attachments,
    });
    host.lan_prepare_inbound("peer", &request).unwrap();
    for (index, (_, bytes)) in files.iter().enumerate() {
        host.lan_upload_inbound(
            "peer",
            id,
            &format!("attachment{index}"),
            bytes,
            bytes.len() as i64,
        )
        .unwrap();
    }
    request
}

#[test]
fn lan_delete_messages_keeps_files_and_clip_history_and_acknowledges_retries_after_restart() {
    let (directory, host) = fixture();
    host.lan_config_update(&json!({"receivedFilesToHistory":true})).unwrap();
    let request = prepare(&host, "attached", &[("one.txt", b"hello")]);
    let receipt = host.lan_commit_inbound("peer", "attached").unwrap();
    let clip_id = receipt["historyItemId"].as_str().unwrap();
    let selection = json!({"conversationId":"dm:peer", "messageIds":["attached"]});
    assert_eq!(host.lan_delete_messages(&selection).unwrap()["deleted"], 1);
    drop(host);

    let reopened = HostState::open(
        AppPaths::from_data_root(directory.path().join("host")),
        28965,
    ).unwrap();
    assert_eq!(reopened.lan_prepare_inbound("peer", &request).unwrap()["alreadyCommitted"], true);
    assert_eq!(reopened.lan_commit_inbound("peer", "attached").unwrap()["delivered"], true);
    assert!(reopened.lan_commit_inbound("other", "attached").is_err());
    assert_eq!(reopened.lan_messages(&selection).unwrap(), json!([]));
    let clips = reopened.store().lock().list_clips().unwrap();
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0].id, clip_id);
    assert_eq!(std::fs::read(&clips[0].file_paths[0]).unwrap(), b"hello");
}

#[test]
fn lan_delete_messages_scopes_selection_and_stops_pending_deliveries() {
    let (_directory, host) = fixture();
    host.lan.lock().enabled = false;
    let store = host.store();
    for (id, conversation) in [("keep", "dm:peer"), ("remove", "dm:peer"), ("other", "dm:other")] {
        let payload = json!({
            "id":id, "conversationId":conversation, "direction":"incoming",
            "senderDeviceId":"peer", "text":id, "isRead":false,
        });
        store.lock().insert_lan_message(id, conversation, &payload.to_string()).unwrap();
    }
    let outgoing = json!({
        "id":"pending", "conversationId":"dm:peer", "direction":"outgoing",
        "deliveries":[{"id":"pending:peer", "status":"failed"}],
    });
    store.lock().insert_lan_message("pending", "dm:peer", &outgoing.to_string()).unwrap();
    let pending = Arc::new(AtomicBool::new(false));
    host.lan_cancels.lock().insert("pending".into(), pending.clone());
    assert_eq!(host.list_due_lan_delivery_ids(), ["pending:peer"]);
    host.drain_push_events();
    let selection = json!({
        "conversationId":"dm:peer", "messageIds":["remove","pending","remove","other","missing"],
    });
    assert_eq!(host.lan_delete_messages(&selection).unwrap(), json!({"ok":true, "deleted":2}));
    assert_eq!(host.lan_delete_messages(&selection).unwrap()["deleted"], 0);
    assert_eq!(host.lan_conversation_summary("dm:peer"), ("keep".to_owned(), 1, None));
    assert!(store.lock().has_lan_message("other").unwrap());
    assert!(pending.load(Ordering::Relaxed));
    assert!(host.list_due_lan_delivery_ids().is_empty());
    host.lan_outbox_deliver_delivery("pending:peer");
    assert!(host.lan_retry(&json!({"messageId":"pending"})).is_err());
    assert!(!store.lock().has_lan_message("pending").unwrap());
    let changes: Vec<_> = host.drain_push_events().into_iter()
        .filter(|(event, _)| event == crate::lan::SHARE_CHANGED_EVENT)
        .map(|(_, data)| data).collect();
    assert_eq!(changes, [json!({"conversationId":"dm:peer","deletedMessageIds":["remove","pending"]})]);
}

#[test]
fn lan_delete_messages_rejects_invalid_ids_and_rolls_back_the_entire_selection() {
    let (_directory, host) = fixture();
    let store = host.store();
    for id in ["first", "second"] {
        let payload = json!({"id":id, "direction":"incoming", "senderDeviceId":"peer"});
        store.lock().insert_lan_message(id, "dm:peer", &payload.to_string()).unwrap();
    }
    for ids in [json!([]), json!(["first", " "]), json!(["first", 2]), json!(vec!["first"; 501])] {
        assert!(host.lan_delete_messages(&json!({"conversationId":"dm:peer", "messageIds":ids})).is_err());
    }
    let db = rusqlite::Connection::open(host.inner.lock().paths.db.clone()).unwrap();
    db.execute_batch("CREATE TRIGGER fail_lan_delete BEFORE DELETE ON lan_message
        WHEN OLD.id='second' BEGIN SELECT RAISE(ABORT,'delete fixture failure'); END;").unwrap();
    host.drain_push_events();
    let selection = json!({"conversationId":"dm:peer", "messageIds":["first", "second"]});
    assert!(host.lan_delete_messages(&selection).unwrap_err().contains("delete fixture failure"));
    assert_eq!(host.lan_messages(&selection).unwrap().as_array().unwrap().len(), 2);
    assert!(!store.lock().has_deleted_lan_receipt("peer", "first").unwrap());
    assert!(!host.drain_push_events().iter().any(|(event, _)| event == crate::lan::SHARE_CHANGED_EVENT));
}

#[test]
fn lan_received_history_is_opt_in_and_persisted() {
    let (_directory, host) = fixture();
    assert_eq!(host.lan_status()["receivedFilesToHistory"], false);
    prepare(&host, "disabled", &[("one.txt", b"hello")]);
    let receipt = host.lan_commit_inbound("peer", "disabled").unwrap();
    assert_eq!(receipt["delivered"], true);
    assert_eq!(receipt["historyImportRequested"], false);
    assert!(host.store().lock().list_clips().unwrap().is_empty());
    host.lan_config_update(&json!({"receivedFilesToHistory":true}))
        .unwrap();
    let settings = host
        .lan
        .lock()
        .peers_path
        .parent()
        .unwrap()
        .join("settings.json");
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(settings).unwrap()).unwrap();
    assert_eq!(saved["receivedFilesToHistory"], true);
    let mut reloaded = host.lan.lock().clone();
    reloaded.received_files_to_history = false;
    reloaded.load_settings();
    assert!(reloaded.received_files_to_history);
    // Enabling later does not backfill old deliveries on a network retry.
    host.lan_commit_inbound("peer", "disabled").unwrap();
    assert!(host.store().lock().list_clips().unwrap().is_empty());
    let previous = host.lan_status();
    assert!(host
        .lan_config_update(
            &json!({"deviceAlias":"must not change", "receivedFilesToHistory":"yes"})
        )
        .is_err());
    assert_eq!(host.lan_status()["deviceAlias"], previous["deviceAlias"]);
}

#[test]
fn lan_received_history_groups_local_files_and_does_not_resurrect_deleted_items() {
    let (directory, host) = fixture();
    host.lan_config_update(&json!({"receivedFilesToHistory":true}))
        .unwrap();
    prepare(
        &host,
        "grouped",
        &[("one.txt", b"hello"), ("two.bin", b"world")],
    );
    let receipt = host.lan_commit_inbound("peer", "grouped").unwrap();
    assert_eq!(receipt["historyImportCompleted"], true);
    let id = receipt["historyItemId"].as_str().unwrap();
    let clip = host.store().lock().get_clip(id).unwrap();
    assert_eq!(clip.kind, ClipKind::FileClipItem);
    assert_eq!(clip.file_paths.len(), 2);
    assert_eq!(std::fs::read(&clip.file_paths[0]).unwrap(), b"hello");
    assert_eq!(std::fs::read(&clip.file_paths[1]).unwrap(), b"world");
    assert_eq!(clip.description, "局域网接收 · Laptop");
    assert!(clip
        .file_paths
        .iter()
        .all(|path| Path::new(path).is_absolute()));
    host.lan_commit_inbound("peer", "grouped").unwrap();
    assert_eq!(host.store().lock().list_clips().unwrap().len(), 1);
    host.delete_item(&json!({"id":id})).unwrap();
    let retried = host.lan_commit_inbound("peer", "grouped").unwrap();
    assert_eq!(retried["historyImportCompleted"], true);
    assert_eq!(retried["historyItemId"], id);
    assert!(host.store().lock().list_clips().unwrap().is_empty());
    assert!(host
        .lan_commit_inbound("different-peer", "grouped")
        .is_err());
    drop(host);
    let reopened = HostState::open(
        AppPaths::from_data_root(directory.path().join("host")),
        28965,
    )
    .unwrap();
    assert_eq!(
        reopened.lan_commit_inbound("peer", "grouped").unwrap()["historyImportCompleted"],
        true
    );
    assert!(reopened.store().lock().list_clips().unwrap().is_empty());
}

#[test]
fn lan_received_history_import_is_atomic_and_failed_import_can_retry() {
    let (_directory, host) = fixture();
    host.lan_config_update(&json!({"receivedFilesToHistory":true}))
        .unwrap();
    prepare(&host, "retry", &[("one.txt", b"hello")]);
    let db_path = host.inner.lock().paths.db.clone();
    let db = rusqlite::Connection::open(db_path).unwrap();
    // Fail the receipt write inside the same transaction as history insertion.
    db.execute_batch("CREATE TRIGGER fail_history_receipt BEFORE UPDATE ON lan_message WHEN NEW.id='retry' AND json_extract(NEW.payload,'$.historyImportCompleted')=1 BEGIN SELECT RAISE(ABORT,'receipt fixture failure'); END;").unwrap();
    let failed = host.lan_commit_inbound("peer", "retry").unwrap();
    assert_eq!(failed["delivered"], true);
    assert_eq!(failed["historyImportCompleted"], false);
    assert!(failed["historyImportError"]
        .as_str()
        .unwrap()
        .contains("receipt fixture failure"));
    assert!(
        host.store().lock().list_clips().unwrap().is_empty(),
        "receipt failure must roll back history insertion"
    );
    db.execute_batch("DROP TRIGGER fail_history_receipt;")
        .unwrap();
    let retried = host.lan_commit_inbound("peer", "retry").unwrap();
    assert_eq!(retried["historyImportCompleted"], true);
    assert!(retried.get("historyImportError").is_none());
    assert_eq!(host.store().lock().list_clips().unwrap().len(), 1);
}

#[test]
fn lan_received_history_rejects_nonlocal_changed_and_incomplete_files() {
    let (_directory, host) = fixture();
    let inbox = host.inner.lock().paths.inbox.clone();
    std::fs::create_dir_all(&inbox).unwrap();
    let file = inbox.join("file.txt");
    std::fs::write(&file, b"hello").unwrap();
    let mut payload = json!({
        "id":"validation", "senderDeviceId":"peer", "senderAlias":"Laptop", "status":"received",
        "attachments":[{"localPath":file, "status":"received", "sizeBytes":5, "sha256":crate::lan::sha256_hex(b"hello")}],
    });
    assert!(received_file_clip(&payload, &inbox).is_ok());
    payload["attachments"][0]["status"] = json!("pending");
    assert!(received_file_clip(&payload, &inbox).is_err());
    payload["attachments"][0]["status"] = json!("received");
    std::fs::write(&file, b"other").unwrap();
    assert!(received_file_clip(&payload, &inbox)
        .unwrap_err()
        .contains("校验失败"));
    payload["attachments"][0]["localPath"] = json!("remote/file.txt");
    assert!(received_file_clip(&payload, &inbox)
        .unwrap_err()
        .contains("绝对路径"));
}
