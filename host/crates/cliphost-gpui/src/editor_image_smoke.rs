//! Opt-in GPUI regression. Drive only this test's hidden windows, never global input.
use super::*;
use anyhow::{ensure, Context as _};
use cliphost_core::{
    model::{ClipKind, ClipRecord},
    AppPaths, AppStore,
};
use gpui::{
    AnyWindowHandle, Application, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput,
    ScrollWheelEvent, Timer,
};
use std::time::Duration;

#[test]
#[ignore = "Requires a Windows GPUI renderer; run this test on its own"]
fn image_editor_window_smoke() -> anyhow::Result<()> {
    cliphost_core::force_headless(true);
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .join(".tmp");
    std::fs::create_dir_all(&base)?;
    let root = tempfile::Builder::new()
        .prefix("image-editor-")
        .tempdir_in(base)?;
    let paths = AppPaths::from_data_root(root.path().to_owned());
    let host = Arc::new(
        HostState::open_isolated_visual(paths.clone(), 29065).map_err(anyhow::Error::msg)?,
    );
    let path = paths.image_temp.join("sample.png");
    image::RgbImage::from_pixel(104, 20000, image::Rgb([35, 151, 225])).save(&path)?;
    let mut record = ClipRecord::new_text("", "image-editor-fixture");
    record.kind = ClipKind::ImageClipItem;
    record.image_path = Some(path.to_string_lossy().into_owned());
    record.content_hash = cliphost_core::model::sha256_hex(&std::fs::read(&path)?);
    AppStore::open_unprojected(&paths.db)?.insert_clip(&record, true)?;
    let tokens =
        DesignTokens::from_json(crate::preview::TOKENS_JSON).map_err(anyhow::Error::msg)?;
    let result = Arc::new(Mutex::new(None));
    let output = result.clone();
    Application::new()
        .with_assets(crate::DesignAssets)
        .run(move |cx| {
            let mut windows = vec![];
            for (width, dark) in [(320., true), (480., false)] {
                let bounds = Bounds::centered(None, size(px(width), px(600.)), cx);
                let handle = cx
                    .open_window(
                        WindowOptions {
                            titlebar: None,
                            focus: false,
                            show: false,
                            window_bounds: Some(WindowBounds::Windowed(bounds)),
                            ..Default::default()
                        },
                        |window, cx| {
                            cx.new(|cx| {
                                EditorWindow::new(
                                    host.clone(),
                                    tokens.clone(),
                                    dark,
                                    EditorTarget::History(record.id.clone()),
                                    None,
                                    window,
                                    cx,
                                )
                            })
                        },
                    )
                    .unwrap();
                handle
                    .update(cx, |_, window, _| {
                        crate::platform::set_geometry(window, None, Some((f64::from(width), 600.)))
                    })
                    .unwrap()
                    .unwrap();
                windows.push(handle);
            }
            cx.spawn(async move |cx| {
                let checked = async {
                    for handle in windows {
                        let start = Instant::now();
                        while handle.update(cx, |editor, _, _| editor.loading)? {
                            ensure!(start.elapsed() < Duration::from_secs(10), "load timed out");
                            Timer::after(Duration::from_millis(30)).await;
                        }
                        let exercised =
                            AnyWindowHandle::from(handle).update(cx, |root, window, cx| {
                                let editor =
                                    root.downcast::<EditorWindow>().ok().context("wrong root")?;
                                // Include the production button in the layout. The headless host
                                // still prohibits any process launch and this test never clicks it.
                                editor.update(cx, |view, _| view.can_annotate = true);
                                window.refresh();
                                window.draw(cx).clear();
                                exercise(&editor, window, cx)
                            })?;
                        cx.update(|cx| EditorWindow::save_and_close(handle, cx))?
                            .await?
                            .map_err(anyhow::Error::msg)?;
                        exercised?;
                    }
                    Ok::<_, anyhow::Error>(())
                }
                .await;
                *output.lock().unwrap() = Some(checked);
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        });
    let outcome = result
        .lock()
        .unwrap()
        .take()
        .context("window test exited early")?;
    outcome
}

fn exercise(editor: &Entity<EditorWindow>, w: &mut Window, cx: &mut App) -> anyhow::Result<()> {
    let view = editor.read(cx);
    ensure!(
        view.raster.as_ref().map(|preview| preview.dimensions) == Some((104, 20000)),
        "image did not load: {:?}",
        view.error
    );
    let paint = view.paint_metadata.snapshot().context("no paint")?;
    let canvas = view.image_view.area;
    let fit = view.image_view.scale();
    eprintln!(
        "editor {:?}, canvas {canvas:?}, fit {fit}",
        w.viewport_size()
    );
    ensure!(
        canvas.size.width > px(250.) && canvas.size.height > px(180.),
        "invalid viewport"
    );
    for id in [
        "image-fit",
        "image-width",
        "image-native",
        "image-minus",
        "image-plus",
        "image-annotate",
    ] {
        let control = paint
            .controls
            .get(id)
            .with_context(|| format!("missing {id}"))?;
        ensure!(
            control.bounds.top() >= canvas.bottom() && control.bounds.size.width >= px(24.),
            "obscured {id}"
        );
    }
    let at = canvas.center() + point(px(24.), px(30.));
    for lines in [3., -3.] {
        w.dispatch_input(
            PlatformInput::ScrollWheel(ScrollWheelEvent {
                position: at,
                delta: ScrollDelta::Lines(point(0., lines)),
                ..Default::default()
            }),
            cx,
        );
        let scale = editor.read(cx).image_view.scale();
        if lines > 0. {
            ensure!(scale > fit, "wheel up");
        } else {
            ensure!((scale - fit).abs() < 1e-5, "wheel down");
        }
    }
    let press = |position, click_count| {
        PlatformInput::MouseDown(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count,
            ..Default::default()
        })
    };
    let release = |position| {
        PlatformInput::MouseUp(MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        })
    };
    let width = paint.controls["image-width"].bounds.center();
    w.dispatch_input(press(width, 1), cx);
    w.dispatch_input(release(width), cx);
    ensure!(
        editor.read(cx).image_view.zoom == Zoom::Width,
        "fit width button"
    );
    let outside = canvas.origin - point(px(0.), px(12.));
    w.dispatch_input(press(at, 1), cx);
    let before = editor.read(cx).image_view.pan;
    w.dispatch_input(
        PlatformInput::MouseMove(MouseMoveEvent {
            position: outside,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        }),
        cx,
    );
    w.dispatch_input(release(outside), cx);
    let v = &editor.read(cx).image_view;
    ensure!(
        v.drag.is_none() && v.pan != before,
        "lost drag or outside release"
    );
    w.dispatch_input(press(at, 2), cx);
    w.dispatch_input(release(at), cx);
    let view = editor.read(cx);
    ensure!(
        view.image_view.zoom == Zoom::Fit && view.image_view.pan == Point::default(),
        "double-click reset"
    );
    for (key, expected) in [("1", 1.), ("=", BUTTON_STEP), ("-", 1.), ("0", fit)] {
        let keystroke = gpui::Keystroke {
            key: key.into(),
            modifiers: gpui::Modifiers {
                control: true,
                ..Default::default()
            },
            ..Default::default()
        };
        w.dispatch_input(
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
            }),
            cx,
        );
        w.dispatch_input(PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke }), cx);
        ensure!(
            (editor.read(cx).image_view.scale() - expected).abs() < 1e-5,
            "Ctrl+{key}"
        );
    }
    let view = editor.read(cx);
    ensure!(
        !view.dirty() && view.edit_version == 0 && !view.saving,
        "preview changed the draft"
    );
    Ok(())
}
