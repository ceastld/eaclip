use super::*;
use tempfile::tempdir;

fn key(vk: u32) -> KeyEvent {
    KeyEvent { vk, down: true, alt: false, ctrl: false, shift: false, win: false, now_ms: 1 }
}

#[test]
fn native_close_clipboard_ends_fake_focus_and_allows_next_show() {
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 28965).unwrap();
    host.set_window_runtime_ready(true);
    host.inner.lock().config.enable_no_focus_mode = true;
    for mode in ["Hide", "Fold", "EdgeHide"] {
        host.inner.lock().config.dismiss_behavior = mode.into();
        host.request_show();
        assert!(host.hide_snapshot().has_fake_focus);
        host.dismiss_native_window("clipboard");
        let commands = std::iter::from_fn(|| host.take_chrome_command()).collect::<Vec<_>>();
        assert!(matches!(commands.last(), Some(ChromeCommand::Hide)), "native close must follow a queued show");
        let state = host.hide_snapshot();
        assert!(!state.visible, "{mode}");
        assert!(!state.has_fake_focus, "{mode}");
        assert!(!host.clipboard_no_activate());
        assert!(!host.dispatch_low_level_key(key(0x28)), "hidden window swallowed Down");
        assert!(!host.dispatch_low_level_key(key(0x1B)), "hidden window swallowed Esc");
        host.request_show();
        assert!(host.hide_snapshot().visible);
        assert!(host.hide_snapshot().has_fake_focus);
    }
}

#[cfg(feature = "fusion")]
#[test]
fn capture_source_dismisses_only_its_own_surface_and_preserves_pinning() {
    use crate::fusion::CaptureSource;
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 28965).unwrap();
    host.set_main_hwnd(42);
    assert_eq!(host.fusion_window_handle(CaptureSource::Global), 0);
    assert_eq!(host.fusion_window_handle(CaptureSource::Workspace), 42);
    host.set_main_hwnd(0);
    for pinned in [false, true] {
        for source in [CaptureSource::Global, CaptureSource::Workspace, CaptureSource::Clipboard, CaptureSource::SuperMenu] {
            host.request_show();
            host.set_window_pinned(pinned);
            {
                let mut inner = host.inner.lock();
                inner.ui.main_visible = true;
                inner.ui.panel_visible = true;
            }
            while host.take_chrome_command().is_some() {}
            host.prepare_capture_from(source).unwrap();
            let commands = std::iter::from_fn(|| host.take_chrome_command()).collect::<Vec<_>>();
            assert_eq!(commands.iter().any(|cmd| matches!(cmd, ChromeCommand::HideMain)), source == CaptureSource::Workspace);
            assert_eq!(commands.iter().any(|cmd| matches!(cmd, ChromeCommand::Hide)), source == CaptureSource::Clipboard);
            assert!(!commands.iter().any(|cmd| matches!(cmd, ChromeCommand::HidePanel)));
            assert_eq!(host.inner.lock().ui.main_visible, source != CaptureSource::Workspace);
            assert!(host.inner.lock().ui.panel_visible);
            assert_eq!(host.hide_snapshot().visible, source != CaptureSource::Clipboard);
            assert_eq!(host.hide_snapshot().is_pinned, pinned);
        }
    }
}

