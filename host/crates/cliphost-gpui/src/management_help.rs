//! A local help launcher. Long-form guides and illustrated release history
//! stay on the website. No network access is needed to render this page.
use super::*;
use crate::settings::{onboarding, settings_widgets as widgets};
use gpui::{img, Div, FocusHandle, KeyDownEvent, Stateful};

pub(crate) const CHANGELOG_URL: &str = "https://clip.alinko.cc/docs/changelog/";
pub(crate) const PROJECT_URL: &str = "https://github.com/ceastld/eaclip";
pub(crate) const FEEDBACK_URL: &str = "https://github.com/ceastld/eaclip/issues";
pub(crate) const SITE_URL: &str = "https://clip.alinko.cc/";
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Panel {
    Main,
    Commands,
    Support,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Link(&'static str),
    Show(Panel),
    Guide,
    Version,
    Referral,
}
use Action::*;
use Panel::*;

const PROJECT: Action = Link(PROJECT_URL);
const HISTORY: Action = Link(CHANGELOG_URL);
const DOCS: Action = Link("https://clip.alinko.cc/docs/");
const KEYS: Action = Link("https://clip.alinko.cc/docs/hotkeys/");
const FAQ: Action = Link("https://clip.alinko.cc/docs/faq/");
const FEEDBACK: Action = Link(FEEDBACK_URL);
const SITE: Action = Link(SITE_URL);
const COMMANDS_DOC: Action = Link("https://www.wolai.com/rU43LqAXtZ8xDBNHxtKGni");
const AUTHOR: Action = Link("https://getquicker.net/User/Actions/113342-Cea");
const EMAIL: Action = Link("mailto:1950946176@qq.com");
const GROUP: Action = Link("https://qm.qq.com/q/cYbl1b5I9q");

impl Panel {
    fn actions(self) -> &'static [Action] {
        match self {
            Main => &[
                PROJECT,
                HISTORY,
                Version,
                Guide,
                DOCS,
                KEYS,
                FAQ,
                Show(Commands),
                FEEDBACK,
                SITE,
                Show(Support),
            ],
            Commands => &[Show(Main), COMMANDS_DOC],
            Support => &[Show(Main), AUTHOR, EMAIL, GROUP, Referral],
        }
    }
}

pub(super) struct HelpState {
    panel: Panel,
    focus: Vec<FocusHandle>,
    selected_command: String,
    tab_focus: FocusHandle,
    copied: Option<String>,
    copy_generation: u64,
    search_placeholder: Option<String>,
}

impl HelpState {
    pub(super) fn new(cx: &mut Context<ManagementPage>) -> Self {
        Self {
            panel: Main,
            focus: Main.actions().iter().map(|_| cx.focus_handle()).collect(),
            selected_command: "paste".into(),
            tab_focus: cx.focus_handle(),
            copied: None,
            copy_generation: 0,
            search_placeholder: None,
        }
    }
}

