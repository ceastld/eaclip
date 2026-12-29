use super::*;
use std::sync::atomic::AtomicUsize;
use tokio::io::AsyncWriteExt;

struct Peer {
    mode: AtomicUsize,
    calls: Mutex<Vec<String>>,
    entered: tokio::sync::Notify,
    release: tokio::sync::Notify,
    cancelled: tokio::sync::Notify,
}

async fn fixture() -> (tempfile::TempDir, HostState, Arc<Peer>, tokio::task::JoinHandle<()>, tokio::task::JoinHandle<Result<(), String>>) {
    crate::clipboard::force_headless(true);
    let dir = tempfile::tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("BetterClipTauri")), 28965).unwrap();
    host.favor_folder_create(&json!({"name":"Protected home"})).unwrap();
    let peer = Arc::new(Peer { mode: AtomicUsize::new(0), calls: Mutex::new(Vec::new()),
        entered: tokio::sync::Notify::new(), release: tokio::sync::Notify::new(),
        cancelled: tokio::sync::Notify::new() });
    let (server, mut client) = tokio::io::duplex(65536);
    let serving = tokio::spawn(crate::quicker_rpc::serve(server, host.quicker_rpc(), "fixture",
        Arc::new(crate::pipe_rpc::StopSignal::default()), Arc::new(|_| None)));
    let control = peer.clone();
    let responding = tokio::spawn(async move {
        while let Ok(Some(request)) = crate::quicker_rpc::read_message(&mut client).await {
            if request.type_name == "cancel" { control.cancelled.notify_one(); continue; }
            if request.type_name != "request" { continue; }
            let method = request.method.as_deref().unwrap();
            let mut reply = request.clone();
            reply.type_name = "response".into();
            reply.method = None;
            if method == "quicker.ping" { reply.payload = Some(json!("pong")); }
            else {
                control.calls.lock().push(method.into());
                let mode = control.mode.load(Ordering::SeqCst);
                if mode == 3 { control.entered.notify_one(); control.release.notified().await; }
                // Withhold the response while still reading the caller's cancellation.
                if mode == 4 { continue; }
                if mode == 2 { reply = crate::pipe_rpc::PipeRpcMessage::error(request.id, "fixture", "browser failed"); }
                else { reply.payload = Some(match method {
                    "quicker.evaluateExpression" => json!("true"),
                    "quicker.getCurrentBrowserTab" if mode == 1 => Value::Null,
                    "quicker.getCurrentBrowserTab" => json!({"Title":" 页面中文 ", "Url":" https://example.test/?x=1&y=中文 ", "Icon":" icon-data "}),
                    "quicker.getAllBrowserTabs" if mode == 1 => json!([]),
                    "quicker.getAllBrowserTabs" => json!((0..12).map(|i| json!({"Title":format!("Tab {i}"),"Url":format!("https://example.test/{i}"),"Icon":"tab-icon"})).chain([json!({"Url":" "})]).collect::<Vec<_>>()),
                    _ => panic!("unexpected callback: {method}"),
                }); }
            }
            if client.write_all(&crate::pipe_rpc::encode_frame(&reply).unwrap()).await.is_err() { break; }
        }
    });
    tokio::time::timeout(Duration::from_secs(2), async {
        while host.quicker_rpc.select().is_none() { tokio::time::sleep(Duration::from_millis(5)).await; }
    }).await.unwrap();
    (dir, host, peer, responding, serving)
}

fn tabs_menu(host: &HostState, parent: &str) -> (String, String) {
    {
        let mut inner = host.inner.lock();
        inner.extras.favor_menu.default_favorite1 = parent.into();
        inner.extras.menu_global.show_adder_menu_item = true;
        inner.extras.menu_global.quick_load_submenu = false;
        inner.extras.menu_global.max_single_load_count = 5;
    }
    let created = host.menu_create_session("favor");
    let session = created["sessionId"].as_str().unwrap().to_string();
    let adder = created["root"]["items"].as_array().unwrap().iter().find(|n| n["role"] == "favor-add").unwrap();
    assert_eq!(adder["payload"]["parentId"], parent);
    let children = host.menu_nodes(&session, adder["id"].as_str().unwrap()).unwrap();
    let node = children["items"].as_array().unwrap().iter().find(|n| n["role"] == "favor-add-open-tabs").unwrap();
    (session, node["id"].as_str().unwrap().to_string())
}

