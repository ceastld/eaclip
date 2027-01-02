//! Synthetic input goes through the real GPUI dispatch tree, without global
//! events, the system pasteboard or a production profile.
use cliphost_core::HostState;
use cliphost_gpui::{
    preview::{DesignTokens, PreviewModel, FIXTURE_JSON},
    view::{ClipboardPreview, UiModel},
    DesignAssets,
};
use gpui::{
    prelude::*, px, size, AnyWindowHandle, Application, Bounds, Keystroke, Timer, WindowBounds,
    WindowOptions,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) struct Snapshot {
    pub gallery: bool,
    pub session: String,
    pub report: std::path::PathBuf,
}

impl Snapshot {
    // Only the isolated visual example can request a frame. The Swift
    // harness checks this session and PID before capturing a single window.
    async fn ready(&self, cx: &mut gpui::AsyncApp) {
        assert!(cliphost_core::is_headless());
        Timer::after(Duration::from_millis(450)).await;
        let proof = serde_json::json!({
            "fixture": if self.gallery { "gallery" } else { "source" },
            "pid": std::process::id(), "session": self.session, "isolated": true,
            "theme": "light", "language": cliphost_core::i18n::displayed_language().wire_name(),
        });
        std::fs::write(&self.report, proof.to_string()).expect("Report the verified list frame");
        Timer::after(Duration::from_secs(10)).await;
        cx.update(|app| app.quit()).ok();
    }
}

