//! The built-in entries and recipe editor share the same scrollable action list.
use super::*;
use global_hotkey::Command;

#[derive(Default)]
pub(in super::super) struct ActionRows {
    open: Option<String>,
    saving: HashSet<String>,
    extra: Option<&'static str>,
}

impl ActionRows {
    pub(super) fn close(&mut self) {
        self.open = None;
        self.extra = None;
    }
}

fn extra_target(command: Command) -> Option<&'static str> {
    match command {
        Command::Capture {
            action: action @ ("capture" | "fullscreen" | "all-screens" | "pin" | "pins" | "history"),
            ..
        } => Some(action),
        _ => None,
    }
}

fn run(host: &HostState, command: Command) -> Result<(), String> {
    if cliphost_core::is_headless() {
        return Ok(());
    }
    match command {
        Command::Capture { action, .. } => return host.launch_fusion_from_workspace(action),
        Command::Clipboard => host.show_web_route("/clipboard"),
        Command::Favorites => host.show_web_route("/favorites"),
        Command::SuperMenu => return host.request_super_menu(),
        Command::WinV | Command::QuickPaste => {
            return Err(tr("请使用对应的快捷键。", "Use the shortcut for this action.").into())
        }
    }
    Ok(())
}

impl SettingsForm {
    pub(in super::super) fn take_extra_target(&mut self) -> Option<&'static str> {
        self.action_rows.extra.take()
    }

    fn set_tray_action(&mut self, key: String, enabled: bool, cx: &mut Context<Self>) {
        if self.leave_locked || !self.action_rows.saving.insert(key.clone()) {
            return;
        }
        self.trigger_issue = None;
        let host = self.host.clone();
        let field = key.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::tray::set_action_visible(&host, &field, enabled) })
                .await;
            let _ = this.update(cx, |form, cx| {
                form.action_rows.saving.remove(&key);
                if let Err(message) = result {
                    form.trigger_issue = Some((key, message));
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn unified_action_row(
        &self,
        field: &Value,
        t: &ThemeTokens,
        window: &Window,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let key = field["key"].as_str().unwrap_or_default();
        let palette = self.palette(t);
        let width = widgets::row_width(
            f32::from(window.viewport_size().width),
            &self.tokens.settings,
        );
        let compact = width < 495.;
        let stack = width < 338.;
        let gap = px(if compact { 6. } else { 10. });
        let active = self.capture.as_deref() == Some(key);
        let open = self.action_rows.open.as_deref() == Some(key);
        let hint = field["description"].as_str().unwrap_or_default().to_owned();
        let label = field["label"].as_str().unwrap_or_default().to_owned();
        let title = div()
            .id(SharedString::from(format!("trigger-label-{key}")))
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(9.))
            .when(!stack, |d| d.flex_1())
            .when(stack, |d| d.w_full())
            .child(
                svg()
                    .path(
                        self.tokens
                            .icons
                            .get(icon_for(key))
                            .cloned()
                            .unwrap_or_default(),
                    )
                    .size(px(16.))
                    .flex_none()
                    .text_color(color(&t.text_secondary)),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(color(&t.text))
                    .child(label),
            )
            .tooltip(settings_help(
                format!("{} · {hint}", field["label"].as_str().unwrap_or_default()),
                t.clone(),
            ));
        let mut tray = div().w(px(56.)).flex_none().flex().justify_center();
        if let Some(visible) = crate::tray::action_visible(&self.host, key) {
            let name = key.to_owned();
            tray = tray.child(
                self.chip(
                    format!("action-tray-{key}").into(),
                    tr("托盘", "Tray").into(),
                    visible,
                    false,
                    t,
                    cx,
                )
                .w_full()
                .h(px(30.))
                .justify_center()
                .tooltip(settings_help(
                    if visible {
                        tr("从托盘菜单隐藏", "Hide from tray menu")
                    } else {
                        tr("在托盘菜单显示", "Show in tray menu")
                    }
                    .into(),
                    t.clone(),
                ))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_tray_action(name.clone(), !visible, cx)
                })),
            );
        } else {
            tray = tray.child(div().text_color(palette.description).child("—"));
        }
        let name = key.to_owned();
        let more = div()
            .id(SharedString::from(format!("action-more-{key}")))
            .flex()
            .items_center()
            .justify_center()
            .size(px(30.))
            .flex_none()
            .rounded(px(6.))
            .cursor_pointer()
            .text_color(color(&t.text_secondary))
            .hover(move |s| s.bg(palette.control_hover))
            .when(open, |d| d.bg(palette.selected))
            .tooltip(settings_help(
                tr("更多操作", "More options").into(),
                t.clone(),
            ))
            .child("⋯")
            .on_click(cx.listener(move |form, _, _, cx| {
                form.action_rows.open = (!open).then(|| name.clone());
                cx.notify();
            }));
        let controls = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(gap)
            .when(stack, |d| d.w_full())
            .child(
                div()
                    .when(!stack, |d| d.w(px(if compact { 120. } else { 160. })))
                    .when(stack, |d| d.flex_1())
                    .child(self.shortcut_control(field, t, cx)),
            )
            .child(tray)
            .child(more);
        let line = div()
            .min_w_0()
            .w_full()
            .flex()
            .gap(gap)
            .when(stack, |d| d.flex_col())
            .when(!stack, |d| d.items_center())
            .child(title)
            .child(controls);
        let mut row = div()
            .id(SharedString::from(format!("trigger-row-{key}")))
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(7.))
            .px(px(8.))
            .py(px(9.))
            .rounded(px(6.))
            .when(active, |d| d.bg(palette.selected))
            .child(line);
        if open {
            let mut buttons = div().flex().flex_wrap().gap(px(6.));
            let button = |id: &str, label: &'static str| {
                self.small_button(
                    SharedString::from(format!("action-{id}-{key}")),
                    label,
                    t,
                    cx,
                )
            };
            if let Some(shortcut) = global_hotkey::shortcut(key) {
                let command = shortcut.command;
                if !matches!(command, Command::WinV | Command::QuickPaste) {
                    let name = key.to_owned();
                    buttons = buttons.child(button("run", tr("立即运行", "Run")).on_click(
                        cx.listener(move |form, _, _, cx| {
                            let (host, key) = (form.host.clone(), name.clone());
                            form.trigger_issue = None;
                            cx.spawn(async move |this, cx| {
                                let result = cx
                                    .background_executor()
                                    .spawn(async move { run(&host, command) })
                                    .await;
                                if let Err(error) = result {
                                    let _ = this.update(cx, |form, cx| {
                                        form.trigger_issue = Some((key, error));
                                        cx.notify()
                                    });
                                }
                            })
                            .detach();
                        }),
                    ));
                }
                if let Some(action) = extra_target(command) {
                    let text = if cliphost_core::is_headless() {
                        None
                    } else {
                        rustshot::embedded_resident::shortcut_label(action)
                    };
                    buttons =
                        buttons.child(button("extra", tr("组合触发", "Extra binding")).on_click(
                            cx.listener(move |form, _, _, _| {
                                form.action_rows.extra = Some(action);
                                form.host.open_capture_page("hotkeys");
                            }),
                        ));
                    if let Some(keys) = text.filter(|s| !s.is_empty()) {
                        buttons = buttons.child(widgets::description(palette).child(keys));
                    }
                }
                let default = shortcut.default_chord();
                let value = text_value(field);
                for (action, name, chord) in [
                    ("reset", tr("恢复默认", "Reset"), default),
                    ("clear", tr("清除快捷键", "Clear shortcut"), ""),
                ] {
                    if chord == value || (action == "reset" && default.is_empty()) {
                        continue;
                    }
                    let key = key.to_owned();
                    buttons = buttons.child(button(action, name).on_click(cx.listener(
                        move |form, _, window, cx| {
                            form.stop_recording(window, cx);
                            form.save(&key, json!(chord), window, cx);
                        },
                    )));
                }
            }
            row = row
                .child(widgets::description(palette).child(hint))
                .child(buttons);
        }
        row.when_some(self.shortcut_issue(field), |d, error| {
            d.child(
                widgets::description(palette)
                    .text_color(color(&t.error))
                    .child(error),
            )
        })
    }
}

#[test]
fn fusion_extra_targets_are_limited_to_commands_with_a_second_recorder() {
    let ids = global_hotkey::SHORTCUTS
        .iter()
        .filter_map(|s| extra_target(s.command))
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        [
            "capture",
            "fullscreen",
            "all-screens",
            "pin",
            "pins",
            "history"
        ]
    );
}
