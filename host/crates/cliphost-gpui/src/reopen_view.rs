//! Explorer history management and the compact Reopen picker use the same row actions.
use super::*;
use crate::settings::settings_help;
use gpui::{Div, FontWeight};

impl ReopenWindow {
    fn action_button(&self, id: impl Into<SharedString>, icon: &str, label: &'static str) -> Stateful<Div> {
        let t = self.tokens.theme(self.dark);
        div()
            .id(id.into())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(30.))
            .px(px(if label.is_empty() { 7. } else { 9. }))
            .rounded(px(6.))
            .text_size(px(12.))
            .text_color(color(&t.text_secondary))
            .cursor_pointer()
            .hover(|style| style.bg(color(&t.tertiary)))
            .child(self.icon(icon, 16.).text_color(color(&t.text_secondary)))
            .when(!label.is_empty(), |button| button.gap(px(6.)).child(label))
    }

    fn header(&self, t: &ThemeTokens, cx: &mut Context<Self>) -> Div {
        let header = div().flex_none().flex().items_center().justify_between().gap(px(8.));
        if self.quick {
            return header
                .child(
                    div()
                        .id("reopen-caption-drag")
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.icon("folder-open", 19.).text_color(color(&t.accent)))
                        .child(tr("重新打开文件夹", "Reopen folder"))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|_, event: &gpui::MouseDownEvent, window, cx| {
                                let _ = platform::begin_owned_move_at_client(window, event.position);
                                cx.stop_propagation();
                            }),
                        ),
                )
                .child(
                    self.action_button("reopen-close", "close", "")
                        .tooltip(settings_help(tr("关闭", "Close").into(), t.clone()))
                        .on_click(cx.listener(|this, _, window, cx| this.dismiss(window, cx))),
                );
        }
        let recording = self.snapshot["recording"].as_bool().unwrap_or(true);
        let (icon, label) = if self.settings_open {
            ("chevron-left", tr("返回列表", "Back to list"))
        } else {
            ("settings", tr("记录设置", "Settings"))
        };
        let toggle = div()
            .id("reopen-recording")
            .flex()
            .items_center()
            .gap(px(7.))
            .h(px(32.))
            .cursor_pointer()
            .text_color(color(&t.text_secondary))
            .tooltip(settings_help(
                if recording {
                    tr(
                        "暂停记录新关闭的文件夹，保留已有历史",
                        "Pause new records and keep existing history",
                    )
                } else {
                    tr(
                        "恢复记录关闭的文件夹和标签页",
                        "Resume recording closed folders and tabs",
                    )
                }
                .into(),
                t.clone(),
            ))
            .child(if recording {
                tr("记录历史", "Record history")
            } else {
                tr("记录已暂停", "Paused")
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .w(px(34.))
                    .h(px(19.))
                    .px(px(3.))
                    .rounded_full()
                    .bg(color(if recording { &t.accent } else { &t.text_muted }))
                    .when(recording, |track| track.justify_end())
                    .child(div().size(px(13.)).rounded_full().bg(color(&t.surface))),
            )
            .on_click(
                cx.listener(move |this, _, _, cx| this.mutate(json!({"action":"settings","recording":!recording}), cx)),
            );
        let title = if self.settings_open {
            tr("记录设置", "History settings")
        } else {
            tr("最近关闭的文件夹", "Recently closed folders")
        };
        header
            .flex_wrap()
            .child(
                div()
                    .text_size(px(18.))
                    .line_height(px(28.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                div().flex().items_center().gap(px(14.)).child(toggle).child(
                    self.action_button("reopen-settings", icon, label)
                        .border_1()
                        .border_color(color(&t.border))
                        .bg(color(&t.surface))
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_settings(window, cx))),
                ),
            )
    }

    fn filters(&self, t: &ThemeTokens, window: &Window, cx: &mut Context<Self>) -> Div {
        let mut toolbar = div().flex().flex_none().flex_wrap().items_center().gap(px(10.));
        if !self.quick {
            let mut tabs = div()
                .flex()
                .items_center()
                .flex_none()
                .gap(px(2.))
                .p(px(3.))
                .rounded(px(8.))
                .bg(color(&t.surface))
                .border_1()
                .border_color(color(&t.border));
            for (tab, id, name, key) in [
                (Tab::History, "reopen-history-tab", tr("历史记录", "History"), "entries"),
                (
                    Tab::Exclusions,
                    "reopen-exclusions-tab",
                    tr("排除列表", "Exclusions"),
                    "exclusions",
                ),
            ] {
                let count = self.snapshot[key].as_array().map_or(0, Vec::len);
                let active = self.tab == tab;
                tabs = tabs.child(
                    div()
                        .id(id)
                        .flex()
                        .items_center()
                        .h(px(28.))
                        .px(px(10.))
                        .gap(px(6.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .text_size(px(13.))
                        .when(active, |item| {
                            item.bg(color(&t.selected)).font_weight(FontWeight::MEDIUM)
                        })
                        .when(!active, |item| {
                            item.text_color(color(&t.text_secondary))
                                .hover(|s| s.bg(color(&t.hover)))
                        })
                        .child(name)
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(color(&t.text_muted))
                                .child(count.to_string()),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.tab == tab {
                                return;
                            }
                            this.tab = tab;
                            this.selected.clear();
                            this.context = None;
                            this.reproject(false, cx);
                        })),
                );
            }
            toolbar = toolbar.child(tabs);
        }
        let focused = self.search.read(cx).focus_handle().is_focused(window);
        toolbar.child(
            div()
                .flex_1()
                .min_w(px(206.))
                .h(px(36.))
                .pl(px(10.))
                .pr(px(3.))
                .flex()
                .items_center()
                .gap(px(7.))
                .rounded(px(8.))
                .border_1()
                .border_color(color(if focused { &t.accent } else { &t.border }))
                .bg(color(&t.search_background))
                .child(self.icon("search", 16.).text_color(color(&t.text_muted)))
                .child(self.search.clone())
                .when(!self.query.is_empty(), |element| {
                    element.child(
                        self.action_button("reopen-clear-search", "close", "")
                            .tooltip(settings_help(tr("清除搜索", "Clear search").into(), t.clone()))
                            .on_click(cx.listener(|this, _, window, cx| this.clear_search(window, cx))),
                    )
                }),
        )
    }

    fn list_header(&self, t: &ThemeTokens, cx: &mut Context<Self>) -> Div {
        let bar = div()
            .flex()
            .flex_none()
            .min_h(px(38.))
            .items_center()
            .px(px(12.))
            .gap(px(8.))
            .text_color(color(&t.text_muted))
            .bg(color(&t.secondary))
            .border_b_1()
            .border_color(color(&t.border));
        if self.tab == Tab::Exclusions {
            return bar.child(tr(
                "排除的文件夹将不再新增记录",
                "Excluded folders are not added to history.",
            ));
        }
        let count = self.projection.len();
        let selected = self.selected.len();
        let all = selected > 0 && selected == count;
        let partial = selected > 0 && !all;
        let caption = if selected != 0 {
            cliphost_core::trf!("已选 {} 项", "{} selected", selected)
        } else if !self.query.trim().is_empty() {
            cliphost_core::trf!("全选匹配的 {} 项", "Select {} matches", count)
        } else {
            tr("全选", "Select all").to_owned()
        };
        let select = div()
            .id("reopen-select-all")
            .flex()
            .items_center()
            .h(px(32.))
            .gap(px(10.))
            .cursor_pointer()
            .text_color(color(&t.text_secondary))
            .child(self.checkbox(all, t).when(partial, |box_| {
                box_.border_color(color(&t.accent))
                    .bg(color(&t.accent))
                    .child(div().w(px(8.)).h(px(2.)).bg(color(&t.background)))
            }))
            .child(caption)
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.busy || this.leave_locked {
                    return;
                }
                this.selected = if all {
                    HashSet::new()
                } else {
                    this.projection.iter().map(row_key).collect()
                };
                cx.notify();
            }));
        let bar = bar.child(select).child(div().flex_1());
        if selected > 0 {
            return bar
                .child(
                    self.button("reopen-deselect", tr("取消选择", "Deselect"))
                        .border_0()
                        .bg(gpui::transparent_black())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.selected.clear();
                            cx.notify();
                        })),
                )
                .child(
                    self.button("reopen-remove-selected", tr("移除记录", "Remove"))
                        .text_color(color(&t.error))
                        .tooltip(settings_help(
                            tr(
                                "仅移除所选历史，保留实际文件夹",
                                "Only removes the selected history, never the folders",
                            )
                            .into(),
                            t.clone(),
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.mutate(json!({"action":"remove","entries":this.selected_entries()}), cx)
                        })),
                );
        }
        bar.child(
            div()
                .id("reopen-sort")
                .mr(px(32.))
                .h(px(30.))
                .px(px(5.))
                .flex()
                .items_center()
                .gap(px(5.))
                .cursor_pointer()
                .rounded(px(5.))
                .hover(|style| style.bg(color(&t.tertiary)))
                .child(tr("关闭时间", "Closed"))
                .child(
                    self.icon(if self.oldest_first { "arrow-up" } else { "arrow-down" }, 13.)
                        .text_color(color(&t.text_muted)),
                )
                .tooltip(settings_help(
                    if self.oldest_first {
                        tr("最新的排在前面", "Show newest first")
                    } else {
                        tr("最早的排在前面", "Show oldest first")
                    }
                    .into(),
                    t.clone(),
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.oldest_first = !this.oldest_first;
                    this.reproject(false, cx);
                })),
        )
    }
    fn render_row(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.projection.get(index).cloned() else {
            return div().into_any_element();
        };
        let t = self.tokens.theme(self.dark);
        let (value, opened, rule) = match row {
            Row::History(row) => (row, false, false),
            Row::Opened(row) => (row, true, false),
            Row::Exclusion(row) => (row, false, true),
            Row::Label(label) => {
                return div()
                    .h(px(28.))
                    .px(px(12.))
                    .pt(px(8.))
                    .text_size(px(12.))
                    .text_color(color(&t.text_muted))
                    .child(label)
                    .into_any_element()
            }
        };
        let key = entry_key(&value);
        let selected = self.selected.contains(&key);
        let highlighted = selected || self.cursor == Some(index);
        let path = path_of(&value).to_string();
        let is_open = opened || value["opened"].as_bool() == Some(true);
        let mut line = div()
            .id(SharedString::from(format!("reopen-row-{index}")))
            .w_full()
            .px(px(9.))
            .py(px(7.))
            .flex()
            .items_center()
            .gap(px(8.))
            .when(index > 0 && !self.quick, |row| {
                row.border_t_1().border_color(color(&t.border))
            })
            .when(highlighted, |row| row.bg(color(&t.selected)))
            .when(!highlighted, |row| row.hover(|style| style.bg(color(&t.hover))))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.cursor = Some(index);
                    this.focus.focus(window);
                    cx.notify();
                }),
            );
        if !self.quick && !rule {
            line = line.child(
                div()
                    .id(SharedString::from(format!("reopen-check-{index}")))
                    .flex_none()
                    .p(px(3.))
                    .cursor_pointer()
                    .child(self.checkbox(selected, t))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.busy || this.leave_locked {
                            return;
                        }
                        if !this.selected.remove(&key) {
                            this.selected.insert(key.clone());
                        }
                        cx.stop_propagation();
                        cx.notify();
                    })),
            );
        }
        let mut heading = div().w_full().min_w_0().flex().items_center().gap(px(6.)).child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(FontWeight::MEDIUM)
                .child(title(&value)),
        );
        if rule || (is_open && !opened) {
            let status = if !rule {
                tr("已打开", "Open")
            } else if value["includeChildren"].as_bool() == Some(true) {
                tr("含子文件夹", "Includes subfolders")
            } else {
                tr("仅此文件夹", "This folder only")
            };
            heading = heading.child(
                div()
                    .flex_none()
                    .text_size(px(11.))
                    .text_color(color(&t.text_secondary))
                    .px(px(5.))
                    .py(px(1.))
                    .rounded(px(4.))
                    .bg(color(&t.tertiary))
                    .child(status),
            );
        }
        let main = div()
            .id(SharedString::from(format!("reopen-main-{index}")))
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(9.))
            .child(
                self.icon(if is_open { "folder-open" } else { "folder-closed" }, 20.)
                    .text_color(color(if rule { &t.text_muted } else { &t.accent })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(heading)
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(color(&t.text_muted))
                            .child(path.clone()),
                    ),
            )
            .tooltip(settings_help(path, t.clone()))
            .when(!rule, |main| {
                let open = value.clone();
                main.cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| this.open_entry(open.clone(), window, cx)))
            });
        line = line.child(main);
        if rule {
            line = line.child(
                self.button(
                    SharedString::from(format!("reopen-rule-remove-{index}")),
                    tr("恢复记录", "Allow"),
                )
                .tooltip(settings_help(
                    tr(
                        "解除此规则，已移除的历史不会恢复",
                        "Allow future records. Removed history stays removed.",
                    )
                    .into(),
                    t.clone(),
                ))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.mutate(
                        json!({"action":"unexclude","path":value["path"],"revision":value["revision"]}),
                        cx,
                    );
                })),
            );
        } else if opened {
            line = line.child(
                self.button(
                    SharedString::from(format!("reopen-switch-{index}")),
                    tr("切换到", "Switch"),
                )
                .on_click(cx.listener(move |this, _, window, cx| this.open_entry(value.clone(), window, cx))),
            );
        } else {
            if !self.quick {
                line = line.child(
                    div()
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(color(&t.text_muted))
                        .child(record_time(&value)),
                );
            }
            let menu = value.clone();
            line = line
                .child(
                    self.action_button(format!("reopen-more-{index}"), "more", "")
                        .tooltip(settings_help(tr("更多操作", "More options").into(), t.clone()))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_context(index, menu.clone(), window, cx);
                            cx.stop_propagation();
                        })),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, window, cx| {
                        this.open_context(index, value.clone(), window, cx);
                        cx.stop_propagation();
                    }),
                );
        }
        line.into_any_element()
    }

    fn open_context(&mut self, index: usize, entry: Value, window: &mut Window, cx: &mut Context<Self>) {
        self.context_anchor = Some(window.mouse_position());
        self.context = Some(entry);
        self.cursor = Some(index);
        self.context_selection = 0;
        self.focus.focus(window);
        cx.notify();
    }

    fn render_context(&self, t: &ThemeTokens, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.context.as_ref() else {
            return div().into_any_element();
        };
        let mut card = div()
            .w(px(220.))
            .p(px(5.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .occlude()
            .rounded(px(9.))
            .border_1()
            .border_color(color(&t.border))
            .bg(color(&t.surface))
            .shadow_lg()
            .child(
                div()
                    .px(px(9.))
                    .py(px(6.))
                    .text_size(px(12.))
                    .truncate()
                    .text_color(color(&t.text_muted))
                    .child(title(row)),
            );
        for (index, (id, icon, label)) in CONTEXT_ACTIONS.iter().enumerate() {
            card = card.child(
                self.action_button(*id, icon, tr(label.0, label.1))
                    .w_full()
                    .justify_start()
                    .when(index == self.context_selection, |item| item.bg(color(&t.selected)))
                    .on_click(cx.listener(move |this, _, window, cx| this.run_context_action(index, window, cx))),
            );
        }
        let viewport = window.viewport_size();
        let position = self
            .context_anchor
            .unwrap_or_else(|| gpui::point(viewport.width - px(24.), px(110.)));
        let corner = if position.x < viewport.width * 0.5 {
            gpui::Corner::TopLeft
        } else {
            gpui::Corner::TopRight
        };
        div()
            .absolute()
            .inset_0()
            .occlude()
            .child(div().id("reopen-context-dismiss").absolute().inset_0().on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.context = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            ))
            .child(
                gpui::deferred(
                    gpui::anchored()
                        .anchor(corner)
                        .position(position)
                        .snap_to_window_with_margin(px(8.))
                        .child(card),
                )
                .with_priority(2),
            )
            .into_any_element()
    }

    fn empty(&self, t: &ThemeTokens) -> Div {
        let searched = !self.query.trim().is_empty();
        let (title, hint) = if self.loading {
            (tr("正在读取…", "Loading…"), "")
        } else if searched {
            (
                tr("未找到匹配的文件夹", "No matching folders"),
                tr("换个关键词或清除搜索", "Try a different name or clear the search."),
            )
        } else if self.tab == Tab::Exclusions {
            (
                tr("还没有排除的文件夹", "No folders excluded"),
                tr(
                    "在历史记录中右键单击文件夹，选择「不再记录此文件夹」",
                    "Right-click a folder in History to exclude it.",
                ),
            )
        } else if self.snapshot["recording"] == false {
            (
                tr("记录已暂停", "History paused"),
                tr(
                    "开启记录后，新关闭的文件夹会出现在这里",
                    "Resume recording to see newly closed folders.",
                ),
            )
        } else {
            (
                tr("暂无最近关闭的文件夹", "No recently closed folders"),
                tr(
                    "关闭资源管理器窗口或标签页后，文件夹会出现在这里",
                    "Folders appear when you close an Explorer window or tab.",
                ),
            )
        };
        div()
            .flex_1()
            .min_h_0()
            .px(px(12.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(7.))
            .text_center()
            .text_color(color(&t.text_muted))
            .child(
                self.icon(if searched { "search" } else { "folder-open" }, 26.)
                    .text_color(color(&t.text_muted)),
            )
            .child(div().text_size(px(14.)).text_color(color(&t.text)).child(title))
            .when(!hint.is_empty(), |body| body.child(hint))
    }

    fn results(&mut self, t: &ThemeTokens, cx: &mut Context<Self>) -> Div {
        let mut results = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(10.))
            .border_1()
            .border_color(color(&t.border))
            .bg(color(&t.surface));
        if self.projection.is_empty() {
            return results.child(self.empty(t));
        }
        if !self.quick {
            results = results.child(self.list_header(t, cx));
        }
        let weak = cx.weak_entity();
        let items = list(self.list.clone(), move |index, _, cx| {
            weak.update(cx, |this, cx| this.render_row(index, cx))
                .unwrap_or_else(|_| div().into_any_element())
        })
        .w_full()
        .flex_1()
        .min_h_0();
        let weak = cx.weak_entity();
        results.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(items)
                .child(self.scrollbar.render(
                    "reopen-scrollbar",
                    ScrollbarTarget::List(self.list.clone()),
                    self.epoch,
                    ScrollbarStyle {
                        ink: color(&t.text_muted),
                        metrics: self.tokens.scrollbar,
                        always_visible: false,
                    },
                    Rc::new(move |_, cx| {
                        let _ = weak.update(cx, |_, cx| cx.notify());
                    }),
                )),
        )
    }
    fn settings_body(&self, t: &ThemeTokens, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut card = div()
            .flex_none()
            .flex()
            .flex_col()
            .px(px(14.))
            .rounded(px(10.))
            .border_1()
            .border_color(color(&t.border))
            .bg(color(&t.surface));
        for (label, hint, input) in [
            (
                tr("历史上限", "History limit"),
                cliphost_core::trf!(
                    "默认 {} 条，调低后下次记录时生效",
                    "Keeps {} folders by default. Lower limits apply at the next record.",
                    DEFAULT_REOPEN_HISTORY_LIMIT
                ),
                &self.limit_input,
            ),
            (
                tr("菜单显示数量", "Reopen menu items"),
                cliphost_core::trf!(
                    "可设为 1–{} 条，不超过历史上限。跳过已打开的文件夹。",
                    "1–{} items, up to the history limit. Skips open folders.",
                    MAX_REOPEN_MENU_LIMIT
                ),
                &self.menu_input,
            ),
        ] {
            let active = input.read(cx).focus_handle().is_focused(window);
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .py(px(12.))
                    .border_b_1()
                    .border_color(color(&t.border))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(div().text_size(px(14.)).child(label))
                            .child(div().text_color(color(&t.text_muted)).child(hint)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_none()
                            .w(px(72.))
                            .h(px(34.))
                            .px(px(8.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(color(if active { &t.accent } else { &t.border }))
                            .bg(color(&t.search_background))
                            .child(input.clone()),
                    ),
            );
        }
        let show_menu = self.snapshot["showMenu"].as_bool().unwrap_or(false);
        let mut launch = div().flex().flex_wrap().items_center().gap(px(6.));
        for (id, label, use_window) in [
            (
                "reopen-launch-direct",
                tr("打开最近关闭的文件夹", "Open latest folder"),
                false,
            ),
            ("reopen-launch-window", tr("显示快捷重开窗", "Show quick picker"), true),
        ] {
            launch = launch.child(
                self.button(id, label)
                    .when(use_window == show_menu, |choice| {
                        choice
                            .bg(color(&t.selected))
                            .border_color(color(&t.accent))
                            .child(self.icon("check", 14.).text_color(color(&t.accent)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if use_window != show_menu {
                            this.mutate(json!({"action":"settings","showMenu":use_window}), cx);
                        }
                    })),
            );
        }
        card = card.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(9.))
                .py(px(12.))
                .child(
                    div()
                        .text_size(px(14.))
                        .child(tr("运行「重开」时", "When using Reopen")),
                )
                .child(launch),
        );
        div()
            .id("reopen-settings-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(card)
            .child(div().text_color(color(&t.text_muted)).child(tr(
                "按 Enter 或离开输入框即可保存",
                "Press Enter or leave a field to save.",
            )))
    }

    fn footer(&self, cx: &mut Context<Self>) -> Div {
        let bar = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(5.))
            .flex_wrap();
        if self.quick {
            return bar.child(
                self.action_button(
                    "reopen-manage",
                    "history",
                    tr("管理文件夹历史", "Manage folder history"),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.dismiss(window, cx);
                    this.host.open_settings_page("explorer");
                })),
            );
        }
        bar.child(
            self.action_button(
                "reopen-file-menu-settings",
                "list",
                tr("文件菜单设置", "File menu settings"),
            )
            .on_click(cx.listener(|this, _, _, _| this.host.open_settings_page("menu_file"))),
        )
        .when(
            !self.settings_open
                && self.tab == Tab::History
                && !self.projection.is_empty()
                && self.selected.is_empty()
                && self.query.trim().is_empty(),
            |bar| {
                bar.child(
                    self.action_button("reopen-clear-all", "broom", tr("清空历史…", "Clear history…"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.dialog_selection = 0;
                            this.confirm = Some(Confirm::Clear {
                                entries: this.entries(),
                            });
                            this.focus.focus(window);
                            cx.notify();
                        })),
                )
            },
        )
    }
}

