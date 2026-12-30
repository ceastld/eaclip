//! Data settings share the settings cards, but writes still require explicit confirmation.
use super::*;
use crate::settings::{settings_help, settings_widgets as widgets};
use gpui::{Div, KeyDownEvent, Stateful};
use unicode_segmentation::UnicodeSegmentation;

#[cfg(all(windows, feature = "fusion"))]
#[path = "management_storage.rs"]
mod storage;
#[cfg(all(windows, feature = "fusion"))]
pub(super) use storage::StorageState;

#[cfg(any(windows, target_os = "macos", test))]
#[path = "macos_favorite_transfer.rs"]
pub(super) mod transfer;

// Preserve both ends, even for an unusually long final directory name.
// Only the displayed label is shortened. Commands and tooltips use the original.
fn folder_label(path: &str, fits: impl Fn(&str) -> bool) -> String {
    if fits(path) {
        return path.to_owned();
    }
    let parts: Vec<_> = path.graphemes(true).collect();
    let shorten = |count: usize| {
        let head = count / 3;
        format!(
            "{}…{}",
            parts[..head].concat(),
            parts[parts.len() - (count - head)..].concat()
        )
    };
    let (mut lo, mut hi) = (0, parts.len());
    while hi > lo + 1 {
        let mid = (lo + hi) / 2;
        if fits(&shorten(mid)) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    shorten(lo)
}

fn data_folder_status(paths: &Value) -> &'static str {
    if paths["fallbackFrom"].is_string() {
        tr("临时使用默认目录", "Temporarily using default")
    } else if paths["legacyDataRootActive"] == true {
        tr("使用旧版目录", "Using legacy folder")
    } else if string(paths, "sidecarOverridePath").is_empty() {
        tr("默认", "Default")
    } else {
        tr("自定义", "Custom")
    }
}

impl ManagementPage {
    pub(crate) fn set_data_palette(&mut self, palette: SettingsPalette, cx: &mut Context<Self>) {
        self.data_palette = Some(palette);
        cx.notify();
    }

    pub(crate) fn folder_overridden(&self) -> bool {
        self.paths["envOverrideActive"] == true
    }

    pub(super) fn can_edit_folder(&self) -> bool {
        !self.data_leave_locked && !self.loading && !self.saving && !self.picking
            && !self.folder_overridden() && !self.transfer_busy()
    }

