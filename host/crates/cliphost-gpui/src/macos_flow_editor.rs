//! Editing is local until Save. Only a previously committed row can run.
use super::*;
use crate::macos_flows::{self as flows, Flow, Output, Plan, Profile};
use rustshot::quick_action::Source;

#[derive(Default)]
pub(super) struct State {
    pub(super) open: bool,
    edit: Option<Draft>,
    error: Option<&'static str>,
    epoch: u64,
    #[cfg(debug_assertions)]
    reply: Option<std::rc::Rc<std::cell::Cell<Option<Plan>>>>,
}

struct Draft {
    revision: u64,
    original: Option<Flow>,
    row: Flow,
    name: Entity<SearchInput>,
    letter: Entity<SearchInput>,
    modifiers: usize,
    plan: Plan,
    confirm_delete: bool,
}

#[derive(Clone, Copy)]
enum Change {
    Back,
    New,
    Edit(usize),
    Run(usize),
    Toggle(usize),
    Source(Source),
    Output(Output),
    Review,
    History,
    Enable,
    Menu,
    Mask(usize),
    Save,
    Cancel,
    Reset,
    Delete,
}

impl HomeSettingsPage {
    #[cfg(debug_assertions)]
    pub(in crate::settings) fn verify_capture_flow(
        &mut self,
        stage: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        assert!(cliphost_core::is_headless() && self.host.capture_enabled());
        match stage {
            0 => {
                self.flows.reply = Some(flows::install_fixture(cx));
                self.open_flows();
                self.change_flow(Change::New, 1, window, cx).unwrap();
                let draft = self.flows.edit.as_ref().unwrap();
                draft
                    .name
                    .update(cx, |f, cx| f.set_text("项目截图".into(), window, cx));
                draft
                    .letter
                    .update(cx, |f, cx| f.set_text("y".into(), window, cx));
                for option in [
                    Change::Source(Source::CurrentScreen),
                    Change::Output(Output::CopySavePin),
                    Change::History,
                    Change::Mask(1),
                ] {
                    self.change_flow(option, 1, window, cx).unwrap();
                }
            }
            1 => {
                self.change_flow(Change::Save, 1, window, cx).unwrap();
                let (revision, profile) = flows::snapshot(cx).unwrap();
                assert_eq!(revision, 2);
                let last = profile.rows.len() - 1;
                assert_eq!(profile.rows[last].name, "项目截图");
                assert_eq!(flows::chord(profile.rows[last].key).as_deref(), Some("⌃⌘Y"));
                assert!(self.change_flow(Change::Run(last), 1, window, cx).is_err());
                flows::dispatch(flows::FIRST + last as u32, 1, cx);
                assert!(self.flows.reply.as_ref().unwrap().get().is_none());
                self.change_flow(Change::Run(last), revision, window, cx)
                    .unwrap();
            }
            2 => {
                let result = self.flows.reply.as_ref().unwrap();
                assert_eq!(
                    result.take(),
                    Some(Plan {
                        source: Source::CurrentScreen,
                        output: Output::CopySavePin,
                        edit: true,
                        keep_history: false,
                    })
                );
                let n = flows::snapshot(cx).unwrap().1.rows.len();
                self.change_flow(Change::Toggle(n - 1), 2, window, cx)
                    .unwrap();
                flows::dispatch(flows::FIRST + n as u32 - 1, 3, cx);
                assert!(self.flows.reply.as_ref().unwrap().get().is_none());
                self.change_flow(Change::Edit(n - 1), 3, window, cx)
                    .unwrap();
                for _ in 0..2 {
                    self.change_flow(Change::Delete, 3, window, cx).unwrap();
                }
                assert_eq!(flows::snapshot(cx).unwrap().1, Profile::default());
                self.change_flow(Change::Back, 4, window, cx).unwrap();
            }
            _ => panic!("unknown flow check"),
        }
        cx.notify();
    }

    pub(super) fn open_flows(&mut self) {
        if !self.host.capture_enabled() || self.switching_capture {
            return;
        }
        self.flows.open = true;
        self.flows.error = None;
        self.flows.epoch = self.flows.epoch.wrapping_add(1);
    }

