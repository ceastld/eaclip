use super::*;
use crate::capture::Image;
use crate::region_stitch;

#[test]
fn polygon_closes_without_an_extra_vertex_and_preserves_transparency() {
    let mut draft = Draft::new(Mode::Polygon, None).unwrap();
    let canvas = Rect::full(64, 64);
    for point in [(10, 10), (50, 10), (50, 50)] {
        assert!(!draft.vertex(Point::from_tuple(point), false, 2.));
    }
    assert!(draft.vertex(Point::from_tuple((21, 10)), false, 2.));
    assert!(draft.vertex(Point::from_tuple((49, 49)), true, 2.));
    assert_eq!(draft.vertices.len(), 3);
    let (rect, mask) = draft.polygon(canvas).unwrap();
    assert_eq!(rect, Rect::drag((10, 10), (50, 50), 64, 64));
    let mut image = Image {
        width: 40,
        height: 40,
        bgra: vec![255; 40 * 40 * 4],
        readback_ms: 0.,
    };
    mask.apply(&mut image, rect);
    assert_eq!(&image.bgra[39 * 4..40 * 4], &[255; 4]);
    assert_eq!(&image.bgra[39 * 40 * 4..39 * 40 * 4 + 4], &[0; 4]);
    draft.undo();
    assert!(!draft.ready());
    assert!(draft.polygon(canvas).is_err());
    draft.vertex(Point::from_tuple((30, 10)), false, 1.);
    assert!(draft.polygon(canvas).is_err());
}

#[test]
fn region_seed_undo_and_failed_addition_are_transactional() {
    let initial = Rect::full(50, 40);
    let mut draft = Draft::new(Mode::Regions, Some(initial)).unwrap();
    draft.region(initial, true).unwrap();
    draft.region(Rect { x: 100, ..initial }, false).unwrap();
    assert_eq!(draft.ops.len(), 1);
    draft.region(Rect { x: 100, ..initial }, true).unwrap();
    assert_eq!((draft.plan.width, draft.plan.height), (100, 40));
    assert!(draft.region(Rect::full(100_000, 100_000), true).is_err());
    assert_eq!((draft.plan.width, draft.plan.height), (100, 40));
    draft.undo();
    assert_eq!(draft.plan.selected().collect::<Vec<_>>(), [initial]);
    draft.region(initial, false).unwrap();
    assert!(!draft.ready());
    draft.undo();
    assert!(draft.ready());
    draft.undo();
    assert!(!draft.ready());
}

#[test]
fn drag_can_reach_operation_limit_then_undo() {
    let mut draft = Draft::new(Mode::Regions, None).unwrap();
    for size in 1..=region_stitch::MAX_REGIONS as u32 {
        draft.region(Rect::full(size, 10), true).unwrap();
    }
    assert!(draft.region(Rect::full(100, 10), true).is_err());
    draft.undo();
    draft.region(Rect::full(100, 10), true).unwrap();
    assert_eq!(draft.plan.width, 100);
}

/// 显式运行。只向隐藏测试窗口投递 GPUI 事件，不读取桌面、不操作系统剪贴板。
#[cfg(windows)]
#[test]
#[ignore = "requires an isolated Windows GPUI process and RUSTSHOT_DATA_DIR"]
fn shape_capture_window_roundtrip() {
    use gpui::{point, px, AppContext, Application, WindowOptions};
    use windows::Win32::{
        Foundation::{LPARAM, WPARAM},
        System::Threading::CreateMutexW,
        UI::WindowsAndMessaging::{PostMessageW, SIZE_RESTORED, WM_SIZE},
    };

    assert!(std::env::var_os("RUSTSHOT_DATA_DIR").is_some());
    let passed = std::rc::Rc::new(std::cell::Cell::new(false));
    let completed = passed.clone();
    Application::new()
        .with_assets(crate::toolbar_icons::IconAssets)
        .run(move |cx| {
            crate::theme::install(cx);
            let handle = cx
                .open_window(
                    WindowOptions {
                        show: false,
                        focus: false,
                        window_bounds: Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(
                            point(px(0.), px(0.)),
                            gpui::size(px(900.), px(680.)),
                        ))),
                        ..Default::default()
                    },
                    |w, cx| {
                        // 隐藏窗口没有首个原生尺寸事件，和正式截图窗口一样在工厂退出后同步视口。
                        unsafe {
                            PostMessageW(
                                Some(hwnd(w)),
                                WM_SIZE,
                                WPARAM(SIZE_RESTORED as usize),
                                LPARAM((768 << 16) | 1024),
                            )
                            .unwrap();
                        }
                        let (source, previews) = crate::canvas_source::CanvasSource::image(Image {
                            width: 1024,
                            height: 768,
                            bgra: vec![255; 1024 * 768 * 4],
                            readback_ms: 0.,
                        })
                        .unwrap();
                        let focus = cx.focus_handle();
                        w.focus(&focus);
                        let lock = crate::capture_lock::CaptureLock::new(
                            unsafe { CreateMutexW(None, false, None) }.unwrap(),
                        );
                        assert!(lock.claim_gpui_open());
                        cx.new(|_| {
                            let mut view = CaptureView::new(
                                source,
                                previews,
                                focus,
                                None,
                                Some(lock),
                                None,
                                vec![],
                            );
                            view.control_selection_ready = true;
                            view.install_quick_action(Default::default());
                            view
                        })
                    },
                )
                .unwrap();
            cx.spawn(async move |cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    cx.update_window(handle.into(), exercise_window).unwrap();
                }));
                completed.set(result.is_ok());
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        });
    assert!(passed.get());
}

