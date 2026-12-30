use super::*;
use serde_json::json;

fn profile(id: &str, session: &str) -> Value {
    json!({"browser_instance_id":id,"session_id":session, "name":"同名",
           "capabilities":{"methods":["tabs.query","windows.getAll"]}})
}

#[test]
fn source_is_explicit_or_unique_and_never_follows_a_reconnected_profile() {
    let work = profile("work", "one");
    let other = profile("other", "two");
    assert_eq!(source("", json!([])), Err(BookmarkError::NoBrowser));
    assert_eq!(
        source("", json!([work, other])),
        Err(BookmarkError::ChooseProfile)
    );
    assert_eq!(
        source("work", json!([other])),
        Err(BookmarkError::ProfileOffline)
    );
    let chosen = source("work", json!([other, work])).unwrap();
    assert_eq!(chosen, source("", json!([work])).unwrap());
    assert_ne!(
        chosen,
        source("work", json!([profile("work", "new")])).unwrap()
    );
    assert_eq!(source("work", json!([work, work])), Err(CHANGED));
    assert_eq!(source("work", json!([profile("work", "")])), Err(CHANGED));
    let mut missing = work;
    missing["capabilities"]["methods"] = json!(["bookmarks.getTree", "tabs.query"]);
    assert_eq!(source("", json!([missing])), Err(PERMISSION));
}

#[test]
fn never_queries_private_popup_or_ambiguous_windows() {
    let windows = json!([
        {"id":1,"type":"normal","incognito":true},
        {"id":2,"type":"normal"},
        {"id":3,"type":"popup","incognito":false},
        {"id":4,"type":"normal","incognito":false}
    ]);
    assert_eq!(normal_windows(&windows).unwrap(), vec![4]);
    assert_eq!(
        normal_windows(&json!([windows[3], windows[3]])),
        Err(CHANGED)
    );
    assert_eq!(
        normal_windows(&json!([{"type":"normal","incognito":false}])),
        Err(CHANGED)
    );
}

fn item(id: i64) -> Value {
    json!({"id":id,"windowId":7,"incognito":false,
           "url":"https://example.test/path?q=中文#part","title":" 工作页 ",
           "favIconUrl":"https://private.test/favicon.ico"})
}

#[test]
fn list_preserves_original_urls_but_not_pending_values_or_remote_icons() {
    let mut entries = vec![item(1)];
    for (i, (key, val)) in [
        ("incognito", json!(true)),
        ("incognito", Value::Null),
        ("pendingUrl", json!("https://moving.test/")),
        ("url", json!("chrome://settings/")),
        ("url", json!("file:///D:/local")),
        ("url", json!("javascript:alert(1)")),
        ("url", json!("https://foo:bar@example.test")),
        ("url", json!("https://@example.test")),
        ("url", json!("https://example.test\\path")),
        ("url", json!("https://example.test/\u{202e}a")),
        ("url", json!("https://example.test/\n")),
        (
            "url",
            json!("https://example.test/".to_owned() + &"x".repeat(8200)),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut entry = item(i as i64 + 2);
        entry[key] = val;
        entries.push(entry);
    }
    let mut untitled = item(30);
    untitled["title"] = json!("spoof\u{202e}text");
    entries.push(untitled);
    let mut pages = Pages::default();
    pages.append(7, &Value::Array(entries)).unwrap();
    let results = pages.finish().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].title, "工作页");
    assert_eq!(results[0].url, "https://example.test/path?q=中文#part");
    assert_eq!(results[1].title, results[1].url);
    assert!(results.iter().all(|tab| tab.icon.is_empty()));
}

#[test]
fn distinguishes_no_web_pages_missing_permission_and_moved_tabs() {
    let mut pages = Pages::default();
    pages.append(7, &json!([])).unwrap();
    assert!(pages.finish().unwrap().is_empty());
    let mut hidden = item(1);
    hidden.as_object_mut().unwrap().remove("url");
    let mut pages = Pages::default();
    pages.append(7, &json!([hidden])).unwrap();
    assert_eq!(pages.finish().unwrap_err(), PERMISSION);
    let mut pages = Pages::default();
    pages.append(7, &json!([item(1)])).unwrap();
    assert_eq!(pages.append(7, &json!([item(1)])), Err(CHANGED));
    assert_eq!(pages.append(8, &json!([item(2)])), Err(CHANGED));
    assert_eq!(pages.append(7, &json!({})), Err(CHANGED));
}
