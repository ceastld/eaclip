use super::*;
use tokio::io::AsyncWriteExt;

#[cfg(windows)]
#[path = "browser_tests/current.rs"]
mod current;

struct Peer {
    calls: Mutex<Vec<String>>,
}

async fn fixture() -> (tempfile::TempDir, HostState, Arc<Peer>, tokio::task::JoinHandle<()>, tokio::task::JoinHandle<Result<(), String>>) {
    crate::clipboard::force_headless(true);
    let dir = tempfile::tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("BetterClipTauri")), 28965).unwrap();
    host.favor_folder_create(&json!({"name":"Protected home"})).unwrap();
    let peer = Arc::new(Peer { calls: Mutex::new(Vec::new()) });
    let (server, mut client) = tokio::io::duplex(65536);
    let serving = tokio::spawn(crate::quicker_rpc::serve(server, host.quicker_rpc(), "fixture",
        Arc::new(crate::pipe_rpc::StopSignal::default()), Arc::new(|_| None)));
    let control = peer.clone();
    let responding = tokio::spawn(async move {
        while let Ok(Some(request)) = crate::quicker_rpc::read_message(&mut client).await {
            if request.type_name != "request" { continue; }
            let method = request.method.as_deref().unwrap();
            let mut reply = request.clone();
            reply.type_name = "response".into();
            reply.method = None;
            if method == "quicker.ping" { reply.payload = Some(json!("pong")); }
            else {
                control.calls.lock().push(method.into());
                reply.payload = Some(Value::Null);
            }
            if client.write_all(&crate::pipe_rpc::encode_frame(&reply).unwrap()).await.is_err() { break; }
        }
    });
    tokio::time::timeout(Duration::from_secs(2), async {
        while host.quicker_rpc.select().is_none() { tokio::time::sleep(Duration::from_millis(5)).await; }
    }).await.unwrap();
    (dir, host, peer, responding, serving)
}

#[cfg(windows)]
fn tabs_menu(host: &HostState, parent: &str) -> (String, String) {
    tabs_menu_for_target(host, parent, 42)
}

#[cfg(windows)]
fn tabs_menu_for_target(host: &HostState, parent: &str, target: i64) -> (String, String) {
    {
        let mut inner = host.inner.lock();
        inner.extras.favor_menu.default_favorite1 = parent.into();
        inner.extras.menu_global.show_adder_menu_item = true;
        inner.extras.menu_global.show_book_marks_menu = false;
        inner.extras.menu_global.quick_load_submenu = false;
        inner.extras.menu_global.max_single_load_count = 5;
    }
    let created = if target == 0 {
        // Never resolve an unspecified test receiver from the real desktop.
        let generation = host.inner.lock().super_menu.generation;
        host.menu_create_session_for_target_at_generation("favor", "", 79, target, generation,
            None, |h, files| h.menu_build_context("favor", files))
    } else {
        host.menu_create_session_ex("favor", "", 79, target)
    };
    let session = created["sessionId"].as_str().unwrap().to_string();
    let adder = created["root"]["items"].as_array().unwrap().iter().find(|n| n["role"] == "favor-add").unwrap();
    assert_eq!(adder["payload"]["parentId"], parent);
    // Capture and the folder chooser can push the tabs command past the first five items.
    let adder_id = adder["id"].as_str().unwrap();
    let mut children = host.menu_nodes(&session, adder_id).unwrap();
    loop {
        if let Some(node) = children["items"].as_array().unwrap().iter().find(|n| n["role"] == "favor-add-open-tabs") {
            return (session, node["id"].as_str().unwrap().to_string());
        }
        let cursor = children["nextCursor"].as_str().expect("missing open tabs command");
        children = host.menu_nodes_ex(&session, adder_id, "children", Some(cursor)).unwrap();
    }
}

