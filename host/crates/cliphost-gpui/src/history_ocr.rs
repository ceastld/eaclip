//! One background consumer. Queue identifiers only, never decoded images.
use super::{broadcast, Arc, Duration, HostEvent, HostState};
#[cfg(windows)]
use rustshot::embedded::HistoryOcr;
use std::collections::VecDeque;
use tokio::time::{sleep_until, Instant};

#[derive(Default)]
struct Pending {
    ids: VecDeque<String>,
    reload: bool,
}

impl Pending {
    fn observe(&mut self, event: HostEvent) {
        if event.name == "nativeRefreshRequired" {
            self.reload = true;
        } else if event.name == "clipChanged" {
            if event.data["op"] == "reload" && event.data.get("usedId").is_none() {
                self.reload = true;
            }
            if let Some(items) = event.data["items"].as_array() {
                for item in items.iter().rev() {
                    if item["kind"] == "ImageClipItem" {
                        if let Some(id) = item["id"].as_str() {
                            self.ids.retain(|old| old != id);
                            self.ids.push_front(id.to_owned());
                        }
                    }
                }
            }
        }
    }
}

#[cfg(windows)]
pub(super) async fn run(host: Arc<HostState>, events: broadcast::Receiver<HostEvent>) {
    tokio::time::sleep(Duration::from_secs(2)).await;
    let Ok(Some(session)) = tokio::task::spawn_blocking(HistoryOcr::start).await else {
        tracing::info!("Clipboard image search indexing requires a Windows OCR language pack");
        return;
    };
    consume(&host, events, Arc::new(session), std::future::pending()).await;
}

#[cfg(target_os = "macos")]
pub(super) async fn run(host: Arc<HostState>, events: broadcast::Receiver<HostEvent>) {
    let mut sessions = cliphost_core::clipboard::macos_history_ocr_sessions();
    loop {
        // While disabled, do not poll, read history or run Vision. Backfill
        // from the current DB instead of replaying events from a prior grant.
        let Some(epoch) = sessions
            .wait_for(Option::is_some)
            .await
            .ok()
            .and_then(|s| *s)
        else {
            return;
        };
        let paused = async {
            let _ = sessions.changed().await;
        };
        if !consume(&host, events.resubscribe(), epoch, paused).await {
            return;
        }
    }
}

