//! Exercise real windows with isolated data and local GPUI events only.
use super::*;
use anyhow::{ensure, Context as _};
use cliphost_core::AppPaths;
use gpui::{AnyWindowHandle, Application, EntityInputHandler, KeyDownEvent, PlatformInput, Timer};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

fn press(window: &mut Window, cx: &mut App, key: &str, control: bool) {
    let keystroke = gpui::Keystroke {
        key: key.into(),
        modifiers: gpui::Modifiers {
            control,
            ..Default::default()
        },
        ..Default::default()
    };
    window.dispatch_input(
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
        }),
        cx,
    );
    window.dispatch_input(PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke }), cx);
}

#[test]
#[ignore = "Requires a Windows GPUI renderer. Run this test on its own."]
fn text_pin_windows_smoke() -> anyhow::Result<()> {
    cliphost_core::force_headless(true);
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .join(".tmp");
    std::fs::create_dir_all(&scratch)?;
    let data = tempfile::Builder::new()
        .prefix("text-pin-db-")
        .tempdir_in(&scratch)?;
    let previews = if std::env::var_os("EACLIP_TEXT_PIN_PREVIEW").is_some() {
        let dir = tempfile::Builder::new()
            .prefix("text-pin-preview-")
            .tempdir_in(&scratch)?
            .keep();
        eprintln!("Text pin previews in {}", dir.display());
        Some(dir)
    } else {
        None
    };
    let host = Arc::new(
        HostState::open_isolated_visual(AppPaths::from_data_root(data.path().to_owned()), 29065)
            .map_err(anyhow::Error::msg)?,
    );
    let original = "收件人　林晓\n电　话　010-0000 0000\n地　址　云杉路 16 号 3 号楼 302 室";
    let added = host
        .add_text(&json!({"text": original}))
        .map_err(anyhow::Error::msg)?;
    let id = added["createdIds"][0]
        .as_str()
        .context("missing original ID")?
        .to_owned();
    let body = TextPin::load(&host, &id).map_err(anyhow::Error::msg)?;
    let long_note = format!("{}末尾", "收藏正文".repeat(17_000));
    let favorite = host.favor_add_text_items(&json!({ "text": long_note }))
        .map_err(anyhow::Error::msg)?;
    let favorite_id = favorite["createdIds"][0].as_str().context("missing favorite ID")?;
    ensure!(TextPin::load_favorite(&host, favorite_id).map_err(anyhow::Error::msg)? == long_note,
        "pinning a favorite must keep text beyond the hover preview limit");
    let tokens =
        DesignTokens::from_json(crate::preview::TOKENS_JSON).map_err(anyhow::Error::msg)?;
    let result = Arc::new(Mutex::new(None));
    let output = result.clone();
    Application::new()
        .with_assets(crate::DesignAssets)
        .run(move |cx| {
            let first =
                TextPin::open(host.clone(), tokens.clone(), false, body.clone(), cx).unwrap();
            let bindings = cx.key_bindings().borrow().bindings().len();
            let second = TextPin::open(host.clone(), tokens, true, body, cx).unwrap();
            assert_eq!(bindings, cx.key_bindings().borrow().bindings().len());
            assert_ne!(first.read(cx).unwrap().slot, second.read(cx).unwrap().slot);
            cx.spawn(async move |cx| {
                let checked = async {
                    Timer::after(Duration::from_millis(150)).await;
                    for (handle, name) in [(first, "light"), (second, "dark")] {
                        let input = handle.update(cx, |pin, _, _| pin.input.clone())?;
                        AnyWindowHandle::from(handle).update(cx, |_, window, cx| {
                            window.refresh();
                            window.draw(cx).clear();
                            let layout = input.read(cx).diagnostics();
                            ensure!(
                                layout["layoutReady"] == true && layout["inputMode"] == "multiline",
                                "{layout}"
                            );
                            ensure!(
                                layout["bounds"]["height"].as_f64().unwrap_or_default() >= 68.
                                    && layout["bounds"]["y"].as_f64().unwrap_or_default() < 20.,
                                "{layout}"
                            );
                            ensure!(input.read(cx).text() == original);
                            if name == "light" {
                                let end =
                                    original.split("302").next().unwrap().encode_utf16().count();
                                input.update(cx, |field, cx| {
                                    field.replace_text_in_range(
                                        Some(end..end + 3),
                                        "305",
                                        window,
                                        cx,
                                    )
                                });
                                press(window, cx, "z", true);
                                ensure!(input.read(cx).text() == original, "undo");
                                press(window, cx, "y", true);
                                ensure!(input.read(cx).text().ends_with("305 室"), "redo");
                            }
                            Ok::<_, anyhow::Error>(())
                        })??;
                        if let Some(dir) = &previews {
                            let hwnd = handle
                                .update(cx, |_, window, _| {
                                    platform::set_no_activate(window, true)?;
                                    platform::show(window, true, false)?;
                                    platform::hwnd(window)
                                })?
                                .map_err(anyhow::Error::msg)?;
                            Timer::after(Duration::from_millis(450)).await;
                            use windows::Win32::UI::WindowsAndMessaging::{
                                GetWindowLongPtrW, GWL_EXSTYLE, WS_EX_TOPMOST,
                            };
                            ensure!(
                                unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) }
                                    & WS_EX_TOPMOST.0 as isize
                                    != 0
                            );
                            if name == "dark" {
                                AnyWindowHandle::from(handle).update(cx, |_, window, cx| {
                                    window.dispatch_input(
                                        PlatformInput::MouseMove(gpui::MouseMoveEvent {
                                            position: gpui::point(px(28.), px(26.)),
                                            ..Default::default()
                                        }),
                                        cx,
                                    );
                                    window.refresh();
                                })?;
                                Timer::after(Duration::from_millis(130)).await;
                            }
                            crate::super_menu::style_fixture::capture(
                                hwnd.0 as isize,
                                &dir.join(format!("{name}.png")),
                            )?;
                            handle
                                .update(cx, |_, window, _| platform::hide(window))?
                                .map_err(anyhow::Error::msg)?;
                        }
                    }
                    AnyWindowHandle::from(first)
                        .update(cx, |_, window, cx| press(window, cx, "escape", false))?;
                    ensure!(
                        first.update(cx, |pin, _, _| pin.confirm_close)?,
                        "dirty close guard"
                    );
                    AnyWindowHandle::from(first)
                        .update(cx, |_, window, cx| press(window, cx, "s", true))?;
                    ensure!(
                        first.update(cx, |pin, _, cx| pin.dirty(cx) && !pin.copying)?,
                        "Ctrl+S should not save or copy"
                    );
                    AnyWindowHandle::from(first)
                        .update(cx, |_, window, cx| press(window, cx, "escape", false))?;
                    // Copy only a field, then copy the complete edited text. The
                    // isolated core never writes to the computer's clipboard.
                    for partial in [true, false] {
                        first.update(cx, |pin, _, cx| {
                            let range = if partial {
                                "收件人　".len().."收件人　林晓".len()
                            } else {
                                0..0
                            };
                            pin.input
                                .update(cx, |input, cx| input.set_selection(range, false, cx));
                            if partial {
                                pin.copy(false, cx);
                            }
                        })?;
                        if !partial {
                            AnyWindowHandle::from(first)
                                .update(cx, |_, window, cx| press(window, cx, "c", true))?;
                        }
                        let start = Instant::now();
                        while first.update(cx, |pin, _, _| pin.copying)? {
                            ensure!(start.elapsed() < Duration::from_secs(10), "copy timed out");
                            Timer::after(Duration::from_millis(20)).await;
                        }
                        ensure!(
                            first.update(cx, |pin, _, cx| pin.dirty(cx) == partial
                                && pin.copied.is_some()
                                && !pin.confirm_close
                                && pin.error.is_none())?,
                            "incorrect copy state ({partial})"
                        );
                    }
                    ensure!(second
                        .update(cx, |pin, _, cx| pin.input.read(cx).text() == original
                            && !pin.dirty(cx))?);
                    ensure!(TextPin::load(&host, &id).map_err(anyhow::Error::msg)? == original);
                    let items = host
                        .search_items(&json!({"webSessionId":"pin-test"}))
                        .map_err(anyhow::Error::msg)?;
                    ensure!(
                        items["total"] == 1,
                        "the text pin must not add a history record"
                    );
                    // Hit the close button after revealing the transient controls.
                    AnyWindowHandle::from(second).update(cx, |_, window, cx| {
                        let position = gpui::point(window.viewport_size().width - px(21.), px(22.));
                        window.dispatch_input(
                            PlatformInput::MouseMove(gpui::MouseMoveEvent {
                                position,
                                ..Default::default()
                            }),
                            cx,
                        );
                        window.refresh();
                        window.draw(cx).clear();
                        window.dispatch_input(
                            PlatformInput::MouseDown(gpui::MouseDownEvent {
                                position,
                                button: MouseButton::Left,
                                click_count: 1,
                                ..Default::default()
                            }),
                            cx,
                        );
                        window.dispatch_input(
                            PlatformInput::MouseUp(gpui::MouseUpEvent {
                                position,
                                button: MouseButton::Left,
                                click_count: 1,
                                ..Default::default()
                            }),
                            cx,
                        );
                    })?;
                    ensure!(
                        second.update(cx, |_, _, _| ()).is_err(),
                        "hover close button"
                    );
                    AnyWindowHandle::from(first)
                        .update(cx, |_, window, cx| press(window, cx, "escape", false))?;
                    ensure!(
                        first.update(cx, |_, _, _| ()).is_err(),
                        "close after full copy"
                    );
                    Ok::<_, anyhow::Error>(())
                }
                .await;
                *output.lock().unwrap() = Some(checked);
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        });
    let checked = result
        .lock()
        .unwrap()
        .take()
        .context("window test ended early")?;
    checked
}