pub(super) fn exercise(
    tokens: DesignTokens,
    host: Arc<HostState>,
    notice_ids: Vec<String>,
    snapshot: Option<Snapshot>,
) {
    assert!(cliphost_core::is_headless());
    let model = PreviewModel::from_json(FIXTURE_JSON).expect("Built-in history");
    Application::new().with_assets(DesignAssets).run(move |cx| {
        let editor_tokens = tokens.clone();
        let bounds = Bounds::centered(None, size(px(440.), px(680.)), cx);
        let handle = cx
            .open_window(
                WindowOptions {
                    titlebar: None,
                    window_min_size: Some(size(px(300.), px(250.))),
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    focus: true,
                    show: true,
                    ..Default::default()
                },
                move |window, cx| {
                    cx.new(|cx| {
                        ClipboardPreview::new(
                            tokens,
                            UiModel::Fixture(model),
                            false,
                            "all".into(),
                            String::new(),
                            false,
                            false,
                            Instant::now(),
                            window,
                            cx,
                        )
                    })
                },
            )
            .expect("Create list search window");
        cx.activate(true);
        let target = AnyWindowHandle::from(handle);
        target
            .update(cx, |_, window, _| window.activate_window())
            .unwrap();
        cx.spawn(async move |cx| {
            for _ in 0..60 {
                Timer::after(Duration::from_millis(100)).await;
                if target
                    .update(cx, |_, window, _| window.is_window_active())
                    .unwrap()
                {
                    break;
                }
            }
            Timer::after(Duration::from_millis(350)).await;
            let send = |cx: &mut gpui::AsyncApp, key: &str, committed: Option<&str>| {
                let mut stroke = Keystroke::parse(key).expect("Simulation key");
                if let Some(text) = committed {
                    stroke.key_char = Some(text.into());
                }
                target
                    .update(cx, |_, window, cx| {
                        assert!(window.is_window_active(), "List window was not activated");
                        window.dispatch_keystroke(stroke, cx);
                    })
                    .unwrap();
            };
            let report = |cx: &mut gpui::AsyncApp| {
                handle
                    .update(cx, |view, window, cx| view.report(window, cx))
                    .unwrap()
            };
            let initial = report(cx);
            assert_eq!(initial["focus"]["historyList"], true);
            assert_eq!(initial["nativeHostStarted"], false);
            handle.update(cx, |view, _, cx| view.show_source_visual(cx)).unwrap();
            for _ in 0..40 {
                Timer::after(Duration::from_millis(100)).await;
                if handle.update(cx, |view, _, _| view.source_visual_painted()).unwrap() {
                    break;
                }
            }
            assert!(handle.update(cx, |view, _, _| view.source_visual_painted()).unwrap());
            println!("History source app icon and fallback badge rendered at 16 points with original Mac labels.");
            if let Some(frame) = snapshot.as_ref().filter(|frame| !frame.gallery) {
                frame.ready(cx).await;
                return;
            }
            if snapshot.is_none() {
                cliphost_gpui::menu::ContextMenuPopup::exercise_mac_inline_menu(
                    handle, &host, &editor_tokens, cx,
                ).await;
                assert_eq!(report(cx)["focus"]["historyList"], true);
            }
            // Use committed Unicode text, including a joined emoji. No physical
            // keystroke is sent to the machine's active keyboard layout.
            send(cx, "x", Some("快速复制"));
            assert_eq!(report(cx)["historyTyping"], true);
            send(cx, "7", None);
            send(cx, "x", Some("👩🏽‍💻"));
            send(cx, "backspace", None);
            assert_eq!(report(cx)["query"], "快速复制7");
            send(cx, "backspace", None);
            for _ in 0..40 {
                Timer::after(Duration::from_millis(100)).await;
                if report(cx)["total"] == 1 {
                    break;
                }
            }
            let result = report(cx);
            assert_eq!(result["query"], "快速复制");
            assert_eq!(result["total"], 1);
            assert_eq!(result["focus"]["historyList"], true);
            handle
                .update(cx, |view, _, cx| {
                    assert!(view.set_context_menu_layout_visual(true, cx));
                })
                .unwrap();
            send(cx, "x", None);
            assert_eq!(report(cx)["query"], "快速复制");
            send(cx, "backspace", None);
            assert_eq!(report(cx)["query"], "快速复制");
            handle
                .update(cx, |view, window, cx| {
                    assert!(view.set_context_menu_layout_visual(false, cx));
                    view.show_gallery_visual(window, cx);
                })
                .unwrap();
            for _ in 0..60 {
                Timer::after(Duration::from_millis(100)).await;
                if report(cx)["gallery"]["thumbnails"].as_u64().unwrap_or(0) >= 2 {
                    break;
                }
            }
            let gallery = report(cx);
            assert_eq!(gallery["focus"]["primaryPage"], "gallery");
            assert_eq!(gallery["gallery"]["visibleCount"], 93);
            assert_eq!(gallery["gallery"]["list"], false);
            assert!((2..=72).contains(&gallery["gallery"]["thumbnails"].as_u64().unwrap()));
            let selection = |cx: &mut gpui::AsyncApp| {
                handle.update(cx, |view, _, cx| view.gallery_selection_visual(cx)).unwrap()
            };
            let gallery_mouse = |cx: &mut gpui::AsyncApp, x: f32, y: f32, command, shift, control, right| {
                use gpui::{point, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
                target.update(cx, |_, window, app| {
                    let position = point(px(x), px(editor_tokens.layout.title_bar_height + 36. + y));
                    let button = if right { MouseButton::Right } else { MouseButton::Left };
                    let modifiers = Modifiers { platform: command, shift, control, ..Default::default() };
                    window.dispatch_input(PlatformInput::MouseMove(MouseMoveEvent {
                        position, modifiers, ..Default::default()
                    }), app);
                    window.dispatch_input(PlatformInput::MouseDown(MouseDownEvent {
                        position, modifiers, button, click_count: 1, ..Default::default()
                    }), app);
                    window.dispatch_input(PlatformInput::MouseUp(MouseUpEvent {
                        position, modifiers, button, click_count: 1, ..Default::default()
                    }), app);
                }).unwrap();
            };
            let gallery_click = |cx: &mut gpui::AsyncApp, x, y, command, shift| {
                gallery_mouse(cx, x, y, command, shift, false, false);
            };
            let gallery_menu = |cx: &mut gpui::AsyncApp, x, y, control: bool, order: &[usize], pick: Option<&str>| {
                gallery_mouse(cx, x, y, false, false, control, !control);
                handle.update(cx, |view, window, cx| {
                    view.check_gallery_menu_visual(order, pick, window, cx);
                }).unwrap();
            };
            // The 440-point fixture lays out three grid columns. Click their
            // interiors so this exercises the actual card hitboxes and modifiers.
            assert_eq!(selection(cx), [0]);
            gallery_menu(cx, 70., 40., true, &[0], Some("Batch(Adjust)"));
            Timer::after(Duration::from_millis(180)).await;
            gallery_click(cx, 220., 40., true, false);
            assert_eq!(selection(cx), [0, 1]);
            Timer::after(Duration::from_millis(180)).await;
            gallery_click(cx, 365., 40., false, true);
            assert_eq!(selection(cx), [1, 2]);
            Timer::after(Duration::from_millis(180)).await;
            gallery_menu(cx, 220., 40., false, &[1, 2], Some("Batch(Reveal)"));
            Timer::after(Duration::from_millis(180)).await;
            // Click the actual list button at the right edge of the gallery toolbar.
            target.update(cx, |_, window, app| {
                use gpui::{point, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
                let position = point(window.viewport_size().width - px(20.), px(editor_tokens.layout.title_bar_height + 18.));
                window.dispatch_input(PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }), app);
                window.dispatch_input(PlatformInput::MouseDown(MouseDownEvent {
                    position, button: MouseButton::Left, click_count: 1, ..Default::default()
                }), app);
                window.dispatch_input(PlatformInput::MouseUp(MouseUpEvent {
                    position, button: MouseButton::Left, click_count: 1, ..Default::default()
                }), app);
            }).unwrap();
            assert_eq!(report(cx)["gallery"]["list"], true);
            Timer::after(Duration::from_millis(180)).await;
            assert_eq!(selection(cx), [1, 2]);
            gallery_click(cx, 185., 3. * 64. + 24., true, false);
            assert_eq!(selection(cx), [1, 2, 3]);
            Timer::after(Duration::from_millis(180)).await;
            send(cx, "cmd-a", None);
            assert_eq!(selection(cx), (0..93).collect::<Vec<_>>());
            send(cx, "cmd-c", None);
            assert_eq!(selection(cx).len(), 93);
            send(cx, "escape", None);
            assert!(selection(cx).is_empty());
            println!("Embedded gallery grid and list multi-selection, Select All, copy guard and Escape passed.");
            Timer::after(Duration::from_millis(180)).await;
            gallery_click(cx, 170., 4. * 64. + 24., false, false);
            Timer::after(Duration::from_millis(180)).await;
            if let Some(frame) = snapshot.as_ref().filter(|frame| frame.gallery) {
                gallery_menu(cx, 170., 4. * 64. + 24., false, &[4], Some("Pick(Gif)"));
                Timer::after(Duration::from_millis(180)).await;
                gallery_click(cx, 170., 3. * 64. + 24., false, false);
                Timer::after(Duration::from_millis(180)).await;
                assert_eq!(selection(cx), [4, 3]);
                assert_eq!(report(cx)["gallery"]["list"], true);
                assert_eq!(report(cx)["nativeHostStarted"], false);
                frame.ready(cx).await;
                return;
            }
            gallery_click(cx, 170., 3. * 64. + 24., true, false);
            Timer::after(Duration::from_millis(180)).await;
            gallery_menu(cx, 170., 4. * 64. + 24., true, &[4, 3], Some("Batch(Gif)"));
            Timer::after(Duration::from_millis(180)).await;
            // An unselected movie owns the whole next menu, without the old pair.
            gallery_menu(cx, 170., 2. * 64. + 24., false, &[2], Some("Convert"));
            Timer::after(Duration::from_millis(180)).await;
            gallery_click(cx, 202., -18., false, false);
            Timer::after(Duration::from_millis(180)).await;
            assert_eq!(report(cx)["gallery"]["visibleCount"], 1);
            gallery_menu(cx, 170., 24., false, &[2], Some("SaveMovie"));
            Timer::after(Duration::from_millis(180)).await;
            gallery_click(cx, 91., -18., false, false);
            Timer::after(Duration::from_millis(180)).await;
            assert_eq!(report(cx)["gallery"]["visibleCount"], 92);
            gallery_click(cx, 30., -18., false, false);
            Timer::after(Duration::from_millis(180)).await;
            assert_eq!(report(cx)["gallery"]["visibleCount"], 93);
            send(cx, "cmd-f", None);
            Timer::after(Duration::from_millis(250)).await;
            gallery_menu(cx, 170., 24., true, &[0], None);
            println!("Embedded gallery video filters, right-click and Control-click menus, ordered GIF selection and search focus passed.");
            handle.update(cx, |view, _, cx| view.start_gallery_dimensions_visual(cx)).unwrap();
            for _ in 0..50 {
                Timer::after(Duration::from_millis(100)).await;
                if report(cx)["gallery"]["visibleCount"] == 1 {
                    break;
                }
            }
            handle.update(cx, |view, _, cx| view.finish_gallery_dimensions_visual(cx)).unwrap();
            println!("Embedded gallery dimensions matched the current video query and retired the previous image search.");
            Timer::after(Duration::from_millis(120)).await;
            send(cx, "x", Some("蓝色"));
            Timer::after(Duration::from_millis(120)).await;
            assert_eq!(report(cx)["gallery"]["visibleCount"], 1);
            assert_eq!(report(cx)["query"], "快速复制");
            handle
                .update(cx, |view, window, cx| {
                    view.check_gallery_visual(window, cx);
                    println!("Embedded GPUI gallery loaded visible thumbnails, switched to list, filtered dates and retired stale actions.");
                    view.show_isolated_favorites_visual(host.clone(), window, cx);
                })
                .unwrap();
            let wait_for_favorites = async |cx: &mut gpui::AsyncApp, total: usize| {
                for _ in 0..60 {
                    Timer::after(Duration::from_millis(100)).await;
                    let state = report(cx);
                    let page = &state["focus"]["favorites"];
                    if page["loaded"] == true && page["total"] == total {
                        return;
                    }
                }
                panic!(
                    "Favorites did not reach {total} matches, last list state {:?}",
                    report(cx)["focus"]["favorites"]
                );
            };
            wait_for_favorites(cx, 2).await;
            // A query may finish before the platform has installed the new
            // title bar's input handler. Wait for a fresh presentation first.
            let (sender, ready) = tokio::sync::oneshot::channel();
            target
                .update(cx, |_, window, _| {
                    window.on_next_frame(move |_, _| {
                        let _ = sender.send(());
                    });
                    window.refresh();
                })
                .unwrap();
            ready.await.unwrap();
            assert_eq!(report(cx)["focus"]["favorites"]["list"], true);
            send(cx, "3", None);
            assert_eq!(report(cx)["focus"]["favorites"]["query"], "3");
            send(cx, "x", Some("截图"));
            send(cx, "backspace", None);
            wait_for_favorites(cx, 1).await;
            let result = report(cx);
            assert_eq!(result["focus"]["favorites"]["query"], "3截");
            assert_eq!(result["query"], "快速复制");
            println!("GPUI list search filtered history and favorites and ignored menu input.");
            exercise_placement(cx, target, &host).await;
            cx.update(|app| {
                cliphost_gpui::editor::exercise_notice_editor(
                    host.clone(),
                    editor_tokens.clone(),
                    &notice_ids,
                    app,
                );
            })
            .unwrap();
            cx.update(|app| {
                cliphost_gpui::favorite_save::FavoriteSavePopup::exercise_mac_popup(
                    &host, &editor_tokens, app,
                );
            }).unwrap();
            cliphost_gpui::menu::ContextMenuPopup::exercise_mac_history(&host, &editor_tokens, cx).await;
            exercise_direct_search(cx, host, editor_tokens).await;
            cx.update(ClipboardPreview::exercise_hover_addresses).unwrap();
            cx.update(|app| app.quit()).unwrap();
        })
        .detach();
    });
}