#[tokio::test]
async fn collect_link_uses_current_browser_page_and_rejects_unavailable_results() {
    let (_dir, host, peer, responding, serving) = fixture().await;
    // A slow browser must not prevent window-state changes.
    peer.mode.store(3, Ordering::SeqCst);
    let testing = host.clone();
    let collect = tokio::task::spawn_blocking(move || testing.execute_verb("collect link --title ignored --data ignored"));
    tokio::time::timeout(Duration::from_secs(2), peer.entered.notified()).await.unwrap();
    let testing = host.clone();
    let responsive = tokio::time::timeout(Duration::from_secs(1), tokio::task::spawn_blocking(move || {
        testing.apply_window_action("setPinned", true);
    })).await;
    peer.release.notify_one();
    responsive.unwrap().unwrap();
    let result = collect.await.unwrap().unwrap();
    let draft_id = result["draftId"].as_str().unwrap();
    let draft = host.collect_get(&json!({"draftId": draft_id})).unwrap();
    assert_eq!(draft["detail"]["kind"], "LinkClipItem");
    assert_eq!(draft["detail"]["title"], "页面中文");
    assert_eq!(draft["detail"]["linkUrl"], "https://example.test/?x=1&y=中文");
    let store = host.inner.lock().store.clone();
    let parent = store.lock().list_favors().unwrap()[0].id.clone();
    assert!(store.lock().list_clips().unwrap().is_empty());
    host.collect_commit(&json!({"draftId": draft_id, "parentId": parent, "title": "Saved page", "content": "must not replace URL"})).unwrap();
    let saved = store.lock().get_favor(draft["detail"]["id"].as_str().unwrap()).unwrap();
    assert_eq!(saved.body_text.as_deref(), Some("https://example.test/?x=1&y=中文"));
    assert_eq!(saved.icon, "icon-data");
    assert_eq!(saved.name, "Saved page");

    let navigation = host.inner.lock().ui.pending_nav.clone();
    for (mode, expected) in [(1, crate::browser::UNAVAILABLE), (2, "browser failed")] {
        peer.mode.store(mode, Ordering::SeqCst);
        let testing = host.clone();
        let error = tokio::task::spawn_blocking(move || testing.execute_verb("collect link")).await.unwrap().unwrap_err();
        assert!(error.contains(expected), "{error}");
        assert!(host.collect_drafts.lock().is_empty());
        assert_eq!(host.inner.lock().ui.pending_nav, navigation);
        assert_eq!(store.lock().list_favors().unwrap().len(), 2);
    }
    assert_eq!(*peer.calls.lock(), ["quicker.getCurrentBrowserTab"; 3]);
    responding.abort();
    let _ = responding.await;
    serving.await.unwrap().unwrap();
}

#[tokio::test]
async fn browser_callbacks_populate_favorites_and_tabs() {
    let (_dir, host, peer, responding, serving) = fixture().await;
    let testing = host.clone();
    let control = peer.clone();
    tokio::task::spawn_blocking(move || {
        let folder = testing.favor_folder_create(&json!({"name":"Browser fixture"})).unwrap();
        let parent = folder["id"].as_str().unwrap();
        let item = testing.favor_add_link(&json!({"parentId":parent})).unwrap();
        assert_eq!(item["title"], "页面中文");
        assert_eq!(item["linkUrl"], "https://example.test/?x=1&y=中文");
        let store = testing.inner.lock().store.clone();
        assert_eq!(store.lock().get_favor(item["id"].as_str().unwrap()).unwrap().icon, "icon-data");
        let (session, node) = tabs_menu(&testing, parent);
        let first = testing.menu_nodes(&session, &node).unwrap();
        assert_eq!(first["items"].as_array().unwrap().len(), 5);
        assert_eq!(first["items"][0]["icon"], "tab-icon");
        assert_eq!(first["items"][0]["payload"]["parentId"], parent);
        let calls = control.calls.lock().len();
        let second = testing.menu_nodes_ex(&session, &node, "children", Some("more")).unwrap();
        assert_eq!(second["items"][0]["title"], "Tab 5");
        assert_eq!(control.calls.lock().len(), calls, "pagination reuses the same tab snapshot");
        testing.menu_invoke(&session, first["items"][0]["id"].as_str().unwrap(), &json!({})).unwrap();
        let saved = store.lock().get_favor(parent).unwrap();
        assert_eq!(saved.children.len(), 2);
        let links = saved.children.iter().map(|id| store.lock().get_favor(id).unwrap()).collect::<Vec<_>>();
        let saved_tab = links.iter().find(|item| item.body_text.as_deref()==Some("https://example.test/0")).unwrap();
        assert_eq!(saved_tab.icon, "tab-icon", "invoking a browser tab must persist its displayed favicon");
        control.mode.store(1, Ordering::SeqCst);
        assert!(testing.favor_add_link(&json!({"parentId":parent})).is_err());
        assert_eq!(store.lock().get_favor(parent).unwrap().children.len(), 2);
        let empty = testing.menu_nodes(&session, &node).unwrap();
        assert_eq!(empty["items"][0]["role"], "favor-add-open-tabs-empty");
        control.mode.store(2, Ordering::SeqCst);
        let failed = testing.menu_nodes(&session, &node).unwrap();
        assert!(failed["items"][0]["description"].as_str().unwrap().contains("browser failed"));
        assert!(testing.favor_add_link(&json!({"parentId":parent})).unwrap_err().contains("browser failed"));
        let calls = control.calls.lock().len();
        testing.favor_add_link(&json!({"parentId":parent,"url":"https://manual.test"})).unwrap();
        assert_eq!(control.calls.lock().len(), calls, "explicit link needs no extension");
    }).await.unwrap();
    responding.abort();
    let _ = responding.await;
    serving.await.unwrap().unwrap();
}

