//! 融合图库和图片工具共用一行筛选、搜索和操作。详情栏只占用下方网格宽度。
use super::{
    recordings,
    tools::{self, MenuOrigin},
    widgets, ButtonKind, Filter, Icon, OpenAction, SettingsView,
};
use crate::toolbar_icons;
use gpui::{div, prelude::*, px, rgb, Context, Div, FontWeight, SharedString, Window};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Layout {
    Labels,
    IconMenus,
    Icons,
}

impl Layout {
    fn fit(width: f32, tabs: f32, menus: f32) -> Self {
        // 标签各有 10px 内边距，按钮包括箭头和边框。先缩搜索框，再收起文字。
        let filters = tabs + 4. * 20. + 3. * 4.;
        if width >= filters + 132. + menus + 44. + 33. + 28. + 4. * 10. {
            Self::Labels
        } else if width >= filters + 106. + 3. * 28. + 4. * 6. {
            Self::IconMenus
        } else {
            Self::Icons
        }
    }
}

impl SettingsView {
    pub(super) fn history_header(
        &self,
        width: f32,
        inset: f32,
        detail_fits: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let palette = crate::theme::palette(cx);
        let surface = widgets::surface(cx);
        let embedded = self.is_panel();
        let clipboard = self.history.clipboard.is_some();
        let layout = if embedded {
            let measure =
                |text: &'static str| widgets::text_width(window, text, 13., FontWeight::SEMIBOLD);
            let tabs = Filter::ALL
                .iter()
                .map(|filter| measure(filter.title()))
                .sum();
            let menus = measure(crate::tr!("工具", "Tools")) + measure(crate::tr!("新建", "New"));
            if clipboard {
                // 搜索和时间筛选位于剪贴板标题栏。留出列表、缩略图、工具和更多按钮。
                if width >= tabs + 4. * 8. + 3. * 2. + 4. * 30. {
                    Layout::IconMenus
                } else {
                    Layout::Icons
                }
            } else {
                Layout::fit(width, tabs, menus)
            }
        } else {
            Layout::Labels
        };
        let icons = layout == Layout::Icons;
        let compact = layout != Layout::Labels;
        let mut filters = if embedded {
            div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .gap(px(if icons {
                    0.
                } else if clipboard {
                    2.
                } else {
                    4.
                }))
        } else {
            widgets::segmented(surface)
        };
        for filter in Filter::ALL {
            let count = self
                .history
                .items
                .iter()
                .filter(|item| {
                    filter.accepts(item)
                        && self.history.created_range().contains(item.created)
                        && !self.history.pending.iter().any(|p| p.key == item.key)
                })
                .count();
            let title = filter.title();
            let label = format!("{title} {count}");
            let id = SharedString::from(format!("history-filter-{filter:?}"));
            let active = self.history.filter == filter;
            let button = if embedded {
                let tone = if active {
                    palette.accent
                } else {
                    palette.muted
                };
                let icon = match filter {
                    Filter::All => Icon::Images,
                    Filter::Shots => Icon::RegionRect,
                    Filter::Pins => Icon::Pin,
                    Filter::Recordings => Icon::Video,
                };
                div()
                    .id(id)
                    .relative()
                    .h(px(if clipboard { 30. } else { 34. }))
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_size(px(13.))
                    .whitespace_nowrap()
                    .text_color(rgb(tone))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .rounded_md()
                    .hover(move |s| s.bg(rgb(palette.hover)))
                    .tooltip(widgets::hint(label))
                    .when(icons, |tab| {
                        tab.w(px(28.))
                            .child(toolbar_icons::action(icon, tone).size(px(16.)))
                    })
                    .when(!icons, |tab| {
                        tab.px(px(if clipboard { 4. } else { 10. })).child(title)
                    })
                    .when(active, |tab| {
                        tab.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .h(px(2.))
                                .w(px(20.))
                                .rounded_full()
                                .bg(rgb(palette.accent)),
                        )
                    })
            } else {
                widgets::segment(id, label, active, palette, surface)
            };
            filters = filters.child(button.on_click(cx.listener(move |view, _, window, cx| {
                if view.history.filter != filter && view.history.tools.pick.is_none() {
                    view.history_set_single(None, cx);
                    view.history.tools.menu = None;
                }
                view.history.filter = filter;
                if clipboard {
                    view.history.reset_clipboard_scroll();
                    window.focus(&view.history.focus);
                }
                view.history_preview_tick(true, cx);
                cx.notify();
            })));
        }
        let bar = div()
            .flex_shrink_0()
            .px(px(inset))
            .pb_3()
            .flex()
            .items_center()
            .child(filters);
        if clipboard {
            return bar
                .pt(px(4.))
                .pb(px(6.))
                .gap(px(2.))
                .child(div().flex_1())
                .child(self.clipboard_gallery_modes(cx))
                .when(
                    width >= 232.
                        && self.history.selected.is_none()
                        && self.history.tools.pick.is_none(),
                    |bar| {
                        bar.child(self.history_tools_trigger(MenuOrigin::Toolbar, true, window, cx))
                    },
                )
                .child(self.history_view_trigger(detail_fits, cx));
        }
        let search = div().child(self.history.search.clone());
        if embedded {
            let show_tools = self.history.selected.is_none() && self.history.tools.pick.is_none();
            let gap = match layout {
                Layout::Labels => 10.,
                Layout::IconMenus => 6.,
                Layout::Icons => 4.,
            };
            return bar
                .pt(px(14.))
                .gap(px(gap))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w(px(0.))
                        .justify_end()
                        .child(search.flex_1().min_w(px(0.)).max_w(px(218.))),
                )
                .when(show_tools, |bar| {
                    bar.child(self.history_tools_trigger(MenuOrigin::Toolbar, compact, window, cx))
                })
                .child(self.history_new_trigger(compact, cx))
                .child(self.history_view_trigger(detail_fits, cx));
        }
        let actions = div()
            .ml_auto()
            .flex()
            .items_center()
            .gap_3()
            .when(self.history.filter == Filter::Recordings, |bar| {
                bar.child(
                    widgets::button(
                        "history-recording-folder",
                        crate::tr!("打开录屏目录", "Open recording folder"),
                        ButtonKind::Secondary,
                        palette,
                        surface,
                    )
                    .on_click(cx.listener(|view, _, _, cx| view.history_recording_folder(cx))),
                )
            })
            .child(search.w(px(220.)).flex_shrink_0())
            .child(
                widgets::icon_button(
                    "history-refresh",
                    Icon::Refresh,
                    !self.history.loading,
                    palette,
                )
                .on_click(cx.listener(|view, _, _, cx| view.history_refresh(cx))),
            )
            .child(self.history_new_trigger(false, cx))
            .child(self.history_tools_trigger(MenuOrigin::Toolbar, false, window, cx))
            .when(detail_fits, |bar| {
                bar.child(
                    widgets::icon_button("history-detail-toggle", Icon::Sliders, true, palette)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.history_toggle_detail(true, window, cx)
                        })),
                )
            });
        bar.flex_wrap().gap_3().child(actions)
    }

    fn history_view_trigger(&self, detail_fits: bool, cx: &mut Context<Self>) -> Div {
        let palette = crate::theme::palette(cx);
        let open = self.history.tools.menu == Some(MenuOrigin::View);
        let button = widgets::icon_button("history-view", Icon::More, true, palette)
            .when(!open, |s| {
                s.tooltip(widgets::hint(crate::tr!("更多操作", "More actions")))
            })
            .when(open, |s| s.bg(rgb(palette.hover)))
            .on_click(cx.listener(move |view, _, window, cx| {
                window.focus(&view.history.focus);
                view.history.tools.menu = (!open).then_some(MenuOrigin::View);
                cx.notify();
            }));
        let menu = open.then(|| {
            let item = |id: &'static str, icon, title, hint: &'static str| {
                tools::menu_item(id.into(), icon, title, hint.into(), true, palette)
            };
            let detail = if !detail_fits {
                crate::tr!("查看详情", "View details")
            } else if self.history.detail {
                crate::tr!("隐藏详情栏", "Hide details")
            } else {
                crate::tr!("显示详情栏", "Show details")
            };
            tools::menu_panel("history-view-menu", cx)
                .w(px(222.))
                .child(
                    item(
                        "history-refresh",
                        Icon::Refresh,
                        crate::tr!("刷新", "Refresh"),
                        "F5",
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.history.tools.menu = None;
                        if !view.history.loading {
                            view.history_refresh(cx);
                        }
                        cx.notify();
                    })),
                )
                .child(
                    item("history-detail-toggle", Icon::Sliders, detail, "").on_click(cx.listener(
                        move |view, _, window, cx| {
                            view.history.tools.menu = None;
                            view.history_toggle_detail(detail_fits, window, cx);
                        },
                    )),
                )
                .when(self.history.filter == Filter::Recordings, |menu| {
                    menu.child(
                        item(
                            "history-recording-folder",
                            Icon::Folder,
                            crate::tr!("打开录屏目录", "Open recording folder"),
                            "",
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.history.tools.menu = None;
                            view.history_recording_folder(cx);
                            cx.notify();
                        })),
                    )
                })
                .into_any_element()
        });
        self.history_menu_slot(MenuOrigin::View, button, menu, cx)
    }

    fn history_toggle_detail(
        &mut self,
        detail_fits: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if detail_fits {
            self.history.detail = !self.history.detail;
        } else {
            self.history.detail_drawer = true;
            window.focus(&self.history.focus);
        }
        self.history_preview_tick(true, cx);
        cx.notify();
    }

    fn history_recording_folder(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = recordings::open(&crate::recording::library_dir(), OpenAction::Folder) {
            self.status = crate::trf!(
                "无法打开录屏目录：{error}",
                "Cannot open the folder: {error}"
            );
            cx.notify();
        }
    }
}

#[cfg(test)]
mod embedded_toolbar_tests {
    use super::Layout;
    #[test]
    fn single_row_keeps_text_at_normal_widths_in_both_languages() {
        for (client, sidebar, tabs, menus) in [
            (900., 160., 110., 54.),
            (998., 160., 110., 54.),
            (1060., 160., 110., 54.),
            (1117., 217., 200., 70.),
        ] {
            assert_eq!(
                Layout::fit(client - sidebar - 40., tabs, menus),
                Layout::Labels
            );
        }
    }
    #[test]
    fn narrow_windows_compact_actions_before_filters() {
        assert_eq!(Layout::fit(490., 110., 54.), Layout::IconMenus);
        assert_eq!(Layout::fit(560. - 217. - 24., 200., 70.), Layout::Icons);
    }
}
