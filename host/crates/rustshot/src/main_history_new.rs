//! 图库顶栏“新建 ▾”：往图库里添内容的入口——截图、录屏、剪贴板贴图、生成二维码、加入图片文件；
//! 和“工具 ▾”（对已选内容的动作）分开。截图与贴图由托盘常驻进程执行，主窗口只发请求。
use super::{
    tools::{menu_item, menu_panel, menu_separator, menu_trigger, MenuOrigin, MenuStyle},
    widgets, SettingsView,
};
use crate::toolbar_icons::Icon;
use gpui::{div, prelude::*, px, rgb, Context, Div, SharedString, Window};
#[cfg(not(feature = "embedded-host"))]
use std::time::Duration;

/// 托盘里的截图入口；数值与托盘菜单的“区域截图”“当前屏幕”一致。
#[derive(Clone, Copy)]
enum Capture {
    Region,
    Screen,
    Record,
}

/// 主窗口最小化动画结束后再冻结桌面，免得截到正在收起的主窗口。
#[cfg(not(feature = "embedded-host"))]
const MINIMIZE_SETTLE: Duration = Duration::from_millis(300);

/// 找到托盘常驻窗口并允许它切到前台；托盘没在运行时返回 None。
#[cfg(not(feature = "embedded-host"))]
fn tray_window() -> Option<windows::Win32::Foundation::HWND> {
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId,
    };
    unsafe {
        let window = FindWindowW(crate::brand::RESIDENT_WINDOW_CLASS, None).ok()?;
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        if pid != 0 {
            let _ = AllowSetForegroundWindow(pid);
        }
        Some(window)
    }
}

#[cfg(not(feature = "embedded-host"))]
fn post_tray(message: u32, parameter: usize) -> bool {
    use windows::Win32::{
        Foundation::{LPARAM, WPARAM},
        UI::WindowsAndMessaging::PostMessageW,
    };
    tray_window().is_some_and(|window| unsafe {
        PostMessageW(Some(window), message, WPARAM(parameter), LPARAM(0)).is_ok()
    })
}

#[cfg(not(feature = "embedded-host"))]
fn tray_missing() -> String {
    crate::trf!(
        "{} 托盘没有运行，无法截图或贴图；请先启动它",
        "The {} tray isn't running; start it to capture or pin",
        crate::brand::NAME
    )
}

impl SettingsView {
    /// “新建 ▾”按钮连同菜单；和“工具”共用展开状态与菜单外框。
    pub(super) fn history_new_trigger(&self, compact: bool, cx: &mut Context<Self>) -> Div {
        let open = self.history.tools.menu == Some(MenuOrigin::New);
        let button = menu_trigger(
            "history-new",
            Icon::Capture,
            crate::tr!("新建", "New"),
            open,
            if compact {
                MenuStyle::Icon
            } else if self.is_panel() {
                MenuStyle::Primary
            } else {
                MenuStyle::Standard
            },
            cx,
        )
        .on_click(cx.listener(|view, _, _, cx| {
            view.history.tools.menu = if view.history.tools.menu == Some(MenuOrigin::New) {
                None
            } else {
                Some(MenuOrigin::New)
            };
            cx.notify();
        }));
        let menu = open.then(|| self.history_new_menu(cx).into_any_element());
        self.history_menu_slot(MenuOrigin::New, button, menu, cx)
    }

