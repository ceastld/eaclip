//! 嵌入式动作列表。宿主提供内置分组，流程行直接复用录入、冲突检查和保存逻辑。
use super::*;
use crate::{settings_widgets::hint as tip, toolbar_icons::Icon};
use gpui::{AnyView, Div, ScrollHandle, Stateful};

#[derive(Default)]
pub(crate) struct ActionRows {
    pub(crate) header: Option<AnyView>,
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

// 组合键使用文本，长键位可悬停查看全名，右侧始终留出清除按钮。
pub(super) fn shortcut_field(
    id: SharedString,
    keys: Option<Vec<String>>,
    recording: bool,
    width: f32,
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
        tr!("点击设置", "Set shortcut").to_owned()
    };
    div()
        .id(id)
        .w(px(width))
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
                .truncate()
                .text_center()
                .child(label),
        )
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

    pub(crate) fn embedded_action_rows(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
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
        if state.header.is_some() {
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
        if let Some(header) = state.header.as_ref().filter(|_| !state.flows_only) {
            // 宿主录入框会消费按下事件，必须在捕获阶段先释放当前流程的输入钩子。
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .capture_any_mouse_down(cx.listener(|view, _, _, cx| {
                        if view.recording_hotkey {
                            view.stop_recording_hotkey();
                            view.status.clear();
                            cx.notify();
                        }
                    }))
                    .child(header.clone()),
            );
        }
        let mut actions = Vec::new();
        let mut shared = Vec::new();
        for action in &self.quick_actions.store.actions {
            if action.uses_main_entry() {
                shared.push(action);
            } else {
                actions.push(self.action_row(action, width, cx));
            }
        }
        let mut section = widgets::section(tr!("动作流程", "Action flows"), palette)
            .track_focus(&self.hotkey_focus)
            .on_key_down(cx.listener(Self::record_hotkey))
            .when(!actions.is_empty(), |section| {
                section.child(widgets::card(surface, actions))
            });
        if !shared.is_empty() {
            let expanded = state.show_shared;
            section = section.child(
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
                section = section.child(widgets::card(
                    surface,
                    shared.into_iter().map(|action| {
                        let id = action.id.clone();
                        widgets::row(
                            action.label().to_owned(),
                            Some(action.recipe.summary().into()),
                            palette,
                        )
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
        body.child(section).into_any_element()
    }

    fn action_row(&self, action: &QuickAction, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let palette = widgets::palette(cx);
        let surface = widgets::surface(cx);
        let compact = width < 520.;
        let narrow = width < 358.;
        let gap = px(if compact { 6. } else { 10. });
        let id = action.id.clone();
        let expanded = self.quick_actions.rows.expanded.as_deref() == Some(&id);
        let tray_id = id.clone();
        let enabled = action.enabled;
        let title = div()
            .id(SharedString::from(format!("quick-label-{id}")))
            .when(narrow, |s| s.w(px((width - 34.).max(120.))))
            .when(!narrow, |s| s.flex_1())
            .min_w(px(0.))
            .truncate()
            .text_size(px(14.))
            .when(!enabled, |s| s.text_color(rgb(palette.muted)))
            .child(action.label().to_owned())
            .tooltip(tip(format!(
                "{} · {}",
                action.label(),
                action.recipe.summary()
            )));
        let key = self.quick_key_control(action, if compact { 120. } else { 160. }, cx);
        let tray = widgets::chip(
            SharedString::from(format!("quick-tray-{tray_id}")),
            tr!("托盘", "Tray"),
            action.in_tray,
            palette,
            surface,
        )
        .w(px(56.))
        .h(px(30.))
        .justify_center()
        .tooltip(tip(if action.in_tray {
            tr!("从托盘菜单隐藏", "Hide from tray menu")
        } else {
            tr!("在托盘菜单显示", "Show in tray menu")
        }))
        .on_click(cx.listener(move |view, _, _, cx| {
            view.toggle_quick_action(&tray_id, true, cx);
        }));
        let more = widgets::icon_button(
            SharedString::from(format!("quick-more-{id}")),
            if expanded {
                Icon::ChevronUp
            } else {
                Icon::More
            },
            true,
            palette,
        )
        .size(px(30.))
        .tooltip(tip(if expanded {
            tr!("收起", "Collapse")
        } else {
            tr!("更多", "More")
        }))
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
            .when(narrow, |s| s.flex_col().items_start().py_2())
            .when(!narrow, |s| s.h(px(49.)))
            .child(title)
            .when(!enabled, |s| {
                s.child(widgets::note(tr!("已停用", "Disabled"), palette))
            })
            .child(controls);
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .px(px(7.))
            .child(row)
            .when(expanded, |row| row.child(self.action_details(action, cx)))
            .into_any_element()
    }

    fn action_details(&self, action: &QuickAction, cx: &mut Context<Self>) -> Div {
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
            .child(options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
