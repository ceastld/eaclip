//! A compact launcher for frequent operations. Large, stateful tools belong
//! in the retained content area, never in a second settings window.
use super::*;
#[cfg(windows)]
use crate::fusion_tools::{shortcut, CAPTURE, TOOLS};
use gpui::{linear_color_stop, linear_gradient};

type Command = (&'static str, &'static str, &'static str, &'static str);
#[cfg(windows)]
const CLIPS: [Command; 3] = [
    ("favor", "star", "收藏", "Favorites"),
    ("panel", "open-panel", "超级面板", "Panel"),
    ("super", "grid", "超级菜单", "Super menu"),
];
#[cfg(target_os = "macos")]
const CLIPS: [Command; 4] = [
    ("favor", "star", "收藏", "Favorites"),
    ("panel", "open-panel", "面板", "Panel"),
    ("quick-copy", "copy", "便捷复制", "Quick copy"),
    ("search", "search", "搜索", "Search"),
];
const CAPTURES: [Command; 3] = [
    ("record", "record", "录屏", "Record"),
    ("ocr", "ocr", "识别并复制", "OCR & copy"),
    ("pin", "pin", "剪贴板贴图", "Pin"),
];
const LINKS: [Command; 3] = [
    ("shot-gallery", "image", "图库", "Library"),
    ("shot-pins", "pins", "贴图管理", "Pins"),
    #[cfg(windows)]
    ("shot-tools", "grid", "图片工具", "Image tools"),
    #[cfg(target_os = "macos")]
    ("shot-tools", "grid", "拼图与 GIF", "Combine & GIF"),
];
#[cfg(windows)]
const MENUS: [Command; 4] = [
    ("clipboardMenu", "clipboard", "剪贴板菜单", "Clip menu"),
    ("window", "desktop", "窗口菜单", "Windows"),
    ("file", "file", "文件菜单", "Files"),
    ("bookmarks", "link", "书签", "Bookmarks"),
];

#[cfg(target_os = "macos")]
const IMAGE_COMMANDS: [Command; 4] = [
    ("edit-file", "edit", "标注文件", "Annotate file"),
    ("edit-clipboard", "clipboard", "标注剪贴板图片", "Annotate clipboard"),
    ("image-adjust", "sliders", "调整图片", "Adjust image"),
    ("images-pdf", "file", "图片转 PDF", "Images to PDF"),
];

#[cfg(target_os = "macos")]
const REGION_COMMANDS: [Command; 4] = [
    ("copy-region", "copy", "框选即复制", "Select and copy"),
    ("pin-region", "pin", "框选即贴图", "Select and pin"),
    ("quick-save", "folder", "框选后直接保存", "Select and save"),
    ("copy-save", "clipboard", "框选复制并快存", "Copy and save region"),
];

#[cfg(windows)]
const SETTINGS: [Command; 2] = [
    ("trigger", "keyboard", "动作与触发", "Actions & triggers"),
    ("shot-capture", "sliders", "截图设置", "Capture settings"),
];

#[cfg(target_os = "macos")]
const SETTINGS: [Command; 2] = [
    ("clip", "clipboard", "剪贴板设置", "Clipboard settings"),
    ("shot-save", "sliders", "保存与输出", "Save & output"),
];

// Only the duplicate clipboard menu follows its category. Window, file and
// bookmark shortcuts still launch their own menus even if their tabs are hidden.
#[cfg(windows)]
fn workspace_menus(style: &Value) -> &'static [Command] {
    let selected = style["visibleCategories"].as_str().unwrap_or_default();
    if cliphost_core::extra_settings::menu_categories(selected).contains(&"clipboard") {
        &MENUS
    } else {
        &MENUS[1..]
    }
}

