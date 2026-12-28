//! 走 Windows 和 GPUI 的真实鼠标消息顺序，不启动采集或编码线程。
use super::*;
use crate::{
    capture::Image,
    geometry::ScreenRect,
    gpui_smoke::{isolate_input, Input, SMOKE_MOVE},
    recording::Recording,
};
use std::{cell::RefCell, rc::Rc, time::Duration};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    UI::Input::KeyboardAndMouse::VK_ESCAPE,
};

async fn exercise(cx: &mut gpui::AsyncApp) -> Result<()> {
    let work = super::super::monitor_work((0, 0));
    let region = ScreenRect {
        left: work.x + 80,
        top: work.y + 80,
        width: 320,
        height: 180,
    };
    let geometry = Geometry::new(super::super::virtual_bounds(), region)?;
    let recording = Recording::for_annotation_test();
    let view = cx.update(|cx| DrawingView::open(geometry, recording.clone(), cx))??;
    let executor = cx.background_executor().clone();
    let settle = || executor.timer(Duration::from_millis(200));
    settle().await;
    let input = view.update(cx, |v, w, cx| -> Result<Input> {
        let h = hwnd(w);
        isolate_input(h)?;
        v.choose(LiveTool::Pen, cx);
        Ok(Input {
            handle: h.0 as usize,
            scale: w.scale_factor(),
        })
    })??;
    input.stroke(&[(20, 20), (60, 50), (130, 30)])?;
    settle().await;
    let committed = view.update(cx, |v, _, _| -> Result<_> {
        if v.captured || !v.has_annotations() || !v.live.can_undo() {
            return Err("正常松手后没有提交第一笔".into());
        }
        let frame = v.live.snapshot().ok_or("屏幕标注为空")?;
        let encoded = recording.annotations.snapshot().ok_or("录制标注为空")?;
        if !Arc::ptr_eq(&frame, &encoded) {
            return Err("显示与录制未使用同一帧".into());
        }
        let mut image = Image {
            width: region.width,
            height: region.height,
            bgra: vec![255; (region.width * region.height * 4) as usize],
            readback_ms: 0.,
        };
        encoded.composite(&mut image, region)?;
        if image.bgra.iter().all(|&value| value == 255) {
            return Err("松手后没有合成标注像素".into());
        }
        Ok(frame)
    })??;

    // 第二笔还没有松手时按 Esc，随后迟到的 Up 不得重新提交。
    let h = HWND(input.handle as *mut _);
    let pos = |x: isize, y: isize| LPARAM((y << 16) | x);
    unsafe {
        PostMessageW(Some(h), WM_LBUTTONDOWN, WPARAM(1), pos(20, 90))?;
        PostMessageW(Some(h), WM_MOUSEMOVE, WPARAM(SMOKE_MOVE | 1), pos(180, 120))?;
    }
    settle().await;
    if !view.update(cx, |v, _, _| v.captured && v.drawing())? {
        return Err("第二笔未进入拖动".into());
    }
    input.key(VK_ESCAPE.0 as usize);
    unsafe { PostMessageW(Some(h), WM_LBUTTONUP, WPARAM(0), pos(180, 120))? };
    settle().await;
    view.update(cx, |v, w, cx| -> Result<()> {
        let flags = (WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_LAYERED).0 as isize;
        if v.drawing()
            || v.captured
            || unsafe { GetCapture() } == hwnd(w)
            || unsafe { GetWindowLongPtrW(hwnd(w), GWL_EXSTYLE) } & flags != flags
            || recording.is_stopping()
        {
            return Err("Esc 未恢复鼠标穿透或误停录制".into());
        }
        let frame = recording.annotations.snapshot().ok_or("Esc 丢失已有标注")?;
        if frame.scene.layers.len() != committed.scene.layers.len() {
            return Err("未完成手势被错误提交".into());
        }
        v.set_drawing(true, w, cx)?;
        v.undo(cx);
        if v.has_annotations() || recording.annotations.snapshot().is_some() {
            return Err("再次进入绘图时撤销记录不正确".into());
        }
        v.close(w);
        Ok(())
    })?
}

#[test]
#[ignore = "独立运行，需要交互桌面和隔离的 RUSTSHOT_DATA_DIR，仅向自有绘图窗口投递消息"]
fn recording_annotation_native_release_and_escape() -> Result<()> {
    let result = Rc::new(RefCell::new(None));
    let outcome = result.clone();
    gpui::Application::new().run(move |cx| {
        crate::theme::install(cx);
        cx.spawn(async move |cx| {
            *outcome.borrow_mut() = Some(exercise(cx).await);
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
    });
    result.take().ok_or("原生绘图测试未完成")?
}