#[cfg(windows)]
#[tokio::test]
async fn open_tabs_use_the_selected_connector_and_keep_the_menu_snapshot() {
    use omnitrigger_browser::{broker, client::BrowserClient, framing, platform};
    use tokio::time::timeout;

    async fn extension(pipe: &str, profile: &str) -> platform::Client {
        timeout(Duration::from_secs(5), async {
            let mut stream = loop {
                if let Ok(stream) = platform::connect(pipe).await { break stream; }
                tokio::time::sleep(Duration::from_millis(10)).await;
            };
            let hello = json!({
                "v":1, "type":"hello", "role":"extension", "name":"Browser",
                "browser_instance_id":profile, "session_id":format!("{profile}-session"),
                "capabilities":{"methods":["windows.getAll", "tabs.query"]}
            });
            framing::write(&mut stream, &hello).await.unwrap();
            assert_eq!(framing::read(&mut stream).await.unwrap()["ok"], true);
            stream
        }).await.unwrap()
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Case { Choose, First, More, Empty, Denied, Switch, Close, Picker }

    async fn page(host: &HostState, menu: &(String, String), work: &mut platform::Client,
        other: &mut platform::Client, case: Case) -> Result<Value, String> {
        let reading = host.clone();
        let (session, node) = menu.clone();
        let mut worker = tokio::task::spawn_blocking(move || {
            if case == Case::Picker {
                let folder = reading.favor_folder_create(&json!({"name":"Picker"}))?;
                let id = folder["id"].as_str().unwrap();
                let params = json!({"parentId":id, "url":"https://untrusted.invalid", "title":"ignore"});
                let pages = reading.favorite_open_pages()?;
                assert_eq!(pages.pages().len(), 12);
                assert!(!format!("{pages:?}").contains("example.test"));
                assert!(reading.favor_add_open_page(&pages, 12, &params).is_err());
                assert!(reading.store().lock().get_favor(id).unwrap().children.is_empty());
                let picked = reading.favor_add_open_page(&pages, 8, &params)?;
                reading.inner.lock().extras.menu_global.bookmark_browser_instance_id = "personal".into();
                assert!(reading.favor_add_open_page(&pages, 0, &params).is_err());
                assert_eq!(reading.store().lock().get_favor(id).unwrap().children.len(), 1);
                return Ok(picked);
            }
            let cursor = (case == Case::More).then_some("more");
            reading.menu_nodes_ex(&session, &node, "children", cursor)
        });
        timeout(Duration::from_secs(8), async {
            let mut queries = 0;
            let result = loop {
                let call = tokio::select! {
                    done = &mut worker => break done.unwrap(),
                    wrong = framing::read(&mut *other) => panic!("other profile queried: {wrong:?}"),
                    message = framing::read(&mut *work) => message.unwrap(),
                };
                assert!(!matches!(case, Case::Choose | Case::More), "unexpected query for {case:?}");
                assert_eq!(call["browser_instance_id"], "work");
                assert_eq!(call["session_id"], "work-session");
                let mut reply = json!({"v":1,"type":"result","id":call["id"],"session_id":"work-session",
                    "ok":true, "has_value":true});
                match call["method"].as_str().unwrap() {
                    "windows.getAll" => {
                        assert_eq!(call["args"], json!([{"windowTypes":["normal"]}]));
                        reply["value"] = json!([{"id":42,"type":"normal","incognito":false,"focused":true}]);
                    }
                    "tabs.query" => {
                        assert_eq!(call["args"], json!([{"windowId":42}]));
                        queries += 1;
                        if case == Case::Switch {
                            host.inner.lock().extras.menu_global.bookmark_browser_instance_id = "personal".into();
                        }
                        if case == Case::Close {
                            // The host, menu and store must remain responsive while waiting for the browser.
                            let checking = host.clone();
                            let session = menu.0.clone();
                            timeout(Duration::from_secs(2), tokio::task::spawn_blocking(move || {
                                checking.apply_window_action("setPinned", true);
                                assert!(checking.menu_nodes(&session, "root").is_ok());
                                let store = checking.inner.lock().store.clone();
                                assert!(!store.lock().list_favors().unwrap().is_empty());
                                assert!(checking.menu_close_session(&session));
                            })).await.unwrap().unwrap();
                        }
                        if case == Case::Denied {
                            reply["ok"] = json!(false);
                            reply["has_value"] = json!(false);
                            reply["error"] = json!({"code":"permission_required","message":"private fixture",
                                "effect_state":"not_started"});
                        } else {
                            let count = if case == Case::Empty { 0 } else { 12 };
                            reply["value"] = json!((0..count).map(|i| json!({
                                "id":i+1,"index":i,"windowId":42,"active":i==0,"incognito":false,
                                "title":format!("Tab {i}"),"url":format!("https://example.test/{i}")
                            })).collect::<Vec<_>>());
                        }
                    }
                    method => panic!("unexpected extension request: {method}"),
                }
                framing::write(&mut *work, &reply).await.unwrap();
            };
            assert_eq!(queries, usize::from(!matches!(case, Case::Choose | Case::More)), "{case:?}");
            result
        }).await.unwrap()
    }

    // Keep a responsive Quicker peer connected to catch any accidental fallback.
    let (_dir, mut host, peer, responding, serving) = fixture().await;
    let pipe = format!(r"\\.\pipe\cliphost-open-tabs-test-{}", uuid::Uuid::new_v4());
    host.bookmark_test_pipe = Some(pipe.clone());
    let endpoint = pipe.clone();
    let server = tokio::spawn(async move { broker::serve(&endpoint).await });
    let mut work = extension(&pipe, "work").await;
    let mut other = extension(&pipe, "personal").await;
    let folder = host.favor_folder_create(&json!({"name":"Browser fixture"})).unwrap();
    let parent = folder["id"].as_str().unwrap();
    let menu = tabs_menu(&host, parent);
    let unavailable = |page: &Value| {
        assert_eq!(page["items"][0]["role"], "favor-add-open-tabs-empty");
        let hint = page["items"][0]["description"].as_str().unwrap();
        assert!(!hint.is_empty() && !hint.contains("Quicker") && !hint.contains("private fixture"));
    };
    unavailable(&page(&host, &menu, &mut work, &mut other, Case::Choose).await.unwrap());
    host.inner.lock().extras.menu_global.bookmark_browser_instance_id = "work".into();
    let first = page(&host, &menu, &mut work, &mut other, Case::First).await.unwrap();
    assert_eq!(first["items"].as_array().unwrap().len(), 5);
    let item = &first["items"][0];
    assert_eq!(item["title"], "Tab 0");
    assert_eq!(item["icon"], "fa:Light_Globe");
    assert_eq!(item["payload"]["parentId"], parent);
    let next = page(&host, &menu, &mut work, &mut other, Case::More).await.unwrap();
    assert_eq!(next["items"][0]["title"], "Tab 5");
    host.inner.lock().extras.menu_global.bookmark_browser_instance_id = "personal".into();
    for old in [item, &next["items"][0]] {
        assert!(host.menu_invoke(&menu.0, old["id"].as_str().unwrap(), &json!({})).is_err());
    }
    host.inner.lock().extras.menu_global.bookmark_browser_instance_id = "work".into();
    host.menu_invoke(&menu.0, item["id"].as_str().unwrap(), &json!({})).unwrap();
    let store = host.inner.lock().store.clone();
    let saved = store.lock().get_favor(parent).unwrap();
    assert_eq!(saved.children.len(), 1);
    let link = store.lock().get_favor(&saved.children[0]).unwrap();
    assert_eq!(link.body_text.as_deref(), Some("https://example.test/0"));
    assert_eq!(link.name, "Tab 0");
    assert!(link.icon.is_empty());
    for case in [Case::Empty, Case::Denied, Case::Switch] {
        unavailable(&page(&host, &menu, &mut work, &mut other, case).await.unwrap());
    }
    // Refresh retires stale commands, including the second page.
    for old in [item, &next["items"][0]] {
        assert!(host.menu_invoke(&menu.0, old["id"].as_str().unwrap(), &json!({})).is_err());
    }
    host.inner.lock().extras.menu_global.bookmark_browser_instance_id = "work".into();
    let closed = page(&host, &menu, &mut work, &mut other, Case::Close).await;
    assert_eq!(closed.unwrap_err(), "Session not found");
    let selected = page(&host, &menu, &mut work, &mut other, Case::Picker).await.unwrap();
    assert_eq!(selected["title"], "Tab 8");
    assert_eq!(selected["linkUrl"], "https://example.test/8");
    host.inner.lock().extras.menu_global.bookmark_browser_instance_id = "work".into();

    drop(work);
    timeout(Duration::from_secs(5), async {
        let mut client = BrowserClient::connect(&pipe, None).await.unwrap();
        while client.profiles().await.unwrap().as_array().unwrap().len() != 1 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let (session, node) = tabs_menu(&host, parent);
        let checking = host.clone();
        let mut worker = tokio::task::spawn_blocking(move || checking.menu_nodes(&session, &node));
        tokio::select! {
            done = &mut worker => unavailable(&done.unwrap().unwrap()),
            wrong = framing::read(&mut other) => panic!("switched to personal profile: {wrong:?}"),
        }
    }).await.unwrap();
    assert!(peer.calls.lock().is_empty(), "tab menus must never query Quicker");
    assert_eq!(store.lock().get_favor(parent).unwrap().children.len(), 1);
    drop(other);
    server.abort();
    responding.abort();
    let _ = responding.await;
    timeout(Duration::from_secs(3), serving).await.unwrap().unwrap().unwrap();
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
