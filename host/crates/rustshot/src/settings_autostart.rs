//! 开机启动设置；状态以当前用户启动项与 Windows“启动应用”为准，不写入 settings.ini。
use crate::{
    autostart::AutostartState, settings_view::SettingsView, settings_widgets as widgets,
    toolbar_icons::Icon,
};
use gpui::{prelude::*, rgb, AnyElement, Context};
use std::path::Path;

impl SettingsView {
    pub(crate) fn refresh_autostart(&mut self) {
        self.autostart = crate::autostart::state().map_err(|error| error.to_string());
    }
    fn apply_autostart(&mut self, enabled: bool) {
        match crate::autostart::set(enabled) {
            Ok(state) => {
                self.status = match (&state, enabled) {
                    (AutostartState::On, true) => {
                        trf!("已开启开机启动：登录 Windows 后 {} 在托盘常驻。", "Launch at startup is on: {} stays in the tray after you sign in to Windows.", crate::brand::NAME)
                    }
                    (AutostartState::Off, false) => {
                        tr!("已关闭开机启动。", "Launch at startup is off.").into()
                    }
                    _ => tr!(
                        "开机启动状态已更新，请查看启动设置说明。",
                        "Startup state updated; see the startup notes for details."
                    )
                    .into(),
                };
                self.autostart = Ok(state);
            }
            Err(error) => {
                self.status = trf!(
                    "开机启动设置失败：{error}",
                    "Failed to change launch at startup: {error}"
                );
                self.refresh_autostart();
            }
        }
    }
    pub(crate) fn autostart_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = widgets::palette(cx);
        let surface = widgets::surface(cx);
        let enabled = matches!(
            self.autostart,
            Ok(AutostartState::On | AutostartState::OtherLocation(_))
        );
        let description = match &self.autostart {
            Ok(AutostartState::Off | AutostartState::On) => tr!(
                "登录 Windows 后在系统托盘运行，不会自动截图。",
                "Start in the tray when you sign in to Windows, without taking a capture."
            )
            .into(),
            Ok(AutostartState::OtherLocation(program)) => if Path::new(program).exists() {
                tr!(
                    "启动项指向另一份程序，悬停查看路径。",
                    "Another copy starts at sign-in. Hover for its path."
                )
            } else {
                tr!(
                    "启动项指向的程序已不存在，悬停查看路径。",
                    "The startup file is missing. Hover for its path."
                )
            }
            .into(),
            Ok(AutostartState::BlockedBySystem) => tr!(
                "已在 Windows「启动应用」中关闭，打开开关即可重新启用。",
                "Disabled in Windows Startup Apps. Turn on to re-enable."
            )
            .into(),
            Err(error) => trf!(
                "无法读取开机启动状态：{error}",
                "Cannot read startup status: {error}"
            )
            .into(),
        };
        let mut row = widgets::general_row(
            Icon::Power,
            tr!("开机自动启动", "Launch at startup"),
            Some(description),
            palette,
        )
        .id("settings-autostart")
        .cursor_pointer()
        .hover(move |style| style.bg(rgb(palette.hover)))
        .active(|style| style.opacity(0.8));
        if let Ok(AutostartState::OtherLocation(program)) = &self.autostart {
            row = row.tooltip(widgets::hint(program.clone())).child(
                widgets::button(
                    "settings-autostart-relocate",
                    tr!("改为当前程序", "Use this copy"),
                    widgets::ButtonKind::Secondary,
                    palette,
                    surface,
                )
                .child(self.settings_probe("settings-autostart-relocate"))
                .on_click(cx.listener(|view, _, _, cx| {
                    // 更换路径时保持启用，不能同时触发外层开关。
                    cx.stop_propagation();
                    view.apply_autostart(true);
                    cx.notify();
                })),
            );
        }
        row.child(widgets::switch(enabled, palette, surface))
            .child(self.settings_probe("settings-autostart"))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.apply_autostart(!enabled);
                cx.notify();
            }))
            .into_any_element()
    }
}
