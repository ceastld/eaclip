use super::*;
use crate::crisp_svg::{svg, CrispSvg};
use crate::settings::SettingsPalette;
use gpui::{Hsla, MouseButton, Stateful, WindowAppearance};
use gpui_rsx::rsx;

fn button_base(id: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(34.))
        .px(px(14.))
        .rounded(px(8.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .border_1()
        .cursor_pointer()
        .child(label)
}

fn button(id: &'static str, label: &'static str, t: &ThemeTokens) -> Stateful<Div> {
    let p = SettingsPalette::new(t);
    button_base(id, label)
        .border_color(p.control_border)
        .bg(p.control)
        .hover(|s| s.bg(p.control_hover).border_color(p.control_hover_border))
}

fn choice(id: &'static str, active: bool, t: &ThemeTokens) -> Stateful<Div> {
    let p = SettingsPalette::new(t);
    div()
        .id(id)
        .flex()
        .flex_1()
        .min_w_0()
        .rounded(px(10.))
        .border_1()
        .bg(if active { p.selected } else { p.card })
        .border_color(if active { p.focus_border } else { p.card_border })
        .cursor_pointer()
        .hover(|s| s.border_color(color(&t.accent)))
}

fn heading(title: &'static str, detail: &'static str, t: &ThemeTokens, compact: bool) -> Div {
    let (gap, title_size, detail_size) = if compact { (2., 20., 13.) } else { (6., 24., 14.) };
    rsx! {
        <div flex flex_col gap={px(gap)} flex_none>
            <div text_size={px(title_size)} font_weight={FontWeight::SEMIBOLD}>{title}</div>
            <div text_size={px(detail_size)} text_color={color(&t.text_secondary)}>{detail}</div>
        </div>
    }
}

// The same small chart acts as a thumbnail and as its pasted image.
fn sample_image(accent: Hsla, scale: f32) -> Div {
    div()
        .flex_none()
        .flex()
        .items_end()
        .gap(px(2. * scale))
        .p(px(3. * scale))
        .rounded(px(3. * scale))
        .bg(accent.opacity(0.12))
        .children(
            [6., 9., 7., 12., 15.]
                .into_iter()
                .map(|height| div().rounded(px(scale)).w(px(3. * scale)).h(px(height * scale)).bg(accent)),
        )
}

impl Setup {
    fn icon(&self, name: &str, side: f32, tint: Hsla) -> CrispSvg {
        svg().path(self.tokens.icons[name].clone()).flex_none().size(px(side)).text_color(tint)
    }

    fn header(&self, t: &ThemeTokens, compact: bool, narrow: bool, cx: &Context<Self>) -> Div {
        let p = SettingsPalette::new(t);
        let accent = color(&t.accent);
        let steps = [
            (Step::Welcome, tr("偏好", "Setup")),
            (Step::Shortcut, tr("打开与隐藏", "Open & hide")),
            (Step::Paste, tr("粘贴", "Paste")),
        ];
        #[cfg(feature = "fusion")]
        let logo = gpui::img(gpui::ImageSource::Resource(gpui::Resource::Embedded("fusion.svg".into())))
            .size(px(28.))
            .flex_none();
        #[cfg(not(feature = "fusion"))]
        let logo = self.icon("clipboard", 24., accent);
        // Only the space beside the step buttons should drag the window.
        let drag = || {
            div().flex_1().h_full().flex().items_center().gap(px(9.)).on_mouse_down(
                MouseButton::Left,
                |_, window, _| {
                    let _ = crate::platform::begin_owned_move(window);
                },
            )
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .h(px(if compact { 48. } else { 60. }))
            .pl(px(if narrow { 14. } else { 22. }))
            .pr(px(12.))
            .bg(p.titlebar)
            .border_b_1()
            .border_color(p.card_border)
            .child(
                drag()
                    .child(logo)
                    .child(div().font_weight(FontWeight::BOLD).text_size(px(16.)).child("EaClip")),
            )
            .children(steps.into_iter().enumerate().map(|(index, (step, label))| {
                let current = step == self.step;
                let done = index < self.step as usize;
                let active = !current && !self.saving && !self.recording;
                let number = div()
                    .size(px(21.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .bg(if current {
                        accent
                    } else if done {
                        p.selected
                    } else {
                        color(&t.tertiary)
                    })
                    .text_color(color(if current { &t.surface } else { &t.text_muted }))
                    .when(done, |d| d.child(self.icon("check", 14., accent)))
                    .when(!done, |d| d.child((index + 1).to_string()));
                div()
                    .id(("setup-step", index))
                    .relative()
                    .flex_none()
                    .h_full()
                    .px(px(if narrow { 7. } else { 12. }))
                    .flex()
                    .gap(px(7.))
                    .justify_center()
                    .items_center()
                    .text_color(color(if current { &t.text } else { &t.text_muted }))
                    .when(active, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(p.row_hover).text_color(accent))
                            .on_click(cx.listener(move |this, _, _, cx| this.go(step, cx)))
                    })
                    .when(current, |d| {
                        d.font_weight(FontWeight::SEMIBOLD)
                            .child(div().absolute().bottom_0().w(px(28.)).h(px(3.)).rounded_full().bg(accent))
                    })
                    .child(number)
                    .when(!narrow || current, |d| d.child(label))
            }))
            .child(drag())
            .child(
                div()
                    .id("close-setup")
                    .flex()
                    .size(px(32.))
                    .rounded(px(7.))
                    .justify_center()
                    .items_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(color(&t.tertiary)))
                    .child(self.icon("close", 16., color(&t.text_secondary)))
                    .on_click(cx.listener(|this, _, window, _| this.dismiss(window))),
            )
    }

    fn welcome(&self, t: &ThemeTokens, compact: bool, cx: &Context<Self>) -> Div {
        let p = SettingsPalette::new(t);
        let s = &self.tokens.settings;
        let themes = [
            ("auto", tr("跟随系统", "System")),
            ("light", tr("浅色", "Light")),
            ("dark", tr("深色", "Dark")),
            ("custom", tr("自定义", "Custom")),
        ];
        let cards = div().flex().gap(px(10.)).children(
            themes.into_iter().filter(|(mode, _)| *mode != "custom" || self.original.theme == "custom").map(
                |(mode, label)| {
                    let active = self.draft.theme == mode;
                    let preview = if mode == "custom" { self.custom_theme.as_ref().unwrap_or(t) } else { t };
                    choice(mode, active, t)
                        .flex_col()
                        .gap(px(if compact { 4. } else { 9. }))
                        .p(px(if compact { 6. } else { 10. }))
                        .child(widgets::theme_thumbnail(mode, preview, &self.tokens.themes).h(px(if compact { 44. } else { 60. })))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .px(px(2.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(label)
                                .child(self.indicator(active, t)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.draft.theme = mode.into();
                            cx.notify();
                        }))
                },
            ),
        );
        let toggle = |id: &'static str, icon: &str, title: &'static str, hint: &'static str, on: bool| {
            let tint = color(if icon == "capture" { &t.accent } else { &t.warning });
            widgets::row(false, false, s)
                .id(id)
                .gap(px(12.))
                .when(compact, |row| row.py(px(4.)))
                .cursor_pointer()
                .hover(|style| style.bg(p.row_hover))
                .child(
                    div()
                        .size(px(34.))
                        .flex_none()
                        .rounded(px(9.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(tint.opacity(0.11))
                        .child(self.icon(icon, 19., tint)),
                )
                .child(
                    widgets::label_column(false)
                        .child(widgets::label(false, t).font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(widgets::description(p).child(hint)),
                )
                .child(widgets::switch(on, s, t, p))
        };
        let mut rows = Vec::new();
        #[cfg(all(windows, feature = "fusion"))]
        rows.push(
            toggle(
                "setup-capture",
                "capture",
                tr("截图与录屏", "Screen capture"),
                if self.draft.capture {
                    tr(
                        "点剪贴板底部的齿轮，在工作台选择「区域截图」或「录屏」。",
                        "Click the Clipboard gear, then select Capture region or Record.",
                    )
                } else {
                    tr(
                        "截图、录屏、贴图和图库入口将隐藏。可在工作台重新开启。",
                        "Hide these tools, pins and the library. Restore in Workspace.",
                    )
                },
                self.draft.capture,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.draft.capture = !this.draft.capture;
                this.trial = None;
                cx.notify();
            }))
            .into_any_element(),
        );
        rows.push(
            toggle(
                "setup-launch",
                "desktop",
                tr("开机自启", "Start at login"),
                tr(
                    "登录 Windows 后在后台运行 EaClip。",
                    "Run EaClip in the background when you sign in to Windows.",
                ),
                self.draft.launch,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.draft.launch = !this.draft.launch;
                cx.notify();
            }))
            .into_any_element(),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(if compact { 8. } else { 18. }))
            .child(heading(
                tr("欢迎使用 EaClip", "Welcome to EaClip"),
                tr(
                    "复制过的文字、图片和文件会留在本机历史中，随时可以找回。",
                    "Find text, images and files you copied in your local clipboard history.",
                ),
                t,
                compact,
            ))
            .child(cards)
            .child(widgets::card(rows, s, p))
    }

    fn indicator(&self, selected: bool, t: &ThemeTokens) -> Div {
        div()
            .size(px(17.))
            .rounded_full()
            .border_1()
            .flex()
            .items_center()
            .justify_center()
            .flex_none()
            .border_color(color(if selected { &t.accent } else { &t.border_secondary }))
            .when(selected, |d| d.bg(color(&t.accent)).child(self.icon("check", 12., color(&t.surface))))
    }

    fn window_preview(&self, mode: DismissBehavior, t: &ThemeTokens) -> Div {
        let accent = color(&t.accent);
        let desktop = div()
            .relative()
            .flex_none()
            .w(px(32.))
            .h(px(22.))
            .rounded(px(4.))
            .border_1()
            .border_color(color(&t.border_secondary))
            .bg(color(&t.secondary));
        match mode {
            DismissBehavior::Hide => desktop.child(
                div().absolute().bottom(px(2.)).left(px(10.)).w(px(10.)).h(px(2.)).rounded_full().bg(accent),
            ),
            DismissBehavior::EdgeHide => desktop.child(
                div().absolute().right_0().top(px(4.)).w(px(4.)).h(px(12.)).rounded(px(1.)).bg(accent),
            ),
            DismissBehavior::Fold => desktop.child(
                div().absolute().top(px(3.)).left(px(5.)).w(px(20.)).h(px(5.)).rounded(px(2.)).bg(accent),
            ),
        }
    }

    fn mode_card(
        &self,
        id: &'static str,
        active: bool,
        title: &'static str,
        detail: &'static str,
        preview: Option<DismissBehavior>,
        t: &ThemeTokens,
    ) -> Stateful<Div> {
        choice(id, active, t)
            .flex_col()
            .gap(px(7.))
            .p(px(12.))
            .child(
                div()
                    .flex()
                    .gap(px(7.))
                    .items_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .when_some(preview, |d, mode| d.child(self.window_preview(mode, t)))
                    .child(div().flex_1().min_w_0().child(title))
                    .child(self.indicator(active, t)),
            )
            .child(div().text_size(px(12.)).text_color(color(&t.text_muted)).child(detail))
    }

    fn hide_options(&self, t: &ThemeTokens, compact: bool, cx: &Context<Self>) -> Div {
        let modes = [
            (
                DismissBehavior::Hide,
                "hide",
                tr("常规", "Normal"),
                tr("完全隐藏，按快捷键打开", "Use the shortcut to reopen."),
            ),
            (
                DismissBehavior::EdgeHide,
                "edge",
                tr("贴边", "Edge"),
                tr("靠边收起，移到边缘展开", "Hover at the edge to reopen."),
            ),
            (
                DismissBehavior::Fold,
                "fold",
                tr("折叠", "Fold"),
                tr("只留标题栏，移入展开", "Hover over the title bar to expand."),
            ),
        ];
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(if compact { 6. } else { 10. }))
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("窗口失去焦点时", "When the window loses focus")),
            )
            .child(div().flex().gap(px(10.)).children(modes.into_iter().map(|(mode, id, title, detail)| {
                self.mode_card(id, self.draft.dismiss == mode, title, detail, (!compact).then_some(mode), t)
                    .when(compact, |card| card.p(px(6.)).gap(px(2.)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.saving {
                            this.draft.dismiss = mode;
                            cx.notify();
                        }
                    }))
            })))
    }

    fn shortcut(&self, t: &ThemeTokens, compact: bool, cx: &Context<Self>) -> Div {
        let p = SettingsPalette::new(t);
        let recording = self.recording;
        let keys = hotkey_display(&self.draft.shortcut);
        let mut display = div().min_w_0().flex().flex_wrap().items_center().gap(px(8.)).min_h(px(44.));
        if recording || keys.is_empty() {
            display = display.text_size(px(17.)).text_color(color(&t.accent)).child(if recording {
                tr("按下新的组合键…", "Press your shortcut…")
            } else {
                tr("未设置快捷键", "No shortcut assigned")
            });
        } else {
            for (i, key) in keys.split(" + ").enumerate() {
                if i > 0 {
                    display = display.child(div().text_color(color(&t.text_muted)).child("+"));
                }
                display = display.child(
                    div()
                        .min_w(px(44.))
                        .h(px(44.))
                        .px(px(12.))
                        .rounded(px(8.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(color(&t.secondary))
                        .border_1()
                        .border_b_2()
                        .border_color(color(&t.border_secondary))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(18.))
                        .child(key.to_string()),
                );
            }
        }
        let toggle_recording =
            |this: &mut Self, _: &gpui::ClickEvent, window: &mut Window, cx: &mut Context<Self>| {
                this.recording = !this.recording;
                this.error = None;
                this.focus.focus(window);
                cx.notify();
            };
        let panel = div()
            .flex()
            .flex_wrap()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .p(px(if compact { 8. } else { 12. }))
            .rounded(px(self.tokens.settings.card_radius))
            .border_1()
            .border_color(if recording { p.focus_border } else { p.card_border })
            .bg(p.card)
            .child(display.id("setup-keycaps").when(!recording, |keys| {
                keys.cursor_pointer()
                    .hover(|s| s.text_color(p.focus_border))
                    .on_click(cx.listener(toggle_recording))
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(10.))
                    .child(
                        button(
                            "record",
                            if recording {
                                tr("取消录制", "Cancel")
                            } else {
                                tr("录制快捷键", "Record shortcut")
                            },
                            t,
                        )
                        .on_click(cx.listener(toggle_recording)),
                    )
                    .child(button("default", tr("恢复默认", "Use default"), t).on_click(cx.listener(
                        |this, _, _, cx| this.choose_shortcut(global_hotkey::DEFAULT_CLIP_TOGGLE, cx),
                    )))
                    .when(
                        self.draft.shortcut != self.original.shortcut
                            && self.original.shortcut != global_hotkey::DEFAULT_CLIP_TOGGLE,
                        |d| {
                            d.child(button("restore", tr("撤销更改", "Undo"), t).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.draft.shortcut.clone_from(&this.original.shortcut);
                                    this.go(Step::Shortcut, cx);
                                },
                            )))
                        },
                    ),
            );
        let failed = !cliphost_core::is_headless()
            && self.draft.shortcut == self.original.shortcut
            && binding(&self.host.hotkey_binding_statuses()).is_some_and(|s| s["state"] == "Failed");
        let hint = if recording {
            tr(
                "搭配 Ctrl、Alt 或 Win 键。按 Esc 取消录制。",
                "Include Ctrl, Alt or Win. Press Esc to cancel.",
            )
        } else if failed {
            tr(
                "当前快捷键未能注册，请换一个组合键。",
                "The current shortcut is unavailable. Choose another one.",
            )
        } else if self.quicker {
            if self.draft.shortcut == global_hotkey::DEFAULT_CLIP_TOGGLE {
                tr("反引号在 Esc 下方。也可用 Quicker 打开。", "The backtick is below Esc. Or use Quicker.")
            } else {
                tr("也可通过 Quicker 动作打开剪贴板。", "You can also open the clipboard from Quicker.")
            }
        } else if !self.draft.show_tray_icon {
            if self.draft.shortcut == global_hotkey::DEFAULT_CLIP_TOGGLE {
                tr("反引号键通常在 Esc 下方。", "The backtick key is usually below Esc.")
            } else {
                tr(
                    "点「录制快捷键」可更换组合键。",
                    "Click Record shortcut to choose a different key combination.",
                )
            }
        } else if self.draft.shortcut == global_hotkey::DEFAULT_CLIP_TOGGLE {
            tr(
                "反引号键通常在 Esc 下方。也可以单击托盘图标打开历史。",
                "The backtick key is usually below Esc. You can also click the tray icon.",
            )
        } else {
            tr(
                "也可以单击任务栏托盘里的 EaClip 图标打开历史。",
                "You can also open history from the EaClip tray icon.",
            )
        };
        div()
            .flex()
            .flex_col()
            .gap(px(if compact { 6. } else { 14. }))
            .child(if compact {
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("按快捷键打开或隐藏剪贴板", "Show or hide with a shortcut"))
            } else {
                heading(
                    tr("打开与隐藏剪贴板", "Show and hide the clipboard"),
                    tr(
                        "在要粘贴的位置按下快捷键，再按一次即可隐藏。",
                        "Press the shortcut where you want to paste. Press it again to hide the window.",
                    ),
                    t,
                    compact,
                )
            })
            .child(panel)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_color(color(if failed { &t.warning } else { &t.text_muted }))
                            .child(self.icon("keyboard", 18., color(&t.text_muted)))
                            .child(div().flex_1().min_w_0().child(hint)),
                    )
                    .when(self.quicker, |row| {
                        row.child(
                            div()
                                .id("setup-tray")
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .h(px(30.))
                                .cursor_pointer()
                                .hover(|s| s.text_color(color(&t.accent)))
                                .child(tr("显示托盘图标", "Show tray icon"))
                                .child(widgets::switch(
                                    self.draft.show_tray_icon,
                                    &self.tokens.settings,
                                    t,
                                    p,
                                ))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.draft.show_tray_icon = !this.draft.show_tray_icon;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .child(self.hide_options(t, compact, cx))
    }

    fn paste(&self, t: &ThemeTokens, compact: bool, cx: &Context<Self>) -> Div {
        let modes = [
            (1, "single", tr("单击粘贴", "Click to paste"), tr("直接粘贴到光标处", "Paste at the cursor")),
            (2, "copy", tr("单击复制", "Click to copy"), tr("双击才粘贴", "Double-click to paste")),
            (3, "double", tr("双击粘贴", "Double-click"), tr("单击只选中", "One click selects")),
        ];
        let options = div().flex().gap(px(10.)).children(modes.into_iter().map(|(mode, id, title, desc)| {
            self.mode_card(id, self.draft.mode == mode, title, desc, None, t)
                .when(compact, |d| d.p(px(8.)).gap(px(3.)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.saving {
                        return;
                    }
                    this.draft.mode = mode;
                    this.trial = None;
                    cx.notify();
                }))
        }));
        div()
            .flex()
            .flex_col()
            .gap(px(if compact { 8. } else { 16. }))
            .child(heading(
                tr("怎样粘贴更顺手？", "How do you prefer to paste?"),
                tr(
                    "选一种方式，点击示例记录试试。练习不会改动系统剪贴板。",
                    "Try a sample. Practice leaves your clipboard untouched.",
                ),
                t,
                compact,
            ))
            .child(options)
            .child(self.practice(t, compact, cx))
            .when(self.draft.capture, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(13.))
                        .text_color(color(&t.text_muted))
                        .child(self.icon("capture", 17., color(&t.accent)))
                        .child(div().flex_1().min_w_0().child(tr(
                            "试用区域截图时，框选后按 Ctrl + C 复制，再到聊天框或文档里粘贴。",
                            "Select a region, press Ctrl + C to copy, then Ctrl + V to paste.",
                        ))),
                )
            })
    }

    fn practice(&self, t: &ThemeTokens, compact: bool, cx: &Context<Self>) -> Div {
        let p = SettingsPalette::new(t);
        let accent = color(&t.accent);
        let gap = px(if compact { 4. } else { 6. });
        let label = |sample| match sample {
            Sample::Meeting => tr("明天下午三点开会", "Meeting tomorrow at 3 PM"),
            Sample::Room => tr("地点在一号会议室", "Meeting room 1"),
            Sample::Screenshot => tr("截图 · 本周进度", "Screenshot · Progress"),
        };
        let title = |icon: &str, text: &'static str| {
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(self.icon(icon, 16., accent))
                .child(text)
        };
        let examples = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(gap)
            .child(title("clipboard", tr("示例记录", "Example history")))
            .children(Sample::entries(self.draft.capture).into_iter().enumerate().map(|(index, sample)| {
                let selected = self.trial.map(Trial::sample) == Some(sample);
                div()
                    .id(("trial", index))
                    .min_h(px(if compact { 34. } else { 38. }))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(7.))
                    .px(px(9.))
                    .py(px(if compact { 4. } else { 6. }))
                    .text_size(px(13.))
                    .cursor_pointer()
                    .bg(if selected { p.selected } else { p.page })
                    .hover(|s| s.bg(color(&t.tab_active)))
                    .child(if sample == Sample::Screenshot {
                        sample_image(accent, 1.).into_any_element()
                    } else {
                        self.icon("text", 18., color(&t.text_secondary)).into_any_element()
                    })
                    .child(div().flex_1().min_w_0().child(label(sample)))
                    .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                        if let Some(trial) = Trial::click(sample, this.draft.mode, event.click_count()) {
                            this.trial = Some(trial);
                            cx.notify();
                        }
                    }))
            }));
        let output = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .justify_center()
            .items_center()
            .gap(px(6.))
            .rounded(px(7.))
            .p(px(8.))
            .bg(p.page)
            .text_color(color(&t.text_muted))
            .text_size(px(13.));
        let output = match self.trial {
            Some(Trial::Pasted(Sample::Screenshot)) => {
                output.child(sample_image(accent, if compact { 2.5 } else { 3. }))
            }
            Some(Trial::Pasted(sample)) => output.text_color(color(&t.text)).child(label(sample)),
            Some(Trial::Copied(_)) => output.child(tr(
                "已复制，按 Ctrl + V 或双击粘贴。",
                "Copied. Press Ctrl + V or double-click to paste.",
            )),
            Some(Trial::Selected(_)) => {
                output.child(tr("已选中，双击这条记录粘贴。", "Selected. Double-click the item to paste."))
            }
            None => output.child(tr("点左侧记录试试", "Try an item on the left")),
        };
        let result = if matches!(self.trial, Some(Trial::Pasted(_))) {
            title("check", tr("已粘贴", "Pasted"))
        } else {
            title("paste", tr("粘贴结果", "Paste preview"))
        };
        div()
            .flex()
            .gap(px(14.))
            .p(px(if compact { 8. } else { 14. }))
            .rounded(px(self.tokens.settings.card_radius))
            .bg(p.card)
            .border_1()
            .border_color(p.card_border)
            .child(examples)
            .child(div().w(px(1.)).bg(p.row_border))
            .child(div().flex_1().min_w_0().flex().flex_col().gap(gap).child(result).child(output))
    }

    fn footer(&self, t: &ThemeTokens, compact: bool, cx: &Context<Self>) -> Div {
        let p = SettingsPalette::new(t);
        let blocked = self.recording || self.saving;
        let primary = if self.saving {
            tr("保存中…", "Saving…")
        } else if self.step != Step::Paste {
            tr("下一步", "Next")
        } else if self.first_run {
            tr("保存并打开剪贴板", "Save and open clipboard")
        } else {
            tr("保存设置", "Save settings")
        };
        let accent = color(&t.accent);
        div()
            .flex_none()
            .h(px(if compact { 52. } else { 66. }))
            .px(px(if compact { 18. } else { 26. }))
            .flex()
            .items_center()
            .gap(px(10.))
            .bg(p.card)
            .border_t_1()
            .border_color(p.card_border)
            .child(
                div()
                    .id("skip")
                    .text_color(color(&t.text_muted))
                    .cursor_pointer()
                    .hover(|s| s.text_color(color(&t.text)))
                    .child(if self.first_run {
                        tr("跳过引导", "Skip setup")
                    } else {
                        tr("取消", "Cancel")
                    })
                    .on_click(cx.listener(|this, _, window, _| this.dismiss(window))),
            )
            .child(div().flex_1())
            .when(self.step != Step::Welcome, |d| {
                d.child(button("back", tr("上一步", "Back"), t).on_click(cx.listener(|this, _, _, cx| {
                    this.go(if this.step == Step::Paste { Step::Shortcut } else { Step::Welcome }, cx);
                })))
            })
            .child(
                button_base("next", primary)
                    .bg(accent)
                    .border_color(accent)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(&t.surface))
                    .child(self.icon(
                        if self.step == Step::Paste { "check" } else { "chevron-right" },
                        16.,
                        color(&t.surface),
                    ))
                    .when(blocked, |b| b.opacity(0.5).cursor_default())
                    .when(!blocked, |b| b.hover(|s| s.bg(accent.opacity(0.88)).border_color(accent)))
                    .on_click(cx.listener(|this, _, window, cx| this.advance(window, cx))),
            )
    }
}

