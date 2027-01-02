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

    fn profile_command(
        &mut self,
        subject: String,
        command: &'static str,
        key: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.profile.review = None;
        self.profile.saving = true;
        let host = self.host.clone();
        cx.spawn(async move |this, cx| {
            let expected = subject.clone();
            let result = cx.background_executor()
                .spawn(async move {
                    if let Some(key) = key {
                        host.resolve_account_shortcut(&expected, &key, command == "retry")
                    } else {
                        host.account_settings_command(&expected, command)
                    }
                })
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
                            "enable" | "restore" | "enableKeys" | "restoreKeys" if this.profile.review != Some(command) => {
                                this.profile.review = Some(command);
                            }
                            _ => this.profile_command(subject.clone(), command, None, cx),
                        }
                        cx.notify();
                    }))
            };
            detail = summary(status, state.saving);
            if !state.saving && status["boundToOther"] != true && status["unreadable"] != true {
                if let Some(command) = state.review {
                    let (text, confirm) = match command {
                        "enableKeys" => (
                            tr("加入全局快捷键和便捷粘贴操作键。已有云端按键会替换本机对应按键，冲突项保留本机值。Win+V 系统接管和鼠标手势不变。",
                               "Include global and Quick Paste keys. Cloud bindings replace local ones except on conflicts. Windows integration and mouse gestures stay local."),
                            tr("确认同步快捷键", "Sync shortcuts")),
                        "restoreKeys" => (
                            tr("用上次接收云端快捷键前的本机副本替换当前按键。同步保持暂停，重新开启后这些修改会参与同步。",
                               "Restore the local keys from before the last cloud update. Sync stays paused. Resuming will merge these changes."),
                            tr("确认恢复快捷键", "Restore shortcuts")),
                        "restore" => (
                            tr("用上次接收云端设置前的本机偏好覆盖当前偏好。同步会保持暂停，重新开启时会合并这些修改。",
                               "Replace current preferences with the local copy from before the last cloud update. Sync stays paused. Resuming will merge these changes."),
                            tr("确认恢复本机设置", "Restore local settings")),
                        _ if status["initialized"] == true => (
                            tr("合并暂停期间的修改。两边都改过同一项时使用云端值。", "Merge changes made while paused. Cloud values win for preferences edited on both computers."),
                            tr("确认恢复同步", "Resume sync")),
                        _ if cfg!(windows) && (status["bound"] != true || status["keysEnabled"] == true) => (
                            tr("首次开启会恢复云端的外观、列表、粘贴偏好、全局快捷键和便捷粘贴操作键。云端为空时上传本机值，之后双向同步。快捷键冲突会保留本机按键并逐项提示。Win+V 系统接管、路径、脚本和隐私设置留在本机。",
                               "Restore appearance, list, paste and keyboard preferences from the cloud, or upload yours if empty. Changes then sync both ways. Conflicting keys stay local for review. Windows integration, paths, scripts and privacy settings stay local."),
                            tr("确认开启设置同步", "Enable settings sync")),
                        _ => (
                            tr("首次开启会用云端的外观、列表和粘贴偏好替换本机对应设置。云端为空时上传本机偏好，之后自动双向同步。",
                               "Restore appearance, list and paste preferences from the cloud, or upload yours if empty. Changes then sync both ways."),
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
                    if cfg!(windows) && status["keysEnabled"] != true {
                        actions = actions
                            .child(button("enableKeys", tr("加入快捷键", "Include shortcuts")));
                    }
                    if status["running"] != true {
                        actions = actions.child(button("sync", tr("立即同步", "Sync now")));
                    }
                    actions = actions.child(button("disable", tr("暂停同步", "Pause")));
                } else {
                    if cfg!(windows) && status["canRestoreKeys"] == true {
                        actions = actions
                            .child(button("restoreKeys", tr("恢复快捷键", "Restore shortcuts")));
                    }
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
        let conflicts = status["keyConflicts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|_| cfg!(windows) && enabled && !state.saving && state.review.is_none())
            .map(|issue| self.shortcut_issue(issue, t, palette, cx));
        widgets::card(
            std::iter::once(row)
                .chain(confirmation)
                .chain(conflicts)
                .map(IntoElement::into_any_element),
            s,
            palette,
        )
    }

    fn shortcut_issue(
        &self,
        issue: &Value,
        t: &ThemeTokens,
        palette: SettingsPalette,
        cx: &Context<Self>,
    ) -> Div {
        let key = issue["key"].as_str().unwrap_or_default();
        let label = issue["label"].as_str().unwrap_or(key);
        let local = issue["local"].as_str().unwrap_or_default();
        let cloud = issue["cloud"].as_str().unwrap_or_default();
        let page = if issue["quick"] == true {
            "quickPaste"
        } else {
            "trigger"
        };
        let mut actions = div().flex().flex_wrap().gap(px(6.)).ml_auto();
        for (command, title) in [
            ("retry", tr("重试云端按键", "Retry cloud key")),
            ("keep", tr("保留本机", "Keep local")),
            ("edit", tr("改键", "Edit")),
        ] {
            let key = key.to_owned();
            let subject = match &self.account_state {
                AccountState::SignedIn(id) => id.subject.clone(),
                _ => return div(),
            };
            actions = actions.child(self.button(format!("key-conflict-{key}-{command}"), title, t, palette)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.leave_locked || !this.active || this.profile.saving
                        || !matches!(&this.account_state, AccountState::SignedIn(id) if id.subject == subject)
                    { return }
                    if command == "edit" {
                        cx.emit(HomeEvent::Open(page));
                    } else {
                        this.profile_command(subject.clone(),command,Some(key.clone()),cx);
                        cx.notify();
                    }
                })));
        }
        let title = cliphost_core::trf!(
            "{label} · 云端 {cloud} · 本机 {local}",
            "{label} · Cloud {cloud} · Local {local}"
        );
        widgets::row(true, false, &self.tokens.settings).child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(8.))
                .child(
                    widgets::label_column(false)
                        .child(widgets::label(false, t).child(title))
                        .child(
                            widgets::description(palette)
                                .text_color(color(&t.error))
                                .child(issue["reason"].as_str().unwrap_or_default().to_owned()),
                        ),
                )
                .child(actions),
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
        } else if cfg!(windows) {
            tr(
                "换机时恢复外观、列表、粘贴偏好和快捷键",
                "Restore appearance, list, paste and keyboard preferences",
            )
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
    if let Some(count) = status["keyConflicts"]
        .as_array()
        .map(Vec::len)
        .filter(|n| *n > 0)
    {
        return cliphost_core::trf!(
            "{count} 个快捷键冲突，其他设置继续同步",
            "{count} shortcut conflicts. Other settings still sync."
        );
    }
    if let Some(time) = status["lastSync"].as_str().filter(|s| !s.is_empty()) {
        return cliphost_core::trf!("上次同步 {time}", "Last synced {time}");
    }
    tr("自动同步已开启", "Auto-sync on").into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_conflicts_take_precedence_over_last_sync_but_not_pause() {
        let mut status =
            json!({"bound":true,"enabled":true,"lastSync":"11:45","keyConflicts":[{},{}]});
        let message = summary(&status, false);
        assert!(message.contains('2') && !message.contains("11:45"));
        status["enabled"] = json!(false);
        assert_eq!(summary(&status, false), tr("已暂停", "Paused"));
    }
}
