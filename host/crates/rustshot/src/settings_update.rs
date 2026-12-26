//! 常规设置中的更新区。手动检查在后台执行，自动检查结果从托盘回执读取。
use super::{MainPage, SettingsTab, SettingsView};
use crate::{settings_widgets as widgets, toolbar_icons, update_check};
use gpui::{
    div, prelude::*, px, rgb, AnyElement, App, AppContext, Context, CursorStyle, Render,
    SharedString, Window,
};
use std::sync::{
    atomic::{AtomicU8, Ordering},
    Arc,
};

const CANCELLED: u8 = u8::MAX;

#[derive(Clone, Copy, Default)]
enum Phase {
    #[default]
    Idle,
    Checking,
    Finished,
    Failed,
    Installing,
    Handoff,
    Blocked(&'static str),
    Busy,
    InstallFailed,
}

#[derive(Default)]
pub(super) struct UpdateSettings {
    latest: Option<update_check::Version>,
    phase: Phase,
    progress: Arc<AtomicU8>,
}

impl UpdateSettings {
    pub(super) fn handing_off(&self) -> bool {
        matches!(self.phase, Phase::Handoff)
    }

    fn running(&self) -> bool {
        matches!(
            self.phase,
            Phase::Checking | Phase::Installing | Phase::Handoff
        )
    }

    fn available(&self) -> Option<update_check::Version> {
        self.latest
            .filter(|v| *v > update_check::Version::current())
    }

    pub(super) fn refresh(&mut self) {
        if cfg!(feature = "embedded-host") || self.running() {
            return;
        }
        if let Some(version) = update_check::cached_release() {
            if self.latest != Some(version) {
                self.phase = Phase::Idle;
            }
            self.latest = Some(version);
        }
    }
}

struct UpdateHint(String);

impl Render for UpdateHint {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = widgets::palette(cx);
        div()
            .p_2()
            .rounded_md()
            .bg(rgb(palette.background))
            .text_color(rgb(palette.foreground))
            .text_size(px(12.))
            .child(self.0.clone())
    }
}