    fn edit_flow(
        &mut self,
        revision: u64,
        original: Option<Flow>,
        row: Flow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        let t = self.tokens.theme(self.dark);
        let palette = self.palette.unwrap_or_else(|| SettingsPalette::new(t));
        let mut input = |text: String, placeholder: &'static str| {
            cx.new(|cx| {
                let mut field = SearchInput::new(window, cx);
                field.set_colors(
                    InputColors {
                        background: gpui::transparent_black(),
                        foreground: color(&t.text),
                        placeholder: color(&t.text_muted),
                        border: palette.control_border,
                        selection: color(&t.tab_active),
                        caret: color(&t.accent),
                    },
                    cx,
                );
                field.set_metrics(30., 13., 8., cx);
                field.set_double_click_clears(false);
                field.set_placeholder(placeholder, cx);
                field.set_text(text, window, cx);
                field
            })
        };
        let i = row.key.saturating_sub(1) as usize;
        let letter = if row.key == 0 {
            String::new()
        } else {
            (flows::KEYS.as_bytes()[i % 36] as char).to_string()
        };
        self.flows.edit = Some(Draft {
            revision,
            original,
            plan: row.plan().ok_or_else(flows::invalid)?,
            name: input(row.title().to_owned(), tr("流程名称", "Action name")),
            letter: input(letter, tr("留空", "None")),
            modifiers: i / 36,
            row,
            confirm_delete: false,
        });
        Ok(())
    }

    fn change_flow(
        &mut self,
        change: Change,
        revision: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        use Change::*;
        if matches!(change, Back | Cancel) {
            self.flows.edit = None;
            self.flows.open = !matches!(change, Back);
            return Ok(());
        }
        let (current, profile) = flows::snapshot(cx)?;
        if current != revision {
            return Err(flows::invalid());
        }
        let at = |i| profile.rows.get(i).cloned().ok_or_else(flows::invalid);
        if self.flows.edit.is_none() {
            return match change {
                New => self.edit_flow(
                    revision,
                    None,
                    profile.new_action().ok_or_else(|| {
                        tr(
                            "最多新建 51 个自定义流程。",
                            "Up to 51 custom actions are supported.",
                        )
                    })?,
                    window,
                    cx,
                ),
                Edit(i) => {
                    let old = at(i)?;
                    self.edit_flow(revision, Some(old.clone()), old, window, cx)
                }
                Toggle(i) => {
                    let old = at(i)?;
                    let row = Flow {
                        enabled: !old.enabled,
                        ..old.clone()
                    };
                    flows::apply(profile.revised(Some(&old), Some(row))?, current, cx)?;
                    Ok(())
                }
                Run(i) => {
                    flows::run(i, revision, cx);
                    Ok(())
                }
                _ => Err(flows::invalid()),
            };
        }
        let draft = self.flows.edit.as_mut().unwrap();
        if draft.revision != current {
            return Err(flows::invalid());
        }
        if draft.name.read(cx).is_composing() || draft.letter.read(cx).is_composing() {
            return Err(tr("请先完成文字输入。", "Finish composing text first."));
        }
        if !matches!(change, Delete) {
            draft.confirm_delete = false;
        }
        match change {
            Source(source) => draft.plan.source = source,
            Output(output) => {
                if output.recognition() != draft.plan.output.recognition() {
                    draft.plan.keep_history = !output.recognition();
                }
                draft.plan.output = output;
            }
            Review => draft.plan.edit = !draft.plan.edit,
            History if draft.plan.output.saves() => {
                draft.plan.keep_history = !draft.plan.keep_history
            }
            Enable => draft.row.enabled = !draft.row.enabled,
            Menu => draft.row.menu = !draft.row.menu,
            Mask(i) if i < flows::MASKS.len() => draft.modifiers = i,
            Reset => {
                let row = draft.row.preset().ok_or_else(flows::invalid)?;
                let old = draft.original.clone();
                return self.edit_flow(current, old, row, window, cx);
            }
            Delete if !draft.confirm_delete => draft.confirm_delete = true,
            Save | Delete => {
                let change = if matches!(change, Delete) {
                    None
                } else {
                    let mut row = draft.row.clone();
                    let name = draft.name.read(cx).text().trim();
                    if row.title() != name {
                        row.name = name.to_owned();
                    }
                    let letter = draft.letter.read(cx).text().trim();
                    row.key = if letter.is_empty() {
                        0
                    } else {
                        let m = draft.modifiers;
                        let flags = gpui::Modifiers {
                            platform: true,
                            alt: m % 3 != 1,
                            control: m % 3 != 0,
                            shift: m >= 3,
                            ..Default::default()
                        };
                        flows::key_code(letter, &flags).ok_or_else(|| {
                            tr("按键请填写一个英文字母或数字。", "Use one letter or digit.")
                        })?
                    };
                    row.code = draft.plan.recipe().pack().map_err(|_| flows::invalid())?;
                    Some(row)
                };
                let next = profile.revised(draft.original.as_ref(), change)?;
                flows::apply(next, current, cx)?;
                self.flows.edit = None;
            }
            _ => return Err(flows::invalid()),
        }
        Ok(())
    }

    pub(super) fn flow_page(&self, t: &ThemeTokens, p: SettingsPalette, cx: &Context<Self>) -> Div {
        use Change::*;
        let session = flows::snapshot(cx);
        let revision = session.as_ref().map_or(0, |(r, _)| *r);
        let epoch = self.flows.epoch;
        let feature = crate::macos_capture_feature::epoch();
        let ink = color(&t.text);
        let muted = color(&t.text_secondary);
        let accent = color(&t.accent);
        let active = self.active && !self.leave_locked && !self.switching_capture;
        let button = |id: String, label: &'static str, selected: bool, action: Change| {
            self.button(format!("flow-{epoch}-{id}"), label, t, p)
                .when(selected, |b| {
                    b.bg(p.selected)
                        .border_color(p.selected_border)
                        .text_color(accent)
                })
                .when(active, |b| {
                    b.on_click(cx.listener(move |this, _, window, cx| {
                        if !this.active
                            || this.leave_locked
                            || this.switching_capture
                            || !this.flows.open
                            || this.flows.epoch != epoch
                            || !window.is_window_active()
                            || !this.host.capture_enabled()
                            || !crate::macos_capture_feature::current(feature)
                        {
                            return;
                        }
                        let err = this.change_flow(action, revision, window, cx).err();
                        this.flows.epoch = this.flows.epoch.wrapping_add(1);
                        this.flows.error = err;
                        cx.notify();
                    }))
                })
        };
        let line = || div().w_full().flex().flex_wrap().items_center().gap(px(6.));
        let caption = |label: &'static str| div().text_size(px(12.)).text_color(muted).child(label);
        let text = |value: String| {
            div()
                .min_w_0()
                .text_size(px(13.))
                .text_color(ink)
                .child(value)
        };
        let head = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("截图动作流程", "Capture actions")),
            )
            .child(if self.flows.edit.is_some() {
                button(
                    "cancel".into(),
                    tr("取消编辑", "Cancel edit"),
                    false,
                    Cancel,
                )
            } else {
                button(
                    "back".into(),
                    tr("返回工作台", "Back to workspace"),
                    false,
                    Back,
                )
            });
        let mut page = div()
            .flex_none()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(12.))
            .text_color(ink)
            .child(head);
        if let Some(error) = self.flows.error {
            page = page.child(widgets::note(error, p).text_color(color(&t.error)));
        }
        let Ok((_, profile)) = session else {
            return page.child(widgets::note(
                tr(
                    "当前会话无法载入截图流程。原有设置已保留。",
                    "Capture actions are unavailable. Existing settings were kept.",
                ),
                p,
            ));
        };
        let s = &self.tokens.settings;
        if let Some(draft) = &self.flows.edit {
            let plan = draft.plan;
            let group = |label: &'static str| {
                widgets::row(true, false, s)
                    .gap(px(8.))
                    .child(caption(label))
            };
            let toggle = |id: &'static str, label: &'static str, on: bool, action| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(button(id.into(), label, on, action))
                    .child(caption(if on {
                        tr("开", "On")
                    } else {
                        tr("关", "Off")
                    }))
            };
            let summary = widgets::row(true, false, s)
                .gap(px(8.))
                .child(div().w_full().h(px(32.)).child(draft.name.clone()))
                .child(text(plan.summary()).text_color(accent));
            let sources = [
                rustshot::quick_action::Source::Region,
                rustshot::quick_action::Source::CurrentScreen,
                rustshot::quick_action::Source::LastRegion,
            ];
            let source = group(tr("采集范围", "Capture source"))
                .child(
                    line().children(sources.into_iter().enumerate().map(|(i, value)| {
                        button(
                            format!("source-{i}"),
                            value.label(),
                            plan.source == value,
                            Source(value),
                        )
                    })),
                )
                .child(toggle(
                    "edit-first",
                    tr("先标注再完成", "Edit before output"),
                    plan.edit,
                    Review,
                ));
            let mut output = group(tr("完成时执行", "Output steps"));
            for recognition in [false, true] {
                output = output.child(
                    line().children(
                        flows::Output::ALL
                            .into_iter()
                            .enumerate()
                            .filter(|(_, value)| value.recognition() == recognition)
                            .map(|(i, value)| {
                                button(
                                    format!("out-{i}"),
                                    value.label(),
                                    plan.output == value,
                                    Output(value),
                                )
                            }),
                    ),
                );
            }
            if plan.output.saves() {
                output = output.child(toggle(
                    "history",
                    tr("沿用图库设置", "Follow gallery setting"),
                    plan.keep_history,
                    History,
                ));
            }
            if plan.output.recognition() {
                output = output.child(widgets::note(
                    tr(
                        "内置识别在本机完成。扫码打开前会先显示网址供核对。",
                        "Recognition runs locally. Review a scanned address before opening it.",
                    ),
                    p,
                ));
            }
            let keys = group(tr("全局快捷键","Global shortcut"))
                .child(line().children(flows::MASKS.iter().enumerate().map(|(i,label)| {
                    button(format!("mod-{i}"),*label,draft.modifiers==i,Mask(i))
                })).child(div().w(px(80.)).h(px(32.)).child(draft.letter.clone())))
                .child(widgets::note(tr("选择组合键，填写一个英文字母或数字。清空按键即可取消绑定。需要开启本次全局快捷键。",
                    "Choose modifiers and enter a letter or digit. Clear the field to unbind. Enable global shortcuts for this session."),p));
            let options = widgets::row(false, false, s)
                .flex_wrap()
                .gap(px(18.))
                .child(toggle(
                    "enable",
                    tr("启用流程", "Enabled"),
                    draft.row.enabled,
                    Enable,
                ))
                .child(toggle(
                    "tray",
                    tr("在菜单栏显示", "Show in menu bar"),
                    draft.row.menu,
                    Menu,
                ));
            let card = widgets::card(
                vec![
                    summary.into_any_element(),
                    source.into_any_element(),
                    output.into_any_element(),
                    keys.into_any_element(),
                    options.into_any_element(),
                ],
                s,
                p,
            );
            let mut save = line().justify_end();
            if draft.original.is_some() {
                save = if draft.row.preset().is_some() {
                    save.child(button(
                        "reset".into(),
                        tr("恢复预设", "Reset preset"),
                        false,
                        Reset,
                    ))
                } else {
                    save.child(
                        button(
                            "delete".into(),
                            if draft.confirm_delete {
                                tr("确认删除", "Confirm removal")
                            } else {
                                tr("删除流程", "Delete action")
                            },
                            false,
                            Delete,
                        )
                        .text_color(color(&t.error)),
                    )
                };
            }
            return page.child(card).child(save.child(button(
                "save".into(),
                tr("保存流程", "Save action"),
                true,
                Save,
            )));
        }
        page = page.child(
            line()
                .child(button(
                    "new".into(),
                    tr("＋ 新建自定义流程", "＋ New action"),
                    true,
                    New,
                ))
                .child(caption(tr(
                    "启停和编辑仅影响这里的流程。",
                    "Changes apply to actions listed here.",
                ))),
        );
        for builtin in [false, true] {
            let rows: Vec<_> = profile
                .rows
                .iter()
                .enumerate()
                .filter(|(_, row)| row.preset().is_some() == builtin)
                .map(|(i, row)| {
                    let mut title =
                        line().child(text(row.title().to_owned()).font_weight(FontWeight::MEDIUM));
                    if let Some(shortcut) = flows::chord(row.key) {
                        title = title.child(text(shortcut).text_color(accent));
                    }
                    if row.menu && row.enabled {
                        title = title.child(caption(tr("菜单栏", "Menu bar")));
                    }
                    let info = div()
                        .flex_1()
                        .min_w(px(170.))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(title)
                        .child(
                            text(row.plan().map_or_else(String::new, Plan::summary))
                                .text_color(muted),
                        );
                    widgets::row(false, false, s)
                        .flex_wrap()
                        .gap(px(8.))
                        .child(info)
                        .child(button(
                            format!("toggle-{i}"),
                            if row.enabled {
                                tr("停用", "Disable")
                            } else {
                                tr("启用", "Enable")
                            },
                            false,
                            Toggle(i),
                        ))
                        .child(button(
                            format!("edit-{i}"),
                            tr("编辑", "Edit"),
                            false,
                            Edit(i),
                        ))
                        .when(row.enabled, |r| {
                            r.child(button(format!("run-{i}"), tr("运行", "Run"), true, Run(i)))
                        })
                        .into_any_element()
                })
                .collect();
            if !rows.is_empty() {
                page = page.child(
                    widgets::section(
                        if builtin {
                            tr("内置流程", "Built-in actions")
                        } else {
                            tr("自定义流程", "Custom actions")
                        },
                        s,
                        t,
                    )
                    .child(widgets::card(rows, s, p)),
                );
            }
        }
        page
    }
}
