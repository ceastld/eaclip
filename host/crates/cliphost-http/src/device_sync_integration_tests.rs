//! Real TLS on loopback, with isolated stores and a simulated clipboard writer.
//! No discovery broadcasts, firewall changes, production data or desktop writes.
use crate::{event_bus, lan_tls, HttpState};
use cliphost_core::{
    clipboard_sync::{SyncEvent, SyncKind},
    paths::AppPaths,
    HostState,
};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

#[derive(Clone)]
struct Wire {
    port: u16,
    fingerprint: String,
    origin: String,
    authorization: String,
}
impl Wire {
    async fn post(&self, body: Value) -> (u16, Value) {
        let wire = self.clone();
        tokio::task::spawn_blocking(move || {
            cliphost_core::lan::https_post_json_status(
                "127.0.0.1",
                wire.port,
                "/cliplink/device-sync/v1/events",
                &wire.fingerprint,
                &body,
                &[
                    ("X-ClipLink-Device", &wire.origin),
                    ("Authorization", &wire.authorization),
                ],
            )
        })
        .await
        .unwrap()
        .unwrap()
    }
    async fn media(&self, id: &str, bytes: Vec<u8>) -> Result<u16, String> {
        let wire = self.clone();
        let path = format!("/cliplink/device-sync/v1/events/{id}/media");
        tokio::task::spawn_blocking(move || {
            cliphost_core::lan::https_put_bytes(
                "127.0.0.1",
                wire.port,
                &path,
                &wire.fingerprint,
                &bytes,
                "application/octet-stream",
                &[
                    ("X-ClipLink-Device", &wire.origin),
                    ("Authorization", &wire.authorization),
                ],
            )
        })
        .await
        .unwrap()
    }
    fn text(&self, id: &str, seq: u64, text: &str) -> Value {
        json!(SyncEvent::text(
            id.into(),
            self.origin.clone(),
            seq,
            text.into()
        ))
    }
    fn image(&self, id: &str, seq: u64, bytes: &[u8]) -> Value {
        json!(SyncEvent {
            message_type: "clipboard".into(),
            version: 1,
            event_id: id.into(),
            origin_device_id: self.origin.clone(),
            origin_seq: seq,
            kind: SyncKind::Image,
            sha256: cliphost_core::model::sha256_hex(bytes),
            text: None,
            image: Some(cliphost_core::clipboard_sync::validate_image(bytes).unwrap()),
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn device_sync_loopback_tls_types_actions_retry_and_revocation() {
    cliphost_core::force_headless(true);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors().nth(3).unwrap().join(".tmp/device-sync-http-tests");
    std::fs::create_dir_all(&root).unwrap();
    let directory = tempfile::tempdir_in(root).unwrap();
    let a = HostState::open(AppPaths::from_data_root(directory.path().join("a")), 29065).unwrap();
    let b = HostState::open(AppPaths::from_data_root(directory.path().join("b")), 29066).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    assert!(address.ip().is_loopback());
    let port = address.port();
    b.lan_config_update(&json!({"enabled":true, "port":port}))
        .unwrap();
    let a_info = a.lan_info();
    let pairing = b
        .lan_accept_inbound_pair_from(
            &json!({
                "deviceId":a.sync_device_id(), "alias":"Windows A",
                "baseUrl":"https://127.0.0.1:29999",
                "certificateFingerprint":a_info["certificateFingerprint"],
                "tokenForReceiver":cliphost_core::lan::create_token(),
                "pairingCode":b.lan_status()["pairingCode"]["code"],
            }),
            Some("127.0.0.1"),
        )
        .unwrap();
    let wire = Wire {
        port,
        origin: a.sync_device_id(),
        fingerprint: b.lan_info()["certificateFingerprint"]
            .as_str()
            .unwrap()
            .into(),
        authorization: format!("Bearer {}", pairing["tokenForRequester"].as_str().unwrap()),
    };
    let enable = json!({"enabled":true,"textEnabled":true,"imageEnabled":false});
    if cfg!(target_os = "macos") {
        // A real paired peer must never gain access from saved preferences,
        // a bridge call, or a native switch without a monitoring session.
        assert_eq!(b.device_sync_status()["enabled"], false);
        assert!(b.device_sync_config_update(&json!({"enabled":true})).is_err());
        assert!(b.device_sync_interactive_update(&json!({"enabled":true})).is_err());
    } else {
        b.device_sync_config_update(&enable).unwrap();
    }
    let writes = Arc::new(AtomicUsize::new(0));
    let counter = writes.clone();
    b.set_clipboard_ui_runner(move |job| {
        counter.fetch_add(1, Ordering::SeqCst);
        job()
    });
    let server = tokio::spawn(lan_tls::serve_lan_https_listener(
        HttpState {
            host: b.clone(),
            events: event_bus(),
        },
        listener,
    ));
    struct AbortServer(tokio::task::JoinHandle<std::io::Result<()>>);
    impl Drop for AbortServer {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let _server = AbortServer(server);

    let event = wire.text("tls-text", 1, "  原文\r\n😀  ");
    let mut unauthorized = wire.clone();
    unauthorized.authorization = format!("Bearer {}", cliphost_core::lan::create_token());
    assert_eq!(unauthorized.post(event.clone()).await.0, 401);
    assert_eq!(writes.load(Ordering::SeqCst), 0);
    let (code, ack) = wire.post(event.clone()).await;
    if cfg!(target_os = "macos") {
        assert_eq!(code, 401, "{ack}");
        assert_eq!(writes.load(Ordering::SeqCst), 0);
        assert_eq!(b.device_sync_status()["enabled"], false);
        return;
    }
    assert_eq!(code, 200, "{ack}");
    assert_eq!(ack["clipboard"], "applied");
    assert_eq!(writes.load(Ordering::SeqCst), 1);
    assert_eq!(wire.post(event).await.1, ack);
    assert_eq!(
        writes.load(Ordering::SeqCst),
        1,
        "retry must not rewrite the clipboard"
    );
    let detail = b.detail(&json!({"id":ack["historyId"]})).unwrap();
    assert_eq!(detail["bodyText"], "  原文\r\n😀  ");

    let image = include_bytes!("../../../../ui-design/assets/clip-main-thumbnail.png").to_vec();
    let event = wire.image("tls-image", 2, &image);
    let (code, rejected) = wire.post(event.clone()).await;
    assert_eq!(
        code, 409,
        "images can be disabled independently: {rejected}"
    );
    assert!(rejected["detail"].as_str().unwrap().contains("disabled"));
    assert_eq!(writes.load(Ordering::SeqCst), 1);
    b.device_sync_config_update(&json!({"imageEnabled":true}))
        .unwrap();
    assert_eq!(wire.post(event.clone()).await.1["status"], "pendingMedia");
    assert_eq!(wire.media("tls-image", image.clone()).await.unwrap(), 200);
    let (_, image_ack) = wire.post(event).await;
    assert_eq!(image_ack["clipboard"], "applied");
    assert_eq!(writes.load(Ordering::SeqCst), 2);
    assert_eq!(
        b.detail(&json!({"id":image_ack["historyId"]})).unwrap()["kind"],
        "ImageClipItem"
    );

    b.device_sync_config_update(&json!({"deviceId":wire.origin, "applyClipboard":false}))
        .unwrap();
    let (_, both_effects) = wire
        .post(wire.text("legacy-action", 3, "keep history and clipboard"))
        .await;
    assert_eq!(both_effects["history"], "saved");
    assert_eq!(both_effects["clipboard"], "applied");
    assert_eq!(writes.load(Ordering::SeqCst), 3);

    assert_eq!(
        wire.post(wire.image("revoked-image", 4, &image)).await.1["status"],
        "pendingMedia"
    );
    b.device_sync_config_update(&json!({"enabled":false}))
        .unwrap();
    let rejected = wire.media("revoked-image", image).await.unwrap_err();
    assert!(rejected.contains("401 Unauthorized") && rejected.contains("disabled"));
    assert_eq!(
        writes.load(Ordering::SeqCst),
        3,
        "disabling sync invalidates an in-flight image"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn account_devices_direct_tls_without_pair_code_and_logout() {
    cliphost_core::force_headless(true);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors().nth(3).unwrap().join(".tmp/device-sync-http-tests");
    std::fs::create_dir_all(&root).unwrap();
    let directory = tempfile::tempdir_in(root).unwrap();
    let mut hosts = vec![];
    let mut servers = tokio::task::JoinSet::new();
    let writes = Arc::new(AtomicUsize::new(0));
    for (name, port) in [("a", 29071), ("b", 29072)] {
        let paths = AppPaths::from_data_root(directory.path().join(name));
        let peers = paths.configs.join("LanShare").join("peers.json");
        let host = HostState::open(paths, port).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        host.lan_config_update(&json!({"enabled":true,"port":port}))
            .unwrap();
        let count = writes.clone();
        host.set_clipboard_ui_runner(move |job| {
            count.fetch_add(1, Ordering::SeqCst);
            job()
        });
        servers.spawn(lan_tls::serve_lan_https_listener(
            HttpState {
                host: host.clone(),
                events: event_bus(),
            },
            listener,
        ));
        hosts.push((host, peers));
    }
    let a = &hosts[0].0;
    let b = &hosts[1].0;
    let (left, right) = (a.clone(), b.clone());
    let token = tokio::task::spawn_blocking(move || left.link_account_loopback_for_test(&right))
        .await
        .unwrap();
    let wire = Wire {
        port: b.lan_port(),
        origin: a.sync_device_id(),
        fingerprint: b.lan_info()["certificateFingerprint"]
            .as_str()
            .unwrap()
            .into(),
        authorization: format!("Bearer {token}"),
    };
    for (host, path) in &hosts {
        assert_eq!(host.lan_peers()[0]["accountLinked"], true);
        let saved: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(saved, json!([]));
    }
    let event = wire.text("account-text", 1, "同账号直连");
    assert!(a.account_text_for_test(&b.sync_device_id(), 1).is_none());
    assert!(b.lan_info().get("accountKey").is_none());
    assert_eq!(wire.post(event.clone()).await.0, 401);
    assert_eq!(writes.load(Ordering::SeqCst), 0);
    for (host, _) in &hosts {
        host.lan_config_update(&json!({"accountSyncEnabled":true}))
            .unwrap();
    }
    let captured = a.account_text_for_test(&b.sync_device_id(), 2);
    let expected_writes = if cfg!(target_os = "macos") {
        // Account-level opt-in also cannot replace the Mac session grant.
        assert!(captured.is_none());
        assert_eq!(wire.post(event).await.0, 401);
        0
    } else {
        let (code, ack) = wire.post(captured.unwrap()).await;
        assert_eq!(code, 200, "{ack}");
        assert_eq!(ack["clipboard"], "applied");
        assert_eq!(
            b.detail(&json!({"id":ack["historyId"]})).unwrap()["bodyText"],
            "同账号直连 2"
        );
        1
    };
    assert_eq!(writes.load(Ordering::SeqCst), expected_writes);
    b.lan_config_update(&json!({"accountSyncEnabled":false}))
        .unwrap();
    assert_eq!(wire.post(wire.text("off", 2, "disabled")).await.0, 401);
    b.lan_config_update(&json!({"accountSyncEnabled":true}))
        .unwrap();
    b.logout_devices_for_test();
    assert_eq!(b.lan_peers(), json!([]));
    assert_eq!(b.lan_status()["accountDevices"], json!([]));
    assert_eq!(
        wire.post(wire.text("after-logout", 3, "expired")).await.0,
        401
    );
    assert_eq!(writes.load(Ordering::SeqCst), expected_writes);
    a.lan_config_update(&json!({"accountBlock":b.sync_device_id()}))
        .unwrap();
    assert_eq!(a.lan_status()["accountDevices"][0]["blocked"], true);
    assert_eq!(a.lan_peers(), json!([]));
    assert!(a.account_text_for_test(&b.sync_device_id(), 3).is_none());
}