// The fixture has no production command pump. Dispatch only the typed
// request and its GPUI presentation, using the actual search worker.
async fn exercise_direct_search(
    cx: &mut gpui::AsyncApp,
    host: Arc<HostState>,
    tokens: DesignTokens,
) {
    use cliphost_gpui::{ceabox::CeaBoxWindow, instance::macos_activation::Launch};
    let mut existing = None;
    let mut dispatch = |cx: &mut gpui::AsyncApp, args: &[&str]| {
        let argv: Vec<_> = args.iter().map(|arg| arg.to_string()).collect();
        let Launch::Search(request) = Launch::parse_command(&argv).unwrap() else {
            panic!("Expected a search request");
        };
        cx.update(|app| {
            assert!(request.present(&host));
            if host.ceabox_native_snapshot().visible {
                CeaBoxWindow::show(&mut existing, host.clone(), tokens.clone(), false, app)
                    .expect("Show the real search window");
            } else {
                CeaBoxWindow::hide(existing.unwrap(), app);
            }
        })
        .unwrap();
        existing.unwrap()
    };
    let handle = dispatch(cx, &["verb", "--", "search", "clip"]);
    let target = AnyWindowHandle::from(handle);
    let report = |cx: &mut gpui::AsyncApp| {
        handle
            .update(cx, |view, window, app| {
                (window.is_window_active(), view.report(window, app))
            })
            .unwrap()
    };
    let loaded = async |cx: &mut gpui::AsyncApp, source: &str, query: &str, count: usize| {
        for _ in 0..100 {
            Timer::after(Duration::from_millis(60)).await;
            let (active, state) = report(cx);
            if active
                && state["source"] == source
                && state["query"] == query
                && state["resultsCurrent"] == true
                && state["loading"] == false
                && state["renderedItems"] == count
                && state["error"].is_null()
            {
                if count != 0 && source != "全部" {
                    assert!(state["selected"].as_str().unwrap().starts_with(source));
                }
                return;
            }
        }
        panic!("Search did not settle in {source}: {:?}", report(cx));
    };
    loaded(cx, "剪贴板", "", 3).await;
    assert!(dispatch(cx, &["search", "favor"]) == handle);
    loaded(cx, "收藏", "", 2).await;
    // Allow the AppKit text input client to observe the new focus first.
    Timer::after(Duration::from_millis(180)).await;
    target
        .update(cx, |_, window, app| {
            let mut stroke = Keystroke::parse("x").unwrap();
            stroke.key_char = Some("展位说明".into());
            window.dispatch_keystroke(stroke, app);
        })
        .unwrap();
    loaded(cx, "收藏", "展位说明", 1).await;
    assert!(dispatch(cx, &["search", "clip"]) == handle);
    loaded(cx, "剪贴板", "展位说明", 0).await;
    assert!(dispatch(cx, &["search-toggle"]) == handle);
    assert!(!host.ceabox_native_snapshot().visible);
    assert_eq!(report(cx).1["renderedItems"], 0);
    assert!(dispatch(cx, &["search-toggle"]) == handle);
    loaded(cx, "全部", "展位说明", 1).await;
    assert!(dispatch(cx, &["search", "hide"]) == handle);
    assert!(!host.ceabox_native_snapshot().visible);
    println!("GPUI direct search switched sources, kept the query and toggled a single window.");
}