impl Render for ReopenWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.tokens.theme(self.dark).clone();
        let mut body = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .track_focus(&self.focus)
            .font_family(self.tokens.typography.font_family.clone())
            .text_size(px(12.))
            .text_color(color(&t.text))
            .bg(color(&t.background))
            .px(px(if self.quick { 12. } else { 16. }))
            .pt(px(12.))
            .pb(px(7.))
            .gap(px(10.))
            .capture_key_down(cx.listener(|this, event, window, cx| this.key_down(event, window, cx)))
            .child(self.header(&t, cx));
        if self.settings_open {
            body = body.child(self.settings_body(&t, window, cx));
        } else {
            body = body.child(self.filters(&t, window, cx)).child(self.results(&t, cx));
        }
        if let Some(error) = self.error.clone() {
            let retry = self.failed_request.clone();
            let cancellable = self
                .failed_request
                .as_ref()
                .is_some_and(|request| request["action"] != "settings");
            body = body.child(
                div()
                    .flex_none()
                    .px(px(14.0))
                    .py(px(7.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .bg(color(&t.surface))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.0))
                            .text_color(color(&t.error))
                            .child(error),
                    )
                    .child(self.button("reopen-retry", tr("重试", "Retry")).on_click(cx.listener(
                        move |this, _, _, cx| {
                            if let Some(request) = retry.clone() {
                                this.mutate(request, cx);
                            } else {
                                this.reload(cx);
                            }
                        },
                    )))
                    .when(cancellable, |row| {
                        row.child(
                            self.button("reopen-cancel-failed", tr("取消本次操作", "Cancel this operation"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.failed_request = None;
                                    this.error = None;
                                    this.confirm = None;
                                    this.context = None;
                                    cx.notify();
                                })),
                        )
                    }),
            );
        }
        if let Some(feedback) = self.feedback.clone() {
            let mut feedback_row = div()
                .flex_none()
                .mx(px(12.0))
                .mb(px(6.0))
                .px(px(9.0))
                .py(px(5.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .rounded(px(5.0))
                .border_1()
                .border_color(color(&t.border))
                .bg(color(&t.surface))
                .text_size(px(11.0))
                .child(div().flex_1().min_w_0().child(feedback));
            if let Some(undo) = self.undo.clone() {
                feedback_row = feedback_row.child(
                    self.button("reopen-undo", tr("撤销", "Undo"))
                        .border_0()
                        .text_color(color(&t.accent))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.mutate(json!({"action":"restore","undo":undo.clone()}), cx)
                        })),
                );
            }
            feedback_row = feedback_row.child(self.button("reopen-feedback-close", "×").border_0().on_click(
                cx.listener(|this, _, _, cx| {
                    this.feedback = None;
                    this.undo = None;
                    cx.notify();
                }),
            ));
            body = body.child(feedback_row);
        }

        body = body.child(self.footer(cx));
        if self.context.is_some() {
            body = body.child(self.render_context(&t, window, cx));
        }
        if self.confirm.is_some() {
            body = body.child(self.render_confirm(cx));
        }
        body.when(self.busy || self.leave_locked, |body| {
            body.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(gpui::rgba(0x00000010))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
            )
        })
    }
}