    fn history_new_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = crate::theme::palette(cx);
        let surface = widgets::surface(cx);
        let item = |id: &'static str, icon: Icon, title: &'static str, hint: String| {
            menu_item(SharedString::from(id), icon, title, hint, true, palette)
        };
        menu_panel("history-new-menu", cx)
            .child(
                item(
                    "history-new-region",
                    Icon::RegionRect,
                    crate::tr!("区域截图", "Capture region"),
                    String::new(),
                )
                .on_click(cx.listener(|view, _, window, cx| {
                    view.history_new_capture(Capture::Region, window, cx)
                })),
            )
            .child(
                item(
                    "history-new-screen",
                    Icon::Monitor,
                    crate::tr!("截取当前屏幕", "Capture current screen"),
                    String::new(),
                )
                .on_click(cx.listener(|view, _, window, cx| {
                    view.history_new_capture(Capture::Screen, window, cx)
                })),
            )
            .child(
                // 宿主直接请求录屏，独立版保留原来的选区快捷键。
                item(
                    "history-new-record",
                    Icon::Video,
                    crate::tr!("录屏", "Record screen"),
                    if cfg!(feature = "embedded-host") {
                        crate::tr!("框选录屏区域", "Select an area").into()
                    } else {
                        crate::tr!("框选后按 G", "Select, then G").into()
                    },
                )
                .on_click(cx.listener(|view, _, window, cx| {
                    view.history_new_capture(Capture::Record, window, cx)
                })),
            )
            .child(
                item(
                    "history-new-clipboard",
                    Icon::Copy,
                    crate::tr!("从剪贴板贴图", "Pin from clipboard"),
                    String::new(),
                )
                .on_click(cx.listener(|view, _, _, cx| view.history_new_clipboard_pin(cx))),
            )
            .child(menu_separator(surface))
            .child(
                item(
                    "history-new-qr",
                    Icon::Qr,
                    crate::tr!("生成二维码", "Create QR code"),
                    String::new(),
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.history.tools.menu = None;
                    view.open_tool_popup(
                        None,
                        crate::tr!("生成二维码", "Create QR code"),
                        crate::image_tool_view::qr_view::popup,
                        cx,
                    );
                })),
            )
            .child(
                item(
                    "history-new-files",
                    Icon::Image,
                    crate::tr!("加入图片文件…", "Add image files…"),
                    "Ctrl+O".into(),
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.history.tools.menu = None;
                    view.history_choose_files(cx);
                })),
            )
            .child(self.history_open_video_item(cx))
            .child(div().h(px(2.)))
            .child(
                div()
                    .px(px(10.))
                    .pb_1()
                    .text_size(px(11.))
                    .text_color(rgb(palette.muted))
                    .child(crate::tr!(
                        "截图前主窗口先收起；完成的截图和贴图会出现在图库里。",
                        "The main window minimizes first; new captures and pins appear here."
                    )),
            )
    }

    /// 宿主负责先隐藏窗口，再把请求交给常驻截图引擎。
    #[cfg(feature = "embedded-host")]
    fn history_new_capture(&mut self, kind: Capture, _window: &mut Window, cx: &mut Context<Self>) {
        self.history.tools.menu = None;
        let action = match kind {
            Capture::Region => "capture",
            Capture::Screen => "fullscreen",
            Capture::Record => "record",
        };
        if let Err(error) = crate::embedded_resident::dispatch_from_workspace(action) {
            self.status = error;
        }
        cx.notify();
    }

    /// 先收起主窗口，等动画结束再请托盘开始截图。
    #[cfg(not(feature = "embedded-host"))]
    fn history_new_capture(&mut self, kind: Capture, window: &mut Window, cx: &mut Context<Self>) {
        self.history.tools.menu = None;
        if tray_window().is_none() {
            self.status = tray_missing();
            cx.notify();
            return;
        }
        window.minimize_window();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MINIMIZE_SETTLE).await;
            let parameter = match kind {
                Capture::Region | Capture::Record => 0,
                Capture::Screen => 1,
            };
            if !post_tray(crate::ui::CAPTURE_MESSAGE, parameter) {
                let _ = this.update(cx, |view, cx| {
                    view.status = tray_missing();
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// 请托盘按剪贴板内容贴图；贴图出现后稍等重扫，让它进图库。
    fn history_new_clipboard_pin(&mut self, cx: &mut Context<Self>) {
        self.history.tools.menu = None;
        #[cfg(feature = "embedded-host")]
        let result = crate::embedded_resident::dispatch("pin");
        #[cfg(not(feature = "embedded-host"))]
        let result = post_tray(crate::ui::PIN_MESSAGE, crate::tray::PIN_CLIPBOARD as usize)
            .then_some(())
            .ok_or_else(tray_missing);
        self.status = match result {
            Ok(()) => {
                self.history_rescan_later(cx);
                crate::tr!("已请求贴出剪贴板内容", "Pinning the clipboard").into()
            }
            Err(error) => error,
        };
        cx.notify();
    }
}