pub(crate) fn version_info() -> String {
    let build = if cfg!(debug_assertions) {
        "Debug"
    } else {
        "Release"
    };
    format!(
        "EaClip {VERSION} · {} {} · Rust + GPUI · {build}",
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

impl ManagementPage {
    pub(crate) fn show_help_result(
        &mut self,
        commands: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if commands {
            self.activate_help(Show(Commands), window, cx);
        } else {
            // Reveal the guide tile without starting onboarding on a search click.
            self.message = None;
            self.help.panel = Main;
            if let Some(index) = Main.actions().iter().position(|action| *action == Guide) {
                self.help.focus[index].focus(window);
            }
            cx.notify();
        }
    }

    pub(crate) fn help_focus_handles(&self, cx: &App) -> Vec<FocusHandle> {
        let mut handles = self.help.focus[..self.help.panel.actions().len()].to_vec();
        if self.help.panel == Commands {
            handles.extend([
                self.command_search.read(cx).focus_handle(),
                self.help.tab_focus.clone(),
            ]);
        }
        handles
    }

    fn activate_help(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if self.data_leave_locked {
            return;
        }
        self.message = None;
        match action {
            Link(uri) => self.open_target(uri.into(), true, window, cx),
            Guide => {
                if let Err(error) = onboarding::open(self.host.clone(), false, cx) {
                    self.message = Some((true, error));
                }
            }
            Show(panel) => {
                let previous = self.help.panel;
                self.help.panel = panel;
                let index = panel
                    .actions()
                    .iter()
                    .position(|a| *a == Show(previous))
                    .unwrap_or(0);
                self.help.focus[index].focus(window);
            }
            Version => copy(
                self,
                "version".into(),
                version_info(),
                Duration::from_secs(2),
                cx,
            ),
            Referral => copy(
                self,
                "referral".into(),
                "113342-5249".into(),
                Duration::from_secs(2),
                cx,
            ),
        }
        cx.notify();
    }
}

struct HelpView<'a, 'b> {
    page: &'a ManagementPage,
    t: &'a ThemeTokens,
    p: SettingsPalette,
    compact: bool,
    cx: &'a Context<'b, ManagementPage>,
}

impl HelpView<'_, '_> {
    fn control(&self, action: Action) -> Stateful<Div> {
        let help = &self.page.help;
        let index = help
            .panel
            .actions()
            .iter()
            .position(|a| *a == action)
            .expect("visible help action");
        let p = self.p;
        div()
            .id(("help-action", index))
            .track_focus(&help.focus[index])
            .flex()
            .items_center()
            .gap(px(6.))
            .border_1()
            .border_color(p.control_border)
            .rounded(px(7.))
            .min_h(px(32.))
            .px(px(10.))
            .bg(p.control)
            .text_size(px(12.))
            .focus(move |s| s.border_color(p.focus_border))
            .when(self.page.data_leave_locked, |el| el.opacity(0.5))
            .when(!self.page.data_leave_locked, |el| {
                el.cursor_pointer()
                    .hover(move |s| s.bg(p.control_hover))
                    .on_click(self.cx.listener(move |page, _, window, cx| {
                        page.activate_help(action, window, cx)
                    }))
                    .on_key_down(
                        self.cx
                            .listener(move |page, event: &KeyDownEvent, window, cx| {
                                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                    window.prevent_default();
                                    cx.stop_propagation();
                                    page.activate_help(action, window, cx);
                                }
                            }),
                    )
            })
    }

    fn button(&self, action: Action, label: &'static str) -> Stateful<Div> {
        self.control(action)
            .child(label)
            .when(matches!(action, Link(_)), |el| el.child(self.arrow()))
    }

    fn arrow(&self) -> Div {
        div()
            .text_color(color(&self.t.text_muted))
            .text_size(px(12.))
            .child("↗")
    }

    fn icon(&self, name: &str, size: f32) -> impl IntoElement {
        svg()
            .path(
                self.page
                    .tokens
                    .icons
                    .get(name)
                    .cloned()
                    .unwrap_or_default(),
            )
            .size(px(size))
            .flex_none()
            .text_color(color(&self.t.accent))
    }

    fn tile(
        &self,
        action: Action,
        icon: &str,
        title: &'static str,
        detail: &'static str,
    ) -> Stateful<Div> {
        let p = self.p;
        self.control(action)
            .flex_1()
            .min_w_0()
            .min_h(px(if self.compact { 42. } else { 60. }))
            .py(px(9.))
            .px(px(12.))
            .gap(px(10.))
            .rounded(px(self.page.tokens.settings.card_radius))
            .border_color(p.card_border)
            .bg(p.card)
            .child(self.icon(icon, 18.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .when(!self.compact, |el| {
                        el.child(widgets::description(p).child(detail))
                    }),
            )
            .when(self.compact, |el| {
                el.tooltip(crate::settings::settings_help(
                    detail.into(),
                    self.t.clone(),
                ))
            })
            .when(matches!(action, Link(_)), |el| el.child(self.arrow()))
            .when(!matches!(action, Link(_)), |el| {
                el.child(self.icon("chevron-right", 12.))
            })
    }

    fn main(&self) -> Div {
        let s = &self.page.tokens.settings;
        let t = self.t;
        let core = widgets::row(true, false, s).gap(px(10.))
            .child(div().flex().items_center().gap(px(10.))
                .child(self.icon("clipboard", 30.))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.))
                    .child(div().flex().items_center().gap(px(8.))
                        .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child("EaClip"))
                        .child(widgets::description(self.p).child(format!("v{VERSION}"))))
                    .child(widgets::description(self.p).child(tr(
                        "开源的 Windows 剪贴板管理器，支持历史搜索、收藏和跨设备互传。",
                        "An open-source Windows clipboard manager for search, favorites and device transfers.")))))
            .child(actions()
                .child(self.button(PROJECT, tr("项目源码", "Source code")))
                .child(self.button(HISTORY, tr("更新记录", "Update history")))
                .child(self.button(Version, if self.page.help.copied.as_deref() == Some("version") {
                    tr("已复制", "Copied")
                } else { tr("复制版本信息", "Copy version info") })));
        let pair = |a: Stateful<Div>, b: Stateful<Div>| div().flex().gap(px(8.)).child(a).child(b);
        let tools = widgets::section(tr("使用帮助", "Help"), s, t)
            .child(pair(
                self.tile(
                    Guide,
                    "play",
                    tr("首次使用引导", "Getting started"),
                    tr("设置快捷键、隐藏和粘贴方式", "Shortcuts, hiding and pasting"),
                ),
                self.tile(
                    DOCS,
                    "file",
                    tr("使用文档", "User guide"),
                    tr("查看功能和设置说明", "Features and settings"),
                ),
            ))
            .child(pair(
                self.tile(
                    KEYS,
                    "keyboard",
                    tr("快捷键", "Shortcuts"),
                    tr("查找按键和鼠标操作", "Keyboard and mouse controls"),
                ),
                self.tile(
                    FAQ,
                    "search",
                    tr("常见问题", "Troubleshooting"),
                    tr("排查启动、复制和粘贴问题", "Startup, copy and paste issues"),
                ),
            ))
            .child(pair(
                self.tile(
                    Show(Commands),
                    "code",
                    tr("命令速查", "Commands"),
                    tr("搜索并复制命令示例", "Find and copy examples"),
                ),
                self.tile(
                    FEEDBACK,
                    "edit",
                    tr("问题反馈", "Give feedback"),
                    tr(
                        "报告问题或提出功能建议",
                        "Report a bug or request a feature",
                    ),
                ),
            ));
        div()
            .flex()
            .flex_col()
            .gap(px(if self.compact { 12. } else { 18. }))
            .child(
                widgets::section(tr("软件核心", "Project"), s, t).child(widgets::card(
                    [core.into_any_element()],
                    s,
                    self.p,
                )),
            )
            .child(tools)
            .child(
                actions()
                    .child(self.button(SITE, tr("官网", "Website")))
                    .child(self.button(Show(Support), tr("联系与支持作者", "Contact & support"))),
            )
    }

    fn back(&self, title: &'static str) -> Div {
        actions()
            .child(self.button(Show(Main), tr("‹ 返回帮助", "‹ Back to Help")))
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
    }

    fn support(&self) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(self.back(tr("联系与支持作者", "Contact & support")))
            .child(
                actions()
                    .child(self.button(AUTHOR, tr("Cea 分享的动作", "Cea’s actions")))
                    .child(self.button(EMAIL, "1950946176@qq.com"))
                    .child(self.button(GROUP, tr("加入 QQ 群 1138261231", "QQ group 1138261231"))),
            )
            .child(
                actions()
                    .child(tr("Quicker 推荐码", "Quicker referral code"))
                    .child("113342-5249")
                    .child(self.button(
                        Referral,
                        if self.page.help.copied.as_deref() == Some("referral") {
                            tr("已复制", "Copied")
                        } else {
                            tr("复制", "Copy")
                        },
                    )),
            )
            .child(
                widgets::section(
                    tr("赞赏", "Support the author"),
                    &self.page.tokens.settings,
                    self.t,
                )
                .child(
                    div().flex().flex_wrap().gap(px(12.)).children(
                        [
                            (self.page.alipay.clone(), tr("支付宝", "Alipay")),
                            (self.page.wepay.clone(), tr("微信", "WeChat")),
                        ]
                        .into_iter()
                        .map(|(image, label)| {
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(5.))
                                .child(img(image).w(px(168.)).h(px(168.)))
                                .child(label)
                        }),
                    ),
                ),
            )
    }
}