#[cfg(feature = "fusion")]
#[test]
fn capture_selector_blur_and_clicks_do_not_dismiss_and_expiry_restores_real_clicks() {
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 28965).unwrap();
    host.set_window_runtime_ready(true);
    host.set_clipboard_web_view_ready(true);
    host.inner.lock().config.enable_no_focus_mode = true;
    for startup_failed in [false, true] {
        for pinned in [false, true] {
            host.request_show();
            host.set_window_pinned(pinned);
            host.set_pointer_in_host(true);
            while host.take_chrome_command().is_some() {}
            host.prepare_fusion_capture(false).unwrap();
            let stamp = host.inner.lock().capture_visibility.unwrap().started;
            if !startup_failed {
                host.reconcile_capture_visibility(stamp, stamp + Duration::from_millis(10), true, None);
            }
            host.notify_deactivated();
            host.on_foreground_hwnd(123);
            host.notify_outside_click_at(-10000,-10000);
            host.set_pointer_in_host(false);
            assert_eq!(host.poll_hide().reason, "capture-visible");
            assert!(!host.dispatch_low_level_key(key(0x1B)), "selector must receive Escape");
            assert!(host.hide_snapshot().visible);
            assert_eq!(host.hide_snapshot().is_pinned,pinned);
            if startup_failed {
                host.reconcile_capture_visibility(stamp, stamp + Duration::from_secs(3), false, Some((10, 10)));
            } else {
                let end = stamp + Duration::from_millis(100);
                host.reconcile_capture_visibility(stamp, end, false, Some((10, 10)));
                host.reconcile_capture_visibility(stamp, end + Duration::from_millis(210), false, Some((10, 10)));
            }
            assert!(host.hide_snapshot().visible);
            assert!(host.inner.lock().capture_visibility.unwrap().settled);
            // A real outside click after selection/cancellation restores ordinary policy.
            assert!(!host.try_dispatch_input_mouse(0x0201, -10000,-10000,0));
            assert!(host.inner.lock().capture_visibility.is_none());
            assert_eq!(host.hide_snapshot().visible,pinned);
        }
    }
}

#[cfg(feature = "fusion")]
#[test]
fn capture_cancellation_keeps_static_pointer_but_new_motion_restores_auto_hide() {
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 28965).unwrap();
    host.request_show();
    host.prepare_fusion_capture(false).unwrap();
    let stamp = host.inner.lock().capture_visibility.unwrap().started;
    host.reconcile_capture_visibility(stamp, stamp + Duration::from_secs(3), false, Some((10, 10)));
    let mut inner = host.inner.lock();
    assert!(HostState::capture_preserves_pointer_locked(&mut inner, (10, 10)));
    assert!(!HostState::capture_preserves_pointer_locked(&mut inner, (11, 10)));
    assert!(inner.capture_visibility.is_none());
}

#[cfg(feature = "fusion")]
#[test]
fn direct_favorite_worker_failure_releases_input_on_exit_not_startup_timeout() {
    use crate::fusion::CaptureSource;
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 28965).unwrap();
    host.request_show();
    let started = host.prepare_capture_from(CaptureSource::SuperMenu).unwrap().unwrap();
    host.reconcile_capture_visibility(started, started + Duration::from_secs(4), false, None);
    assert!(host.inner.lock().capture_visibility.unwrap().holding_input());
    host.finish_capture_visibility_preservation(Some(started));
    let exit = host.inner.lock().capture_visibility.unwrap().idle_since.unwrap();
    host.reconcile_capture_visibility(started, exit + Duration::from_millis(210), false, Some((10, 10)));
    assert!(host.inner.lock().capture_visibility.unwrap().settled);
    assert!(host.hide_snapshot().visible);
}

#[cfg(feature = "fusion")]
#[test]
fn accepted_capture_that_finishes_before_first_poll_uses_short_release_tail() {
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 28965).unwrap();
    host.request_show();
    host.prepare_fusion_capture(false).unwrap();
    let started = {
        let mut inner = host.inner.lock();
        let guard = inner.capture_visibility.as_mut().unwrap();
        // The resident had a confirmed pending request when arming this guard.
        guard.seen_busy = true;
        guard.started
    };
    host.reconcile_capture_visibility(started, started + Duration::from_millis(10), false, None);
    host.reconcile_capture_visibility(started, started + Duration::from_millis(220), false, Some((0, 0)));
    assert!(host.inner.lock().capture_visibility.unwrap().settled);
    assert!(host.hide_snapshot().visible);
}

