//! 嵌入式动作列表。宿主提供内置分组，流程行直接复用录入、冲突检查和保存逻辑。
use super::*;
use crate::{
    embedded_view::{ActionList, ActionListHost},
    quick_action::QuickRecipe,
    settings_widgets::hint as tip,
    toolbar_icons::{self, Icon},
};
use gpui::{Div, ScrollHandle, Stateful};

#[derive(Default)]
pub(crate) struct ActionRows {
    pub(crate) header: Option<gpui::AnyView>,
    pub(crate) host: Option<ActionListHost>,
    flows_only: bool,
    show_shared: bool,
    expanded: Option<String>,
    confirming: bool,
    list_scroll: ScrollHandle,
    editor_scroll: ScrollHandle,
}

impl ActionRows {
    pub(crate) fn enter(&mut self, route: &str) {
        if route == "action-keys" {
            self.flows_only = true;
        }
        self.select(self.flows_only);
    }
    fn select(&mut self, flows_only: bool) {
        self.flows_only = flows_only;
        self.list_scroll = ScrollHandle::new();
        self.show_shared = false;
        self.expand(None);
    }
    fn expand(&mut self, id: Option<String>) {
        self.expanded = id;
        self.confirming = false;
    }
    pub(super) fn start_edit(&mut self) {
        self.editor_scroll = ScrollHandle::new();
        self.expand(None);
    }
    pub(crate) fn scroll(&self, editing: bool) -> &ScrollHandle {
        if editing {
            &self.editor_scroll
        } else {
            &self.list_scroll
        }
    }
}

// 按实际采集和输出步骤说明行为。预设改过步骤后不能继续按原 ID 显示说明。
fn flow_caption(recipe: QuickRecipe) -> (Icon, SharedString) {
    use Source::*;
    use Step::*;
    let (icon, description) = match (recipe.source, recipe.edit, recipe.steps) {
        (Region, true, [Some(CopyImage), None, None]) => (
            Icon::RegionRect,
            tr!(
                "框选后可标注，确认时复制图片",
                "Select, annotate, then copy the image"
            ),
        ),
        (Region, false, [Some(CopyImage), None, None]) => (
            Icon::Copy,
            tr!(
                "将选区图片复制到剪贴板",
                "Copy the selection to the clipboard"
            ),
        ),
        (Region, false, [Some(Pin), None, None]) => (
            Icon::Pin,
            tr!("将选区图片置于其他窗口之上", "Pin the selection on top"),
        ),
        (Region, false, [Some(CopyImage), Some(Pin), None]) => (
            Icon::Layers,
            tr!(
                "复制选区图片，并置顶显示",
                "Copy the selection and pin it on top"
            ),
        ),
        (Region, false, [Some(QuickSave), None, None]) => (
            Icon::Save,
            tr!(
                "松开鼠标，直接存入默认文件夹",
                "Release to save in the default folder"
            ),
        ),
        (Region, false, [Some(CopyImage), Some(QuickSave), None]) => (
            Icon::Save,
            tr!(
                "松开鼠标，复制图片并存入默认文件夹",
                "Release to copy the image and save it in the default folder"
            ),
        ),
        (Region, true, [Some(QuickSave), None, None]) => (
            Icon::Save,
            tr!(
                "框选后可标注，确认时存入默认文件夹",
                "Annotate, then confirm to save in the default folder"
            ),
        ),
        (Region, false, [Some(OcrCopy), None, None]) => (
            Icon::Ocr,
            tr!("提取并复制选区中的文字", "Copy text from the selection"),
        ),
        (Region, false, [Some(TableCopy), None, None]) => (
            Icon::Table,
            tr!(
                "框选表格，按行列复制内容",
                "Copy the selected table as rows and columns"
            ),
        ),
        (Region, false, [Some(TranslatePin), None, None]) => (
            Icon::Translate,
            tr!(
                "翻译选区文字并置顶显示译文",
                "Translate the selection and pin the image"
            ),
        ),
        (Region, false, [Some(QrCopy), None, None]) => (
            Icon::Qr,
            tr!(
                "框选二维码，复制其中的内容",
                "Copy the contents of a QR code"
            ),
        ),
        (Region, false, [Some(QrOpen), None, None]) => (
            Icon::Globe,
            tr!(
                "用浏览器打开二维码中的链接",
                "Open the QR link in your browser"
            ),
        ),
        (LastRegion, false, [Some(CopyImage), None, None]) => (
            Icon::Reselect,
            tr!(
                "重新截取上次的区域并复制",
                "Capture the last region again and copy it"
            ),
        ),
        (CurrentScreen, false, [Some(QuickSave), None, None]) => (
            Icon::Monitor,
            tr!(
                "将鼠标所在屏幕存入默认文件夹",
                "Save the screen under the pointer to the default folder"
            ),
        ),
        (ActiveWindow, false, [Some(QuickSave), None, None]) => (
            Icon::BringFront,
            tr!(
                "将当前活动窗口存入默认文件夹",
                "Save the active window to the default folder"
            ),
        ),
        _ => return (Icon::Sparkle, recipe.summary().into()),
    };
    (icon, description.into())
}

