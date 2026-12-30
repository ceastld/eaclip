use super::*;
use crate::crisp_svg::{svg, CrispSvg};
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
    button_base(id, label)
        .border_color(color(&t.border))
        .bg(color(&t.surface))
        .hover(|s| s.bg(color(&t.secondary)).border_color(color(&t.border_secondary)))
}

fn choice(id: &'static str, active: bool, t: &ThemeTokens) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_1()
        .min_w_0()
        .rounded(px(10.))
        .border_1()
        .bg(color(if active { &t.selected } else { &t.surface }))
        .border_color(color(if active { &t.accent } else { &t.border }))
        .cursor_pointer()
        .hover(|s| s.border_color(color(&t.accent)))
}

fn toggle_switch(on: bool, t: &ThemeTokens) -> Div {
    div()
        .w(px(38.))
        .h(px(22.))
        .flex_none()
        .rounded_full()
        .p(px(3.))
        .flex()
        .bg(color(if on { &t.accent } else { &t.text_muted }))
        .when(on, |d| d.justify_end())
        .child(div().size(px(16.)).rounded_full().bg(gpui::white()))
}

fn heading(title: &'static str, detail: &'static str, t: &ThemeTokens) -> Div {
    rsx! {
        <div flex flex_col gap={px(6.)} flex_none>
            <div text_size={px(24.)} font_weight={FontWeight::SEMIBOLD}>{title}</div>
            <div text_size={px(14.)} text_color={color(&t.text_secondary)}>{detail}</div>
        </div>
    }
}

impl Setup {
    fn icon(&self, name: &str, side: f32, tint: Hsla) -> CrispSvg {
        svg().path(self.tokens.icons[name].clone()).flex_none().size(px(side)).text_color(tint)
    }