impl Render for Setup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = match self.draft.theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => matches!(window.appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark),
        };
        let t = match (&self.custom_theme, self.draft.theme.as_str()) {
            (Some(theme), "custom") => theme,
            _ => self.tokens.theme(dark),
        };
        let compact = window.viewport_size().height < px(480.);
        let narrow = window.viewport_size().width < px(620.);
        let page = match self.step {
            Step::Welcome => self.welcome(t, compact, cx),
            Step::Shortcut => self.shortcut(t, compact, cx),
            Step::Paste => self.paste(t, compact, cx),
        };
        div()
            .id("onboarding")
            .track_focus(&self.focus)
            .size_full()
            .overflow_hidden()
            .font_family(self.tokens.typography.font_family.clone())
            .text_size(px(14.))
            .text_color(color(&t.text))
            .bg(SettingsPalette::new(t).page)
            .flex()
            .flex_col()
            .on_key_down(cx.listener(Self::key_down))
            .child(self.header(t, compact, narrow, cx))
            .child(
                div()
                    .id(match self.step {
                        Step::Welcome => "setup-welcome",
                        Step::Shortcut => "setup-shortcut",
                        Step::Paste => "setup-paste",
                    })
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .min_h_full()
                            .px(px(if narrow { 16. } else { 28. }))
                            .py(px(if compact { 10. } else { 16. }))
                            .flex()
                            .flex_col()
                            .justify_center()
                            .child(div().w_full().max_w(px(670.)).mx_auto().flex_none().child(page)),
                    ),
            )
            .children(self.error.as_ref().map(|error| {
                div()
                    .flex_none()
                    .px(px(30.))
                    .pb(px(8.))
                    .text_color(color(&t.error))
                    .text_size(px(13.))
                    .child(error.clone())
            }))
            .child(self.footer(t, compact, cx))
    }
}
