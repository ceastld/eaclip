//! A compact launcher for frequent operations. Large, stateful tools belong
//! in the retained content area, never in a second settings window.
use super::*;
#[cfg(windows)]
use crate::fusion_tools::{shortcut, TOOLS};
use gpui::{linear_color_stop, linear_gradient};

type Command = (&'static str, &'static str, &'static str, &'static str);
#[cfg(windows)]
const CLIPS: &[Command] = &[
    ("favor", "star", "收藏", "Favorites"),
    ("panel", "open-panel", "超级面板", "Panel"),
];
#[cfg(target_os = "macos")]
const CLIPS: &[Command] = &[
    ("favor", "star", "收藏", "Favorites"),
    ("quick-copy", "copy", "便捷复制", "Quick copy"),
    ("search", "search", "搜索", "Search"),
];
const CAPTURES: &[Command] = &[
    #[cfg(windows)]
    ("fullscreen", "desktop", "全屏截图", "Full screen"),
    #[cfg(target_os = "macos")]
    ("fullscreen", "desktop", "复制主屏", "Copy display"),
    ("all-screens", "multi-screen", "所有屏幕", "All displays"),
    ("ocr", "ocr", "识别并复制", "OCR & copy"),
    ("pin", "pin", "剪贴板贴图", "Pin clipboard"),
];

