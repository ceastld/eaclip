use super::*;
use crate::quicker_action::{MENU_FILE, MENU_REOPEN, MENU_TEXT};

fn menu_favorite(host: &HostState, body: &str, param: &str) -> CeaBoxExecutionTarget {
    let clip = ClipRecord {
        kind: ClipKind::ActionClipItem,
        execute_param: param.into(),
        ..ClipRecord::new_text(body, "")
    };
    let favorite = FavorRecord::from_clip(&clip, None);
    host.store().lock().insert_favor(&favorite).unwrap();
    host.set_shell_open_runner(|_| panic!("unexpected external action"));
    host.set_input_runner(|_| panic!("menu favorites must not paste"));
    target(CeaBoxSource::Favorite, &favorite.id)
}

fn usage(host: &HostState, id: &str) -> i32 {
    host.store()
        .lock()
        .get_usage(&crate::store::favor_usage_key(id))
        .unwrap()
        .usage_count
}

#[test]
fn protected_search_cannot_load_external_menu_data() {
    let mut f = fixture();
    f.host.keyboard_input_qa = true;
    let request = f.host.capture_native_ceabox_execute().unwrap();
    f.host.begin_ceabox_effect(&request).unwrap();
    let result = f
        .host
        .load_ceabox_menu(&request, "file", || panic!("external data"));
    assert!(result.unwrap_err().contains("KEYBOARD_QA_SIDE_EFFECT"));
    assert!(!f.host.super_menu_active());
}

#[test]
fn replacing_a_menu_retires_the_previous_session() {
    let f = fixture();
    let old = f.host.menu_create_session_ex("text", "", 0, 78);
    let id = old["sessionId"].as_str().unwrap();
    assert_eq!(f.host.menu_session_target_handle(id), 78);
    let item = menu_favorite(&f.host, MENU_TEXT, "");
    let request = f.host.capture_native_ceabox_execute().unwrap();
    f.host.execute_native_ceabox(&request, &item).unwrap();
    assert!(!f.host.menus.close(id));
    assert!(f.host.super_menu_active());
}

#[test]
fn only_supported_templates_are_routed_without_parameters() {
    use crate::quicker_action::{FAVOR_ADDER, MENU_BOOKMARKS, MENU_WINDOW};
    for (body, expected) in [
        (MENU_WINDOW, Some("window")),
        (MENU_BOOKMARKS, Some("bookmarks")),
        (FAVOR_ADDER, None),
        ("文件菜单", None),
    ] {
        let mut item = FavorRecord::from_clip(&ClipRecord::new_text(body, ""), None);
        item.kind = ClipKind::ActionClipItem;
        assert_eq!(menu::category(&item), expected);
        item.execute_param = " ".into();
        assert_eq!(menu::category(&item), None);
    }
}

#[test]
fn known_favorites_open_one_native_menu_for_the_original_window() {
    for (body, action) in [
        (MENU_FILE.to_owned(), "file"),
        (
            json!({"Id":"local-file","TemplateId":MENU_FILE}).to_string(),
            "file",
        ),
        (
            json!({"Action":{"Id":"local-reopen","SharedActionId":MENU_REOPEN}}).to_string(),
            "reopen",
        ),
        (
            json!({"Id":"local-text","SourceActionInfo":{"Id":MENU_TEXT}}).to_string(),
            "text",
        ),
    ] {
        let f = fixture();
        let item = menu_favorite(&f.host, &body, "");
        let request = f.host.capture_native_ceabox_execute().unwrap();
        f.host.inner.lock().last_non_host_fg = 99;
        f.host.execute_native_ceabox(&request, &item).unwrap();
        let menu = f.host.super_menu_state_detail();
        assert_eq!(menu["visible"], true);
        assert_eq!(menu["action"], action);
        let id = menu["sessionId"].as_str().unwrap();
        assert_eq!(f.host.menu_session_target_handle(id), 42);
        assert!(!f.host.ceabox_native_snapshot().visible);
        assert_eq!(
            f.host.execute_native_ceabox(&request, &item).unwrap_err(),
            RETIRED
        );
        assert_eq!(f.host.super_menu_state_detail()["sessionId"], id);
        assert_eq!(usage(&f.host, &item.id), 1);
    }
}

#[test]
fn missing_or_retired_menu_target_never_falls_back_or_records_usage() {
    let f = fixture();
    let item = menu_favorite(&f.host, MENU_FILE, "");
    let mut request = f.host.capture_native_ceabox_execute().unwrap();
    request.target = None;
    assert!(f.host.execute_native_ceabox(&request, &item).is_err());
    assert!(!f.host.super_menu_active());
    assert_eq!(usage(&f.host, &item.id), 0);

    let request = f.host.capture_native_ceabox_execute().unwrap();
    f.host.ceabox_retire_execution();
    assert_eq!(
        f.host.execute_native_ceabox(&request, &item).unwrap_err(),
        RETIRED
    );
    assert!(!f.host.super_menu_active());
    assert_eq!(usage(&f.host, &item.id), 0);
}

