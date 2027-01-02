use super::*;

#[test]
fn drag_preserves_grab_offset_and_click_keeps_docking() {
    let drag = ToolbarDrag {
        id: 1,
        start: (-710, 354),
        origin: (-730, 320),
        previous: None,
    };
    assert_eq!(drag.anchor(drag.start), None);
    assert_eq!(drag.anchor((-620, 300)), Some((-640, 266)));
    let moved = ToolbarDrag {
        previous: Some(drag.origin),
        ..drag
    };
    assert_eq!(moved.anchor(moved.start), moved.previous);
}

// 用自己的 HWND 接收真实窗口消息，不移动系统鼠标，也不启动音视频采集。
#[test]
#[ignore = "独立 Windows GPUI 进程，验证录屏工具栏原生鼠标捕获和定位"]
fn native_recording_toolbar_drag() {
    let root = std::env::temp_dir().join(format!(
        "rustshot-grip-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    std::env::set_var("RUSTSHOT_DATA_DIR", &root);
    let result = Arc::new(Mutex::new(None));
    let done = result.clone();
    gpui::Application::new()
        .with_assets(crate::toolbar_icons::IconAssets)
        .run(move |cx| {
            crate::theme::install(cx);
            cx.spawn(async move |cx| {
                *done.lock().unwrap() = Some(exercise(cx).await.map_err(|e| e.to_string()));
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        });
    result
        .lock()
        .unwrap()
        .take()
        .expect("拖动测试未完成")
        .unwrap();
}

async fn exercise(cx: &mut gpui::AsyncApp) -> Result<()> {
    let work = monitor_work((0, 0));
    let region = ScreenRect {
        left: work.x + 80,
        top: work.y + 80,
        width: 320,
        height: 180,
    };
    let handle = cx.update(|cx| RecordingView::open_with(region, false, cx))??;
    let executor = cx.background_executor().clone();
    let wait = |ms| executor.timer(Duration::from_millis(ms));
    handle.update(cx, |_, w, _| crate::gpui_smoke::isolate_input(hwnd(w)))??;
    for stage in [Stage::Idle, Stage::Recording, Stage::Preview] {
        handle.update(cx, |v, _, cx| -> Result<()> {
            v.stage = stage;
            v.border
                .as_mut()
                .ok_or("边框未创建")?
                .set_resize_enabled(stage == Stage::Idle)?;
            cx.notify();
            Ok(())
        })??;
        wait(400).await;
        let (input, grip, before) = handle.update(cx, |_, w, _| -> Result<_> {
            let input = crate::gpui_smoke::Input {
                handle: hwnd(w).0 as usize,
                scale: w.scale_factor(),
            };
            let point = button_bounds("rec-grip").ok_or("未渲染拖动把手")?.center();
            let px = |p: Pixels| (f32::from(p) * input.scale).round() as u32;
            Ok((
                input,
                (px(point.x), px(point.y)),
                crate::pin_native::rect(hwnd(w))?,
            ))
        })??;
        input.hover(grip)?;
        wait(50).await;
        // 终点移出原窗口，松手后跨过定位保护期再核对，防止回跳。
        input.drag(grip, (grip.0, grip.1 + 72));
        wait(600).await;
        handle.update(cx, |v, w, _| -> Result<()> {
            let after = crate::pin_native::rect(hwnd(w))?;
            if after.y != before.y + 72
                || after.x != before.x
                || v.region != region
                || v.toolbar_drag.is_some()
                || v.region_drag.is_some()
            {
                return Err(format!(
                    "工具栏移动或选区保持失败：{before:?} -> {after:?}, {:?}",
                    v.region
                )
                .into());
            }
            Ok(())
        })??;
    }
    handle.update(cx, |_, w, _| w.remove_window())?;
    Ok(())
}