    fn header(&self, t: &ThemeTokens, compact: bool, cx: &Context<Self>) -> Div {
        let accent = color(&t.accent);
        let steps = [
            (Step::Welcome, tr("偏好", "Setup")),
            (Step::Shortcut, tr("打开与隐藏", "Open & hide")),
            (Step::Paste, tr("粘贴", "Paste")),
        ];
        let drag = div()
            .flex()
            .items_center()
            .gap(px(9.))
            .flex_1()
            .h_full()
            .on_mouse_down(MouseButton::Left, |_, window, _| {
                let _ = crate::platform::begin_owned_move(window);
            })
            .child(
                div()
                    .size(px(28.))
                    .rounded(px(8.))
                    .bg(accent)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.icon("clipboard", 18., color(&t.surface))),
            )
            .child(div().font_weight(FontWeight::BOLD).text_size(px(16.)).child("EaClip"))
            .child(div().flex_1())
            .children(steps.into_iter().enumerate().map(|(index, (step, label))| {
                let current = step == self.step;
                let done = index < self.step as usize;
                let number = div()
                    .size(px(22.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .bg(color(if current {
                        &t.accent
                    } else if done {
                        &t.selected
                    } else {
                        &t.tertiary
                    }))
                    .text_color(color(if current { &t.surface } else { &t.text_muted }))
                    .when(done, |d| d.child(self.icon("check", 14., accent)))
                    .when(!done, |d| d.child((index + 1).to_string()));
                div()
                    .flex()
                    .gap(px(7.))
                    .items_center()
                    .when(index > 0, |d| {
                        d.child(div().w(px(22.)).mr(px(3.)).h(px(1.)).bg(color(&t.border_secondary)))
                    })
                    .text_color(color(if current { &t.text } else { &t.text_muted }))
                    .when(current, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child(number)
                    .child(label)
            }))
            .child(div().flex_1());
        div()
            .flex_none()
            .flex()
            .items_center()
            .h(px(if compact { 48. } else { 58. }))
            .pl(px(22.))
            .pr(px(12.))
            .bg(color(&t.surface))
            .border_b_1()
            .border_color(color(&t.border))
            .child(drag)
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
        let themes = [
            ("auto", tr("跟随系统", "System")),
            ("light", tr("浅色", "Light")),
            ("dark", tr("深色", "Dark")),
            ("custom", tr("自定义", "Custom")),
        ];
        let cards = div().flex().gap(px(12.)).children(
            themes.into_iter().filter(|(mode, _)| *mode != "custom" || self.original.theme == "custom").map(
                |(mode, label)| {
                    let active = self.draft.theme == mode;
                    choice(mode, active, t)
                        .flex_col()
                        .gap(px(10.))
                        .p(px(10.))
                        .child(
                            widgets::theme_thumbnail(mode, t)
                                .h(px(if compact { 32. } else { 54. }))
                                .p(px(10.))
                                .justify_center()
                                .child(div().w(px(48.)).h(px(4.)).rounded_full().bg(color("#a0aaba"))),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .px(px(3.))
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
        let toggle = |id: &'static str, title: &'static str, hint: &'static str, on: bool| div()
            .id(id)
            .flex_1()
            .min_w_0()
            .flex()
            .gap(px(12.))
            .items_center()
            .p(px(if compact { 8. } else { 14. }))
            .cursor_pointer()
            .hover(|s| s.bg(color(&t.secondary)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().text_color(color(&t.text_muted)).text_size(px(12.)).child(hint)),
            )
            .child(toggle_switch(on, t));
        let options = div().flex().items_center().rounded(px(10.)).overflow_hidden()
            .bg(color(&t.surface)).border_1().border_color(color(&t.border));
        #[cfg(all(windows, feature = "fusion"))]
        let options = options
            .child(toggle("setup-capture", tr("截图与录屏", "Screen capture"),
                tr("包含贴图和图库", "Includes pins and gallery"), self.draft.capture)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.draft.capture = !this.draft.capture;
                    cx.notify();
                })))
            .child(div().w(px(1.)).h(px(32.)).bg(color(&t.border)));
        let startup = toggle("setup-launch", tr("开机自启", "Start at login"),
            tr("登录后在后台运行", "Run in the background"),
            self.draft.launch)
            .on_click(cx.listener(|this, _, _, cx| {
                this.draft.launch = !this.draft.launch;
                cx.notify();
            }));
        div()
            .flex()
            .flex_col()
            .gap(px(if compact { 10. } else { 20. }))
            .child(heading(
                tr("欢迎使用 EaClip", "Welcome to EaClip"),
                tr(
                    "复制过的文字、图片和文件会留在本机历史中。",
                    "Find copied text, images and files in your local history.",
                ),
                t,
            ))
            .child(cards)
            .child(options.child(startup))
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

    fn mode_card(
        &self, id: &'static str, active: bool, title: &'static str, detail: &'static str, t: &ThemeTokens,
    ) -> Stateful<Div> {
        choice(id, active, t)
            .flex_col()
            .gap(px(5.))
            .p(px(12.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title)
                    .child(self.indicator(active, t)),
            )
            .child(div().text_size(px(12.)).text_color(color(&t.text_muted)).child(detail))
    }

    fn hide_options(&self, t: &ThemeTokens, compact: bool, cx: &Context<Self>) -> Div {
        let modes = [
            (DismissBehavior::Hide, "hide", tr("常规", "Normal"),
                tr("完全隐藏，按快捷键打开", "Hide the window completely.")),
            (DismissBehavior::EdgeHide, "edge", tr("贴边", "Edge"),
                tr("贴边收起，移到边缘展开", "Hover at the edge to reopen.")),
            (DismissBehavior::Fold, "fold", tr("折叠", "Fold"),
                tr("只留标题栏，移入展开", "Hover over the title bar to expand.")),
        ];
        div().flex().flex_col().flex_none().gap(px(if compact { 6. } else { 10. }))
            .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD)
                .child(tr("窗口失去焦点时", "When the window loses focus")))
            .child(div().flex().gap(px(10.)).children(modes.into_iter().map(|(mode, id, title, detail)| {
                self.mode_card(id, self.draft.dismiss == mode, title, detail, t)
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
        let recording = self.recording;
        let keys = hotkey_display(&self.draft.shortcut);
        let mut display = div().flex().flex_wrap().items_center().gap(px(8.)).min_h(px(44.));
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
        let panel = div()
            .flex()
            .flex_wrap()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .p(px(if compact { 8. } else { 12. }))
            .rounded(px(12.))
            .border_1()
            .border_color(color(if recording { &t.accent } else { &t.border }))
            .bg(color(&t.surface))
            .child(display)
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
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.recording = !this.recording;
                            this.error = None;
                            this.focus.focus(window);
                            cx.notify();
                        })),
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
                tr("点「录制快捷键」可更换组合键。", "Click Record shortcut to choose a different key combination.")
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
                div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD)
                    .child(tr("按快捷键打开或隐藏剪贴板", "Show or hide with a shortcut"))
            } else {
                heading(
                    tr("打开与隐藏剪贴板", "Show and hide the clipboard"),
                    tr(
                        "在要粘贴的位置按下快捷键，再按一次即可隐藏。",
                        "Press the shortcut where you want to paste. Press it again to hide the window.",
                    ),
                    t,
                )
            })
            .child(panel)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .child(div().flex_1().min_w_0().flex().items_center().gap(px(8.))
                        .text_color(color(if failed { &t.warning } else { &t.text_muted }))
                        .child(self.icon("keyboard", 18., color(&t.text_muted)))
                        .child(div().flex_1().min_w_0().child(hint)))
                    .when(self.quicker, |row| row.child(
                        div().id("setup-tray").flex_none().flex().items_center().gap(px(8.))
                            .h(px(30.)).cursor_pointer().hover(|s| s.text_color(color(&t.accent)))
                            .child(tr("显示托盘图标", "Show tray icon"))
                            .child(toggle_switch(self.draft.show_tray_icon, t))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.draft.show_tray_icon = !this.draft.show_tray_icon;
                                cx.notify();
                            }))
                    )),
            )
            .child(self.hide_options(t, compact, cx))
    }

    fn paste(&self, t: &ThemeTokens, cx: &Context<Self>) -> Div {
        let modes = [
            (1, "single", tr("单击粘贴", "Click to paste"), tr("点一下就粘贴", "Paste right away")),
            (2, "copy", tr("单击复制", "Click to copy"), tr("双击才粘贴", "Double-click to paste")),
            (3, "double", tr("双击粘贴", "Double-click"), tr("单击只选中", "One click selects")),
        ];
        let options = div().flex().gap(px(10.)).children(modes.into_iter().map(|(mode, id, title, desc)| {
            self.mode_card(id, self.draft.mode == mode, title, desc, t)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.saving {
                        return;
                    }
                    this.draft.mode = mode;
                    this.trial = None;
                    cx.notify();
                }))
        }));
        let sample = tr("明天下午三点开会", "Meeting tomorrow at 3 PM");
        let result = match self.trial {
            Some("paste") => format!("{}  {}", tr("已粘贴", "Pasted"), sample),
            Some("copy") => tr("已复制，双击可粘贴", "Copied. Double-click to paste.").into(),
            Some(_) => tr("已选中，双击可粘贴", "Selected. Double-click to paste.").into(),
            None => tr("试着点击这条记录", "Try clicking the entry").into(),
        };
        let trial = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(14.))
            .rounded(px(10.))
            .border_1()
            .border_color(color(&t.border))
            .bg(color(&t.surface))
            .child(
                div()
                    .id("trial")
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .p(px(12.))
                    .rounded(px(7.))
                    .bg(color(&t.selected))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(&t.tab_active)))
                    .child(self.icon("text", 18., color(&t.accent)))
                    .child(sample)
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(color(&t.text_muted))
                            .child(tr("示例记录", "Example")),
                    )
                    .on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                        if let Some(action) = history_click_action(this.draft.mode, event.click_count()) {
                            this.trial = Some(action);
                        } else if event.click_count() == 1 {
                            this.trial = Some("select");
                        }
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pl(px(10.))
                    .text_color(color(&t.text_secondary))
                    .child(self.icon(
                        if self.trial.is_some() { "check" } else { "paste" },
                        16.,
                        color(&t.accent),
                    ))
                    .child(result),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(heading(
                tr("怎样粘贴更顺手？", "How do you prefer to paste?"),
                tr(
                    "选一种方式，点下方的示例试试。练习不会改动系统剪贴板。",
                    "Pick a mode and try the sample. Practice leaves your clipboard untouched.",
                ),
                t,
            ))
            .child(options)
            .child(trial)
    }

    fn footer(&self, t: &ThemeTokens, compact: bool, cx: &Context<Self>) -> Div {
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
            .h(px(if compact { 52. } else { 70. }))
            .px(px(30.))
            .flex()
            .items_center()
            .gap(px(10.))
            .bg(color(&t.surface))
            .border_t_1()
            .border_color(color(&t.border))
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
        let compact = window.viewport_size().height < px(460.);
        let page = match self.step {
            Step::Welcome => self.welcome(t, compact, cx),
            Step::Shortcut => self.shortcut(t, compact, cx),
            Step::Paste => self.paste(t, cx),
        };
        div()
            .id("onboarding")
            .track_focus(&self.focus)
            .size_full()
            .overflow_hidden()
            .font_family(self.tokens.typography.font_family.clone())
            .text_size(px(14.))
            .text_color(color(&t.text))
            .bg(color(&t.background))
            .flex()
            .flex_col()
            .on_key_down(cx.listener(Self::key_down))
            .child(self.header(t, compact, cx))
            .child(
                div().id(match self.step {
                    Step::Welcome => "setup-welcome",
                    Step::Shortcut => "setup-shortcut",
                    Step::Paste => "setup-paste",
                }).flex_1().min_h_0().overflow_y_scroll().child(
                    div()
                        .min_h_full()
                        .px(px(30.))
                        .py(px(match self.step {
                            Step::Welcome | Step::Shortcut if compact => 10.,
                            Step::Welcome => 14.,
                            Step::Shortcut => 16.,
                            _ => 30.,
                        }))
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