impl HomeSettingsPage {
    pub(super) fn capture_switch(
        &self,
        t: &ThemeTokens,
        palette: SettingsPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let on = self.host.capture_enabled();
        let enabled = self.active && !self.leave_locked && !self.switching_capture;
        div()
            .id("home-capture-switch")
            .h(px(32.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(7.))
            .text_size(px(13.))
            .text_color(color(&t.text_secondary))
            .child(if self.switching_capture {
                tr("切换中…", "Switching…")
            } else {
                tr("截图与录屏", "Screen capture")
            })
            .child(self.switch(on, t, palette))
            .tooltip(settings_help(
                tr("包含截图、录屏、贴图和图库。关闭后释放相关快捷键，保留历史和设置。",
                    "Includes recording, pins and the library. Turning it off releases shortcuts and keeps your history and settings.").into(),
                t.clone(),
            ))
            .when(!enabled, |d| d.opacity(0.5))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|d| d.bg(palette.control_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.switching_capture || this.leave_locked || !this.active
                            || this.host.capture_enabled() != on {
                            return;
                        }
                        this.switching_capture = true;
                        this.message = None;
                        cx.notify();
                        let host = this.host.clone();
                        cx.spawn(async move |this, cx| {
                            #[cfg(windows)]
                            let result = cx.background_executor()
                                .spawn(async move { host.set_capture_enabled(!on) })
                                .await;
                            #[cfg(target_os = "macos")]
                            let result = crate::macos_capture_feature::set_enabled(host, !on, cx).await;
                            let _ = this.update(cx, |this, cx| {
                                this.switching_capture = false;
                                #[cfg(target_os = "macos")]
                                this.refresh_session(cx);
                                this.message = result.err().map(|error| (true, error));
                                cx.refresh_windows();
                                cx.notify();
                            });
                        }).detach();
                    }))
            })
    }

    #[cfg(windows)]
    fn invoke_workspace_action(
        &mut self,
        id: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.active || self.leave_locked {
            return;
        }
        if id.starts_with("shot-")
            || matches!(
                id,
                "devices" | "trigger" | "trigger/capture" | "clip" | "about"
            )
        {
            cx.emit(HomeEvent::Open(id));
        } else if TOOLS.iter().any(|tool| tool.action == id) {
            let host = self.host.clone();
            cx.background_executor()
                .spawn(async move {
                    let _ = host.launch_fusion_from_workspace(id);
                })
                .detach();
        } else {
            self.quick_open(id, window, cx);
        }
    }

    #[cfg(target_os = "macos")]
    fn invoke_workspace_action(&mut self, id: &'static str, _: &mut Window, cx: &mut Context<Self>) {
        if !self.active || self.leave_locked {
            return;
        }
        self.message = None;
        match id {
            id if capture_page(id) && self.host.capture_enabled() => cx.emit(HomeEvent::Open(id)),
            "clip" | "quickPaste" | TEXT_ACTIONS_PAGE | DEVICES_PAGE => cx.emit(HomeEvent::Open(id)),
            "clipboard" | "favor" => {
                self.host.show_web_route(if id == "favor" { "/favorites" } else { "/clipboard" });
                cx.activate(true);
            }
            "mac-keys" => self.change_session(mac_controls::Control::Customize, cx),
            _ => if let Err(error) = crate::macos_workspace::invoke(id, cx) {
                self.message = Some((true, error.to_owned()));
            },
        }
        cx.notify();
    }

    pub(super) fn workspace(&self, t: &ThemeTokens, p: SettingsPalette, cx: &Context<Self>) -> Div {
        let capture_enabled = self.host.capture_enabled();
        #[cfg(windows)]
        let statuses = self.host.hotkey_binding_statuses();
        #[cfg(windows)]
        let capture_entry = (CAPTURE.action, CAPTURE.icon, CAPTURE.shortcut_with_page(&statuses));
        #[cfg(windows)]
        let clipboard_keys = (shortcut(&statuses, "HotkeyClipToggle")
            .or_else(|| shortcut(&statuses, "UseWinVShortcut")), "trigger");
        #[cfg(target_os = "macos")]
        let capture_entry = ("capture", "capture", (self.session.and_then(|s| s.shortcut("capture")), "mac-keys"));
        #[cfg(target_os = "macos")]
        let clipboard_keys = (self.session.and_then(|s| s.shortcut("clipboard")), "mac-keys");
        let fg = color(&t.text);
        let secondary = color(&t.text_secondary);
        let primary = color(&t.accent);
        let secondary_accent: gpui::Hsla =
            gpui::rgb(if self.dark { 0x65d8cf } else { 0x087e82 }).into();
        let enabled = self.active && !self.leave_locked;
        let hero = |capture: bool| {
            let (id, icon, title, subtitle, tint, (shortcut, shortcut_page), tools) = if capture {
                (
                    capture_entry.0,
                    capture_entry.1,
                    tr("区域截图", "Capture region"),
                    " ",
                    secondary_accent,
                    capture_entry.2.clone(),
                    CAPTURES.as_slice(),
                )
            } else {
                (
                    "clipboard",
                    "clipboard",
                    tr("剪贴板", "Clipboard"),
                    tr("浏览与粘贴历史记录", "Browse and paste history"),
                    primary,
                    clipboard_keys.clone(),
                    CLIPS.as_slice(),
                )
            };
            let key = shortcut.unwrap_or_else(|| tr("设置快捷键", "Set shortcut").into());
            let open = div()
                .id(SharedString::from(format!("home-open-{id}")))
                .flex_1()
                .min_w_0()
                .h(px(86.))
                .flex()
                .items_center()
                .gap(px(12.))
                .pl(px(16.))
                .pr(px(4.))
                .cursor_pointer()
                .child(
                    div()
                        .flex_none()
                        .size(px(42.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(12.))
                        .bg(tint.opacity(0.14))
                        .child(svg().path(self.icon(icon)).size(px(25.)).text_color(tint)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_size(px(17.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(fg)
                                .truncate()
                                .child(title),
                        )
                        .when(!capture, |d| {
                            d.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(secondary)
                                    .truncate()
                                    .child(subtitle),
                            )
                        })
                        .when(capture, |d| {
                            d.child(
                                div().flex().items_center().gap(px(10.)).children(
                                    [
                                        #[cfg(windows)]
                                        ("fullscreen", "全屏", "Full screen"),
                                        #[cfg(windows)]
                                        ("all-screens", "所有屏幕", "All screens"),
                                        #[cfg(target_os = "macos")]
                                        ("fullscreen", "复制主屏", "Copy display"),
                                        #[cfg(target_os = "macos")]
                                        ("all-screens", "跨屏", "All displays"),
                                    ]
                                    .map(
                                        |(command, zh, en)| {
                                            div()
                                                .id(SharedString::from(format!("home-{command}")))
                                                .cursor_pointer()
                                                .text_size(px(12.))
                                                .text_color(tint)
                                                .hover(|d| d.underline())
                                                .child(tr(zh, en))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        this.invoke_workspace_action(
                                                            command, window, cx,
                                                        );
                                                    },
                                                ))
                                        },
                                    ),
                                ),
                            )
                        }),
                )
                .tooltip(settings_help(title.into(), t.clone()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.invoke_workspace_action(id, window, cx)
                }));
            let badge = div()
                .id(SharedString::from(format!("home-shortcut-{id}")))
                .flex_none()
                .max_w(px(116.))
                .mr(px(14.))
                .h(px(28.))
                .px(px(8.))
                .flex()
                .items_center()
                .border_1()
                .border_color(tint.opacity(0.26))
                .rounded(px(7.))
                .bg(p.card)
                .text_size(px(12.))
                .text_color(secondary)
                .cursor_pointer()
                .hover(move |s| s.border_color(tint).text_color(tint))
                .tooltip(settings_help(
                    format!("{} · {key}", tr("修改快捷键", "Edit shortcut")),
                    t.clone(),
                ))
                .child(div().min_w_0().truncate().child(key))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.invoke_workspace_action(shortcut_page, window, cx)
                }));
            let lower = div()
                .flex()
                .items_center()
                .gap(px(3.))
                .px(px(7.))
                .py(px(7.))
                .children(tools.iter().copied().map(|(action, icon, zh, en)| {
                    #[cfg(target_os = "macos")]
                    let tooltip = self.session.unwrap_or_default().label(action, if action == "panel" {
                    tr("打开收藏面板", "Open Favorites Panel")
                } else { tr(zh, en) });
                    #[cfg(windows)]
                    let tooltip = TOOLS.iter().find(|tool| tool.action == action).map_or_else(
                        || tr(zh, en).to_string(),
                        |tool| tool.label(&statuses, "    "),
                    );
                    div()
                        .id(SharedString::from(format!("home-open-{action}")))
                        .h(px(38.))
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(6.))
                        .rounded(px(7.))
                        .cursor_pointer()
                        .text_size(px(13.))
                        .text_color(secondary)
                        .hover(move |s| s.bg(tint.opacity(0.10)).text_color(fg))
                        .tooltip(settings_help(tooltip, t.clone()))
                        .child(
                            svg()
                                .path(self.icon(icon))
                                .flex_none()
                                .size(px(16.))
                                .text_color(tint),
                        )
                        .child(div().min_w_0().truncate().child(tr(zh, en)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.invoke_workspace_action(action, window, cx)
                        }))
                }));
            div()
                .id(SharedString::from(format!("home-hero-{id}")))
                .flex_1()
                .flex_basis(px(316.))
                .min_w_0()
                .flex()
                .flex_col()
                .rounded(px(14.))
                .overflow_hidden()
                .border_1()
                .border_color(tint.opacity(0.25))
                .bg(p.card)
                .hover(move |s| s.border_color(tint.opacity(0.62)))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .rounded_t(px(13.))
                        .bg(linear_gradient(
                            120.,
                            linear_color_stop(
                                tint.opacity(if self.dark { 0.15 } else { 0.095 }),
                                0.,
                            ),
                            linear_color_stop(tint.opacity(0.025), 1.),
                        ))
                        .child(open)
                        .child(badge),
                )
                .child(div().mx(px(12.)).h(px(1.)).bg(p.row_border))
                .child(lower)
        };
        let group = |items: &[Command], large: bool| {
            // Keep pairs together when four tiles wrap. Three links share one row.
            let columns = if items.len() == 3 { 3 } else { 2 };
            div()
                .w_full()
                .flex_none()
                .flex()
                .flex_wrap()
                .gap(px(9.))
                .children(items.chunks(columns).map(|row| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex_basis(px(244.))
                        .flex()
                        .gap(px(9.))
                        .children(row.iter().map(|&(id, icon, zh, en)| {
                            let button = div()
                                .id(SharedString::from(format!("home-open-{id}")))
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(10.))
                                .gap(px(8.))
                                .cursor_pointer()
                                .text_size(px(13.))
                                .text_color(secondary)
                                .when(large, |d| {
                                    d.h(px(84.))
                                        .flex_col()
                                        .bg(p.card)
                                        .border_1()
                                        .border_color(p.card_border)
                                        .text_color(fg)
                                        .font_weight(FontWeight::MEDIUM)
                                })
                                .when(!large, |d| d.h(px(38.)).bg(p.control))
                                .hover(move |s| {
                                    s.bg(p.control_hover).border_color(p.selected_border)
                                })
                                .child(
                                    svg()
                                        .path(self.icon(icon))
                                        .size(px(if large { 22. } else { 16. }))
                                        .text_color(if large { primary } else { secondary }),
                                )
                                .child(tr(zh, en))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.invoke_workspace_action(id, window, cx)
                                }));
                            #[cfg(target_os = "macos")]
                            let button = button.when_some(self.session.and_then(|s| s.shortcut(id)), |d, keys| {
                                d.tooltip(settings_help(format!("{}    {keys}", tr(zh, en)), t.clone()))
                            });
                            button
                        }))
                }))
        };
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .flex_wrap()
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child(if capture_enabled {
                        tr("素材与工具", "Media & tools")
                    } else if cfg!(target_os = "macos") {
                        tr("剪贴板工具", "Clipboard tools")
                    } else {
                        tr("快捷菜单", "Menus")
                    }),
            )
            .child(
                div().flex().items_center().gap(px(14.)).children(
                    SETTINGS
                    .into_iter()
                    .filter(|(id, ..)| capture_enabled || *id != "shot-capture")
                    .map(|(id, icon, zh, en)| {
                        let button = div()
                            .id(SharedString::from(format!("home-link-{id}")))
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .text_size(px(12.))
                            .text_color(secondary)
                            .cursor_pointer()
                            .hover(move |s| s.text_color(primary))
                            .child(
                                svg()
                                    .path(self.icon(icon))
                                    .size(px(15.))
                                    .text_color(primary),
                            )
                            .child(tr(zh, en))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.invoke_workspace_action(id, window, cx)
                            }));
                        #[cfg(target_os = "macos")]
                        let button = button.when_some(self.session.and_then(|s| s.shortcut(id)), |d, keys| {
                            d.tooltip(settings_help(format!("{}    {keys}", tr(zh, en)), t.clone()))
                        });
                        button
                    }),
                ),
            );
        let workspace = div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(10.))
            .when(!enabled, |d| d.opacity(0.5))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .gap(px(14.))
                    .child(hero(false))
                    .when(capture_enabled, |d| d.child(hero(true))),
            )
            .child(header)
            .when(capture_enabled, |d| d.child(group(&LINKS, true)));
        #[cfg(windows)]
        let workspace = workspace.child(group(workspace_menus(&self.host.super_menu_style()), false));
        #[cfg(target_os = "macos")]
        let workspace = workspace.when(capture_enabled, |d| {
            d.child(group(&IMAGE_COMMANDS, false)).child(group(&REGION_COMMANDS, false))
        }).when(!capture_enabled, |d| {
            d.child(group(&[
                (TEXT_ACTIONS_PAGE, "edit", "文本操作", "Text actions"),
                ("quickPaste", "clipboard", "便捷粘贴", "Quick paste"),
                (DEVICES_PAGE, "desktop", "跨设备", "Devices"),
            ], true))
        });
        workspace
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fusion_workspace_only_hides_the_duplicate_clipboard_menu() {
        let ids = |style: Value| {
            workspace_menus(&style)
                .iter()
                .map(|m| m.0)
                .collect::<Vec<_>>()
        };
        for selection in ["", "unknown", "window,file,favor", "text"] {
            assert_eq!(
                ids(json!({"visibleCategories":selection})),
                ["window", "file", "bookmarks"]
            );
        }
        for selection in [
            "clipboard",
            "file,clipboard",
            "window,file,favor,bookmarks,text,clipboard",
        ] {
            assert_eq!(
                ids(json!({"visibleCategories":selection})),
                ["clipboardMenu", "window", "file", "bookmarks"]
            );
        }
        assert!(CAPTURES.iter().any(|item| item.0 == "pin"));
    }
}
