//! Exercise the production favorites panel in a dedicated, isolated GPUI process.
use super::*;
use gpui::{AsyncApp, Timer};

fn open(
    host: &Arc<HostState>,
    tokens: &DesignTokens,
    existing: &mut Option<WindowHandle<PanelWindow>>,
    folder: &str,
    app: &mut App,
) {
    host.panel_show(&json!({"favorId":folder})).unwrap();
    let task = std::iter::from_fn(|| host.take_chrome_task())
        .find(|t| matches!(t.command(), ChromeCommand::ShowPanel))
        .expect("The host must dispatch a real panel presentation");
    assert!(host.prepare_chrome_task(task));
    PanelWindow::show(existing, host.clone(), tokens.clone(), false, app).unwrap();
}

async fn ready(
    handle: WindowHandle<PanelWindow>,
    host: &HostState,
    folder: &str,
    cx: &mut AsyncApp,
) {
    for _ in 0..120 {
        Timer::after(Duration::from_millis(40)).await;
        if cx.update(|app| {
            PanelWindow::maintain(handle, host, false, app);
            handle.update(app, |view, window, _| {
                assert!(view.error.is_none(), "Panel error: {:?}", view.error);
                view.initialized && view.committed_scope.is_some() && view.action_available()
                    && view.page["currentFavorId"].as_str() == Some(folder) && !view.items.is_empty()
                    && view.geometry.is_some() && crate::macos_window::tool_window_resizable(window)
                    // Accept only a visible native window with the requested AppKit level.
                    && view.placement.observe(window, host).is_some()
            }).unwrap()
        }).unwrap() {
            host.capture_native_panel_action(None).unwrap();
            return;
        }
    }
    panic!("Panel never became ready for its current page");
}

pub async fn exercise_mac_panel(
    host: Arc<HostState>,
    tokens: DesignTokens,
    smoke: bool,
    cx: &mut AsyncApp,
) -> (f32, f32) {
    assert!(cliphost_core::is_headless() && host.alinko().is_none());
    for name in ["EACLIP_MAC_WORKSPACE_VISUAL", "CLIPHOST_GPUI_ISOLATED"] {
        assert_eq!(std::env::var(name).as_deref(), Ok("1"));
    }
    host.favor_add_text_items(&json!({"text":"志愿者签到表"}))
        .unwrap();
    let mut existing = None;
    cx.update(|app| open(&host, &tokens, &mut existing, "", app))
        .unwrap();
    let handle = existing.unwrap();
    ready(handle, &host, ORPHANS, cx).await;
    let (id, stamp) = handle
        .update(cx, |view, _, _| (view.hwnd, view.lifetime()))
        .unwrap();
    host.dismiss_native_window("panel");
    cx.update(|app| PanelWindow::hide(handle, app)).unwrap();
    assert!(host.capture_native_panel_action(None).is_err());
    Timer::after(Duration::from_millis(100)).await;
    handle
        .update(cx, |view, window, _| {
            assert!(!view.accepts(&stamp));
            assert!(view.placement.observe(window, &host).is_none());
        })
        .unwrap();

    let root = host
        .favor_folder_create(&json!({"title":"青屿设计周"}))
        .unwrap();
    let folder = host
        .favor_folder_create(&json!({"title":"现场导览", "parentId":root["id"]}))
        .unwrap();
    let root = root["id"].as_str().unwrap();
    let folder = folder["id"].as_str().unwrap();
    host.favor_add_text_items(&json!({"parentId":folder, "text":"从东侧入口领取导览手册"}))
        .unwrap();
    host.favor_add_text_items(&json!({"parentId":root, "lineByLine":true,
        "text":"海岸艺术中心\n开幕日程\n工作坊报名\n展位说明\n媒体联络\n交通指南\n嘉宾邀请函\n常用回复"
    })).unwrap();
    cx.update(|app| open(&host, &tokens, &mut existing, root, app))
        .unwrap();
    ready(handle, &host, root, cx).await;
    handle
        .update(cx, |view, _, cx| {
            assert_eq!(view.hwnd, id);
            assert!(!view.accepts(&stamp));
            view.query = "现场导览".into();
            view.filter_items(cx);
            assert_eq!(view.items.len(), 1);
            view.navigate_key("enter", None, cx);
        })
        .unwrap();
    ready(handle, &host, folder, cx).await;
    handle.update(cx, |view, _, cx| view.back(cx)).unwrap();
    ready(handle, &host, root, cx).await;
    for pin in [true, false] {
        host.apply_window_action_for("setPinned", pin, "panel");
        assert_eq!(host.panel_window_state_dto()["isPinned"], pin);
        ready(handle, &host, root, cx).await;
    }
    handle
        .update(cx, |view, _, cx| {
            view.nav_visible = true;
            view.rebuild_rows(cx);
            cx.notify();
        })
        .unwrap();
    Timer::after(Duration::from_millis(400)).await;
    if smoke {
        ContextMenuPopup::exercise_mac_panel_menu(&host, &tokens, cx).await;
    }
    println!("GPUI favorites panel opened unfiled items, reused its window, searched, navigated and toggled pinning on Metal.");
    handle
        .update(cx, |_, window, _| {
            let size = window.viewport_size();
            (f32::from(size.width), f32::from(size.height))
        })
        .unwrap()
}
