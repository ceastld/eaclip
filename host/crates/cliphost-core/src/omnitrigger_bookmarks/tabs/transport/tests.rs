use super::{framing, json, platform, CHANGED, CHUNK_BYTES};
use crate::omnitrigger_bookmarks::OmniTriggerBookmarks;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq)]
enum Case {
    Complete,
    Replaced,
    WrongResult,
    WrongChunk,
    Rejected,
}

async fn hello(pipe: &mut platform::Server) {
    pipe.connect().await.unwrap();
    assert_eq!(
        framing::read(pipe).await.unwrap(),
        json!({"v":1,"type":"hello","role":"client"})
    );
    framing::write(pipe, &json!({"v":1,"type":"hello","ok":true}))
        .await
        .unwrap();
}

async fn profiles(pipe: &mut platform::Server, session: &str) {
    let request = framing::read(pipe).await.unwrap();
    assert_eq!(request["type"], "profiles");
    let reply = json!({"v":1,"type":"result","id":request["id"],"ok":true,"has_value":true,
        "value":[{"browser_instance_id":"work","session_id":session,
                  "capabilities":{"methods":["windows.getAll","tabs.query"]}}]});
    framing::write(pipe, &reply).await.unwrap();
}

async fn roundtrip(case: Case) {
    let path = format!(r"\\.\pipe\eaclip-tabs-{}", uuid::Uuid::new_v4());
    let mut discovery = platform::create(&path, true).unwrap();
    let host = OmniTriggerBookmarks::at_pipe(path.clone());
    let client = tokio::task::spawn_blocking(move || host.open_tabs("work"));
    hello(&mut discovery).await;
    let mut queries = platform::create(&path, false).unwrap();
    profiles(&mut discovery, "old").await;
    hello(&mut queries).await;

    'calls: for (method, args) in [
        ("windows.getAll", json!([{"windowTypes":["normal"]}])),
        ("tabs.query", json!([{"windowId":7}])),
    ] {
        let call = framing::read(&mut queries).await.unwrap();
        assert_eq!(call["method"], method);
        assert_eq!(call["args"], args);
        assert_eq!(call["browser_instance_id"], "work");
        assert_eq!(call["session_id"], "old");
        let id = &call["id"];
        if method == "windows.getAll" {
            let reply = json!({"v":1,"id":id,"type":"result","session_id":"old","ok":true,
                "has_value":true,"value":[{"id":6,"type":"normal","incognito":true},
                {"id":7,"type":"normal","incognito":false}]});
            framing::write(&mut queries, &reply).await.unwrap();
            continue;
        }
        let mut tab = json!({"id":1,"windowId":7,"incognito":false,"title":"Example","url":"https://example.test/"});
        if case == Case::WrongResult || case == Case::Rejected {
            let reply = if case == Case::WrongResult {
                json!({"v":1,"id":id,"type":"result","session_id":"new","ok":true,"has_value":true,"value":[tab]})
            } else {
                json!({"v":1,"id":id,"type":"result","ok":false,"error":{"code":"not_connected"}})
            };
            framing::write(&mut queries, &reply).await.unwrap();
            break;
        }
        tab["unused"] = "x".repeat(2 * CHUNK_BYTES).into();
        let bytes = serde_json::to_vec(&[tab]).unwrap();
        let parts = bytes.chunks(CHUNK_BYTES);
        let begin = json!({"v":1,"id":id,"type":"result.begin","session_id":"old",
            "total_bytes":bytes.len(),"chunk_count":parts.len()});
        framing::write(&mut queries, &begin).await.unwrap();
        for (index, data) in parts.enumerate() {
            let session = if case == Case::WrongChunk && index == 1 {
                "new"
            } else {
                "old"
            };
            let chunk = json!({"v":1,"id":id,"type":"result.chunk","session_id":session,
                "index":index,"data":STANDARD.encode(data)});
            framing::write(&mut queries, &chunk).await.unwrap();
            if session == "new" {
                break 'calls;
            }
            assert_eq!(
                framing::read(&mut queries).await.unwrap(),
                json!({"v":1,"id":id,"type":"result.ack","index":index})
            );
        }
        let end = json!({"v":1,"id":id,"type":"result.end","session_id":"old"});
        framing::write(&mut queries, &end).await.unwrap();
        profiles(
            &mut discovery,
            if case == Case::Replaced { "new" } else { "old" },
        )
        .await;
    }
    let result = client.await.unwrap();
    if case == Case::Complete {
        let pages = result.unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].url, "https://example.test/");
    } else {
        assert_eq!(result.unwrap_err(), CHANGED);
    }
    // A failed call must not lead to a second request on either channel.
    assert!(framing::read(&mut queries).await.is_err());
    assert!(framing::read(&mut discovery).await.is_err());
}

#[tokio::test]
async fn tab_queries_are_bound_across_all_frames_and_profile_rechecks() {
    use Case::*;
    for case in [Complete, WrongResult, WrongChunk, Replaced, Rejected] {
        tokio::time::timeout(Duration::from_secs(15), roundtrip(case))
            .await
            .unwrap();
    }
}