#[cfg(feature = "fusion")]
#[test]
fn capture_selector_escape_does_not_close_underlying_context_menu() {
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 28965).unwrap();
    host.set_window_runtime_ready(true);
    host.request_show();
    assert!(host.acquire_native_context_menu(1, "clipboard"));
    host.prepare_fusion_capture(false).unwrap();
    let esc = key(0x1B);
    assert!(!host.dispatch_low_level_key(esc));
    assert!(host.native_context_menu_is_current(1));
    assert!(host.hide_snapshot().visible);
}
#[cfg(feature = "fusion")]
#[test]
fn capture_visibility_never_blocks_explicit_hide_or_reopens_retired_clipboard() {
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 28965).unwrap();
    host.request_show();
    host.set_window_pinned(true);
    host.prepare_fusion_capture(false).unwrap();
    let stamp = host.inner.lock().capture_visibility.unwrap().started;
    host.window_hide();
    assert!(!host.hide_snapshot().visible);
    assert!(host.inner.lock().capture_visibility.is_none());
    host.reconcile_capture_visibility(stamp, stamp + Duration::from_secs(5), false, None);
    assert!(!host.hide_snapshot().visible);
    host.request_show();
    assert!(host.hide_snapshot().visible);
    assert!(host.inner.lock().capture_visibility.is_none());
}

#[test]
fn native_close_main_and_panel_hide_only_the_requested_host() {
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 28965).unwrap();
    host.request_show();
    host.inner.lock().ui.main_visible = true;
    host.inner.lock().ui.panel_visible = true;
    host.inner.lock().ui.panel_no_focus_session = true;
    host.inner.lock().ui.panel_fake_focus = true;
    while host.take_chrome_command().is_some() {}
    host.dismiss_native_window("panel");
    assert!(matches!(host.take_chrome_command(), Some(ChromeCommand::HidePanel)));
    {
        let inner = host.inner.lock();
        assert!(!inner.ui.panel_visible);
        assert!(!inner.ui.panel_no_focus_session);
        assert!(!inner.ui.panel_fake_focus);
        assert!(inner.ui.main_visible);
    }
    host.dismiss_native_window("main");
    assert!(matches!(host.take_chrome_command(), Some(ChromeCommand::HideMain)));
    assert!(!host.inner.lock().ui.main_visible);
    assert!(host.hide_snapshot().visible);
}

#[test]
fn quick_paste_escape_keeps_later_chord_and_rejects_obsolete_window_commands() {
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 28965).unwrap();
    host.add_text(&json!({ "text": "Escape then new chord" })).unwrap();
    let key = |vk, down, now_ms| KeyEvent { vk, down, alt: true,
        ctrl: false, shift: false, win: false, now_ms };
    host.qp_handle_key_with_dispatch(key(0xc0, true, 1), true);
    host.poll_quick_paste();
    host.qp_web_action(&json!({ "action": "placementReady" }));
    host.qp_handle_key_with_dispatch(key(0xc0, false, 2), true);
    assert_eq!(host.qp_handle_key_with_dispatch(key(0x1b, true, 3), true)["command"], "Cancel");
    assert_eq!(host.qp_handle_key_with_dispatch(key(0xc0, true, 4), true)["command"], "BeginSession");
    host.poll_quick_paste();
    assert_eq!(host.qp_state_detail()["visible"], true);
    assert!(!host.prepare_chrome_command(ChromeCommand::HideQuickPaste), "old hide closed the fresh session");
    host.qp_debug_end();
    assert!(!host.prepare_chrome_command(ChromeCommand::ShowQuickPaste), "old show reopened a canceled session");
    assert_eq!(host.qp_state_detail()["visible"], false);
}

#[test]
fn quick_paste_native_cancel_retires_queued_begin_but_next_chord_still_opens() {
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 28965).unwrap();
    host.window_hide();
    host.add_text(&json!({ "text": "cancel queued opening" })).unwrap();
    while host.take_chrome_command().is_some() {}
    let trigger = |now_ms| KeyEvent { vk: 0xc0, down: true, alt: true,
        ctrl: false, shift: false, win: false, now_ms };
    assert_eq!(host.qp_handle_key_with_dispatch(trigger(1), true)["command"], "BeginSession");
    host.dismiss_native_window("quick-paste");
    host.poll_quick_paste();
    assert_eq!(host.qp_state_detail()["visible"], false, "old queued opening survived native close");
    assert_eq!(host.qp_handle_key(KeyEvent { vk: 0x12, down: false, alt: false,
        ctrl: false, shift: false, win: false, now_ms: 2 })["command"], "None");
    // A fresh chord requires releasing the trigger from the canceled press.
    assert_eq!(host.qp_handle_key_with_dispatch(KeyEvent { down: false, ..trigger(2) }, true)["command"], "None");
    assert_eq!(host.qp_handle_key_with_dispatch(trigger(3), true)["command"], "BeginSession");
    host.poll_quick_paste();
    assert_eq!(host.qp_state_detail()["visible"], true, "a fresh chord was incorrectly canceled");
    host.qp_debug_end();
}