impl SettingsView {
    pub(super) fn update_title_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let version = self.update.available()?;
        if cfg!(debug_assertions) {
            return None;
        }
        let installing = matches!(self.update.phase, Phase::Installing);
        let hint = if installing {
            tr!("查看更新进度", "View update progress").to_string()
        } else {
            trf!("更新至 {} 并重启", "Update to {} and restart", version)
        };
        let surface = widgets::surface(cx);
        let color = if crate::theme::is_light(cx) {
            0x1268c9
        } else {
            0x75bbff
        };
        Some(
            div()
                .id("settings-update-title")
                .size(px(32.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .cursor_pointer()
                .hover(move |s| s.bg(rgb(surface.nav_hover)))
                .tooltip(move |_, cx| cx.new(|_| UpdateHint(hint.clone())).into())
                .child(toolbar_icons::action(
                    toolbar_icons::Icon::CloudDownload,
                    color,
                ))
                .child(self.settings_probe("settings-update-title"))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.switch_tab(SettingsTab::General, window, cx);
                    if view.page == MainPage::Settings && view.tab == SettingsTab::General {
                        // 小窗口里更新区可能在视口下方，确保能看到进度和取消按钮。
                        view.general_scroll.scroll_to_bottom();
                        cx.notify();
                        if !installing {
                            view.install_update(version, cx);
                        }
                    }
                }))
                .into_any_element(),
        )
    }

    /// 下载期间仍可编辑，交给安装助手之前需要再检查一次。
    fn update_blocker(&self, cx: &App) -> Option<&'static str> {
        let save = self.save_settings.read(cx);
        if save.has_changes() || save.is_composing(cx) {
            Some(tr!(
                "请先应用或取消保存规则的修改。",
                "Apply or discard your save settings first."
            ))
        } else if self.translation_has_changes(cx) {
            Some(tr!(
                "请先保存或取消翻译设置的修改。",
                "Save or discard your translation changes first."
            ))
        } else if self.quick_actions.has_changes(cx)
            || self.recording_hotkey
            || self.hotkey_request.is_some()
        {
            Some(tr!(
                "请先完成快捷动作或快捷键的编辑。",
                "Finish editing quick actions or hotkeys first."
            ))
        } else if self.pins.is_renaming() || self.history.has_pending_deletion() {
            Some(tr!(
                "请先完成重命名，或等待删除撤销期结束。",
                "Finish renaming or wait for the undo period to end."
            ))
        } else if cx.windows().len() > 1
            || crate::pin_live_view::has_open_windows()
            || crate::pin_workspace_runtime::is_restoring(cx)
        {
            Some(tr!(
                "请先关闭其它工作窗口，再重试。",
                "Close other work windows and retry."
            ))
        } else {
            None
        }
    }

    fn install_update(&mut self, version: update_check::Version, cx: &mut Context<Self>) {
        if cfg!(debug_assertions)
            || self.update.running()
            || self.update.available() != Some(version)
        {
            return;
        }
        if let Some(reason) = self.update_blocker(cx) {
            self.update.phase = Phase::Blocked(reason);
            cx.notify();
            return;
        }
        self.update.phase = Phase::Installing;
        self.update.progress = Arc::default();
        let progress = self.update.progress.clone();
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            update_check::prepare_update(version, |done, total| {
                let percent = (done * 100 / total.unwrap_or(1).max(1)).min(100) as u8;
                if progress
                    .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                        (n != CANCELLED).then_some(percent)
                    })
                    .is_err()
                {
                    return Err(std::io::ErrorKind::Interrupted.into());
                }
                Ok(())
            })
            .map_err(|e| e.to_string())
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let phase = match result {
                Ok(permit) => {
                    let active = view
                        .update(cx, |view, cx| {
                            cx.notify();
                            if view.update.progress.load(Ordering::Relaxed) == CANCELLED {
                                view.update.phase = Phase::Idle;
                                false
                            } else if let Some(reason) = view.update_blocker(cx) {
                                view.update.phase = Phase::Blocked(reason);
                                false
                            } else {
                                view.update.phase = Phase::Handoff;
                                true
                            }
                        })
                        .unwrap_or(false);
                    if !active {
                        return;
                    }
                    match cx
                        .background_executor()
                        .spawn(async move { permit.install() })
                        .await
                    {
                        Ok(true) => {
                            let _ = cx.update(|cx| cx.quit());
                            return;
                        }
                        Ok(false) => Phase::Busy,
                        Err(error) => {
                            eprintln!("Update: {error}");
                            Phase::InstallFailed
                        }
                    }
                }
                Err(error) => {
                    eprintln!("Update: {error}");
                    Phase::InstallFailed
                }
            };
            let _ = view.update(cx, |view, cx| {
                view.update.phase = if view.update.progress.load(Ordering::Relaxed) == CANCELLED {
                    Phase::Idle
                } else {
                    phase
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn update_progress_tick(&self, cx: &mut Context<Self>) {
        if matches!(self.update.phase, Phase::Installing) {
            cx.notify();
        }
    }

    fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        if self.update.running() {
            return;
        }
        self.update.phase = Phase::Checking;
        cx.notify();
        let request = cx
            .background_executor()
            .spawn(async { update_check::check().ok() });
        cx.spawn(async move |view, cx| {
            let latest = request.await;
            let _ = view.update(cx, |view, cx| {
                view.update.phase = if let Some(latest) = latest {
                    view.update.latest = Some(latest);
                    Phase::Finished
                } else {
                    Phase::Failed
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn update_settings(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = widgets::palette(cx);
        let surface = widgets::surface(cx);
        let current = update_check::Version::current();
        let new_version = self.update.available();
        let checking = self.update.running();
        let status: Option<SharedString> = match self.update.phase {
            Phase::Installing => Some(match self.update.progress.load(Ordering::Relaxed) {
                CANCELLED => tr!("正在取消…", "Canceling…").into(),
                100.. => tr!("正在校验并准备重启…", "Verifying and preparing to restart…").into(),
                n => trf!("正在下载 {}%", "Downloading {}%", n).into(),
            }),
            Phase::Blocked(reason) => Some(reason.into()),
            Phase::Busy => Some(
                tr!(
                    "请先结束截图、贴图或录屏，再从托盘打开设置并重试。",
                    "Close captures, pins and recordings, then reopen settings from the tray."
                )
                .into(),
            ),
            Phase::InstallFailed => Some(
                tr!(
                    "安装准备失败，请重试或查看发布页。",
                    "Could not prepare the update. Retry or view the release."
                )
                .into(),
            ),
            Phase::Checking => {
                Some(tr!("正在检查正式版本…", "Checking for a stable release…").into())
            }
            Phase::Failed => Some(
                tr!(
                    "检查更新失败，请重试。",
                    "Couldn't check for updates. Try again."
                )
                .into(),
            ),
            Phase::Finished | Phase::Idle
                if self.update.latest.is_some() && new_version.is_none() =>
            {
                Some(tr!("上次检查时已是最新版本。", "Up to date at the last check.").into())
            }
            _ => None,
        };
        let check = widgets::button(
            "settings-update-check",
            if matches!(self.update.phase, Phase::Checking) {
                tr!("检查中…", "Checking…")
            } else {
                tr!("检查更新", "Check for updates")
            },
            widgets::ButtonKind::Secondary,
            palette,
            surface,
        )
        .child(self.settings_probe("settings-update-check"))
        .when(checking, |button| {
            button.opacity(0.5).cursor(CursorStyle::Arrow)
        })
        .when(!checking, |button| {
            button.on_click(cx.listener(|view, _, _, cx| view.check_for_updates(cx)))
        });
        let mut rows = vec![widgets::general_row(
            toolbar_icons::Icon::CloudDownload,
            trf!("当前版本 {}", "Current version {}", current),
            status,
            palette,
        )
        .child(check)
        .into_any_element()];
        if let Some(version) = new_version {
            let installing = matches!(self.update.phase, Phase::Installing);
            let canceling = installing && self.update.progress.load(Ordering::Relaxed) == CANCELLED;
            let install = widgets::button(
                "settings-update-install",
                if installing {
                    tr!("取消", "Cancel")
                } else {
                    tr!("更新并重启", "Update & restart")
                },
                widgets::ButtonKind::Primary,
                palette,
                surface,
            )
            .child(self.settings_probe("settings-update-install"))
            .when(!checking, |b| {
                b.on_click(cx.listener(move |view, _, _, cx| view.install_update(version, cx)))
            })
            .when(checking && (!installing || canceling), |b| {
                b.opacity(0.5).cursor(CursorStyle::Arrow)
            })
            .when(installing && !canceling, |b| {
                b.on_click(cx.listener(|view, _, _, cx| {
                    view.update.progress.store(CANCELLED, Ordering::Relaxed);
                    cx.notify();
                }))
            });
            let release = widgets::button(
                "settings-update-release",
                tr!("查看发布页", "View release"),
                widgets::ButtonKind::Secondary,
                palette,
                surface,
            )
            .child(self.settings_probe("settings-update-release"))
            .on_click(move |_, _, cx| cx.open_url(&version.release_url()));
            rows.push(
                widgets::row(
                    trf!("发现新版本 {}", "New version {}", version),
                    None,
                    palette,
                )
                .flex_wrap()
                .when(!cfg!(debug_assertions), |row| row.child(install))
                .child(release)
                .into_any_element(),
            );
        }
        widgets::section(tr!("软件更新", "Software updates"), palette)
            .child(widgets::card(surface, rows))
    }
}
