//! Only an explicit menu action may request permission or capture a display.
use cliphost_core::{i18n::tr, HostState};
use cliphost_gpui::view::ClipboardPreview;
use gpui::{actions, App, KeyBinding, Menu, MenuItem, PromptLevel, WindowHandle};
use rustshot::macos_capture::{self as capture, CaptureError};
use std::{cell::Cell, rc::Rc, sync::Arc};

actions!(eaclip, [ShowHistory, CopyMainDisplay, QuitEaClip]);

type MainWindow = WindowHandle<ClipboardPreview>;

fn show_error(handle: MainWindow, error: CaptureError, cx: &mut App) {
    let _ = handle.update(cx, |_, window, cx| {
        let _reply = window.prompt(
            PromptLevel::Warning,
            tr("未复制截图", "Screenshot not copied"),
            Some(&error.to_string()),
            &[tr("好", "OK")],
            cx,
        );
    });
}

pub(super) fn install(handle: MainWindow, host: Arc<HostState>, cx: &mut App) {
    let clipboard = host.clone();
    cx.on_action(move |_: &ShowHistory, cx| {
        clipboard.request_show();
        cx.activate(true);
    });
    let busy = Rc::new(Cell::new(false));
    cx.on_action(move |_: &CopyMainDisplay, cx| {
        if busy.replace(true) {
            return;
        }
        if !capture::has_permission() && !capture::request_permission() {
            busy.set(false);
            show_error(handle, CaptureError::PermissionDenied, cx);
            return;
        }
        let version = match capture::clipboard_version() {
            Ok(version) => version,
            Err(error) => {
                busy.set(false);
                show_error(handle, error, cx);
                return;
            }
        };
        let busy = busy.clone();
        cx.spawn(async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async { capture::capture_png(0) })
                .await;
            let _ = cx.update(|cx| {
                busy.set(false);
                if let Err(error) =
                    result.and_then(|png| capture::copy_png_if_unchanged(&png, version))
                {
                    show_error(handle, error, cx);
                }
            });
        })
        .detach();
    });
    cx.on_action(move |_: &QuitEaClip, _| {
        host.chrome_web_action(&serde_json::json!({"kind":"mainHostCommand","command":"exit"}));
    });
    cx.bind_keys([KeyBinding::new("cmd-q", QuitEaClip, None)]);
    cx.set_menus(vec![Menu {
        name: "EaClip".into(),
        items: vec![
            MenuItem::action(tr("显示剪贴板历史", "Show Clipboard History"), ShowHistory),
            MenuItem::action(
                tr("复制主屏幕截图", "Copy Main Display Screenshot"),
                CopyMainDisplay,
            ),
            MenuItem::separator(),
            MenuItem::action(tr("退出 EaClip", "Quit EaClip"), QuitEaClip),
        ],
    }]);
}