// 主命令与流程的外观和尺寸保持一致，按钮事件由各自的录入和保存逻辑处理。
impl ActionList {
    pub fn shortcut_field(
        id: SharedString,
        keys: Option<Vec<String>>,
        recording: bool,
        cx: &gpui::App,
    ) -> Stateful<Div> {
        let palette = widgets::palette(cx);
        let surface = widgets::surface(cx);
        let assigned = keys.is_some();
        let label = if let Some(parts) = keys {
            parts.join("+")
        } else if recording {
            tr!("请按键…", "Press keys…").to_owned()
        } else {
            tr!("设置快捷键", "Set shortcut").to_owned()
        };
        div()
            .id(id)
            .h(px(30.))
            .px_1()
            .flex()
            .flex_shrink_0()
            .items_center()
            .rounded_md()
            .cursor_pointer()
            .text_size(px(13.))
            .border_1()
            .border_color(rgb(if recording {
                palette.accent
            } else {
                surface.line
            }))
            .bg(rgb(if recording {
                palette.selected
            } else {
                surface.track
            }))
            .text_color(rgb(if recording {
                palette.accent
            } else if assigned {
                palette.foreground
            } else {
                palette.muted
            }))
            .hover(move |style| style.border_color(rgb(palette.accent)))
            .when(assigned, |field| field.tooltip(tip(label.clone())))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .when(!assigned && !recording, |field| {
                        field.child(
                            toolbar_icons::action(Icon::Keyboard, palette.muted).size(px(16.)),
                        )
                    })
                    .child(div().min_w(px(0.)).truncate().child(label)),
            )
    }

    pub fn tray_button(id: SharedString, visible: bool, cx: &gpui::App) -> Stateful<Div> {
        widgets::chip(
            id,
            tr!("托盘", "Tray"),
            visible,
            widgets::palette(cx),
            widgets::surface(cx),
        )
        .w(px(56.))
        .h(px(30.))
        .justify_center()
        .tooltip(tip(if visible {
            tr!("从托盘菜单隐藏", "Hide from tray menu")
        } else {
            tr!("在托盘菜单显示", "Show in tray menu")
        }))
    }

    pub fn more_button(id: SharedString, expanded: bool, cx: &gpui::App) -> Stateful<Div> {
        widgets::icon_button(
            id,
            if expanded {
                Icon::ChevronUp
            } else {
                Icon::More
            },
            true,
            widgets::palette(cx),
        )
        .size(px(30.))
        .tooltip(tip(if expanded {
            tr!("收起", "Collapse")
        } else {
            tr!("更多", "More")
        }))
    }
}

impl SettingsView {
    pub(crate) fn filter_action_rows(&mut self, flows_only: bool, cx: &mut Context<Self>) {
        if self.quick_actions.has_changes(cx) || self.recording_hotkey {
            return;
        }
        self.quick_actions.draft = None;
        self.quick_actions.picker = None;
        self.quick_actions.rows.select(flows_only);
        cx.notify();
    }

