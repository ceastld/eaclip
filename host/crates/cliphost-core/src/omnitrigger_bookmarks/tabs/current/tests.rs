use super::*;
use serde_json::json;

fn profile() -> Value {
    json!({"browser_instance_id":"work","session_id":"one",
        "capabilities":{"methods":["windows.getAll","tabs.query","tabs.get","windows.get"]}})
}

fn window() -> Value {
    json!({"id":7,"focused":true,"incognito":false,"type":"normal","state":"maximized"})
}

fn active() -> Value {
    json!({"id":12,"windowId":7,"active":true,"incognito":false,"status":"complete",
        "title":"  主页  ","url":"https://example.test/p?q=中文#section",
        "favIconUrl":"https://invalid.example/favicon.ico"})
}

#[test]
fn current_page_checks_only_its_own_capabilities_and_session() {
    let all = profile();
    let mut other = profile();
    other["browser_instance_id"] = json!("other");
    other["capabilities"] = Value::Null;
    let before = current_source("work", json!([other, all])).unwrap();
    assert_eq!(current_source("", json!([all])).unwrap(), before);
    assert_eq!(
        current_source("", json!([other, all])),
        Err(BookmarkError::ChooseProfile)
    );
    assert_eq!(
        current_source("work", json!([other])),
        Err(BookmarkError::ProfileOffline)
    );
    let mut changed = all.clone();
    changed["session_id"] = json!("two");
    assert_ne!(current_source("work", json!([changed])).unwrap(), before);
    for drop_index in 0..4 {
        let mut reduced = all.clone();
        reduced["capabilities"]["methods"]
            .as_array_mut()
            .unwrap()
            .remove(drop_index);
        assert_eq!(current_source("work", json!([reduced])), Err(PERMISSION));
        if drop_index >= 2 {
            assert_eq!(
                super::super::source("work", json!([reduced])).unwrap(),
                before
            );
        }
    }
}

#[test]
fn requires_one_unambiguous_focused_public_window() {
    let normal = window();
    let mut other = window();
    other["id"] = json!(8);
    assert_eq!(focused_window(&json!([normal, other])), Err(WINDOW));
    other["focused"] = json!(false);
    assert_eq!(focused_window(&json!([other, normal])), Ok(7));
    assert_eq!(focused_window(&json!([other])), Err(WINDOW));
    other["id"] = json!(7);
    assert_eq!(focused_window(&json!([normal, other])), Err(WINDOW));
    for (key, value) in [
        ("id", json!(0)),
        ("id", json!(-1)),
        ("id", json!(2147483648_i64)),
        ("focused", Value::Null),
        ("type", json!("popup")),
        ("state", json!("minimized")),
        ("incognito", json!(true)),
        ("incognito", Value::Null),
    ] {
        let mut bad = window();
        bad[key] = value;
        assert_eq!(window_id(&bad), Err(WINDOW), "{key}");
        assert_eq!(focused_window(&json!([bad])), Err(WINDOW), "{key}");
    }
}

#[test]
fn ignores_unrelated_changes_but_rechecks_all_page_fields_before_normalizing() {
    let tab = active();
    let page = ActiveTab::read(7, json!([tab])).unwrap();
    let mut same = active();
    same["index"] = json!(9);
    same["favIconUrl"] = Value::Null;
    page.verify(same).unwrap();
    for (key, value) in [
        ("id", json!(13)),
        ("windowId", json!(8)),
        ("active", json!(false)),
        ("incognito", json!(true)),
        ("status", json!("loading")),
        ("pendingUrl", json!("https://example.test/next")),
        ("title", json!("主页")),
        ("url", json!("https://example.test/next")),
    ] {
        let mut changed = tab.clone();
        changed[key] = value;
        assert_eq!(page.verify(changed), Err(CHANGED), "{key}");
    }
    let saved = page.page().unwrap();
    assert_eq!(saved.title, "主页");
    assert_eq!(saved.url, "https://example.test/p?q=中文#section");
    assert!(saved.icon.is_empty());
}

#[test]
fn missing_permissions_and_invalid_or_pending_pages_fail_without_exposing_content() {
    assert!(ActiveTab::read(7, json!([])).is_err());
    assert!(ActiveTab::read(7, json!([active(), active()])).is_err());
    for (key, value) in [
        ("id", json!(0)),
        ("active", json!(false)),
        ("windowId", json!(8)),
        ("incognito", json!(true)),
        ("incognito", Value::Null),
        ("pendingUrl", json!("")),
        ("status", json!("loading")),
        ("url", json!("https://secret@example.test/")),
        ("url", json!("chrome://settings")),
        ("url", json!("file:///secret")),
    ] {
        let mut bad = active();
        bad[key] = value;
        let error = ActiveTab::read(7, json!([bad])).err().unwrap();
        assert!(!error.message().contains("secret"));
    }
    let mut hidden = active();
    hidden.as_object_mut().unwrap().remove("url");
    assert_eq!(ActiveTab::read(7, json!([hidden])).err(), Some(PERMISSION));
}

#[test]
fn an_unsafe_title_can_only_fall_back_to_the_verified_address() {
    for title in [
        Value::Null,
        json!("  "),
        json!("abc\u{202e}"),
        json!("🦀".repeat(257)),
    ] {
        let mut original = active();
        original["title"] = title;
        let tab = ActiveTab::read(7, json!([original])).unwrap();
        let mut changed = original.clone();
        changed["title"] = json!(" ");
        assert_eq!(tab.verify(changed), Err(CHANGED));
        tab.verify(original).unwrap();
        let saved = tab.page().unwrap();
        assert_eq!(saved.title, saved.url);
        assert!(saved.icon.is_empty());
    }
}