    fn edit_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_edit_folder() {
            self.editing_folder = true;
            self.folder.read(cx).focus_handle().focus(window);
            cx.notify();
        }
    }

    pub(super) fn cancel_folder_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_edit_folder() || self.is_composing(cx) {
            return;
        }
        if self.reset_confirm {
            self.reset_confirm = false;
            self.folder.read(cx).focus_handle().focus(window);
        } else {
            let path = string(&self.paths, "sidecarOverridePath");
            self.folder
                .update(cx, |input, cx| input.set_text(path, window, cx));
            if let Some(error) = self.data_save_error.take() {
                if self.message == Some((true, error)) {
                    self.message = None;
                }
            }
            self.editing_folder = false;
            self.change_folder_focus.focus(window);
        }
        cx.notify();
    }

    pub(super) fn data_view(
        &mut self,
        theme: &ThemeTokens,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(all(windows, feature = "fusion"))]
        self.load_usage(false, cx);
        let view = DataView {
            page: self,
            window,
            width: widgets::row_width(f32::from(window.viewport_size().width), &self.tokens.settings),
            theme,
            palette: self.data_palette.unwrap_or_else(|| SettingsPalette::new(theme)),
            cx,
        };
        let mut locations = vec![view.current_folder()];
        if self.editing_folder && !self.folder_overridden() {
            locations.push(view.editor());
        }
        #[cfg(not(all(windows, feature = "fusion")))]
        if let Some(legacy) = view.legacy_folder() {
            locations.push(legacy);
        }
        let config = view.row(
            "gear",
            tr("配置文件", "Configuration"),
            actions().child(view.open_folder("sidecarDirectory")),
        );
        #[cfg(not(all(windows, feature = "fusion")))]
        locations.push(config);
        #[cfg(all(windows, feature = "fusion"))]
        if self.host.capture_enabled() {
            view.append_media(&mut locations);
        }
        let logs = view.row(
            "file",
            tr("运行日志", "Logs"),
            actions()
                .child(view.action(
                    "latest-log",
                    tr("查看最新", "View latest"),
                    Link,
                    true,
                    |page, window, cx| {
                        page.command(json!({"kind":"mainHostCommand", "command":"openLog"}), window, cx)
                    },
                ))
                .child(view.action("copy-log", tr("复制日志", "Copy log"), Link, true, Self::copy_log))
                .child(view.open_folder("logFolder")),
        );

        let restart = view.row(
            "refresh",
            "EaClip",
            actions().child(view.action(
                "restart-data",
                tr("重启程序", "Restart"),
                Normal,
                true,
                |page, window, cx| {
                    page.command(json!({"kind":"mainHostCommand", "command":"restart"}), window, cx)
                },
            )),
        );
        let s = &self.tokens.settings;
        #[cfg(all(windows, feature = "fusion"))]
        let (folders, maintenance, history) = (
            widgets::section("", s, theme).child(view.storage_heading()),
            view.legacy_folder().into_iter().chain([config, logs, restart]).collect::<Vec<_>>(),
            if self.host.capture_enabled() { vec![view.history(), view.scope_row()] } else { vec![view.history()] },
        );
        #[cfg(not(all(windows, feature = "fusion")))]
        let (folders, maintenance, history) = (
            widgets::section(tr("数据位置", "Data location"), s, theme),
            vec![logs, restart],
            vec![view.history()],
        );
        let maintenance = widgets::section(tr("维护", "Maintenance"), s, theme)
            .child(widgets::card(maintenance, s, view.palette));
        let history = widgets::section(tr("清空历史", "Clear history"), s, theme)
            .child(widgets::card(history, s, view.palette));
        div()
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(folders.child(widgets::card(locations, s, view.palette)))
            .map(|sections| {
                #[cfg(any(windows, target_os = "macos"))]
                let sections = sections.when(self.embedded_data, |sections| {
                    sections
                        .child(view.local_transfer(transfer::Package::Favorites))
                        .child(view.local_transfer(transfer::Package::History))
                });
                if cfg!(all(windows, feature = "fusion")) {
                    sections.child(history).child(maintenance)
                } else {
                    sections.child(maintenance).child(history)
                }
            })
            .into_any_element()
    }
}

struct DataView<'a, 'app> {
    page: &'a ManagementPage,
    window: &'a Window,
    width: f32,
    theme: &'a ThemeTokens,
    palette: SettingsPalette,
    cx: &'a Context<'app, ManagementPage>,
}

#[derive(Clone, Copy)]
enum ActionStyle {
    Normal,
    Link,
    Primary,
    Danger,
}
use ActionStyle::*;

const FOLDER_BASIS: f32 = 292.;

fn folder_info() -> Div {
    div()
        .flex_1()
        .flex_basis(px(FOLDER_BASIS))
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.))
}

fn actions() -> Div {
    div().min_w_0().flex().flex_wrap().items_center().gap(px(6.))
}

impl DataView<'_, '_> {
    fn action(
        &self,
        id: impl Into<SharedString>,
        label: &'static str,
        style: ActionStyle,
        enabled: bool,
        run: impl Fn(&mut ManagementPage, &mut Window, &mut Context<ManagementPage>) + 'static,
    ) -> Stateful<Div> {
        self.data_button(id, label, style, enabled && !self.page.transfer_busy(), move |page, window, cx| {
            if !page.transfer_busy() {
                run(page, window, cx);
            }
        })
    }