#[test]
fn parameterized_template_preserves_the_stored_action_and_argument() {
    let f = fixture();
    let body = json!({"Id":"custom-action","TemplateId":MENU_FILE}).to_string();
    let item = menu_favorite(&f.host, &body, "custom");
    let opened = Arc::new(Mutex::new(Vec::new()));
    let calls = opened.clone();
    f.host.set_shell_open_runner(move |uri| {
        calls.lock().push(uri.to_owned());
        Ok(())
    });
    let request = f.host.capture_native_ceabox_execute().unwrap();
    f.host.execute_native_ceabox(&request, &item).unwrap();
    assert_eq!(*opened.lock(), ["quicker:runaction:custom-action?custom"]);
    assert!(!f.host.super_menu_active());
    assert_eq!(usage(&f.host, &item.id), 1);
}

#[test]
fn clipboard_template_still_pastes_its_payload() {
    let f = fixture();
    insert_clip(&f.host, "history-menu", MENU_FILE, ClipKind::ActionClipItem);
    f.host
        .set_shell_open_runner(|_| panic!("history must not launch actions"));
    let writes = Arc::new(AtomicUsize::new(0));
    let count = writes.clone();
    f.host.set_clipboard_ui_runner(move |job| {
        job()?;
        count.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });
    let request = f.host.capture_native_ceabox_execute().unwrap();
    f.host
        .execute_native_ceabox(&request, &target(CeaBoxSource::Clipboard, "history-menu"))
        .unwrap();
    assert_eq!(writes.load(Ordering::SeqCst), 1);
    assert!(!f.host.super_menu_active());
}

#[test]
fn a_retired_search_or_newer_menu_wins_during_context_loading() {
    for newer_menu in [false, true] {
        let f = fixture();
        let request = f.host.capture_native_ceabox_execute().unwrap();
        f.host.begin_ceabox_effect(&request).unwrap();
        let mut replacement = None;
        let result = f.host.load_ceabox_menu(&request, "file", || {
            if newer_menu {
                replacement = Some(f.host.menu_create_session_ex("text", "", 0, 77));
            }
            f.host.ceabox_hide();
            f.host.ceabox_show(CeaBoxSource::All, None);
            Default::default()
        });
        assert_eq!(result.unwrap_err(), RETIRED);
        assert!(f.host.ceabox_native_snapshot().visible);
        if let Some(menu) = replacement {
            assert_eq!(
                f.host.super_menu_state_detail()["sessionId"],
                menu["sessionId"]
            );
            assert_eq!(
                f.host
                    .menu_session_target_handle(menu["sessionId"].as_str().unwrap()),
                77
            );
        } else {
            assert!(!f.host.super_menu_active());
        }
    }
}

#[test]
fn panel_open_uses_owned_target_and_never_executes_an_old_menu_node() {
    for (body, action) in [
        (MENU_FILE.to_owned(), "file"),
        (
            json!({"Id":"local-text","TemplateId":MENU_TEXT}).to_string(),
            "text",
        ),
        (MENU_REOPEN.to_owned(), "reopen"),
    ] {
        let f = fixture();
        let host = &f.host;
        host.inner.lock().extras.panel.file_default_click_action = "Open".into();
        let entry = menu_favorite(host, &body, "");
        let item = host.store().lock().get_favor(&entry.id).unwrap();
        let invoke = || {
            host.panel_invoke(&json!({
                "favorId":"test","itemId":entry.id,"sourceWindowHandle":333,"targetWindowHandle":777
            }))
        };
        host.inner.lock().last_non_host_fg = 0;
        assert!(invoke().is_err());
        assert!(!host.super_menu_active());
        host.inner.lock().last_non_host_fg = 42;
        assert_eq!(
            host.favor_execute_menu_item(&entry.id, 42, 0).unwrap_err(),
            menu::STALE
        );
        assert_eq!(
            host.run_native_quicker_favorite(&item, Arc::new(|| Ok(())))
                .unwrap_err(),
            menu::STALE
        );
        assert_eq!(usage(host, &entry.id), 0);
        assert_eq!(invoke().unwrap()["action"], "executed");
        let session = host.super_menu_state_detail();
        assert_eq!(session["action"], action);
        assert_eq!(session["visible"], true);
        assert_eq!(
            host.menu_session_target_handle(session["sessionId"].as_str().unwrap()),
            42
        );
        assert_eq!(usage(host, &entry.id), 1);
    }
}

#[test]
fn panel_menu_load_cannot_replace_a_newer_menu_or_switch_windows() {
    let mut f = fixture();
    let entry = menu_favorite(&f.host, MENU_FILE, "");
    let item = f.host.store().lock().get_favor(&entry.id).unwrap();
    let original = (42, f.host.inner.lock().super_menu.generation);
    f.host.keyboard_input_qa = true;
    assert!(f
        .host
        .open_panel_favorite_menu(&item, "file", original, || panic!("external data"))
        .unwrap_err()
        .contains("KEYBOARD_QA_SIDE_EFFECT"));
    f.host.keyboard_input_qa = false;
    for switch in [true, false] {
        let host = &f.host;
        host.inner.lock().last_non_host_fg = 42;
        let result = host.open_panel_favorite_menu(&item, "file", original, || {
            if switch {
                host.inner.lock().last_non_host_fg = 78;
            } else {
                host.menu_create_session_ex("text", "", 0, 42);
            }
            host.menu_build_context("file", "")
        });
        assert_eq!(result.unwrap_err(), menu::STALE);
        assert_eq!(usage(host, &entry.id), 0);
        if switch {
            assert!(!host.super_menu_active());
        } else {
            assert_eq!(host.super_menu_state_detail()["action"], "text");
        }
    }
}