#[test]
fn native_close_quick_paste_cancels_reveal_and_releases_keyboard() {
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 28965).unwrap();
    host.window_hide();
    host.add_text(&json!({ "text": "close without pasting" })).unwrap();
    assert_eq!(host.qp_debug_begin()["sessionActive"], true);
    while host.take_chrome_command().is_some() {}
    host.dismiss_native_window("quick-paste");
    assert_eq!(host.qp_debug_status()["sessionActive"], false);
    assert_eq!(host.qp_state_detail()["visible"], false);
    assert_eq!(host.qp_handle_key(key(0x28))["verdict"], "Pass");
    assert_eq!(host.qp_handle_key(KeyEvent { vk: 0x12, down: false, ..key(0x12) })["command"], "None");
    {
        let inner = host.inner.lock();
        assert!(!inner.qp.awaiting_reveal);
        assert!(inner.qp.reveal_deadline.is_none());
        assert_eq!(inner.qp.push_burst_left, 0);
        assert!(inner.qp.armed.is_none());
        assert!(!inner.qp_wheel_hit.visible);
    }
    assert!(matches!(host.take_chrome_command(), Some(ChromeCommand::HideQuickPaste)));
    assert!(host.take_chrome_command().is_none());
    assert_eq!(host.qp_debug_begin()["sessionActive"], true);
}

#[test]
fn native_close_super_menu_retires_session_and_releases_escape() {
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 28965).unwrap();
    host.set_window_runtime_ready(true);
    host.window_hide();
    let opened = host.menu_create_session("favor");
    let session = opened["sessionId"].as_str().unwrap();
    assert_eq!(host.super_menu_state_detail()["visible"], true);
    host.dismiss_native_window("super-menu");
    assert_eq!(host.super_menu_state_detail()["visible"], false);
    assert!(host.menu_sessions()["sessions"].as_array().unwrap().is_empty());
    assert!(host.menu_nodes(session, "root").is_err());
    assert!(!host.dispatch_low_level_key(key(0x1B)));
    host.menu_create_session("favor");
    assert_eq!(host.super_menu_state_detail()["visible"], true);
}

#[test]
fn native_close_toast_clears_hover_and_stops_hidden_resize() {
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 28965).unwrap();
    host.toast_show();
    host.toast_web_action(&json!({ "action": "hover" }));
    host.dismiss_native_window("copy-toast");
    while host.take_chrome_command().is_some() {}
    host.toast_web_action(&json!({ "action": "contentBounds", "height": 500, "devicePixelRatio": 1 }));
    assert!(host.take_chrome_command().is_none(), "late content bounds reopened a closed toast");
    let inner = host.inner.lock();
    assert!(!inner.toast.visible);
    assert!(!inner.toast.hovered);
    assert!(inner.toast.idle_deadline.is_none());
    assert!(inner.toast.overlay_place.is_none());
}

#[test]
fn native_navigation_restores_hidden_or_folded_clipboard_without_stealing_focus() {
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 28965).unwrap();
    host.inner.lock().config.enable_no_focus_mode = true;
    host.inner.lock().last_non_host_fg = 123;

    for folded in [false, true] {
        for route in ["/clipboard", "/favorites", "/quick-edit?id=owned-fixture"] {
            if folded {
                host.request_show();
                host.apply_window_action("setCollapsed", true);
                assert!(host.hide_snapshot().is_collapsed);
            } else {
                host.window_hide();
                assert!(!host.hide_snapshot().visible);
                assert!(!host.clipboard_no_activate());
            }
            while host.take_chrome_command().is_some() {}

            host.show_web_route(route);

            let snapshot = host.hide_snapshot();
            assert!(snapshot.visible, "{route}, folded={folded}");
            assert!(!snapshot.is_collapsed);
            assert!(snapshot.has_fake_focus);
            assert!(host.clipboard_no_activate());
            assert!(!host.should_activate_on_show());
            assert_eq!(host.inner.lock().last_non_host_fg, 123);
            assert!(matches!(host.take_chrome_command(), Some(ChromeCommand::Show)));
            assert_eq!(host.take_pending_nav("clipboard").as_deref(), Some(route));
            assert!(host.take_pending_nav("main").is_none());
        }
    }

    host.inner.lock().config.enable_no_focus_mode = false;
    host.window_hide();
    host.show_web_route("/clipboard");
    assert!(host.should_activate_on_show());
    assert!(!host.clipboard_no_activate());
}