    fn data_button(
        &self,
        id: impl Into<SharedString>,
        label: &'static str,
        style: ActionStyle,
        enabled: bool,
        run: impl Fn(&mut ManagementPage, &mut Window, &mut Context<ManagementPage>) + 'static,
    ) -> Stateful<Div> {
        let p = self.palette;
        let enabled = enabled && !self.page.data_leave_locked;
        let button = div()
            .id(id.into())
            .h(px(self.page.tokens.settings.control_height))
            .px(px(10.))
            .flex_none()
            .flex()
            .items_center()
            .rounded(px(6.))
            .text_size(px(12.))
            .whitespace_nowrap()
            .child(label);
        let button = match style {
            Link => button.text_color(color(&self.theme.accent)),
            Primary => button
                .bg(p.selected)
                .border_1()
                .border_color(p.selected_border)
                .text_color(color(&self.theme.accent)),
            Normal | Danger => button
                .bg(p.control)
                .border_1()
                .border_color(p.control_border)
                .text_color(color(if matches!(style, Danger) {
                    &self.theme.error
                } else {
                    &self.theme.text_secondary
                })),
        };
        if enabled {
            button
                .cursor_pointer()
                .hover(move |s| s.bg(p.control_hover))
                .on_click(self.cx.listener(move |page, _, window, cx| run(page, window, cx)))
        } else {
            button.opacity(0.45)
        }
    }

    fn open_folder(&self, key: &'static str) -> Stateful<Div> {
        let path = string(&self.page.paths, key);
        self.action(
            format!("open-{key}"),
            tr("打开目录", "Open folder"),
            Link,
            !path.is_empty(),
            move |page, window, cx| page.open_target(path.clone(), false, window, cx),
        )
    }

