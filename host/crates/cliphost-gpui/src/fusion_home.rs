//! The two main actions stay at the top. Each card keeps its own commands
//! and preferences together, and wraps as a unit in a narrow settings window.

use super::*;
use crate::fusion_tools::{shortcut, CAPTURE, TOOLS};

const CLIP_TOOLS: [(&str, &str, &str, &str); 8] = [
    ("favor", "收藏", "Favorites", "star"),
    ("panel", "超级面板", "Panel", "open-panel"),
    ("super", "超级菜单", "Super menu", "grid"),
    ("clipboardMenu", "剪贴板菜单", "Clip menu", "paste"),
    ("file", "文件菜单", "Files", "file"),
    ("window", "窗口菜单", "Windows", "desktop"),
    ("bookmarks", "书签", "Bookmarks", "link"),
    ("clip", "剪贴板设置", "Settings", "gear"),
];

impl HomeSettingsPage {
    fn launch_tool(&self, action: &'static str, cx: &Context<Self>) {
        if !self.active || self.leave_locked {
            return;
        }
        let host = self.host.clone();
        cx.background_executor()
            .spawn(async move {
                // Failures are reported by the host even after the window is hidden.
                let _ = host.launch_fusion(action);
            })
            .detach();
    }

    pub(super) fn workspace(
        &self,
        t: &ThemeTokens,
        palette: SettingsPalette,
        cx: &Context<Self>,
    ) -> Div {
        let statuses = self.host.hotkey_binding_statuses();
        let s = &self.tokens.settings;
        let enabled = self.active && !self.leave_locked;
        let accent = color(&t.accent);
        let primary =
            |id: &'static str, icon: &'static str, title: &'static str, keys: Option<String>| {
                let go = div()
                    .id(SharedString::from(format!("home-open-{id}")))
                    .flex_1()
                    .min_w_0()
                    .h(px(52.))
                    .flex()
                    .items_center()
                    .px(px(10.))
                    .gap(px(10.))
                    .rounded(px(7.))
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(
                        div()
                            .flex_none()
                            .size(px(32.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(8.))
                            .bg(accent.opacity(0.11))
                            .child(svg().path(self.icon(icon)).size(px(20.)).text_color(accent)),
                    )
                    .child(title)
                    .when(enabled, |el| {
                        el.cursor_pointer()
                            .hover(|style| style.bg(palette.control_hover))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if id == "clipboard" {
                            this.quick_open(id, window, cx);
                        } else {
                            this.launch_tool(id, cx);
                        }
                    }));
                let tooltip = tr("前往快捷键与唤起", "Open shortcuts and triggers");
                let label = keys.unwrap_or_else(|| tr("设置快捷键", "Set shortcut").into());
                let edit = div()
                    .id(SharedString::from(format!("home-shortcut-{id}")))
                    .flex_none()
                    .max_w(px(134.))
                    .h(px(28.))
                    .px(px(8.))
                    .mr(px(8.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(palette.control_border)
                    .bg(palette.control)
                    .text_size(px(12.))
                    .text_color(color(&t.text_secondary))
                    .tooltip(settings_help(format!("{label}\n{tooltip}"), t.clone()))
                    .child(div().min_w_0().truncate().child(label))
                    .when(enabled, |el| {
                        el.cursor_pointer()
                            .hover(|style| style.bg(palette.control_hover))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.leave_locked {
                            cx.emit(HomeEvent::Open(if id == CAPTURE.action {
                                "trigger/capture"
                            } else {
                                "trigger"
                            }));
                        }
                    }));
                div()
                    .flex()
                    .items_center()
                    .w_full()
                    .gap(px(4.))
                    .child(go)
                    .child(edit)
            };
        let secondary = |id: &'static str, icon: &'static str, name: &'static str| {
            div()
                .id(SharedString::from(format!("home-open-{id}")))
                .flex_1()
                .min_w_0()
                .h(px(58.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(5.))
                .rounded(px(7.))
                .text_size(px(12.))
                .text_color(color(&t.text_secondary))
                .child(
                    svg()
                        .path(self.icon(icon))
                        .size(px(16.))
                        .text_color(color(&t.text_secondary)),
                )
                .child(div().max_w_full().truncate().child(name))
                .when(enabled, |el| {
                    el.cursor_pointer()
                        .hover(|style| style.bg(palette.control_hover))
                })
        };
        let clips = CLIP_TOOLS.chunks(4).map(|group| {
            div()
                .w_full()
                .flex()
                .children(group.iter().map(|&(id, zh, en, icon)| {
                    secondary(id, icon, tr(zh, en)).on_click(cx.listener(
                        move |this, _, window, cx| {
                            if !this.leave_locked {
                                if id == "clip" {
                                    cx.emit(HomeEvent::Open("clip"));
                                } else {
                                    this.quick_open(id, window, cx);
                                }
                            }
                        },
                    ))
                }))
        });
        let captures = TOOLS[1..].chunks(4).map(|group| {
            div()
                .w_full()
                .flex()
                .children(group.iter().copied().map(|tool| {
                    secondary(tool.action, tool.icon, tool.short())
                        .tooltip(settings_help(tool.label(&statuses, "    "), t.clone()))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.launch_tool(tool.action, cx)),
                        )
                }))
        });
        let group = |main: Div, shortcuts: Div| {
            div()
                .flex_1()
                .flex_basis(px(302.))
                .min_w_0()
                .child(widgets::card(
                    [main.into_any_element(), shortcuts.into_any_element()],
                    s,
                    palette,
                ))
        };
        let cards = div()
            .w_full()
            .flex()
            .flex_wrap()
            .gap(px(12.))
            .child(group(
                primary(
                    "clipboard",
                    "clipboard",
                    tr("剪贴板", "Clipboard"),
                    shortcut(&statuses, "HotkeyClipToggle")
                        .or_else(|| shortcut(&statuses, "UseWinVShortcut")),
                ),
                div().w_full().flex().flex_col().children(clips),
            ))
            .child(group(
                primary(
                    CAPTURE.action,
                    CAPTURE.icon,
                    CAPTURE.title(),
                    CAPTURE.shortcut(&statuses),
                ),
                div().w_full().flex().flex_col().children(captures),
            ));
        let links = div()
            .w_full()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .child(
                self.tile(
                    "trigger",
                    "keyboard",
                    tr("快捷键与唤起", "Shortcuts & triggers"),
                    tr(
                        "管理剪贴板和截图快捷键",
                        "Manage clipboard and screen capture shortcuts",
                    ),
                    t,
                    palette,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if !this.leave_locked {
                        cx.emit(HomeEvent::Open("trigger"))
                    }
                })),
            )
            .child(
                self.tile(
                    "devices",
                    "laptop",
                    tr("跨设备", "Devices"),
                    tr("连接设备与同步剪贴板", "Connect devices and sync clipboard"),
                    t,
                    palette,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if !this.leave_locked {
                        cx.emit(HomeEvent::Open(DEVICES_PAGE))
                    }
                })),
            )
            .child(
                self.tile(
                    "update",
                    "cloud-download",
                    tr("融合版更新", "Fusion releases"),
                    tr(
                        "前往 GitHub 查看并下载融合版",
                        "Download Fusion updates from GitHub",
                    ),
                    t,
                    palette,
                )
                .on_click(cx.listener(|this, _, _, cx| this.launch_tool("updates", cx))),
            );
        div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(12.))
            .when(!enabled, |el| el.opacity(0.5))
            .child(cards)
            .child(links)
    }
}