#[test]
fn macos_source_app_names_follow_copy_time_and_omit_hidden_and_unsafe_entries() {
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 28965).unwrap();
    let at = Utc::now();
    let names = ["Editor Pro", "com.example.Sample.exe", " редактор Mac ", "EDITOR PRO",
        "Recently Cleared", "/some/binary", "two;entries", "invalid\nlabel", ""];
    let rows: Vec<_> = names.into_iter().enumerate().map(|(index, name)| {
        let mut row = ClipRecord::new_text(&index.to_string(), name);
        row.create_time = at + chrono::Duration::seconds(index as i64);
        row.is_top = index == 0;
        row
    }).collect();
    host.store().lock().insert_clips(&rows).unwrap();
    host.inner.lock().deferred_hidden.lock().insert(rows[4].id.clone());
    assert_eq!(host.macos_source_app_names(), ["EDITOR PRO", "редактор Mac", "com.example.Sample.exe"]);
}

#[test]
fn macos_reopen_resolves_only_the_primary_tab_for_this_session() {
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let paths = AppPaths::from_data_root(dir.path().join("data"));
    let host = HostState::open(paths.clone(), 28965).unwrap();
    let report = |route: &str| {
        host.chrome_web_action(&json!({
            "kind": "clipboardHostChrome", "sourceHostWindow": "clipboard", "route": route
        }));
    };
    report("/favorites");
    assert!(!host.native_clipboard_reopens_favorites());
    host.settings_form_update(&json!({
        "configId": "clip", "values": { "RememberClipboardTab": true }
    })).unwrap();
    for route in ["/clipboard", "/favorites-other", "/quick-edit?from=/favorites"] {
        report(route);
        assert!(!host.native_clipboard_reopens_favorites(), "{route}");
    }
    for route in ["/favorites/new?draftId=old", "/favorites#folder", "/favorites?itemId=a"] {
        report(route);
        assert!(host.native_clipboard_reopens_favorites(), "{route}");
    }
    drop(host);
    let host = HostState::open(paths, 28965).unwrap();
    assert!(!host.native_clipboard_reopens_favorites());
    host.chrome_web_action(&json!({"kind":"clipboardHostChrome", "route":"/favorites"}));
    assert!(host.native_clipboard_reopens_favorites());
}

#[test]
fn remember_clipboard_tab_applies_to_show_and_toggle_without_replaying_navigation() {
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 28965).unwrap();
    // The first cases exercise no-focus mode. macOS starts in focus mode.
    // Both modes are tested explicitly below regardless of the OS default.
    host.inner.lock().config.enable_no_focus_mode = true;
    let report_route = |route: &str| {
        host.chrome_web_action(&json!({
            "kind": "clipboardHostChrome", "sourceHostWindow": "clipboard", "route": route
        }));
    };
    report_route("/favorites");
    host.execute_verb("clip show").unwrap();
    assert_eq!(host.take_pending_nav("clipboard").as_deref(), Some("/clipboard"));

    host.settings_form_update(&json!({
        "configId": "trigger", "values": { "RememberClipboardTab": true }
    })).unwrap();
    for (current, command, expected) in [
        ("/favorites?itemId=a&focusSearch=1", "clip show", "/favorites"),
        ("/favorites/new?draftId=old", "clip toggle", "/favorites"),
        ("/favorites#folder", "clip show --tab none", "/favorites"),
        ("/favorites", "clip show --focus-search", "/favorites?focusSearch=1"),
        ("/favorites", "clip show -t clip", "/clipboard"),
        ("/clipboard", "clip toggle", "/clipboard"),
        ("/clipboard", "clip toggle --tab favor", "/favorites"),
        ("/clipboard", "favor show", "/favorites"),
        ("/quick-edit?id=old", "clip show", "/clipboard"),
    ] {
        report_route(current);
        host.window_hide();
        host.execute_verb(command).unwrap();
        assert!(host.hide_snapshot().visible);
        assert_eq!(host.take_pending_nav("clipboard").as_deref(), Some(expected), "{current} → {command}");
    }

    report_route("/favorites");
    host.execute_verb("clip toggle").unwrap();
    assert!(!host.hide_snapshot().visible);
    assert!(host.take_pending_nav("clipboard").is_none());
    host.inner.lock().config.enable_no_focus_mode = false;
    host.execute_verb("clip toggle").unwrap();
    assert_eq!(host.take_pending_nav("clipboard").as_deref(), Some("/favorites?focusSearch=1"));
}

