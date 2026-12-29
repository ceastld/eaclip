use super::*;
use omnitrigger_browser::{broker, framing, platform};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Case {
    Unconfirmed,
    StaleMenu,
    ChangedUrl,
    Rejected,
    Timeout,
    Success,
}

fn invoke(pipe: String, case: Case, bookmark: Value) -> Result<Value, String> {
    let mut f = fixture();
    f.host.bookmark_test_pipe = Some(pipe);
    let tree = crate::bookmarks::parse_extension_tree(
        &json!([{"id":"0","children":[{"id":"1","children":[bookmark]}]}]),
        Some("work"),
    )
    .unwrap();
    let context = crate::menu_api::MenuBuildContext {
        bookmarks: Some(tree),
        ..Default::default()
    };
    let (request, menu) = menu_fixture(&f, "bookmarks", context, 0);
    let page = f
        .host
        .menu_nodes_ex(
            &request.session_id,
            &root_role(&menu, "bookmark"),
            "context-menu",
            None,
        )
        .unwrap();
    let delete = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["role"] == "bookmark-delete")
        .unwrap();
    assert_eq!(delete["isEnabled"], true);
    if case == Case::StaleMenu {
        f.host.menus.close(&request.session_id);
    }
    // Only the accepted menu node identifies the browser profile and bookmark.
    let mut params = json!({
        "id":"99", "profile":"personal", "browserInstanceId":"personal",
        "payload":{"id":"99","profile":"personal","url":"https://other.test/"}
    });
    if case != Case::Unconfirmed {
        params["confirmBookmarkDelete"] = json!(true);
    }
    let delete_id = delete["id"].as_str().unwrap();
    let result = f.host.menu_invoke_native(delete_id, &params, &request);
    if matches!(case, Case::Timeout | Case::Success) {
        // A duplicate UI event cannot reuse a request already dispatched to Chrome.
        assert!(f
            .host
            .menu_invoke_native(delete_id, &params, &request)
            .is_err());
    }
    result
}

async fn extension(pipe: &str, profile: &str) -> platform::Client {
    let mut stream = loop {
        if let Ok(stream) = platform::connect(pipe).await {
            break stream;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    let hello = json!({
        "v":1,"type":"hello","role":"extension","name":"Browser",
        "browser_instance_id":profile,"session_id":format!("{profile}-session"),
        "capabilities":{"methods":["bookmarks.get","bookmarks.remove"]}
    });
    framing::write(&mut stream, &hello).await.unwrap();
    assert_eq!(framing::read(&mut stream).await.unwrap()["ok"], true);
    stream
}

async fn check(case: Case) {
    let pipe = format!(r"\\.\pipe\eaclip-bookmark-delete-{}", uuid::Uuid::new_v4());
    let endpoint = pipe.clone();
    let server = tokio::spawn(async move { broker::serve(&endpoint).await });
    let mut work = extension(&pipe, "work").await;
    let mut personal = extension(&pipe, "personal").await;
    let mut bookmark =
        json!({"id":"7","title":"工作","url":"https://example.test/","parentId":"1"});
    let original = bookmark.clone();
    let mut worker = tokio::task::spawn_blocking(move || invoke(pipe, case, original));
    let expected = match case {
        Case::Unconfirmed | Case::StaleMenu => 0,
        Case::ChangedUrl => 1,
        _ => 2,
    };
    let mut calls = 0;
    let result = loop {
        let call = tokio::select! {
            done = &mut worker => break done.unwrap(),
            wrong = framing::read(&mut personal) => panic!("wrong profile: {wrong:?}"),
            message = framing::read(&mut work) => message.unwrap(),
        };
        assert!(calls < expected, "{case:?}: unexpected call {call}");
        assert_eq!(call["browser_instance_id"], "work");
        assert_eq!(call["session_id"], "work-session");
        assert_eq!(call["args"], json!(["7"]));
        let mut reply = json!({
            "v":1,"type":"result","id":call["id"],"session_id":"work-session",
            "ok":true,"has_value":false
        });
        if calls == 0 {
            assert_eq!(call["method"], "bookmarks.get");
            if case == Case::ChangedUrl {
                bookmark["url"] = json!("https://changed.test/");
            }
            reply["has_value"] = json!(true);
            reply["value"] = json!([bookmark]);
        } else {
            assert_eq!(call["method"], "bookmarks.remove");
            // Keep the transport open after an uncertain result to catch any replay.
            if matches!(case, Case::Rejected | Case::Timeout) {
                let (code, effect) = match case {
                    Case::Rejected => ("permission_required", "not_started"),
                    _ => ("timeout", "unknown"),
                };
                reply["ok"] = json!(false);
                reply["error"] = json!({"code":code,"message":"fixture","effect_state":effect});
            }
        }
        calls += 1;
        framing::write(&mut work, &reply).await.unwrap();
    };
    server.abort();
    let _ = server.await;
    assert_eq!(calls, expected, "{case:?}: {result:?}");
    if case == Case::Success {
        let result = result.unwrap();
        assert_eq!(result["closeMenu"], false);
        assert_eq!(result["refresh"], "Root");
    } else {
        let message = result.unwrap_err();
        if case == Case::Timeout {
            assert!(message.contains("未知"), "{message}");
        } else if case == Case::Rejected {
            assert!(message.contains("未执行"), "{message}");
        }
    }
}

#[tokio::test]
async fn native_bookmark_delete_checks_confirmation_identity_and_lifecycle() {
    for case in [
        Case::Unconfirmed,
        Case::StaleMenu,
        Case::ChangedUrl,
        Case::Success,
    ] {
        tokio::time::timeout(Duration::from_secs(10), check(case))
            .await
            .expect("mock broker timed out");
    }
}

#[tokio::test]
async fn rejected_or_uncertain_bookmark_delete_is_never_replayed() {
    for case in [Case::Rejected, Case::Timeout] {
        tokio::time::timeout(Duration::from_secs(10), check(case))
            .await
            .expect("mock broker timed out");
    }
}
