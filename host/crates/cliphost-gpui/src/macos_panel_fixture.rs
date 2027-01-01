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
    host.native_open_favorites_panel(folder).unwrap();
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

fn check_option_drop(host: &HostState, root: &str, folder: &str, note: &str) {
    let before = host.favor_tree().unwrap();
    let drag = ContentDrag::favorite(
        Some(root.into()),
        vec![note.into()],
        vec![vec![root.into(), note.into()]],
        text(&before, "dragRevision"),
        2,
        3,
        "海岸艺术中心".into(),
    );
    let target = DropTarget {
        parent_id: Some(folder.into()),
        anchor_id: None,
        placement: Placement::Into,
    };
    let option = gpui::Modifiers {
        alt: true,
        ..Default::default()
    };
    let (target, copy) = panel_drop(&before, &drag, Some(target), &option).unwrap();
    let result = host
        .favorite_drag_apply(&drag.request(&target, copy))
        .unwrap();
    let after = host.favor_tree().unwrap();
    let clone = result["selectedIds"][0].as_str().unwrap();
    assert_ne!(clone, note);
    assert_eq!(after["childrenById"][root], before["childrenById"][root]);
    assert!(after["childrenById"][folder]
        .as_array()
        .unwrap()
        .iter()
        .any(|id| id == clone));
    host.favorite_drag_undo(
        &json!({"undoId":result["undoId"],"expectedRevision":result["revision"]}),
    )
    .unwrap();
    assert_eq!(
        before["childrenById"],
        host.favor_tree().unwrap()["childrenById"]
    );
    println!("Mac panel Option-drop copied to a separate folder without moving the original and undo restored both.");
}

fn check_drag_source(view: &mut PanelWindow, folder: &str, note: &str, cx: &mut Context<PanelWindow>) {
    assert!(cliphost_core::is_headless() && !crate::favorite_drag::macos_interactive());
    let index = view.items.iter().position(|item| item["id"].as_str() == Some(note)).unwrap();
    let selected = (view.selected.clone(), view.index, view.anchor);
    view.select(index, false, false, cx);
    let revision = text(&view.tree, "dragRevision");
    let drag = ContentDrag::favorite(
        Some(folder.into()), view.selected_ids(true), vec![vec![folder.into(), note.into()]],
        revision.clone(), view.page_generation, view.native_session, "海岸艺术中心".into(),
    );
    view.begin_content_drag(&drag, cx);
    assert!(view.dragging && panel_export_matches(
        &drag, &view.tree, folder, &view.selected_ids(true), view.page_generation, view.native_session,
    ));
    // Do not start an NSDraggingSession. Verify the exact source transition
    // up to the system boundary in the same order as the live panel.
    let lease = view.host.acquire_native_incoming_drag("panel", view.hwnd).unwrap();
    let ticket = view.host.macos_panel_drag_ticket(lease, folder, &drag.item_ids, &revision).unwrap();
    assert!(view.host.prepare_macos_panel_drag_out(ticket).is_err(), "isolation must block export");
    assert!(view.host.release_native_incoming_drag(lease));
    assert!(view.host.macos_panel_drag_ticket(lease, folder, &drag.item_ids, &revision).is_none());
    view.finish_drag(cx);
    assert!(!drag.active() && !view.dragging);
    (view.selected, view.index, view.anchor) = selected;
    println!("GPUI panel drag acquired its own lease on Metal and retired without accessing another application.");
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
    let hover = handle.update(cx, |view, _, cx| {
        let row = panel_hover_item(&view.items[0], &view.tree).unwrap();
        assert_eq!(row.summary, "志愿者签到表");
        assert!(view.macos_hover_current(&row.id, 0, view.page_generation, view.native_session, false, cx));
        let binding = view.macos_hover.favorite(
            view.host.clone(),
            crate::view::macos_hover::Page::Panel(cx.weak_entity()),
            &row, (0, view.page_generation, view.native_session), true,
            view.tokens.theme(view.dark),
        );
        assert!(binding.is_some());
        let ticket = view.macos_hover_request(&row.id).unwrap();
        assert!(ticket.current(&view.host));
        (ticket, row.id)
    }).unwrap();
    let worker = host.clone();
    let hover = cx.background_executor().spawn(async move {
        assert!(hover.0.authorize(&worker, &hover.1, true));
        hover.0
    }).await;
    let (id, stamp) = handle
        .update(cx, |view, _, _| (view.hwnd, view.lifetime()))
        .unwrap();
    host.dismiss_native_window("panel");
    cx.update(|app| PanelWindow::hide(handle, app)).unwrap();
    assert!(host.capture_native_panel_action(None).is_err());
    assert!(!hover.current(&host));
    println!("GPUI panel hover bound a short favorite on Metal and retired its own ticket on hide.");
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
    let added = host.favor_add_text_items(&json!({"parentId":root, "lineByLine":true,
        "text":"海岸艺术中心\n开幕日程\n工作坊报名\n展位说明\n媒体联络\n交通指南\n嘉宾邀请函\n常用回复"
    })).unwrap();
    if smoke {
        check_option_drop(
            &host,
            root,
            folder,
            added["createdIds"][0].as_str().unwrap(),
        );
    }
    cx.update(|app| open(&host, &tokens, &mut existing, root, app))
        .unwrap();
    ready(handle, &host, root, cx).await;
    if smoke {
        handle.update(cx, |view, _, cx| {
            check_drag_source(view, root, added["createdIds"][0].as_str().unwrap(), cx);
        }).unwrap();
    }
    let searched = handle
        .update(cx, |view, _, cx| {
            assert_eq!(view.hwnd, id);
            assert!(!view.accepts(&stamp));
            let original = input_generation(&host.panel_native_snapshot());
            view.query = "现场导览".into();
            view.filter_items(cx);
            assert_eq!(view.items.len(), 1);
            let filtered = input_generation(&host.panel_native_snapshot());
            assert_ne!(original.1, filtered.1, "filter must retire old panel clicks");
            view.filter_items(cx);
            assert_eq!(input_generation(&host.panel_native_snapshot()), filtered);
            view.lifetime()
        })
        .unwrap();
    // Exercise the real workspace dispatcher without installing global keys
    // or Paste Back. The production action also defers work out of the click.
    let raised = Rc::new(std::cell::Cell::new(false));
    let observed = raised.clone();
    cx.update(|app| {
        app.on_action(move |_: &crate::macos_workspace::ShowFavoritesPanel, app| {
            let observed = observed.clone();
            app.defer(move |app| observed.set(PanelWindow::raise_for_launch(handle, "", app)));
        });
        crate::macos_workspace::invoke("panel", app).unwrap();
    })
    .unwrap();
    for _ in 0..40 {
        if raised.get() {
            break;
        }
        Timer::after(Duration::from_millis(25)).await;
    }
    assert!(raised.get(), "Missing typed workspace panel command");
    handle
        .update(cx, |view, _, cx| {
            assert!(view.accepts(&searched));
            assert_eq!(view.query, "现场导览");
            let before = input_generation(&host.panel_native_snapshot());
            view.navigate_key("enter", None, cx);
            assert_ne!(input_generation(&host.panel_native_snapshot()).1, before.1,
                "directory change must retire input before the worker returns");
        })
        .unwrap();
    println!(
        "GPUI panel shortcut retained the active folder and search without replacing its window."
    );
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