#[test]
fn remember_clipboard_tab_persists_the_preference_but_starts_on_history() {
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let paths = AppPaths::from_data_root(dir.path().join("data"));
    let host = HostState::open(paths.clone(), 28965).unwrap();
    host.settings_form_update(&json!({
        "configId": "trigger", "values": { "RememberClipboardTab": true }
    })).unwrap();
    host.chrome_web_action(&json!({"kind": "clipboardHostChrome", "route": "/favorites"}));
    drop(host);

    let host = HostState::open(paths, 28965).unwrap();
    let form = host.settings_form_get(&json!({"configId": "trigger"})).unwrap();
    let field = form["fields"].as_array().unwrap().iter()
        .find(|field| field["key"] == "RememberClipboardTab").unwrap();
    assert_eq!(field["value"], true);
    host.execute_verb("clip show").unwrap();
    let initial = if cfg!(target_os = "macos") { "/clipboard?focusSearch=1" } else { "/clipboard" };
    assert_eq!(host.take_pending_nav("clipboard").as_deref(), Some(initial));
}

#[test]
fn native_main_navigation_keeps_clipboard_hidden() {
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 28965).unwrap();
    host.window_hide();
    while host.take_chrome_command().is_some() {}
    for route in ["/main/home", "/main/settings", "/main/docs", "/settings/clip", "/docs?topic=keys"] {
        host.mark_main_hidden();
        host.show_web_route(route);
        assert!(host.inner.lock().ui.main_visible);
        assert!(!host.hide_snapshot().visible);
        assert!(matches!(host.take_chrome_command(), Some(ChromeCommand::ShowMain)));
        assert_eq!(host.take_pending_nav("main").as_deref(), Some(route));
        assert!(host.take_pending_nav("clipboard").is_none());
    }
}

#[test]
fn pending_navigation_survives_other_windows_opening_before_commands_are_drained() {
    crate::clipboard::force_headless(true);
    let dir = tempdir().unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 28965).unwrap();
    host.inner.lock().config.enable_no_focus_mode = true;
    let folder = host.favor_folder_create(&json!({ "title": "navigation fixture" })).unwrap();
    let folder_id = folder["id"].as_str().unwrap();

    host.execute_verb("clip show").unwrap();
    host.execute_verb("setting clip").unwrap();
    host.panel_show(&json!({ "folderId": folder_id })).unwrap();
    // The latest route for one host may replace its own earlier request only.
    host.show_web_route("/favorites");
    host.chrome_web_action(&json!({
        "kind": "appHostCommand", "command": "open", "route": "/main/home"
    }));

    assert_eq!(host.take_pending_nav("main").as_deref(), Some("/main/home"));
    assert!(host.take_pending_nav("main").is_none());
    assert_eq!(host.take_pending_nav("clipboard").as_deref(), Some("/favorites"));
    assert_eq!(host.take_pending_nav("panel"), Some(panel_spa_route(Some(folder_id))));
    assert!(host.take_pending_nav("clipboard").is_none());
    assert!(host.take_pending_nav("panel").is_none());
}