#[tokio::test]
async fn browser_wait_does_not_lock_host_and_closed_menu_discards_response() {
    let (_dir, host, peer, responding, serving) = fixture().await;
    let testing = host.clone();
    let (session, node, parent) = tokio::task::spawn_blocking(move || {
        let folder = testing.favor_folder_create(&json!({"name":"Waiting browser"})).unwrap();
        let parent = folder["id"].as_str().unwrap().to_string();
        let (session, node) = tabs_menu(&testing, &parent);
        (session, node, parent)
    }).await.unwrap();
    peer.mode.store(3, Ordering::SeqCst);
    let testing = host.clone();
    let menu_id = session.clone();
    let load = tokio::task::spawn_blocking(move || testing.menu_nodes(&menu_id, &node));
    peer.entered.notified().await;
    let testing = host.clone();
    let responsive = tokio::time::timeout(Duration::from_secs(1), tokio::task::spawn_blocking(move || {
        testing.apply_window_action("setPinned", true);
        assert!(testing.menu_nodes(&session, "root").is_ok());
        testing.menu_close_session(&session)
    })).await;
    peer.release.notify_one();
    assert!(responsive.unwrap().unwrap());
    assert_eq!(load.await.unwrap().unwrap_err(), "Session not found");
    let testing = host.clone();
    let old_parent = parent.clone();
    let add = tokio::task::spawn_blocking(move || testing.favor_add_link(&json!({"parentId":old_parent})));
    peer.entered.notified().await;
    host.favor_delete(&json!({"id":parent})).unwrap();
    peer.release.notify_one();
    assert!(add.await.unwrap().unwrap_err().contains("Favorite folder not found"));
    peer.mode.store(4, Ordering::SeqCst);
    let testing = host.clone();
    let failure = tokio::task::spawn_blocking(move || testing.favor_add_link(&json!({}))).await.unwrap().unwrap_err();
    assert!(failure.contains("超时"));
    // Do not drop the peer while the timeout's cancellation is still queued:
    // that races read EOF against a broken-pipe write during fixture teardown.
    tokio::time::timeout(Duration::from_secs(2), peer.cancelled.notified()).await.unwrap();
    responding.abort();
    let _ = responding.await;
    serving.await.unwrap().unwrap();
}

#[tokio::test]
async fn independent_menus_skip_bookmarks_and_favorite_expression_callbacks() {
    let (_dir, host, peer, responding, serving) = fixture().await;
    {
        let mut inner = host.inner.lock();
        inner.extras.menu_global.show_book_marks_menu = true;
        inner.extras.favor_menu.config_items = vec![crate::favor_menu::FavorMenuConfigItem {
            match_expression: "$=1 == 1".into(),
            ..Default::default()
        }];
    }
    let testing = host.clone();
    tokio::task::spawn_blocking(move || {
        for action in ["text", "window", "clipboard"] {
            let menu = testing.menu_create_session(action);
            assert!(testing.menu_close_session(menu["sessionId"].as_str().unwrap()));
        }
    }).await.unwrap();
    // Even a requested bookmark root must never query the connected plugin.
    let testing = host.clone();
    let bookmarks = tokio::task::spawn_blocking(move || testing.menu_create_session("bookmarks")).await.unwrap();
    let items = bookmarks["root"]["items"].as_array().unwrap();
    #[cfg(windows)]
    {
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["role"], "bookmark-connector-install");
        assert_eq!(items[0]["payload"]["waitingForBrowser"], true);
        // Neither automation nor an isolated test instance may install software.
        assert!(host.menu_invoke(bookmarks["sessionId"].as_str().unwrap(),
            items[0]["id"].as_str().unwrap(), &json!({})).is_err());
        assert_eq!(host.bookmark_connector_status(), (false, String::new()));
    }
    let install = items.last().unwrap();
    assert_eq!(install["isEnabled"], true);
    let opened = Arc::new(Mutex::new(Vec::new()));
    let recorded = opened.clone();
    host.set_shell_open_runner(move |url| {
        recorded.lock().push(url.to_owned());
        Ok(())
    });
    let session_id = bookmarks["sessionId"].as_str().unwrap();
    let node_id = install["id"].as_str().unwrap();
    assert_eq!(host.menu_invoke(session_id, node_id, &json!({})).unwrap()["closeMenu"], true);
    #[cfg(windows)]
    {
        assert_eq!(install["role"], "bookmark-store");
        assert_eq!(*opened.lock(), [crate::bookmarks::EXTENSION_STORE_URL]);
    }
    #[cfg(not(windows))]
    assert_eq!(*opened.lock(), [crate::bookmarks::INSTALL_GUIDE_URL]);
    host.menu_close_session(session_id);
    let all_calls = peer.calls.lock().clone();
    responding.abort();
    let _ = responding.await;
    serving.await.unwrap().unwrap();
    assert!(all_calls.is_empty(), "unexpected Quicker callbacks: {all_calls:?}");
    assert!(!bookmarks["message"].as_str().unwrap().is_empty());
}