fn actions() -> Div {
    div().flex().flex_wrap().items_center().gap(px(8.))
}

fn matches_command(item: &Value, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    ["command", "label", "description"].into_iter().any(|key| {
        item[key]
            .as_str()
            .is_some_and(|value| value.to_lowercase().contains(&query))
    }) || item["exampleSections"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|section| {
            section["title"]
                .as_str()
                .is_some_and(|title| title.to_lowercase().contains(&query))
                || section["rows"].as_array().into_iter().flatten().any(|row| {
                    ["line", "hint"].into_iter().any(|key| {
                        row[key]
                            .as_str()
                            .is_some_and(|value| value.to_lowercase().contains(&query))
                    })
                })
        })
}
fn copy(
    page: &mut ManagementPage,
    id: String,
    text: String,
    duration: Duration,
    cx: &mut Context<ManagementPage>,
) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    page.help.copy_generation = page.help.copy_generation.wrapping_add(1);
    let generation = page.help.copy_generation;
    let lifetime = page.generation;
    page.help.copied = Some(id);
    cx.spawn(async move |this, cx| {
        Timer::after(duration).await;
        let _ = this.update(cx, |page, cx| {
            if page.page == "docs"
                && page.generation == lifetime
                && page.help.copy_generation == generation
            {
                page.help.copied = None;
                cx.notify();
            }
        });
    })
    .detach();
    cx.notify();
}
fn command_view(
    page: &ManagementPage,
    t: &ThemeTokens,
    cx: &mut Context<ManagementPage>,
) -> AnyElement {
    let mut root = rsx! {
        <div flex flex_col gap={px(10.)}>
            {page.command_search.clone()}
        </div>
    };
    let items = match &page.catalogue {
        Ok(items) => items
            .iter()
            .filter(|item| matches_command(item, &page.query))
            .cloned()
            .collect::<Vec<_>>(),
        Err(error) => {
            return root
                .child(div().text_color(color(&t.error)).child(error.clone()))
                .into_any_element()
        }
    };
    let Some(selected) = items
        .iter()
        .find(|item| item["command"] == page.help.selected_command)
        .or_else(|| items.first())
    else {
        return root
            .child(tr("无匹配命令。", "No matching commands."))
            .into_any_element();
    };
    let selected_id = super::string(selected, "command");
    let keyboard_items = items
        .iter()
        .map(|item| super::string(item, "command"))
        .collect::<Vec<_>>();
    let tabs = div()
        .track_focus(&page.help.tab_focus)
        .flex()
        .flex_wrap()
        .gap(px(5.))
        .on_key_down(cx.listener(move |page, event: &gpui::KeyDownEvent, _, cx| {
            let step = match event.keystroke.key.as_str() {
                "right" => 1,
                "left" => keyboard_items.len().saturating_sub(1),
                _ => return,
            };
            let at = keyboard_items
                .iter()
                .position(|id| id == &page.help.selected_command)
                .unwrap_or(0);
            page.help.selected_command = keyboard_items[(at + step) % keyboard_items.len()].clone();
            cx.stop_propagation();
            cx.notify();
        }))
        .children(items.iter().map(|item| {
            let id = super::string(item, "command");
            page.button(
                format!("doc-cmd-tab-{id}"),
                super::string(item, "label"),
                true,
                t,
            )
            .when(id == selected_id, |tab| tab.bg(color(&t.tab_active)))
            .on_click(cx.listener(move |page, _, window, cx| {
                page.help.selected_command = id.clone();
                page.help.tab_focus.focus(window);
                cx.notify();
            }))
        }));
    root = root
        .child(tabs)
        .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
            "{} · {}",
            super::string(selected, "label"),
            selected_id
        )))
        .child(super::string(selected, "description"));
    for (si, section) in selected["exampleSections"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let title = super::string(section, "title");
        if !title.is_empty() {
            root = root.child(div().font_weight(FontWeight::SEMIBOLD).child(title));
        }
        for (ri, row) in section["rows"].as_array().into_iter().flatten().enumerate() {
            let line = super::string(row, "line");
            let text = line.clone();
            let key = format!("command:{selected_id}:{si}:{ri}");
            let copy_key = key.clone();
            root = root.child(rsx! {
                <div flex items_start gap={px(8.)} border_1
                    border_color={color(&t.border_secondary)} rounded={px(6.)} p={px(9.)}>
                    <div flex_1 min_w_0 flex flex_col gap={px(4.)}>
                        <div font_family={"Consolas"}>{line}</div>
                        <div text_color={color(&t.text_secondary)}>
                            {super::string(row, "hint")}
                        </div>
                    </div>
                    {page.button(
                        format!("copy:{key}"),
                        if page.help.copied.as_ref() == Some(&key) {
                            tr("已复制", "Copied")
                        } else {
                            tr("复制", "Copy")
                        },
                        true,
                        t,
                    )
                    .on_click(cx.listener(move |page, _, _, cx| {
                        copy(
                            page,
                            copy_key.clone(),
                            text.clone(),
                            Duration::from_millis(2000),
                            cx,
                        )
                    }))}
                </div>
            });
        }
    }
    root.into_any_element()
}
pub(super) fn render(
    page: &mut ManagementPage,
    window: &mut Window,
    cx: &mut Context<ManagementPage>,
) -> AnyElement {
    let placeholder = tr("搜索命令、名称或说明…", "Search commands…").to_string();
    if page.help.panel == Commands && page.help.search_placeholder.as_ref() != Some(&placeholder) {
        page.help.search_placeholder = Some(placeholder.clone());
        let lifetime = page.generation;
        let weak = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = weak.update(cx, |page, cx| {
                if page.page == "docs"
                    && page.generation == lifetime
                    && page.help.search_placeholder.as_ref() == Some(&placeholder)
                {
                    page.command_search
                        .update(cx, |input, cx| input.set_placeholder(placeholder, cx));
                }
            });
        });
    }
    let t = page.tokens.theme(page.dark).clone();
    let p = page
        .data_palette
        .unwrap_or_else(|| SettingsPalette::new(&t));
    let s = &page.tokens.settings;
    let compact = widgets::row_width(f32::from(window.viewport_size().width), s) < 430.;
    let view = HelpView {
        page,
        t: &t,
        p,
        compact,
        cx,
    };
    let (id, content) = match page.help.panel {
        Main => ("help-main", view.main()),
        Support => ("help-support", view.support()),
        Commands => {
            let heading = view.back(tr("命令速查", "Commands"));
            let links = actions()
                .child(view.button(COMMANDS_DOC, tr("命令调用文档", "Command guide")))
                .child(widgets::description(p).child(format!(
                    "{} · {}",
                    tr("本地命令接口", "Local command interface"),
                    super::local_command_status(&page.status)
                )));
            (
                "help-commands",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(heading)
                    .child(links)
                    .child(command_view(page, &t, cx)),
            )
        }
    };
    div()
        .id(id)
        .size_full()
        .overflow_y_scroll()
        .smooth_scroll(id, cx)
        .px(px(s.content_padding_x))
        .py(px(s.content_padding_y))
        .child(content.max_w(px(760.)).w_full().mx_auto())
        .into_any_element()
}

