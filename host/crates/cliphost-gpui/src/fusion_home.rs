//! A compact launcher for frequent operations. Large, stateful tools belong
//! in the retained content area, never in a second settings window.
use super::*;
use crate::fusion_tools::{shortcut, CAPTURE, TOOLS};
use gpui::{linear_color_stop, linear_gradient};

type Command = (&'static str, &'static str, &'static str, &'static str);
const CLIPS: [Command; 3] = [
    ("favor", "star", "收藏", "Favorites"),
    ("panel", "open-panel", "超级面板", "Panel"),
    ("super", "grid", "超级菜单", "Super menu"),
];
const CAPTURES: [Command; 3] = [
    ("record", "record", "录屏", "Record"),
    ("ocr", "ocr", "识别文字", "OCR"),
    ("pin", "pin", "剪贴板贴图", "Pin"),
];
const LINKS: [Command; 4] = [
    ("shot-gallery", "image", "图库", "Library"),
    ("shot-pins", "pins", "贴图管理", "Pins"),
    ("shot-tools", "grid", "图片工具", "Image tools"),
    ("shot-quick-actions", "play", "快捷动作", "Quick actions"),
];
const MENUS: [Command; 4] = [
    ("clipboardMenu", "clipboard", "剪贴板菜单", "Clip menu"),
    ("window", "desktop", "窗口菜单", "Windows"),
    ("file", "file", "文件菜单", "Files"),
    ("bookmarks", "link", "书签", "Bookmarks"),
];

// Only the duplicate clipboard menu follows its category. Window, file and
// bookmark shortcuts still launch their own menus even if their tabs are hidden.
fn workspace_menus(style: &Value) -> &'static [Command] {
    let selected = style["visibleCategories"].as_str().unwrap_or_default();
    if cliphost_core::extra_settings::menu_categories(selected).contains(&"clipboard") {
        &MENUS
    } else {
        &MENUS[1..]
    }
}

impl HomeSettingsPage {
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
                    let _ = host.launch_fusion(id);
                })
                .detach();
        } else {
            self.quick_open(id, window, cx);
        }
    }

    pub(super) fn workspace_footer(
        &self,
        t: &ThemeTokens,
        palette: SettingsPalette,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap(px(10.))
            .child(
                div()
                    .id("workspace-manage")
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .py(px(6.))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .text_color(color(&t.text_secondary))
                    .child(
                        svg()
                            .path(self.icon(if self.management_expanded {
                                "chevron-down"
                            } else {
                                "chevron-right"
                            }))
                            .size(px(14.))
                            .text_color(palette.description),
                    )
                    .child(tr(
                        "托盘、关闭行为与程序管理",
                        "Tray, closing behavior and app controls",
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.management_expanded = !this.management_expanded;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("workspace-update")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .py(px(6.))
                    .text_size(px(13.))
                    .text_color(color(&t.text_secondary))
                    .child(
                        svg()
                            .path(self.icon("refresh"))
                            .size(px(14.))
                            .text_color(palette.description),
                    )
                    .child(tr("融合版更新", "Fusion updates"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.leave_locked {
                            let host = this.host.clone();
                            cx.background_executor()
                                .spawn(async move {
                                    let _ = host.launch_fusion("updates");
                                })
                                .detach();
                        }
                    })),
            )
    }

    pub(super) fn workspace(&self, t: &ThemeTokens, p: SettingsPalette, cx: &Context<Self>) -> Div {
        let statuses = self.host.hotkey_binding_statuses();
        let fg = color(&t.text);
        let secondary = color(&t.text_secondary);
        let primary = color(&t.accent);
        let secondary_accent: gpui::Hsla =
            gpui::rgb(if self.dark { 0x65d8cf } else { 0x087e82 }).into();
        let enabled = self.active && !self.leave_locked;
        let hero = |capture: bool| {
            let (id, icon, title, subtitle, tint, shortcut, tools) = if capture {
                (
                    CAPTURE.action,
                    CAPTURE.icon,
                    tr("区域截图", "Capture region"),
                    " ",
                    secondary_accent,
                    CAPTURE.shortcut(&statuses),
                    CAPTURES,
                )
            } else {
                (
                    "clipboard",
                    "clipboard",
                    tr("剪贴板", "Clipboard"),
                    tr("浏览与粘贴历史记录", "Browse and paste history"),
                    primary,
                    shortcut(&statuses, "HotkeyClipToggle")
                        .or_else(|| shortcut(&statuses, "UseWinVShortcut")),
                    CLIPS,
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
                                        ("fullscreen", "全屏", "Full screen"),
                                        ("all-screens", "所有屏幕", "All screens"),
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
                    this.invoke_workspace_action(
                        if capture {
                            "trigger/capture"
                        } else {
                            "trigger"
                        },
                        window,
                        cx,
                    )
                }));
            let lower = div()
                .flex()
                .items_center()
                .gap(px(3.))
                .px(px(7.))
                .py(px(7.))
                .children(tools.map(|(action, icon, zh, en)| {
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
                            div()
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
                                }))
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
                    .child(tr("素材与工具", "Media & tools")),
            )
            .child(
                div().flex().items_center().gap(px(14.)).children(
                    [
                        ("trigger", "keyboard", "快捷键与唤起", "Shortcuts"),
                        ("shot-capture", "sliders", "截图设置", "Capture settings"),
                    ]
                    .map(|(id, icon, zh, en)| {
                        div()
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
                            }))
                    }),
                ),
            );
        div()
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
                    .child(hero(true)),
            )
            .child(header)
            .child(group(&LINKS, true))
            .child(group(workspace_menus(&self.host.super_menu_style()), false))
    }
}

#[cfg(test)]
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