    pub(crate) fn embedded_action_rows(
        &self,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.quick_actions.editing() {
            return self.quick_action_editor(cx);
        }
        let palette = widgets::palette(cx);
        let surface = widgets::surface(cx);
        let state = &self.quick_actions.rows;
        let compact = width < 520.;
        let mut toolbar = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .justify_between()
            .items_center();
        if state.host.is_some() || state.header.is_some() {
            let mut filters = widgets::segmented(surface);
            for (id, label, flows) in [
                ("quick-all", tr!("全部动作", "All actions"), false),
                ("quick-flows", tr!("动作流程", "Flows"), true),
            ] {
                filters = filters.child(
                    widgets::segment(id, label, state.flows_only == flows, palette, surface)
                        .when(compact, |item| item.px_2())
                        .on_click(
                            cx.listener(move |view, _, _, cx| view.filter_action_rows(flows, cx)),
                        ),
                );
            }
            toolbar = toolbar.child(filters);
        }
        toolbar = toolbar.child(
            widgets::button(
                "quick-add",
                if compact {
                    tr!("新建动作", "New action")
                } else {
                    tr!("新建自定义动作", "New custom action")
                },
                ButtonKind::Primary,
                palette,
                surface,
            )
            .on_click(cx.listener(|view, _, _, cx| view.edit_quick_action(None, cx))),
        );
        let mut body = div()
            .flex()
            .flex_col()
            .gap_4()
            .flex_shrink_0()
            .pt_2()
            .child(toolbar);
        let mut flows = Vec::new();
        let mut shared = Vec::new();
        for action in &self.quick_actions.store.actions {
            if action.uses_main_entry() {
                shared.push(action);
            } else {
                flows.push((action.id.clone(), self.action_row(action, width, cx)));
            }
        }
        body = body
            .track_focus(&self.hotkey_focus)
            .on_key_down(cx.listener(Self::record_hotkey))
            // 宿主录入框会消费按下事件，必须在捕获阶段先释放当前流程的输入钩子。
            .capture_any_mouse_down(cx.listener(|view, _, _, cx| {
                if view.recording_hotkey {
                    view.stop_recording_hotkey();
                    view.status.clear();
                    cx.notify();
                }
            }));
        if let Some(header) = state.header.as_ref().filter(|_| !state.flows_only) {
            body = body.child(header.clone());
        }
        if let Some(host) = &state.host {
            let list = ActionList {
                flows,
                flows_only: state.flows_only,
                width,
            };
            body = body.child((host.render)(list, window, cx));
        } else if !flows.is_empty() {
            body = body.child(
                widgets::section(tr!("动作流程", "Action flows"), palette).child(widgets::card(
                    surface,
                    flows.into_iter().map(|(_, row)| row),
                )),
            );
        }
        if !shared.is_empty() {
            let expanded = state.show_shared;
            body = body.child(
                div().flex().child(
                    widgets::chip(
                        "quick-shared",
                        if expanded {
                            tr!("收起内置流程", "Hide built-in flows")
                        } else {
                            tr!("查看内置流程", "Show built-in flows")
                        },
                        expanded,
                        palette,
                        surface,
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        let rows = &mut view.quick_actions.rows;
                        rows.show_shared = !rows.show_shared;
                        rows.expand(None);
                        cx.notify();
                    })),
                ),
            );
            if expanded {
                // 主命令已经由宿主管理，不能在这里创建一个不生效的托盘开关。
                body = body.child(widgets::card(
                    surface,
                    shared.into_iter().map(|action| {
                        let id = action.id.clone();
                        let (icon, description) = flow_caption(action.recipe);
                        widgets::general_row(
                            icon,
                            action.label().to_owned(),
                            Some(description),
                            palette,
                        )
                        .when(compact, |row| row.flex_col().items_start().gap_2())
                        .child(
                            widgets::button(
                                SharedString::from(format!("quick-edit-{id}")),
                                tr!("编辑流程", "Edit flow"),
                                ButtonKind::Secondary,
                                palette,
                                surface,
                            )
                            .on_click(cx.listener(
                                move |view, _, _, cx| view.edit_quick_action(Some(&id), cx),
                            )),
                        )
                        .into_any_element()
                    }),
                ));
            }
        }
        body.into_any_element()
    }

    fn action_row(&self, action: &QuickAction, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let palette = widgets::palette(cx);
        let surface = widgets::surface(cx);
        let compact = width < 520.;
        // 快捷键、托盘和更多按钮占用固定宽度，文字不足一行时将整组移到下方。
        let narrow = width < 468.;
        let gap = px(if compact { 6. } else { 10. });
        let id = action.id.clone();
        let expanded = self.quick_actions.rows.expanded.as_deref() == Some(&id);
        let tray_id = id.clone();
        let (icon, description) = flow_caption(action.recipe);
        let title = div()
            .id(SharedString::from(format!("quick-label-{id}")))
            .when(narrow, |s| s.w_full())
            .when(!narrow, |s| s.flex_1())
            .min_w(px(0.))
            .flex()
            .items_center()
            .gap(px(9.))
            .tooltip(tip(format!("{} · {description}", action.label())))
            .child(toolbar_icons::action(icon, palette.muted).size(px(16.)))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .when(!action.enabled, |s| s.text_color(rgb(palette.muted)))
                            .child(
                                div()
                                    .min_w(px(0.))
                                    .truncate()
                                    .child(action.label().to_owned()),
                            )
                            .when(!action.enabled, |s| {
                                s.child(widgets::badge(tr!("已停用", "Disabled"), palette, surface))
                            }),
                    )
                    .when(self.quick_actions.rows.flows_only || expanded, |s| {
                        s.child(
                            div()
                                .line_clamp(2)
                                .text_ellipsis()
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .text_color(rgb(palette.muted))
                                .child(description),
                        )
                    }),
            );
        let key = self
            .quick_key_control(action, if compact { 120. } else { 160. }, cx)
            .when(narrow, |s| s.flex_1().min_w(px(0.)));
        let tray = ActionList::tray_button(
            SharedString::from(format!("quick-tray-{tray_id}")),
            action.in_tray,
            cx,
        )
        .on_click(cx.listener(move |view, _, _, cx| {
            view.toggle_quick_action(&tray_id, true, cx);
        }));
        let more =
            ActionList::more_button(SharedString::from(format!("quick-more-{id}")), expanded, cx)
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.quick_actions
                        .rows
                        .expand((!expanded).then(|| id.clone()));
                    cx.notify();
                }));
        let controls = div()
            .flex()
            .items_center()
            .gap(gap)
            .flex_shrink_0()
            .when(narrow, |s| s.w_full().justify_end())
            .child(key)
            .child(tray)
            .child(more);
        let row = div()
            .w_full()
            .flex()
            .items_center()
            .gap(gap)
            .py(px(9.))
            .when(narrow, |s| s.flex_col().items_start())
            .child(title)
            .child(controls);
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .px(px(8.))
            .child(row)
            .when(expanded, |row| {
                row.child(self.action_details(action, width, cx))
            })
            .into_any_element()
    }

    fn action_details(&self, action: &QuickAction, width: f32, cx: &mut Context<Self>) -> Div {
        let palette = widgets::palette(cx);
        let surface = widgets::surface(cx);
        let id = action.id.clone();
        let builtin = action.is_builtin();
        let confirming = self.quick_actions.rows.confirming;
        let button = |key: &str, label: &'static str| {
            widgets::button(
                SharedString::from(format!("quick-{key}-{}", action.id)),
                label,
                ButtonKind::Secondary,
                palette,
                surface,
            )
            .h(px(28.))
            .px_2()
        };
        let mut options = div().flex().flex_wrap().gap_2();
        if confirming {
            options = options.child(
                button("cancel", tr!("取消", "Cancel")).on_click(cx.listener(|view, _, _, cx| {
                    view.quick_actions.rows.confirming = false;
                    cx.notify();
                })),
            );
        } else {
            let run_id = id.clone();
            let edit_id = id.clone();
            let enabled_id = id.clone();
            if action.enabled {
                options = options.child(button("run", tr!("立即运行", "Run now")).on_click(
                    cx.listener(move |view, _, _, cx| {
                        if view.quick_controls_ready(cx) {
                            view.stop_recording_hotkey();
                            view.status = crate::embedded_resident::dispatch_from_workspace(
                                &format!("quick:{run_id}"),
                            )
                            .err()
                            .unwrap_or_default();
                            cx.notify();
                        }
                    }),
                ));
            }
            options = options
                .child(button("edit", tr!("编辑流程", "Edit flow")).on_click(
                    cx.listener(move |view, _, _, cx| view.edit_quick_action(Some(&edit_id), cx)),
                ))
                .child(
                    button(
                        "enabled",
                        if action.enabled {
                            tr!("停用", "Disable")
                        } else {
                            tr!("启用", "Enable")
                        },
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.toggle_quick_action(&enabled_id, false, cx)
                    })),
                );
        }
        let label = match (builtin, confirming) {
            (true, true) => tr!("确认恢复", "Confirm reset"),
            (true, false) => tr!("恢复默认", "Reset"),
            (false, true) => tr!("确认删除", "Confirm deletion"),
            (false, false) => tr!("删除", "Delete"),
        };
        options = options.child(button("reset", label).on_click(cx.listener(
            move |view, _, _, cx| {
                if confirming {
                    view.quick_actions.rows.expand(None);
                    view.reset_or_delete_quick_action(&id, cx);
                } else {
                    view.quick_actions.rows.confirming = true;
                }
                cx.notify();
            },
        )));
        div()
            .flex()
            .flex_col()
            .gap_2()
            .pb_3()
            .child(widgets::note(action.recipe.summary(), palette))
            .when(
                !confirming && action.recipe.steps.contains(&Some(Step::QuickSave)),
                |d| {
                    d.child(
                        self.save_settings
                            .update(cx, |save, cx| save.quick_folder_row(width, cx)),
                    )
                },
            )
            .child(options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flow_captions_describe_each_preset_and_its_save_destination() {
        for preset in crate::quick_action::BUILTIN_PRESETS {
            let (icon, description) = flow_caption(preset.recipe);
            assert!(!matches!(icon, Icon::Sparkle), "{}", preset.id);
            assert!(!description.is_empty());
            assert_eq!(
                description.contains(tr!("默认文件夹", "default folder")),
                preset
                    .recipe
                    .steps_iter()
                    .any(|step| step == Step::QuickSave),
                "{}",
                preset.id,
            );
        }
    }

    #[test]
    fn flow_caption_follows_edits_to_the_save_preset() {
        let mut recipe = builtin_action("quick-save").unwrap().recipe;
        let (icon, direct) = flow_caption(recipe);
        assert!(matches!(icon, Icon::Save));
        recipe.edit = true;
        assert_ne!(flow_caption(recipe).1, direct);
        recipe.steps = [Some(Step::CopyImage), Some(Step::Pin), None];
        assert_eq!(flow_caption(recipe).1, SharedString::from(recipe.summary()));
    }

    #[test]
    fn action_rows_legacy_filter_clears_pending_confirmation() {
        let mut rows = ActionRows::default();
        rows.enter("quick-actions");
        assert!(!rows.flows_only);
        rows.expand(Some("copy".into()));
        rows.confirming = true;
        rows.enter("action-keys");
        assert!(rows.flows_only && rows.expanded.is_none() && !rows.confirming);
        rows.select(false);
        assert!(!rows.flows_only);
        rows.expand(Some("pin".into()));
        rows.confirming = true;
        rows.start_edit();
        assert!(rows.expanded.is_none() && !rows.confirming);
    }

    #[test]
    fn action_rows_keep_disabled_or_independently_bound_presets() {
        for id in ["capture", "ocr-copy"] {
            let mut action = builtin_action(id).unwrap();
            assert!(action.uses_main_entry());
            action.enabled = false;
            assert!(!action.uses_main_entry());
            action.enabled = true;
            action.hotkey = Some(HotkeySpec::from_key_name("F8", crate::hotkey::CTRL).unwrap());
            assert!(!action.uses_main_entry());
        }
    }
}