#[cfg(windows)]
fn exercise_window(root: gpui::AnyView, window: &mut Window, cx: &mut gpui::App) {
    use gpui::{point, px, Keystroke, Modifiers, MouseButton, PlatformInput};
    let view = root.downcast::<CaptureView>().ok().unwrap();
    let scale = window.scale_factor();
    assert!(f32::from(window.viewport_size().width) * scale >= 800.);
    let pos = |x: i32, y: i32| point(px(x as f32 / scale), px(y as f32 / scale));
    let drag = |w: &mut Window, cx: &mut gpui::App, a, b, alt| {
        let modifiers = Modifiers {
            alt,
            ..Default::default()
        };
        w.dispatch_input(
            PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: a,
                modifiers,
                pressed_button: None,
            }),
            cx,
        );
        w.dispatch_input(
            PlatformInput::MouseDown(MouseDownEvent {
                position: a,
                button: MouseButton::Left,
                modifiers,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_input(
            PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: b,
                modifiers,
                pressed_button: Some(MouseButton::Left),
            }),
            cx,
        );
        w.dispatch_input(
            PlatformInput::MouseUp(MouseUpEvent {
                position: b,
                button: MouseButton::Left,
                modifiers,
                click_count: 1,
            }),
            cx,
        );
        w.draw(cx).clear();
    };
    let key = |w: &mut Window, cx: &mut gpui::App, key: &str| {
        w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
        w.draw(cx).clear();
    };
    window.draw(cx).clear();
    key(window, cx, "ctrl-tab");
    assert_eq!(view.read(cx).shapes.as_ref().unwrap().mode, Mode::Polygon);
    for p in [pos(20, 20), pos(100, 20), pos(100, 100), pos(20, 20)] {
        drag(window, cx, p, p, false);
    }
    view.update(cx, |v, _| {
        assert!(
            v.shapes.is_none(),
            "viewport {:?}, pointer {:?}, vertices {:?}, status {}",
            window.viewport_size(),
            v.pointer_sample,
            v.shapes.as_ref().map(|d| &d.vertices),
            v.status
        );
        let image = v.selected_content_image().unwrap();
        assert_eq!((image.width, image.height), (80, 80));
        assert_eq!(image.bgra[79 * 4 + 3], 255);
        assert_eq!(image.bgra[79 * 80 * 4 + 3], 0);
        v.editor.undo();
        assert!(v.editor.document.crop_mask.is_none());
    });
    key(window, cx, "ctrl-shift-tab");
    drag(window, cx, pos(220, 100), pos(140, 20), false);
    drag(window, cx, pos(30, 30), pos(40, 40), true);
    view.update(cx, |v, _| {
        let plan = v.shapes.as_ref().unwrap().plan.clone();
        let image = plan.render(|r| v.content_image_in(r)).unwrap();
        assert_eq!((image.width, image.height), (160, 80));
        assert_eq!(image.bgra[4 * (15 * 160 + 15) + 3], 0);
        assert_eq!(image.bgra[4 * (15 * 160 + 95) + 3], 255);
    });
    key(window, cx, "ctrl-z");
    key(window, cx, "escape");
    assert!(view.read(cx).shapes.is_none());
    assert_eq!(
        view.read(cx).editor.crop,
        Some(Rect::drag((20, 20), (100, 100), 1024, 768))
    );
    // 返回原矩形后，用真实尺寸按钮打开输入框；移动指针不应带着面板移动。
    let center = |cx: &gpui::App, id: &str| view.read(cx).ui_positions.borrow()[id];
    let (x, y) = center(cx, "selection-size-menu");
    let press = point(px(x + 8.), px(y));
    drag(window, cx, press, press, false);
    let popup = center(cx, "selection-size-popup");
    assert!((popup.0 - x).abs() <= crate::capture_size_input::POPUP_WIDTH / 2. + 8.);
    assert!(
        (popup.1 - y).abs() <= crate::capture_size_input::POPUP_HEIGHT / 2. + 24.,
        "anchor {x} {y}, popup {popup:?}, scale {scale}"
    );
    window.dispatch_input(
        PlatformInput::MouseMove(gpui::MouseMoveEvent {
            position: pos(870, 600),
            ..Default::default()
        }),
        cx,
    );
    window.draw(cx).clear();
    assert_eq!(popup, center(cx, "selection-size-popup"));
    key(window, cx, "escape");
    assert!(view.read(cx).selection_size_input.is_none());
    window.remove_window();
}