// The real GPUI window and an isolated store exercise AppKit's asynchronous
// style/size changes. Never synthesize a system mouse event or move another app.
async fn exercise_placement(cx: &mut gpui::AsyncApp, target: AnyWindowHandle, host: &HostState) {
    use cliphost_gpui::macos_window::{initial_bounds, ClipboardWindow};
    let mut placement = ClipboardWindow::default();
    let mut settle = async |cx: &mut gpui::AsyncApp, height: Option<f32>| {
        for _ in 0..80 {
            Timer::after(Duration::from_millis(50)).await;
            let frame = target
                .update(cx, |_, window, _| {
                    placement.observe(window, host).then(|| window.bounds())
                })
                .unwrap();
            if let Some(frame) = frame {
                if height.is_none_or(|h| (f32::from(frame.size.height) - h).abs() < 1.) {
                    return frame;
                }
            }
        }
        panic!("Window did not settle at height {height:?}");
    };
    settle(cx, None).await;
    target
        .update(cx, |_, window, _| {
            window.resize(size(px(463.), px(558.)));
        })
        .unwrap();
    let normal = settle(cx, Some(558.)).await;
    assert_eq!(normal.size.width, px(463.));
    let saved = host
        .macos_clipboard_position()
        .expect("Missing screen position");
    assert!(saved.1.is_finite() && saved.2.is_finite());
    host.apply_window_action("setPinned", true);
    host.apply_window_action("setCollapsed", true);
    let folded = settle(cx, Some(36.)).await;
    assert_eq!(folded.origin, normal.origin);
    // Wait for GPUI to retire the previously focused favorites list, then
    // exercise the otherwise destructive bindings with no visible rows.
    Timer::after(Duration::from_millis(200)).await;
    target
        .update(cx, |_, window, cx| {
            assert_eq!(window.viewport_size().height, px(36.));
            for key in ["backspace", "delete", "ctrl-p"] {
                window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
            }
        })
        .unwrap();
    assert_eq!(
        host.favor_tree().unwrap()["items"]
            .as_object()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(host.clipboard_window_size(false), (463., 558.));
    let (restored, display) = target
        .update(cx, |_, _, app| {
            initial_bounds(host, 463., 558., app).expect("No desktop work area")
        })
        .unwrap();
    assert_eq!(restored, normal);
    assert_eq!(
        target
            .update(cx, |_, window, app| window.display(app).unwrap().id())
            .unwrap(),
        display
    );
    host.apply_window_action("setCollapsed", false);
    host.apply_window_action("setPinned", false);
    let expanded = settle(cx, Some(558.)).await;
    assert_eq!(expanded, normal);
    assert_eq!(host.macos_clipboard_position(), Some(saved));
    println!(
        "Mac list restored screen-local bounds, pinning and the expanded window after folding."
    );

    host.settings_form_update(&serde_json::json!({
        "configId":"clip", "values":{"DismissBehavior":"fold"}
    }))
    .unwrap();
    let mut hover = ClipboardWindow::default();
    let mut sample = |cx: &mut gpui::AsyncApp, point| {
        target
            .update(cx, |_, window, _| hover.check_fold_at(window, host, point))
            .unwrap()
    };
    let inside = [120., 16.];
    let outside = [-40., 16.];
    Timer::after(Duration::from_millis(950)).await;
    assert!(sample(cx, inside));
    assert!(host.hide_snapshot().pointer_in_host);
    assert!(sample(cx, outside));
    assert!(host.hide_snapshot().is_collapsed);
    assert_eq!(settle(cx, Some(36.)).await, folded);
    assert!(sample(cx, outside));
    assert!(sample(cx, inside));
    assert!(!host.hide_snapshot().is_collapsed);
    assert_eq!(settle(cx, Some(558.)).await, normal);
    host.apply_window_action("setCollapsed", true);
    assert_eq!(settle(cx, Some(36.)).await, folded);
    assert!(sample(cx, inside));
    assert!(host.hide_snapshot().is_collapsed);
    assert!(sample(cx, outside));
    assert!(sample(cx, inside));
    assert_eq!(settle(cx, Some(558.)).await, normal);
    println!(
        "AppKit list hit testing folded on leave, respected manual folding and restored on hover."
    );

    // Reuse the actual list frame, a synthetic pointer and this fixture's
    // private settings. No system cursor movement or app activation.
    let location = |value: &str| {
        host.settings_form_update(&serde_json::json!({
            "configId":"clip", "values":{"MacClipboardWindowLocation":value}
        })).unwrap();
    };
    let present = |cx: &mut gpui::AsyncApp, point| {
        target.update(cx, |_, window, _| {
            ClipboardWindow::check_position_at(window, host, display, point)
        }).unwrap()
    };
    location("mouserightbottom");
    host.apply_window_action("setPinned", true);
    host.apply_window_action("setCollapsed", true);
    assert_eq!(settle(cx, Some(36.)).await, folded);
    assert!(present(cx, (88, 84)).is_none());
    host.window_hide();
    assert!(present(cx, (88, 84)).is_none());
    host.request_show();
    let expected = present(cx, (88, 84)).expect("Missing pointer placement");
    let relocated = settle(cx, Some(558.)).await;
    let (_, left, top) = host.macos_clipboard_position().unwrap();
    assert!((left - expected.0).abs() < 1. && (top - expected.1).abs() < 1.);
    assert!(host.hide_snapshot().is_pinned);
    assert_eq!(relocated.size, normal.size);
    assert_eq!(host.clipboard_window_size(false), (463., 558.));
    location("na");
    assert!(present(cx, (310, 180)).is_none());
    assert_eq!(settle(cx, Some(558.)).await, relocated);
    host.apply_window_action("setPinned", false);
    settle(cx, Some(558.)).await;
    println!("Mac clipboard reopened at the requested position and kept its expanded size.");
}