#[cfg(test)]
mod model_tests {
    use super::*;

    #[test]
    fn help_actions_keep_navigation_and_feedback_destinations() {
        for panel in [Main, Support, Commands] {
            let list = panel.actions();
            assert!(list.len() <= Main.actions().len());
            for (index, item) in list.iter().enumerate() {
                assert!(!list[..index].contains(item));
                if let Show(target) = item {
                    assert!(target.actions().contains(&Show(panel)));
                }
                if let Link(uri) = item {
                    assert!(uri.starts_with("https://") || *item == EMAIL);
                }
            }
        }
        assert!(Main
            .actions()
            .contains(&Link("https://github.com/ceastld/eaclip/issues")));
        assert!(Main
            .actions()
            .contains(&Link("https://clip.alinko.cc/docs/changelog/")));
        assert!(version_info().contains(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn command_filter_matches_only_the_web_fields_and_keeps_original_examples() {
        let catalog = super::super::command_catalog().unwrap();
        assert_eq!(
            catalog
                .iter()
                .map(|item| item["command"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["paste", "clip", "favor", "collect", "setting", "menu", "panel", "winp"]
        );
        assert_eq!(
            catalog
                .iter()
                .flat_map(|item| item["exampleSections"].as_array().into_iter().flatten())
                .flat_map(|section| section["rows"].as_array().into_iter().flatten())
                .count(),
            88
        );
        let item = serde_json::json!({"command":"menu","label":"菜单","description":"打开菜单","hiddenKey":"must-not-match","exampleSections":[{"title":"文件","rows":[{"line":r"menu file -f C:\a.txt;C:\b.txt","hint":"打开文件菜单"}]}]});
        assert!(matches_command(&item, " MENU "));
        assert!(matches_command(&item, "打开文件"));
        assert!(matches_command(&item, "c:\\a"));
        assert!(matches_command(&item, "文件"));
        assert!(!matches_command(&item, "must-not-match"));
        assert!(!matches_command(&item, "exampleSections"));
        assert_eq!(
            item["exampleSections"][0]["rows"][0]["line"],
            r"menu file -f C:\a.txt;C:\b.txt"
        );
    }
}