struct Launch {
    id: &'static str,
    art: &'static str,
    title: &'static str,
    hint: &'static str,
    tint: gpui::Hsla,
    #[cfg(windows)]
    keys: (Option<String>, &'static str),
    #[cfg(target_os = "macos")]
    keys: (Option<String>, Option<u32>),
}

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
    (
        "edit-clipboard",
        "clipboard",
        "标注剪贴板图片",
        "Annotate clipboard",
    ),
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
            .child(widgets::switch(on, &self.tokens.settings, t, palette))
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
    fn invoke_workspace_action(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.active || self.leave_locked {
            return;
        }
        if id.starts_with("shot-") || matches!(id, "devices" | "trigger" | "trigger/capture" | "clip" | "about") {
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
                self.host
                    .show_web_route(if id == "favor" { "/favorites" } else { "/clipboard" });
                cx.activate(true);
            }
            _ => {
                if let Err(error) = crate::macos_workspace::invoke(id, cx) {
                    self.message = Some((true, error.to_owned()));
                }
            }
        }
        cx.notify();
    }

    /// Keep the shortcut target independent from launch. Editing a binding
    /// should never start a capture or open the clipboard.
    fn launch_tile(
        &self,
        launch: Launch,
        compact: bool,
        t: &ThemeTokens,
        p: SettingsPalette,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let Launch {
            id,
            art,
            title,
            hint,
            tint,
            keys: (keys, route),
        } = launch;
        let key = keys.unwrap_or_else(|| tr("设置快捷键", "Set shortcut").into());
        let shortcut = div()
            .id(SharedString::from(format!("home-shortcut-{id}")))
            .flex_none()
            .max_w_full()
            .h(px(25.))
            .px(px(7.))
            .flex()
            .gap(px(5.))
            .items_center()
            .border_1()
            .border_color(p.control_border)
            .rounded(px(5.))
            .bg(p.control)
            .text_size(px(12.))
            .text_color(color(&t.text_secondary))
            .cursor_pointer()
            .hover(move |s| s.border_color(tint).text_color(tint))
            .tooltip(settings_help(
                format!("{} · {key}", tr("修改快捷键", "Edit shortcut")),
                t.clone(),
            ))
            .child(
                svg()
                    .path(self.icon("keyboard"))
                    .size(px(14.))
                    .flex_none()
                    .text_color(tint),
            )
            .child(div().min_w_0().truncate().child(key))
            .on_click(cx.listener(move |this, _, _window, cx| {
                cx.stop_propagation();
                #[cfg(windows)]
                this.invoke_workspace_action(route, _window, cx);
                #[cfg(target_os = "macos")]
                this.customize_shortcut(route, cx);
            }));
        div()
            .id(SharedString::from(format!("home-open-{id}")))
            .relative()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .h(px(if compact { 104. } else { 118. }))
            .p(px(if compact { 10. } else { 14. }))
            .flex()
            .flex_col()
            .items_start()
            .bg(linear_gradient(
                145.,
                linear_color_stop(tint.opacity(0.01), 0.),
                linear_color_stop(tint.opacity(if self.dark { 0.15 } else { 0.09 }), 1.),
            ))
            .cursor_pointer()
            .hover(move |s| s.bg(tint.opacity(0.14)))
            .when(!compact, |tile| tile.child(
                svg()
                    .path(self.icon(art))
                    .absolute()
                    .bottom(px(3.))
                    .right(px(3.))
                    .w(px(72.))
                    .h(px(68.))
                    .text_color(tint.opacity(if self.dark { 0.48 } else { 0.35 })),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_none().size(px(7.)).rounded_full().bg(tint))
                    .child(
                        div()
                            .text_size(px(if compact { 14. } else { 17. }))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(&t.text))
                            .child(title),
                    ),
            )
            .child(
                widgets::description(p)
                    .mt(px(3.))
                    .max_w_full()
                    .truncate()
                    .child(hint),
            )
            .child(div().flex_1())
            .child(shortcut)
            .on_click(cx.listener(move |this, _, window, cx| this.invoke_workspace_action(id, window, cx)))
    }

    pub(super) fn workspace(&self, width: f32, t: &ThemeTokens, p: SettingsPalette, cx: &Context<Self>) -> Div {
        let capture_enabled = self.host.capture_enabled();
        #[cfg(windows)]
        let statuses = self.host.hotkey_binding_statuses();
        #[cfg(windows)]
        let keys = |action: &str| {
            if let Some(tool) = TOOLS.iter().find(|tool| tool.action == action) {
                tool.shortcut_with_page(&statuses)
            } else if action == "clipboard" {
                (
                    shortcut(&statuses, "HotkeyClipToggle").or_else(|| shortcut(&statuses, "UseWinVShortcut")),
                    "trigger",
                )
            } else {
                (shortcut(&statuses, "HotkeySuperMenu"), "trigger")
            }
        };
        #[cfg(target_os = "macos")]
        let keys = |action: &str| self.session.unwrap_or_default().tile_shortcut(action);
        let fg = color(&t.text);
        let secondary = color(&t.text_secondary);
        let primary = color(&t.accent);
        let tones = if self.dark {
            [0xb9a0ff, 0x53d6c3, 0xff91ac]
        } else {
            [0x7152c9, 0x008577, 0xc83560]
        };
        let [violet, teal, rose]: [gpui::Hsla; 3] = tones.map(|v| gpui::rgb(v).into());
        let enabled = self.active && !self.leave_locked;
        let mut launch = vec![
            Launch {
                id: "clipboard",
                art: "workspace-clipboard",
                title: tr("剪贴板", "Clipboard"),
                hint: tr("查找并粘贴历史记录", "Find and paste history"),
                tint: primary,
                keys: keys("clipboard"),
            },
            #[cfg(windows)]
            Launch {
                id: "super",
                art: "workspace-menu",
                title: tr("超级菜单", "Super menu"),
                hint: tr("切换窗口、文件和书签", "Windows, files & links"),
                tint: violet,
                keys: keys("super"),
            },
            #[cfg(target_os = "macos")]
            Launch {
                id: "panel",
                art: "workspace-menu",
                title: tr("收藏面板", "Favorites"),
                hint: tr("快速使用收藏内容", "Open saved items"),
                tint: violet,
                keys: keys("panel"),
            },
        ];
        if capture_enabled {
            launch.extend([
                Launch {
                    id: "capture",
                    art: "workspace-capture",
                    title: tr("区域截图", "Capture region"),
                    hint: tr("框选、标注和保存", "Select and annotate"),
                    tint: teal,
                    keys: keys("capture"),
                },
                Launch {
                    id: "record",
                    art: "workspace-record",
                    title: tr("录屏", "Record screen"),
                    hint: tr("选择要录制的区域", "Record a region"),
                    tint: rose,
                    keys: keys("record"),
                },
            ]);
        }
        let columns = if width >= 748. { 4 } else { 2 };
        let compact = width / (columns.min(launch.len()) as f32) < 195.;
        let mut tiles = div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .rounded(px(self.tokens.settings.card_radius))
            .overflow_hidden()
            .border_1()
            .border_color(p.card_border)
            .bg(p.card);
        let mut entries = launch.into_iter().peekable();
        while entries.peek().is_some() {
            let mut row = div().flex().w_full().border_b_1().border_color(p.row_border);
            for (i, item) in entries.by_ref().take(columns).enumerate() {
                row = row.child(
                    self.launch_tile(item, compact, t, p, cx)
                        .when(i > 0, |tile| tile.border_l_1().border_color(p.row_border)),
                );
            }
            tiles = tiles.child(row);
        }

        // Use the available width for the commands; keep long translations
        // readable when the window narrows to a single column.
        let group = |items: &[Command], large: bool| {
            let count = if large && width < 605. {
                1
            } else if items.len() >= 6 && width < 390. {
                2
            } else if items.len() >= 6 && width < 120. * items.len() as f32 {
                3
            } else if items.len() == 4 && width < 500. {
                2
            } else {
                items.len()
            };
            let mut list = div().w_full().flex_none().flex().flex_col().p(px(4.)).gap(px(3.));
            for row in items.chunks(count) {
                list = list.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(3.))
                        .children(row.iter().map(|&(id, icon, zh, en)| {
                            let title = tr(zh, en);
                            let (tint, hint) = match id {
                                "shot-gallery" => (primary, tr("浏览截图和录屏", "Captures & recordings")),
                                "shot-pins" => (violet, tr("查看、分组或恢复贴图", "Organize & restore pins")),
                                "shot-tools" => (teal, tr("拼图、转换与导出", "Combine and export")),
                                _ => (primary, ""),
                            };
                            #[cfg(windows)]
                            let tooltip = TOOLS
                                .iter()
                                .find(|tool| tool.action == id)
                                .map_or_else(|| title.to_string(), |tool| tool.label(&statuses, "    "));
                            #[cfg(target_os = "macos")]
                            let tooltip = self.session.unwrap_or_default().label(id, title);
                            let glyph = svg()
                                .path(self.icon(icon))
                                .size(px(if large { 19. } else { 16. }))
                                .flex_none()
                                .text_color(if large { tint } else { secondary });
                            let mut button = div()
                                .id(SharedString::from(format!("home-open-{id}")))
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .h(px(if large { 64. } else { 36. }))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .text_size(px(13.))
                                .text_color(secondary)
                                .hover(move |s| s.bg(p.control_hover).text_color(fg))
                                .tooltip(settings_help(tooltip, t.clone()))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.invoke_workspace_action(id, window, cx)
                                }));
                            if large {
                                button = button
                                    .gap(px(10.))
                                    .px(px(12.))
                                    .child(
                                        div()
                                            .flex_none()
                                            .size(px(34.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded(px(8.))
                                            .bg(tint.opacity(0.12))
                                            .child(glyph),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(px(3.))
                                            .child(
                                                div()
                                                    .text_size(px(14.))
                                                    .text_color(fg)
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .truncate()
                                                    .child(title),
                                            )
                                            .when(!hint.is_empty(), |d| {
                                                d.child(widgets::description(p).truncate().child(hint))
                                            }),
                                    )
                                    .child(
                                        svg()
                                            .path(self.icon("chevron-right"))
                                            .size(px(14.))
                                            .flex_none()
                                            .text_color(p.description),
                                    );
                            } else {
                                button = button
                                    .justify_center()
                                    .child(glyph)
                                    .child(div().min_w_0().truncate().child(title));
                            }
                            button
                        })),
                );
            }
            list
        };
        let mut quick = CLIPS.to_vec();
        if capture_enabled {
            quick.extend_from_slice(CAPTURES);
        }
        tiles = tiles.child(group(&quick, false));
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
                        .filter(|(id, ..)| capture_enabled || !id.starts_with("shot-"))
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
                                .child(svg().path(self.icon(icon)).size(px(15.)).text_color(primary))
                                .child(tr(zh, en))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.invoke_workspace_action(id, window, cx)
                                }));
                            #[cfg(target_os = "macos")]
                            let button =
                                button.when_some(self.session.and_then(|s| s.shortcut(id)), |d, keys| {
                                    d.tooltip(settings_help(format!("{}    {keys}", tr(zh, en)), t.clone()))
                                });
                            button
                        }),
                ),
            );
        let mut tools = Vec::new();
        if capture_enabled {
            tools.push(group(&LINKS, true).into_any_element());
        }
        #[cfg(windows)]
        tools.push(group(workspace_menus(&self.host.super_menu_style()), false).into_any_element());
        #[cfg(target_os = "macos")]
        if capture_enabled {
            tools.push(group(&IMAGE_COMMANDS, false).into_any_element());
            tools.push(group(&REGION_COMMANDS, false).into_any_element());
        } else {
            tools.push(
                group(
                    &[
                        (TEXT_ACTIONS_PAGE, "edit", "文本操作", "Text actions"),
                        ("quickPaste", "clipboard", "便捷粘贴", "Quick paste"),
                        (DEVICES_PAGE, "desktop", "跨设备", "Devices"),
                    ],
                    true,
                )
                .into_any_element(),
            );
        }
        let workspace = div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(10.))
            .when(!enabled, |d| d.opacity(0.5))
            .child(tiles)
            .child(header)
            .child(widgets::card(tools, &self.tokens.settings, p).p(px(0.)));
        workspace
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fusion_workspace_only_hides_the_duplicate_clipboard_menu() {
        let ids = |style: Value| workspace_menus(&style).iter().map(|m| m.0).collect::<Vec<_>>();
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