    fn heading(&self, icon: &str, label: &'static str) -> Div {
        let asset = self.page.tokens.icons.get(icon).cloned().unwrap_or_default();
        div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(10.))
            .text_size(px(14.))
            .child(
                svg()
                    .path(asset)
                    .size(px(16.))
                    .flex_none()
                    .text_color(color(&self.theme.text_secondary)),
            )
            .child(label)
    }

    fn row(&self, icon: &str, label: &'static str, controls: Div) -> AnyElement {
        widgets::row(false, false, &self.page.tokens.settings)
            .flex_wrap()
            .gap_y(px(6.))
            .child(self.heading(icon, label).flex_1().flex_basis(px(146.)))
            .child(controls)
            .into_any_element()
    }

    fn path_label(
        &self,
        id: impl Into<SharedString>,
        path: String,
        prefix: &str,
        buttons: &[&str],
    ) -> Stateful<Div> {
        let measure = |text: &str| {
            crate::view::label_width(text, 12., &self.page.tokens.typography.font_family, self.window)
        };
        // The button group wraps below the folder if the label column would be too narrow.
        let controls = buttons
            .iter()
            .map(|label| measure(label).ceil() + 22.)
            .sum::<f32>()
            + 6. * buttons.len().saturating_sub(1) as f32
            + self.page.tokens.settings.row_gap;
        let width = (self.width - controls).max(FOLDER_BASIS).min(self.width);
        let available = width - 26. - measure(prefix) - 2.;
        #[cfg(all(windows, feature = "fusion"))]
        let display = path.strip_prefix(r"\\?\").filter(|s| s.as_bytes().get(1) == Some(&b':')).unwrap_or(&path);
        #[cfg(not(all(windows, feature = "fusion")))]
        let display = path.as_str();
        let label = folder_label(display, |s| measure(s) <= available);
        widgets::description(self.palette)
            .id(id.into())
            .pl(px(26.))
            .whitespace_nowrap()
            .overflow_hidden()
            .child(format!("{prefix}{label}"))
            .tooltip(settings_help(path, self.theme.clone()))
    }

    fn current_folder(&self) -> AnyElement {
        let page = self.page;
        let paths = &page.paths;
        let current = string(paths, "dataRoot");
        let original = paths["fallbackFrom"].as_str();
        let locked = page.folder_overridden();
        let status = if page.loading && current.is_empty() {
            tr("加载中…", "Loading…")
        } else if locked {
            tr("只读", "Read-only")
        } else {
            data_folder_status(paths)
        };
        let t = self.theme;
        let badge = div()
            .flex_none()
            .px(px(7.))
            .py(px(2.))
            .rounded(px(5.))
            .text_size(px(11.))
            .line_height(px(16.))
            .text_color(color(&t.accent))
            .bg(color(&t.accent).opacity(0.10))
            .child(status);
        let heading = if cfg!(all(windows, feature = "fusion")) && page.host.capture_enabled() {
            self.heading("folder-open", tr("剪贴板数据", "Clipboard data"))
                .id("clipboard-data-scope")
                .whitespace_nowrap()
                .tooltip(settings_help(
                    tr(
                        "统计剪贴板与收藏数据库、图片和附件。更改目录不会迁移截图、贴图或录屏。",
                        "Includes clipboard and favorites databases, images and attachments. Changing it leaves captures, pins and recordings in place.",
                    )
                    .into(),
                    t.clone(),
                ))
                .into_any_element()
        } else {
            self.heading(
                "folder-open",
                tr("历史、收藏和图片", "History, favorites and images"),
            )
            .into_any_element()
        };
        let title = actions().child(heading).child(badge);
        #[cfg(all(windows, feature = "fusion"))]
        let title = title.children(self.clipboard_size());
        let can_change = !locked && !page.editing_folder;
        let change = tr("更改…", "Change…");
        let labels = [tr("打开目录", "Open folder"), change];
        let buttons = if can_change { &labels[..] } else { &labels[..1] };
        let mut info = folder_info().child(title);
        if !current.is_empty() {
            let editing = page.editing_folder && !locked && !page.reset_confirm;
            if editing && page.folder.read(self.cx).text().trim() == current {
                info = info.child(
                    widgets::description(self.palette)
                        .pl(px(26.))
                        .child(tr("留空使用默认目录", "Leave blank to use the default folder")),
                );
            } else {
                let prefix = if editing || original.is_some() {
                    tr("当前目录  ", "Current folder  ")
                } else {
                    ""
                };
                info = info.child(self.path_label("active-data-path", current, prefix, buttons));
            }
        }
        if let Some(path) = original {
            info = info
                .child(self.path_label(
                    "original-data-path",
                    path.to_owned(),
                    tr("原目录  ", "Original folder  "),
                    buttons,
                ))
                .child(widgets::description(self.palette).pl(px(26.)).child(tr(
                    "重启后会再次尝试打开原目录。新记录仍留在默认目录。",
                    "EaClip will retry the original folder on restart. New entries stay in the default folder.",
                )));
        }
        let mut controls = actions();
        if can_change {
            let focus = self.palette.focus_border;
            let edit = self
                .action(
                    "change-data",
                    change,
                    Normal,
                    page.can_edit_folder(),
                    ManagementPage::edit_folder,
                )
                .track_focus(&page.change_folder_focus)
                .focus(move |s| s.border_color(focus))
                .on_key_down(self.cx.listener(|page, event: &KeyDownEvent, window, cx| {
                    if !event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        window.prevent_default();
                        cx.stop_propagation();
                        page.edit_folder(window, cx);
                    }
                }));
            controls = controls.child(edit);
        }
        widgets::row(false, false, &page.tokens.settings)
            .flex_wrap()
            .gap_y(px(6.))
            .py(px(12.))
            .child(info)
            .child(controls.child(self.open_folder("dataRoot")))
            .into_any_element()
    }

    fn editor(&self) -> AnyElement {
        let page = self.page;
        let editable = page.can_edit_folder();
        let focused = page.folder.read(self.cx).focus_handle().is_focused(self.window);
        let field = div()
            .flex()
            .flex_1()
            .min_w_0()
            .border_1()
            .rounded(px(6.))
            .overflow_hidden()
            .border_color(if focused {
                self.palette.focus_border
            } else {
                self.palette.control_border
            })
            .child(page.folder.clone());
        let browse = self.action(
            "pick-data",
            if page.picking {
                tr("选择中…", "Choosing…")
            } else {
                tr("浏览…", "Browse…")
            },
            Normal,
            editable,
            ManagementPage::pick_folder,
        );
        let mut row = widgets::row(true, false, &page.tokens.settings);
        if page.reset_confirm {
            row = row
                .child(widgets::description(self.palette).child(tr(
                    "恢复默认目录并重启？已有数据会保留在原目录。",
                    "Restore the default folder and restart? Existing data stays in place.",
                )))
                .child(
                    actions()
                        .justify_end()
                        .child(self.action(
                            "cancel-reset",
                            tr("取消", "Cancel"),
                            Normal,
                            editable,
                            ManagementPage::cancel_folder_edit,
                        ))
                        .child(self.action(
                            "confirm-reset",
                            tr("恢复默认", "Restore default"),
                            Primary,
                            editable,
                            |page, window, cx| page.save_location(json!({"dataFolder": ""}), window, cx),
                        )),
                );
        } else {
            row = row
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(field)
                        .child(browse),
                )
                .child(
                    actions()
                        .justify_end()
                        .when(
                            !string(&page.paths, "sidecarOverridePath").is_empty(),
                            |buttons| {
                                buttons.child(self.action(
                                    "reset-data",
                                    tr("恢复默认", "Restore default"),
                                    Link,
                                    editable,
                                    |page, _, cx| {
                                        if page.can_edit_folder() && !page.is_composing(cx) {
                                            page.reset_confirm = true;
                                            cx.notify();
                                        }
                                    },
                                ))
                            },
                        )
                        .child(div().flex_1())
                        .child(self.action(
                            "cancel-data",
                            tr("取消", "Cancel"),
                            Normal,
                            editable,
                            ManagementPage::cancel_folder_edit,
                        ))
                        .child(self.action(
                            "save-data",
                            if page.saving {
                                tr("保存中…", "Saving…")
                            } else {
                                tr("保存", "Save")
                            },
                            Primary,
                            editable,
                            |page, window, cx| {
                                let path = page.folder.read(cx).text().trim().to_owned();
                                page.save_location(json!({"dataFolder": path}), window, cx);
                            },
                        )),
                );
        }
        row.into_any_element()
    }

    fn legacy_folder(&self) -> Option<AnyElement> {
        let page = self.page;
        let error = string(&page.paths, "legacyDataError");
        let path = string(&page.paths, "legacyDataRoot");
        if error.is_empty() && (path.is_empty() || page.paths["legacyDataRootActive"] == true) {
            return None;
        }
        let row = widgets::row(false, false, &page.tokens.settings)
            .flex_wrap()
            .gap_y(px(6.));
        let mut info = folder_info().child(self.heading("folder-closed", tr("旧版数据", "Legacy data")));
        if !error.is_empty() {
            info = info.child(
                widgets::description(self.palette)
                    .pl(px(26.))
                    .text_color(color(&self.theme.error))
                    .child(error),
            );
            return Some(row.child(info).into_any_element());
        }
        let switch = tr("使用旧版目录", "Use legacy folder");
        info = info.child(self.path_label("legacy-data-path", path, "", &[switch]));
        let row = row.child(info).when(!page.folder_overridden(), |row| {
            row.child(
                self.action(
                    "use-legacy-data",
                    switch,
                    Normal,
                    page.can_edit_folder(),
                    |page, window, cx| {
                        if !string(&page.paths, "legacyDataRoot").is_empty()
                            && page.paths["legacyDataRootActive"] != true
                        {
                            page.save_location(json!({"useLegacyDataRoot": true}), window, cx);
                        }
                    },
                )
                .tooltip(settings_help(
                    tr(
                        "重启后直接使用旧版历史、收藏和图片，当前目录的数据会保留。",
                        "Restart to use the old history, favorites and images. Current data stays in place.",
                    )
                    .into(),
                    self.theme.clone(),
                )),
            )
        });
        Some(row.into_any_element())
    }

    fn history(&self) -> AnyElement {
        let page = self.page;
        let title = tr("剪贴板历史", "Clipboard history");
        let enabled = !page.clearing;
        if !page.pending_clear.is_null() {
            let deadline = page.pending_clear["expiresAtUnixMs"].as_i64().unwrap_or(0);
            let seconds = ((deadline - chrono::Utc::now().timestamp_millis()).max(0) + 999) / 1000;
            let count = &page.pending_clear["itemCount"];
            return self.row(
                "broom",
                title,
                actions()
                    .child(
                        widgets::description(self.palette)
                            .child(format!("{} {count} · {seconds}s", tr("待清空", "Pending clear"))),
                    )
                    .child(self.action(
                        "undo-clear",
                        tr("撤销", "Undo"),
                        Primary,
                        enabled,
                        |page, window, cx| page.clear(true, window, cx),
                    )),
            );
        }
        if let Some(non_top) = page.clear_confirm {
            let warning = if non_top {
                tr(
                    "清空所有非置顶记录？可在 5 秒内撤销，之后将永久删除。",
                    "Clear all unpinned records? You have 5 seconds to undo before permanent deletion.",
                )
            } else {
                tr("清空全部记录（含置顶）？可在 5 秒内撤销，之后将永久删除。",
                    "Clear all records, including pinned items? You have 5 seconds to undo before permanent deletion.")
            };
            return widgets::row(true, false, &page.tokens.settings)
                .child(self.heading("broom", title))
                .child(
                    widgets::description(self.palette)
                        .text_color(color(&self.theme.error))
                        .child(warning),
                )
                .child(
                    actions()
                        .justify_end()
                        .child(self.action(
                            "cancel-clear",
                            tr("取消", "Cancel"),
                            Normal,
                            enabled,
                            |page, _, cx| {
                                page.clear_confirm = None;
                                cx.notify();
                            },
                        ))
                        .child(self.action(
                            "confirm-clear",
                            tr("确认清空", "Confirm clear"),
                            Danger,
                            enabled,
                            |page, window, cx| page.clear(false, window, cx),
                        )),
                )
                .into_any_element();
        }
        self.row(
            "broom",
            title,
            actions().children(
                [
                    (true, tr("清空非置顶", "Clear unpinned"), Normal),
                    (false, tr("清空全部", "Clear all"), Danger),
                ]
                .into_iter()
                .map(|(non_top, label, style)| {
                    self.action(
                        format!("clear:{non_top}"),
                        label,
                        style,
                        enabled,
                        move |page, _, cx| {
                            if !page.clearing && page.pending_clear.is_null() {
                                page.clear_confirm = Some(non_top);
                                cx.notify();
                            }
                        },
                    )
                }),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_status_takes_precedence_over_the_saved_custom_folder() {
        let mut paths = json!({"sidecarOverridePath": "old", "fallbackFrom": "old"});
        assert_eq!(data_folder_status(&paths), tr("临时使用默认目录", "Temporarily using default"));
        paths["fallbackFrom"] = Value::Null;
        assert_eq!(data_folder_status(&paths), tr("自定义", "Custom"));
        paths["legacyDataRootActive"] = Value::Bool(true);
        assert_eq!(data_folder_status(&paths), tr("使用旧版目录", "Using legacy folder"));
    }

    #[test]
    fn data_folder_label_keeps_the_root_and_folder_without_splitting_graphemes() {
        let path = r"D:\Documents\Clips\🧑‍💻的收藏";
        let compact = folder_label(path, |s| s.graphemes(true).count() <= 12);
        assert!(compact.starts_with(r"D:\"));
        assert!(compact.ends_with(r"\🧑‍💻的收藏"));
        assert!(compact.contains('…'));
        assert_eq!(compact.graphemes(true).count(), 12);
        assert_eq!(folder_label(path, |_| true), path);
    }
}