#[cfg(windows)]
#[tokio::test]
async fn standalone_bookmarks_share_connector_and_keep_selected_profile() {
    use base64::Engine as _;
    use omnitrigger_browser::{CHUNK_BYTES, broker, client::BrowserClient, framing, platform};

    crate::clipboard::force_headless(true);
    let dir = tempfile::tempdir().unwrap();
    let mut host = HostState::open(AppPaths::from_data_root(dir.path().join("BetterClipTauri")), 28965).unwrap();
    let pipe = format!(r"\\.\pipe\cliphost-bookmarks-test-{}", uuid::Uuid::new_v4());
    host.bookmark_test_pipe = Some(pipe.clone());
    let endpoint = pipe.clone();
    let broker_task = tokio::spawn(async move { broker::serve(&endpoint).await });
    let mut extension = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(stream) = platform::connect(&pipe).await {
                break stream;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap();
    let extension_hello = |profile, session| json!({
        "v":1, "type":"hello", "role":"extension", "browser_instance_id":profile,
        "session_id":session, "name":"工作", "capabilities":{"methods":["bookmarks.getTree"]}
    });
    framing::write(&mut extension, &extension_hello("work", "work-session")).await.unwrap();
    assert_eq!(framing::read(&mut extension).await.unwrap()["ok"], true);
    let mut other = platform::connect(&pipe).await.unwrap();
    framing::write(&mut other, &extension_hello("personal", "personal-session")).await.unwrap();
    assert_eq!(framing::read(&mut other).await.unwrap()["ok"], true);

    let serving_profile = tokio::spawn(async move {
        let tree = json!([{"id":"0","children":[
            {"id":"1","title":"Bookmarks bar","folderType":"bookmarks-bar","children":[
                {"id":"7","title":"工作书签","url":"https://example.test/bookmark"},
                {"id":"8","title":"文".repeat(90_000),"url":"https://example.test/large"}
            ]},
            {"id":"2","title":"Other bookmarks","folderType":"other","children":[
                {"id":"9","title":"Other","url":"https://example.test/other"}
            ]},
            {"id":"3","title":"Mobile bookmarks","folderType":"mobile","children":[
                {"id":"10","title":"Mobile","url":"https://example.test/mobile"}
            ]}
        ]}]);
        let bytes = serde_json::to_vec(&tree).unwrap();
        for _ in 0..3 {
            let call = framing::read(&mut extension).await.unwrap();
            assert_eq!(call["method"], "bookmarks.getTree");
            assert_eq!(call["args"], json!([]));
            assert_eq!(call["browser_instance_id"], "work");
            let id = &call["id"];
            framing::write(&mut extension, &json!({"v":1,"type":"result.begin","id":id,"session_id":"work-session",
                "total_bytes":bytes.len(),"chunk_count":bytes.len().div_ceil(CHUNK_BYTES)})).await.unwrap();
            for (index, chunk) in bytes.chunks(CHUNK_BYTES).enumerate() {
                let data = base64::engine::general_purpose::STANDARD.encode(chunk);
                framing::write(&mut extension, &json!({"v":1,"type":"result.chunk","id":id,
                    "session_id":"work-session","index":index,"data":data})).await.unwrap();
                let ack = framing::read(&mut extension).await.unwrap();
                assert_eq!(ack["type"], "result.ack");
                assert_eq!(ack["index"], index);
            }
            framing::write(&mut extension, &json!({"v":1,"type":"result.end","id":id,"session_id":"work-session"})).await.unwrap();
        }
        let call = framing::read(&mut extension).await.unwrap();
        assert_eq!(call["method"], "bookmarks.getFavicons");
        assert_eq!(call["args"], json!([["7", "8"]]));
        assert_eq!(call["browser_instance_id"], "work");
        let icon = image::RgbaImage::from_pixel(32, 32, image::Rgba([25, 85, 155, 255]));
        let mut png = std::io::Cursor::new(Vec::new());
        icon.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let encoded = base64::engine::general_purpose::STANDARD.encode(png.into_inner());
        framing::write(&mut extension, &json!({"v":1,"type":"result","id":call["id"],"session_id":"work-session",
            "ok":true, "has_value":true, "value":{"7":encoded,"8":"aW52YWxpZA=="}})).await.unwrap();
        // Keep the connection alive until the broker has forwarded the last result.
        extension
    });

    let checking = host.clone();
    let custom = dir.path().join("Bookmarks");
    std::fs::write(&custom, r#"{"roots":{"bookmark_bar":{"name":"书签栏","children":[{"name":"文件书签","url":"https://file.test"}]}}}"#).unwrap();
    let custom_path = custom.to_string_lossy().into_owned();
    tokio::task::spawn_blocking(move || {
        assert!(checking.quicker_rpc.select().is_none());
        let sources = checking.bookmark_sources();
        assert_eq!(sources.profiles.len(), 2, "identical labels must remain distinct");
        assert!(sources.current.is_none());
        assert!(checking.menu_create_session("bookmarks")["message"].as_str().unwrap().contains("多个"));

        checking.settings_form_update(&json!({"configId":"menu_global","values":{
            "BookmarkBrowserInstanceId":"work", "ShowBookMarksMenu":true
        }})).unwrap();
        let sources = checking.bookmark_sources();
        assert_eq!(sources.profiles[sources.current.unwrap()].browser_instance_id, "work");
        let menu = checking.menu_create_session("bookmarks");
        assert_eq!(menu["root"]["items"][0]["title"], "工作书签");
        assert_eq!(menu["root"]["items"][0]["payload"]["id"], "7");
        assert_eq!(menu["root"]["items"][1]["title"].as_str().unwrap().chars().count(), 90_000);
        for (index, title) in [(2, "Other bookmarks"), (3, "Mobile bookmarks")] {
            let folder = &menu["root"]["items"][index];
            assert_eq!(folder["title"], title);
            assert_eq!(folder["hasChildren"], true);
        }
        let favorites = checking.menu_create_session("favor");
        let bookmarks = favorites["root"]["items"].as_array().unwrap().iter()
            .find(|item| item["role"] == "bookmark").unwrap();
        let children = checking.menu_nodes(favorites["sessionId"].as_str().unwrap(), bookmarks["id"].as_str().unwrap()).unwrap();
        assert_eq!(children["items"][0]["title"], "工作书签");
        assert_eq!(children["items"][0]["visual"]["bookmarkIcon"], json!({"profile":"work","id":"7"}));
        assert_eq!(children["items"][0]["icon"], "fa:Light_Bookmark");
        assert_eq!(children["items"][2]["payload"]["id"], "2");
        assert_eq!(children["items"][3]["payload"]["id"], "3");

        // A previously configured file never takes precedence over the extension.
        checking.settings_form_update(&json!({"configId":"menu_global","values":{"BookmarkFilePath":custom_path}})).unwrap();
        assert_eq!(checking.menu_create_session("bookmarks")["root"]["items"][0]["title"], "工作书签");
        let icons = checking.bookmark_favicons("work", &["7".into(), "8".into()]);
        assert_eq!(icons.len(), 1);
        let image = image::load_from_memory(&icons["7"]).unwrap().into_rgba8();
        assert_eq!(image[(0, 0)], image::Rgba([25, 85, 155, 255]));
    }).await.unwrap();

    drop(serving_profile.await.unwrap());
    let mut client = BrowserClient::connect(&pipe, None).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while client.profiles().await.unwrap().as_array().unwrap().len() != 1 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap();
    let missing = tokio::task::spawn_blocking(move || host.menu_create_session("bookmarks")).await.unwrap();
    assert_eq!(missing["root"]["items"][0]["role"], "bookmark-choose");
    assert_eq!(missing["root"]["items"][0]["payload"]["waitingForBrowser"], true);
    assert!(missing["message"].as_str().unwrap().contains("离线"));
    drop(other);
    broker_task.abort();
}