// Return true only when the caller should wait for another recording
// session. Finish awaiting a blocking job before starting a new one.
async fn consume(
    host: &Arc<HostState>,
    mut events: broadcast::Receiver<HostEvent>,
    #[cfg(windows)] session: Arc<HistoryOcr>,
    #[cfg(target_os = "macos")] session: u64,
    paused: impl std::future::Future<Output = ()>,
) -> bool {
    tokio::pin!(paused);
    let mut pending = Pending {
        reload: true,
        ..Default::default()
    };
    let mut next = Instant::now();
    let mut last_refresh = Instant::now();
    let mut changed = false;
    loop {
        tokio::select! {
            _ = &mut paused => return true,
            event = events.recv() => {
                match event {
                    Ok(event) => pending.observe(event),
                    Err(broadcast::error::RecvError::Lagged(_)) => pending.reload = true,
                    Err(broadcast::error::RecvError::Closed) => return false,
                }
            }
            _ = sleep_until(next), if pending.reload || !pending.ids.is_empty() => {
                let state = host.clone();
                if pending.reload {
                    pending.reload = false;
                    match tokio::task::spawn_blocking(move || {
                        #[cfg(windows)]
                        { state.pending_history_ocr_ids() }
                        #[cfg(target_os = "macos")]
                        { state.pending_macos_history_ocr_ids(session) }
                    }).await {
                        Ok(Ok(ids)) => pending.ids = ids.into(),
                        _ => tracing::warn!("Could not load pending clipboard OCR jobs"),
                    }
                    continue;
                }
                let Some(id) = pending.ids.pop_front() else { continue };
                #[cfg(windows)]
                let ocr = session.clone();
                let result = tokio::task::spawn_blocking(move || {
                    #[cfg(windows)]
                    { state.index_history_image(&id, |bytes| ocr.recognize(bytes).ok()) }
                    #[cfg(target_os = "macos")]
                    { state.index_macos_history_image(session, &id, rustshot::macos_editor::recognize_for_index) }
                }).await;
                match result {
                    Ok(Ok(saved)) => changed |= saved,
                    _ => tracing::warn!("Could not update the clipboard image search index"),
                }
                if changed && (pending.ids.is_empty() || last_refresh.elapsed() >= Duration::from_secs(2)) {
                    host.refresh_history_ocr_search();
                    last_refresh = Instant::now();
                    changed = false;
                }
                // Yield between backfill images. No polling timer while idle.
                next = Instant::now() + Duration::from_millis(150);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[cfg(windows)]
    #[test]
    fn history_ocr_can_probe_and_release_winrt_on_a_fresh_worker() {
        let Some(session) = std::thread::spawn(HistoryOcr::start).join().unwrap() else {
            return;
        };
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(100, 100)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        std::thread::spawn(move || {
            for _ in 0..2 {
                assert!(session.recognize(bytes.get_ref()).unwrap().is_empty());
            }
        })
        .join()
        .unwrap();
    }

    #[cfg(all(windows, debug_assertions))]
    #[test]
    fn history_ocr_reads_only_managed_verified_images_and_caches_results() {
        use cliphost_core::{
            model::{sha256_hex, ClipKind, ClipRecord},
            paths::AppPaths,
            AppStore,
        };
        use std::fs;
        cliphost_core::force_headless(true);
        let parent = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .unwrap()
            .join(".tmp");
        fs::create_dir_all(&parent).unwrap();
        let root = tempfile::tempdir_in(parent).unwrap();
        let paths = AppPaths::from_data_root(root.path().to_path_buf());
        paths.ensure().unwrap();
        let bytes = b"only a fixture";
        let db = AppStore::open(&paths.db).unwrap();
        let insert = |path: std::path::PathBuf, hash: &str| {
            fs::write(&path, bytes).unwrap();
            let mut item = ClipRecord::new_text("", "fixture");
            item.kind = ClipKind::ImageClipItem;
            item.image_path = Some(path.to_string_lossy().into_owned());
            item.content_hash = hash.to_owned();
            db.insert_clip(&item, true).unwrap();
            item.id
        };
        let good = insert(paths.image_temp.join("good.png"), &sha256_hex(bytes));
        let stale = insert(paths.image_temp.join("stale.png"), &sha256_hex(b"old"));
        let outside = insert(root.path().join("outside.png"), &sha256_hex(bytes));
        drop(db);
        let host = HostState::open_isolated_visual(paths, 29065).unwrap();
        for id in [&outside, &stale] {
            assert!(!host
                .index_history_image(id, |_| panic!("unexpected OCR"))
                .unwrap());
        }
        assert!(!host.index_history_image(&good, |_| None).unwrap());
        assert!(host.pending_history_ocr_ids().unwrap().contains(&good));
        assert!(host
            .index_history_image(&good, |input| {
                assert_eq!(input, bytes);
                Some("图 片 测 试".into())
            })
            .unwrap());
        assert!(!host
            .index_history_image(&good, |_| panic!("repeated OCR"))
            .unwrap());
        let page = host
            .search_items(&json!({"webSessionId":"test", "query":"图片测试"}))
            .unwrap();
        assert_eq!(page["items"][0]["id"], good);
    }

    #[test]
    fn history_ocr_prioritizes_new_images_and_ignores_usage_and_search_refreshes() {
        let mut pending = Pending::default();
        pending.ids.push_back("older".into());
        for data in [
            json!({"items":[{"id":"latest","kind":"ImageClipItem"},{"id":"text","kind":"TextClipItem"}]}),
            json!({"items":[{"id":"latest","kind":"ImageClipItem"}]}),
            json!({"op":"reload","usedId":"text"}),
            json!({"ts":123}),
        ] {
            pending.observe(HostEvent {
                name: "clipChanged".into(),
                data,
            });
        }
        assert!(!pending.reload);
        assert_eq!(pending.ids, ["latest", "older"]);
        pending.observe(HostEvent {
            name: "clipChanged".into(),
            data: json!({"op":"reload"}),
        });
        assert!(pending.reload);
    }
}
