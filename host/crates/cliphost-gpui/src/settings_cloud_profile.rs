use super::*;

#[derive(Default)]
pub(super) struct State {
    status: Value,
    pub(super) review: Option<&'static str>,
    saving: bool,
    error: Option<String>,
}

impl HomeSettingsPage {
    pub(super) fn refresh_profile(&mut self, cx: &mut Context<Self>) {
        let status = self.host.account_settings_status();
        if self.profile.status != status {
            self.profile.status = status;
            self.profile.error = None;
            cx.notify();
        }
    }

    fn profile_command(&mut self, subject: String, command: &'static str, cx: &mut Context<Self>) {
        self.profile.review = None;
        self.profile.saving = true;
        let host = self.host.clone();
        cx.spawn(async move |this, cx| {
            let expected = subject.clone();
            let result = cx.background_executor()
                .spawn(async move { host.account_settings_command(&expected, command) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if matches!(&this.account_state, AccountState::SignedIn(id) if id.subject == subject) {
                    this.profile.saving = false;
                    this.refresh_profile(cx);
                    this.profile.error = result.err();
                    cx.notify();
                }
            });
        }).detach();
    }

    pub(super) fn profile_card(
        &self,
        t: &ThemeTokens,
        palette: SettingsPalette,
        cx: &Context<Self>,
    ) -> Div {
        let s = &self.tokens.settings;
        let state = &self.profile;
        let status = &state.status;
        let enabled = status["enabled"] == true;
        let mut actions = div().ml_auto().flex().flex_wrap().justify_end().gap(px(6.));
        let mut confirmation = None;
        let mut detail = tr(
            "登录后可在新电脑上恢复外观、列表和粘贴偏好",
            "Sign in to restore appearance, list and paste preferences on a new computer.",
        )
        .to_owned();
        if let AccountState::SignedIn(id) = &self.account_state {
            let button = |command: &'static str, label: &'static str| {
                let subject = id.subject.clone();
                self.button(format!("cloud-settings-{command}"), label, t, palette)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.leave_locked || !this.active || this.profile.saving
                            || !matches!(&this.account_state, AccountState::SignedIn(id) if id.subject == subject)
                        { return }
                        match command {
                            "cancel" => this.profile.review = None,
                            "enable" | "restore" if this.profile.review != Some(command) => {
                                this.profile.review = Some(command);
                            }
                            _ => this.profile_command(subject.clone(), command, cx),
                        }
                        cx.notify();
                    }))
            };
            detail = summary(status, state.saving);
            if !state.saving && status["boundToOther"] != true && status["unreadable"] != true {
                if let Some(command) = state.review {
                    let (text, confirm) = match command {
                        "restore" => (
                            tr("用上次接收云端设置前的本机偏好覆盖当前偏好。同步会保持暂停，重新开启时会合并这些修改。",
                               "Replace current preferences with the local copy from before the last cloud update. Sync stays paused. Resuming will merge these changes."),
                            tr("确认恢复本机设置", "Restore local settings")),
                        _ if status["initialized"] == true => (
                            tr("合并暂停期间的修改。两边都改过同一项时使用云端值。", "Merge changes made while paused. Cloud values win for preferences edited on both computers."),
                            tr("确认恢复同步", "Resume sync")),
                        _ => (
                            tr("首次开启会用云端的外观、列表和粘贴偏好替换本机对应设置。云端为空时上传本机偏好，之后自动双向同步。快捷键、路径、脚本和隐私设置留在本机。",
                               "First sync replaces local appearance, list and paste preferences with cloud values, or uploads yours if the cloud is empty. Changes then sync both ways. Shortcuts, paths, scripts and privacy settings stay local."),
                            tr("确认开启设置同步", "Enable settings sync")),
                    };
                    confirmation = Some(
                        widgets::row(true, false, s)
                            .child(widgets::description(palette).child(text))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .justify_end()
                                    .gap(px(6.))
                                    .child(button("cancel", tr("取消", "Cancel")))
                                    .child(
                                        button(command, confirm)
                                            .bg(color(&t.accent))
                                            .text_color(color(&t.surface)),
                                    ),
                            ),
                    );
                } else if enabled {
                    if status["running"] != true {
                        actions = actions.child(button("sync", tr("立即同步", "Sync now")));
                    }
                    actions = actions.child(button("disable", tr("暂停同步", "Pause")));
                } else {
                    if status["canRestore"] == true {
                        actions = actions.child(button(
                            "restore",
                            tr("恢复本机设置", "Restore local settings"),
                        ));
                    }
                    actions = actions.child(button(
                        "enable",
                        if status["bound"] == true {
                            tr("恢复同步", "Resume sync")
                        } else {
                            tr("开启同步", "Enable sync")
                        },
                    ));
                }
            }
        }
        let info = div()
            .flex_1()
            .min_w(px(226.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                svg()
                    .path(self.icon("settings"))
                    .size(px(20.))
                    .flex_none()
                    .text_color(color(&t.accent)),
            )
            .child(
                widgets::label_column(false)
                    .child(
                        widgets::label(false, t)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr("设置同步", "Settings sync")),
                    )
                    .child(widgets::description(palette).child(detail)),
            );
        let error = state.error.as_deref().or_else(|| status["error"].as_str());
        let row = widgets::row(true, false, s)
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_x(px(12.))
                    .gap_y(px(8.))
                    .child(info)
                    .child(actions),
            )
            .children(
                error
                    .filter(|text| !text.is_empty())
                    .into_iter()
                    .map(|text| {
                        widgets::description(palette)
                            .text_color(color(&t.error))
                            .child(text.to_owned())
                    }),
            );
        widgets::card(
            std::iter::once(row)
                .chain(confirmation)
                .map(IntoElement::into_any_element),
            s,
            palette,
        )
    }
}

fn summary(status: &Value, saving: bool) -> String {
    if status["boundToOther"] == true {
        return tr(
            "本机设置已绑定其他账号，请切回原账号。",
            "Switch to the account linked to these settings.",
        )
        .into();
    }
    if saving {
        return tr("正在保存…", "Saving…").into();
    }
    if status["enabled"] != true {
        return if status["bound"] == true {
            tr("已暂停", "Paused")
        } else {
            tr(
                "换机时恢复外观、列表和粘贴偏好",
                "Restore appearance, list and paste preferences on another computer",
            )
        }
        .into();
    }
    if status["running"] == true {
        return tr("正在同步…", "Syncing…").into();
    }
    if let Some(time) = status["lastSync"].as_str().filter(|s| !s.is_empty()) {
        return cliphost_core::trf!("上次同步 {time}", "Last synced {time}");
    }
    tr("自动同步已开启", "Auto-sync on").into()
}
