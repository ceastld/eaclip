//! Install only for an interactive, non-isolated session. Nothing captures or
//! reads the pasteboard until the user chooses a menu action.
use cliphost_core::{i18n::tr, HostState};
use cliphost_gpui::view::ClipboardPreview;
use gpui::{actions, App, KeyBinding, Menu, MenuItem, PromptLevel, WindowHandle};
use rustshot::{
    macos_capture::{self as capture, CaptureError},
    macos_editor as editor, macos_pin as pin, macos_record as record,
};
use std::{cell::Cell, fmt::Display, rc::Rc, sync::Arc};

actions!(
    eaclip,
    [
        ShowHistory,
        CopyMainDisplay,
        CaptureRegion,
        AnnotateClipboard,
        AnnotateSelected,
        PinSelected,
        AnnotateFile,
        PinClipboard,
        ManagePins,
        HidePins,
        ShowPins,
        RestorePins,
        ClosePins,
        StartRecording,
        StopRecording,
        QuitEaClip
    ]
);

type MainWindow = WindowHandle<ClipboardPreview>;

fn show_error(handle: MainWindow, error: impl Display, cx: &mut App) {
    let _ = handle.update(cx, |_, window, cx| {
        let _reply = window.prompt(
            PromptLevel::Warning,
            tr("操作未完成", "Action failed"),
            Some(&error.to_string()),
            &[tr("好", "OK")],
            cx,
        );
    });
}

fn begin_capture(handle: MainWindow, busy: &Rc<Cell<bool>>, region: bool, cx: &mut App) {
    if busy.get() {
        return;
    }
    if !capture::has_permission() && !capture::request_permission() {
        show_error(handle, CaptureError::PermissionDenied, cx);
        return;
    }
    let (display, version) = if region {
        match editor::pointer_display() {
            Ok(display) => (display, None),
            Err(error) => return show_error(handle, error, cx),
        }
    } else {
        match capture::clipboard_version() {
            Ok(version) => (0, Some(version)),
            Err(error) => return show_error(handle, error, cx),
        }
    };
    busy.set(true);
    let busy = busy.clone();
    cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move { capture::capture_png(display) })
            .await;
        let _ = cx.update(|cx| {
            busy.set(false);
            let png = match result {
                Ok(png) => png,
                Err(error) => return show_error(handle, error, cx),
            };
            if let Some(version) = version {
                if let Err(error) = capture::copy_png_if_unchanged(&png, version) {
                    show_error(handle, error, cx);
                }
            } else if let Err(error) = editor::edit(&png, Some(display)) {
                show_error(handle, error, cx);
            }
        });
    })
    .detach();
}

pub(super) fn install(handle: MainWindow, host: Arc<HostState>, cx: &mut App) {
    let clipboard = host.clone();
    cx.on_action(move |_: &ShowHistory, cx| {
        clipboard.request_show();
        cx.activate(true);
    });
    let busy = Rc::new(Cell::new(false));
    let selection = busy.clone();
    cx.on_action(move |_: &CaptureRegion, cx| begin_capture(handle, &selection, true, cx));
    cx.on_action(move |_: &CopyMainDisplay, cx| begin_capture(handle, &busy, false, cx));
    macro_rules! bind {
        ($action:ty, $perform:path) => {
            cx.on_action(move |_: &$action, cx| {
                if let Err(error) = $perform() {
                    show_error(handle, error, cx);
                }
            });
        };
    }
    bind!(AnnotateClipboard, editor::edit_clipboard);
    cx.on_action(move |_: &AnnotateSelected, cx| {
        let _ = handle.update(cx, |view, _, cx| view.macos_edit_selected(false, cx));
    });
    cx.on_action(move |_: &PinSelected, cx| {
        let _ = handle.update(cx, |view, _, cx| view.macos_edit_selected(true, cx));
    });
    bind!(AnnotateFile, editor::open_file);
    bind!(PinClipboard, pin::pin_clipboard);
    bind!(ManagePins, pin::show_manager);
    bind!(HidePins, pin::hide_all);
    bind!(ShowPins, pin::show_all);
    bind!(RestorePins, pin::restore_all);
    bind!(ClosePins, pin::close_all);
    bind!(StopRecording, record::stop_interactive);
    cx.on_action(move |_: &StartRecording, cx| {
        let display = match editor::pointer_display() {
            Ok(display) => display,
            Err(error) => return show_error(handle, error, cx),
        };
        if let Err(error) = record::start_interactive(display) {
            show_error(handle, error, cx);
        }
    });
    cx.on_action(move |_: &QuitEaClip, cx| {
        if record::is_busy() {
            let _ = record::stop_interactive();
            show_error(
                handle,
                tr(
                    "正在结束录屏，请在保存完成后退出。",
                    "Finishing the recording. Quit again after saving.",
                ),
                cx,
            );
            return;
        }
        host.chrome_web_action(&serde_json::json!({"kind":"mainHostCommand","command":"exit"}));
    });
    cx.bind_keys([
        KeyBinding::new("cmd-q", QuitEaClip, None),
        KeyBinding::new("cmd-shift-s", CaptureRegion, None),
        KeyBinding::new("cmd-shift-p", PinClipboard, None),
    ]);
    cx.set_menus(vec![
        Menu {
            name: "EaClip".into(),
            items: vec![
                MenuItem::action(tr("显示剪贴板历史", "Show Clipboard History"), ShowHistory),
                MenuItem::separator(),
                MenuItem::action(tr("退出 EaClip", "Quit EaClip"), QuitEaClip),
            ],
        },
        Menu {
            name: tr("截图", "Capture").into(),
            items: vec![
                MenuItem::action(
                    tr("选区截图与标注", "Capture and Annotate Region"),
                    CaptureRegion,
                ),
                MenuItem::action(
                    tr("复制主屏幕截图", "Copy Main Display Screenshot"),
                    CopyMainDisplay,
                ),
                MenuItem::separator(),
                MenuItem::action(
                    tr("标注剪贴板图片", "Annotate Clipboard Image"),
                    AnnotateClipboard,
                ),
                MenuItem::action(
                    tr("标注选中图片", "Annotate Selected Image"),
                    AnnotateSelected,
                ),
                MenuItem::action(tr("打开图片标注…", "Open Image…"), AnnotateFile),
                MenuItem::separator(),
                MenuItem::action(
                    tr("录制当前屏幕…", "Record Current Display…"),
                    StartRecording,
                ),
                MenuItem::action(tr("停止录屏", "Stop Recording"), StopRecording),
            ],
        },
        Menu {
            name: tr("贴图", "Pins").into(),
            items: vec![
                MenuItem::action(tr("贴出剪贴板内容", "Pin Clipboard"), PinClipboard),
                MenuItem::action(tr("贴出选中内容", "Pin Selected Item"), PinSelected),
                MenuItem::action(tr("管理贴图", "Manage Pins"), ManagePins),
                MenuItem::separator(),
                MenuItem::action(tr("隐藏所有贴图", "Hide All Pins"), HidePins),
                MenuItem::action(tr("显示所有贴图", "Show All Pins"), ShowPins),
                MenuItem::action(tr("恢复位置并解锁", "Restore and Unlock Pins"), RestorePins),
                MenuItem::action(tr("关闭所有贴图…", "Close All Pins…"), ClosePins),
            ],
        },
    ]);
}
