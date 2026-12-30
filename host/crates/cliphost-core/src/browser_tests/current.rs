use super::*;
use omnitrigger_browser::{broker, framing, platform};
use tokio::time::timeout;

const URL: &str = "https://example.test/?x=1&y=中文";

async fn extension(pipe: &str, profile: &str) -> platform::Client {
    timeout(Duration::from_secs(5), async {
        let mut stream = loop {
            if let Ok(stream) = platform::connect(pipe).await {
                break stream;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        let hello = json!({
            "v":1, "type":"hello", "role":"extension", "name":"Browser",
            "browser_instance_id":profile, "session_id":format!("{profile}-session"),
            "capabilities":{"methods":["windows.getAll","tabs.query","tabs.get","windows.get"]}
        });
        framing::write(&mut stream, &hello).await.unwrap();
        assert_eq!(framing::read(&mut stream).await.unwrap()["ok"], true);
        stream
    })
    .await
    .unwrap()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    Ambiguous,
    Explicit,
    Current,
    Changed,
    Denied,
    Switch,
    Deleted,
    Retired,
    NoReceiver,
    Timeout,
}

// None opens a draft; a parent saves directly. No user data, profile or browser is used.
async fn invoke(
    host: &HostState,
    streams: &mut (platform::Client, platform::Client),
    parent: Option<&str>,
    case: Case,
) -> Result<Value, String> {
    let target = host.clone();
    let folder = parent.map(str::to_owned);
    let mut worker = tokio::task::spawn_blocking(move || match folder {
        Some(id) if matches!(case, Case::Retired | Case::NoReceiver) => {
            target.set_super_menu_hwnd(79);
            let receiver = if case == Case::NoReceiver { 0 } else { 42 };
            let (session, _) = tabs_menu_for_target(&target, &id, receiver);
            let root = target.menu_nodes(&session, "root")?;
            let add = root["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["role"] == "favor-add")
                .unwrap();
            let nodes = target.menu_nodes(&session, add["id"].as_str().unwrap())?;
            let link = nodes["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["role"] == "favor-add-link")
                .unwrap();
            let generation = target.inner.lock().super_menu.generation;
            let request = target.capture_native_super_menu_action(&session, generation, 79)?;
            target.menu_invoke_native(link["id"].as_str().unwrap(), &json!({}), &request)
        }
        None => target.execute_verb("collect link --title ignored --data ignored"),
        Some(id) if case == Case::Explicit => {
            target.favor_add_link(&json!({"parentId":id, "url":"https://manual.test"}))
        }
        Some(id) => target.favor_add_link(&json!({"parentId":id})),
    });
    let window = json!({"id":42, "type":"normal", "incognito":false, "focused":true});
    let tab = json!({"id":9, "windowId":42, "active":true, "incognito":false,
        "status":"complete", "title":"页面中文", "url":URL, "favIconUrl":"https://example.test/icon"});
    let expected = [
        (
            "windows.getAll",
            json!([{"windowTypes":["normal"]}]),
            json!([window]),
        ),
        (
            "tabs.query",
            json!([{"windowId":42,"active":true}]),
            json!([tab]),
        ),
        ("tabs.get", json!([9]), tab),
        ("windows.get", json!([42]), window),
    ];
    timeout(Duration::from_secs(7), async {
        let mut count = 0;
        let result = loop {
            let call = tokio::select! {
                done = &mut worker => break done.unwrap(),
                wrong = framing::read(&mut streams.1) => panic!("wrong profile: {wrong:?}"),
                request = framing::read(&mut streams.0) => request.unwrap(),
            };
            assert!(!matches!(case, Case::Ambiguous | Case::Explicit));
            assert_eq!(call["browser_instance_id"], "work");
            assert_eq!(call["session_id"], "work-session");
            let (method, args, value) = &expected[count];
            count += 1;
            assert_eq!(call["method"], *method);
            assert_eq!(&call["args"], args);
            let mut reply = json!({"v":1, "type":"result", "id":call["id"],
                "session_id":"work-session", "ok":true, "has_value":true, "value":value});
            match (*method, case) {
                ("tabs.query", Case::Timeout) => break (&mut worker).await.unwrap(),
                ("tabs.query", Case::Denied) => {
                    reply["ok"] = json!(false);
                    reply["has_value"] = json!(false);
                    reply["error"] = json!({"code":"permission_required", "message":"private fixture",
                        "effect_state":"not_started"});
                }
                ("tabs.get", Case::Changed) => reply["value"]["url"] = json!("https://changed.test/"),
                ("windows.get", Case::Switch) => {
                    host.inner.lock().extras.menu_global.bookmark_browser_instance_id = "personal".into();
                }
                ("windows.get", Case::Retired) => {
                    let id = host.inner.lock().super_menu.session_id.clone().unwrap();
                    assert!(host.menu_close_session(&id));
                }
                ("tabs.query", Case::Deleted | Case::Current) => {
                    let checking = host.clone();
                    let remove = parent.map(str::to_owned);
                    timeout(
                        Duration::from_secs(2),
                        tokio::task::spawn_blocking(move || {
                            checking.apply_window_action("setPinned", true);
                            assert!(!checking.store().lock().list_favors().unwrap().is_empty());
                            if case == Case::Deleted {
                                checking.favor_delete(&json!({"id":remove.unwrap()})).unwrap();
                            }
                        }),
                    )
                    .await
                    .unwrap()
                    .unwrap();
                }
                _ => {}
            }
            framing::write(&mut streams.0, &reply).await.unwrap();
        };
        match case {
            Case::Ambiguous | Case::Explicit | Case::NoReceiver => assert_eq!(count, 0),
            Case::Current | Case::Switch | Case::Retired => assert_eq!(count, 4),
            Case::Changed => assert!(count >= 3),
            _ => assert!(count >= 2),
        }
        result
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn current_page_saves_only_the_verified_source_and_never_falls_back_to_quicker() {
    let (_dir, mut host, peer, responding, serving) = fixture().await;
    let pipe = format!(r"\\.\pipe\cliphost-current-test-{}", uuid::Uuid::new_v4());
    host.bookmark_test_pipe = Some(pipe.clone());
    let endpoint = pipe.clone();
    let server = tokio::spawn(async move { broker::serve(&endpoint).await });
    let mut browsers = (
        extension(&pipe, "work").await,
        extension(&pipe, "personal").await,
    );
    let parent = host
        .favor_folder_create(&json!({"name":"Browser fixture"}))
        .unwrap();
    let folder = parent["id"].as_str().unwrap();
    let store = host.store();
    invoke(&host, &mut browsers, None, Case::Ambiguous)
        .await
        .unwrap_err();
    invoke(&host, &mut browsers, Some(folder), Case::Explicit)
        .await
        .unwrap();
    host.inner
        .lock()
        .extras
        .menu_global
        .bookmark_browser_instance_id = "work".into();
    let item = invoke(&host, &mut browsers, Some(folder), Case::Current)
        .await
        .unwrap();
    assert_eq!(item["title"], "页面中文");
    assert_eq!(item["linkUrl"], URL);
    assert!(store
        .lock()
        .get_favor(item["id"].as_str().unwrap())
        .unwrap()
        .icon
        .is_empty());
    let result = invoke(&host, &mut browsers, None, Case::Current)
        .await
        .unwrap();
    let id = &result["draftId"];
    let draft = host.collect_get(&json!({"draftId":id})).unwrap();
    assert_eq!(draft["detail"]["kind"], "LinkClipItem");
    assert_eq!(draft["detail"]["title"], "页面中文");
    assert_eq!(draft["detail"]["linkUrl"], URL);
    assert!(store.lock().list_clips().unwrap().is_empty());
    assert_eq!(store.lock().get_favor(folder).unwrap().children.len(), 2);
    host.collect_commit(
        &json!({"draftId":id, "parentId":folder, "title":"Saved page",
        "content":"must not replace URL"}),
    )
    .unwrap();
    let saved = store
        .lock()
        .get_favor(draft["detail"]["id"].as_str().unwrap())
        .unwrap();
    assert_eq!(saved.body_text.as_deref(), Some(URL));
    assert!(saved.icon.is_empty());
    assert_eq!(saved.name, "Saved page");

    let navigation = host.inner.lock().ui.pending_nav.clone();
    for case in [Case::Changed, Case::Denied, Case::Switch] {
        let error = invoke(&host, &mut browsers, None, case).await.unwrap_err();
        assert!(!error.contains("private fixture"));
        assert!(host.collect_drafts.lock().is_empty());
        assert_eq!(host.inner.lock().ui.pending_nav, navigation);
    }
    host.inner
        .lock()
        .extras
        .menu_global
        .bookmark_browser_instance_id = "work".into();
    invoke(&host, &mut browsers, Some(folder), Case::NoReceiver)
        .await
        .unwrap_err();
    invoke(&host, &mut browsers, Some(folder), Case::Retired)
        .await
        .unwrap_err();
    assert_eq!(store.lock().get_favor(folder).unwrap().children.len(), 3);
    // A top-level folder can become the protected home when its children change.
    let nested = host
        .favor_folder_create(&json!({"parentId":folder, "name":"Temporary"}))
        .unwrap();
    let removed = nested["id"].as_str().unwrap();
    let error = invoke(&host, &mut browsers, Some(removed), Case::Deleted)
        .await
        .unwrap_err();
    assert!(error.contains("Favorite folder not found"), "{error}");
    assert!(store.lock().get_favor(removed).is_err());
    assert_eq!(store.lock().get_favor(folder).unwrap().children.len(), 3);
    let error = invoke(&host, &mut browsers, None, Case::Timeout)
        .await
        .unwrap_err();
    assert!(error.contains("超时"), "{error}");
    assert!(host.collect_drafts.lock().is_empty());
    assert_eq!(host.inner.lock().ui.pending_nav, navigation);
    assert!(peer.calls.lock().is_empty());
    drop(browsers);
    server.abort();
    responding.abort();
    let _ = responding.await;
    timeout(Duration::from_secs(3), serving)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}
