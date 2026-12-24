//! Common workspace for docked and independent browsers. All layout decisions
//! use the width of this panel, never the desktop-sized menu overlay.
use super::*;
use gpui::FontWeight;

impl FileBrowserWindow {
    fn tool(
        &self,
        id: &'static str,
        icon: &str,
        hint: &'static str,
        enabled: bool,
    ) -> Stateful<gpui::Div> {
        self.icon_button(id, icon, enabled)
            .h(px(27.))
            .rounded(px(5.))
            .tooltip(crate::settings::settings_help(
                hint.into(),
                self.tokens.theme(self.dark).clone(),
            ))
    }

    fn tinted_icon(&self, kind: &str, icon: &str, size: f32) -> AnyElement {
        let t = self.tokens.theme(self.dark);
        let ink = match kind {
            "folder" => color(&t.pin),
            "desktop" | "video" => gpui::rgb(if self.dark { 0x45cfe3 } else { 0x00849c }).into(),
            "download" | "downloads" | "code" => {
                gpui::rgb(if self.dark { 0x70cc89 } else { 0x23854c }).into()
            }
            "image" | "pictures" | "audio" => {
                gpui::rgb(if self.dark { 0xd19af9 } else { 0x9258bf }).into()
            }
            "pdf" => color(&t.error),
            "archive" => color(&t.warning),
            "file" => color(&t.text_secondary),
            _ => color(&t.accent),
        };
        if icon == "folder-closed" {
            let tab = div()
                .w(px(size * 0.44))
                .h(px(size * 0.25))
                .rounded_t(px(size * 0.08))
                .bg(color(&t.warning));
            return div()
                .relative()
                .size(px(size))
                .flex_none()
                .pt(px(size * 0.13))
                .child(tab)
                .child(
                    div()
                        .absolute()
                        .top(px(size * 0.23))
                        .left_0()
                        .w_full()
                        .h(px(size * 0.62))
                        .rounded(px(size * 0.11))
                        .bg(color(&t.warning)),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(size * 0.34))
                        .left_0()
                        .w_full()
                        .h(px(size * 0.52))
                        .rounded(px(size * 0.09))
                        .bg(color(&t.pin)),
                )
                .into_any_element();
        }
        self.icon(icon, size).text_color(ink).into_any_element()
    }

    fn filter_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.tokens.theme(self.dark);
        let editing = self.filter.read(cx).focus_handle().is_focused(window);
        div()
            .id("file-filter")
            .flex_1()
            .min_w_0()
            .when(self.embedded.is_none(), |el| {
                el.max_w(px(430.)).min_w(px(220.))
            })
            .h(px(29.))
            .flex()
            .items_center()
            .px(px(8.))
            .gap(px(6.))
            .overflow_hidden()
            .rounded(px(7.))
            .border_1()
            .border_color(color(if editing { &t.accent } else { &t.border }))
            .bg(color(&t.search_background))
            .child(self.icon("search", 14.).text_color(color(&t.text_muted)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(self.filter.clone()),
            )
            .when(!self.query.is_empty(), |bar| {
                bar.child(
                    self.icon_button("file-browser-clear", "close", true)
                        .size(px(18.))
                        .on_click(cx.listener(|this, _, window, cx| this.clear_filter(window, cx))),
                )
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if !this.is_composing(cx) {
                        this.open_filter(None, window, cx);
                    }
                }),
            )
    }

    fn title_bar(&self, layout: Layout, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let mut bar = div()
            .flex_none()
            .h(px(self.tokens.file_browser_proposal.caption_height))
            .pl(px(8.))
            .pr(px(if self.embedded.is_some() { 6. } else { 0. }))
            .flex()
            .items_center()
            .gap(px(3.))
            .when(self.embedded.is_none(), |bar| {
                bar.child(div().mx(px(6.)).flex().child(self.tinted_icon(
                    "folder",
                    "folder-open",
                    18.,
                )))
            })
            .child(
                self.tool(
                    "file-browser-back",
                    "chevron-left",
                    tr("后退  Alt+←", "Back  Alt+←"),
                    self.history_index > 0,
                )
                .on_click(cx.listener(|this, _, window, cx| this.history_move(true, window, cx))),
            )
            .child(
                self.tool(
                    "file-browser-forward",
                    "chevron-right",
                    tr("前进  Alt+→", "Forward  Alt+→"),
                    self.history_index + 1 < self.history.len(),
                )
                .on_click(cx.listener(|this, _, window, cx| this.history_move(false, window, cx))),
            )
            .child(
                self.tool(
                    "file-refresh",
                    "refresh",
                    tr("刷新  F5", "Refresh  F5"),
                    true,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.current() && !this.is_composing(cx) {
                        this.reload(cx)
                    }
                })),
            )
            .when(layout.can_show_rail, |bar| {
                bar.child(
                    self.tool(
                        "file-sidebar",
                        "layout-sidebar",
                        if layout.rail > 0. {
                            tr("收起侧栏", "Collapse sidebar")
                        } else {
                            tr("展开侧栏", "Show sidebar")
                        },
                        true,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.workspace.sidebar = Some(layout.rail == 0.);
                        cx.notify();
                    })),
                )
            })
            .child(div().w(px(4.)).flex_none());
        if self.embedded.is_none() {
            bar = bar.child(self.drag_area("file-drag-left", cx));
        }
        bar = bar.child(self.filter_bar(window, cx));
        if let Some(panel) = &self.embedded {
            return bar
                .child(div().w(px(4.)).flex_none())
                .when(panel.can_split, |bar| {
                    bar.child(
                        self.tool(
                            "file-docked-split",
                            "open-panel",
                            tr("并排打开  Ctrl+单击文件夹", "Split  Ctrl+click a folder"),
                            true,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.current() && !this.is_composing(cx) {
                                cx.emit(FileBrowserEvent::OpenPanel(this.path.clone()));
                            }
                        })),
                    )
                })
                .child(self.popup_button(
                    Popup::Actions,
                    "file-docked-more",
                    "more",
                    tr("更多操作", "More actions"),
                    cx,
                ))
                .when(panel.split, |bar| {
                    bar.child(
                        self.tool(
                            "file-docked-close",
                            "close",
                            tr("关闭此栏  Ctrl+W", "Close this pane  Ctrl+W"),
                            true,
                        )
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(FileBrowserEvent::Close))),
                    )
                });
        }
        bar.child(self.drag_area("file-browser-caption", cx))
            .child(
                self.button("file-browser-minimize", "—")
                    .w(px(40.))
                    .h_full()
                    .border_0()
                    .rounded_none()
                    .on_click(|_, window, _| window.minimize_window()),
            )
            .child(
                self.button("file-browser-maximize", "□")
                    .w(px(40.))
                    .h_full()
                    .border_0()
                    .rounded_none()
                    .on_click(|_, window, _| window.zoom_window()),
            )
            .child(
                self.icon_button("file-browser-close", "close", true)
                    .w(px(40.))
                    .h_full()
                    .rounded_none()
                    .on_click(cx.listener(|this, _, window, cx| this.dismiss(window, cx))),
            )
    }

    fn drag_area(&self, id: &'static str, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id(id)
            .flex_grow()
            .min_w(px(20.))
            .h_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    if !this.current() || this.is_composing(cx) {
                        return;
                    }
                    let result = if this.fixture {
                        platform::begin_owned_move_at_client(window, event.position)
                    } else {
                        let owner = this.host.clone();
                        let generation = this.display;
                        let _guard = platform::guard_condition(move || {
                            let state = owner.file_browser_snapshot();
                            state.visible && state.generation == generation
                        });
                        platform::begin_host_move_at_client(
                            window,
                            &this.host,
                            "file-browser",
                            event.position,
                        )
                    };
                    if let Err(error) = result {
                        this.feedback = Some(error);
                        cx.notify();
                    }
                    cx.stop_propagation();
                }),
            )
    }

    fn sidebar(&self, width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.tokens.theme(self.dark);
        let heading = |name: &'static str| {
            div()
                .mt(px(9.))
                .mb(px(5.))
                .pt(px(10.))
                .pl(px(8.))
                .border_t_1()
                .border_color(color(&t.border).opacity(0.7))
                .text_color(color(&t.text_secondary))
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(name)
        };
        let link = |id: String, path: String, active: bool| {
            div()
                .id(SharedString::from(id))
                .rounded(px(6.))
                .flex()
                .items_center()
                .gap(px(7.))
                .flex_none()
                .text_size(px(12.))
                .text_color(color(if active { &t.text } else { &t.text_secondary }))
                .when(active, |el| el.bg(color(&t.selected)))
                .when(!active, |el| el.hover(|s| s.bg(color(&t.tertiary))))
                .cursor_pointer()
                .tooltip(crate::settings::settings_help(
                    if path.is_empty() {
                        tr("主页", "Home").into()
                    } else {
                        path.clone()
                    },
                    t.clone(),
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.navigate(path.clone(), true, window, cx)
                }))
        };
        let mut side = div()
            .id("file-browser-sidebar")
            .w(px(width))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .px(px(8.))
            .py(px(5.))
            .child(
                link(
                    "file-browser-home".into(),
                    String::new(),
                    self.path.is_empty(),
                )
                .px(px(9.))
                .h(px(32.))
                .child(self.tinted_icon("archive", "desktop", 16.))
                .child(tr("主页", "Home")),
            );
        if !self.home.places.is_empty() {
            side = side.child(heading(tr("常用位置", "Favorites")));
            for (i, chunk) in self.home.places.chunks(2).enumerate() {
                let mut row = div().flex().gap(px(3.)).mb(px(3.));
                for (j, place) in chunk.iter().enumerate() {
                    row = row.child(
                        link(
                            format!("file-place-{i}-{j}"),
                            place.path.clone(),
                            self.path.eq_ignore_ascii_case(&place.path),
                        )
                        .flex_1()
                        .min_w_0()
                        .h(px(49.))
                        .flex_col()
                        .justify_center()
                        .gap(px(4.))
                        .child(self.tinted_icon(&place.kind, place_icon(&place.kind), 17.))
                        .child(
                            div()
                                .max_w_full()
                                .truncate()
                                .text_size(px(11.))
                                .child(place.name.clone()),
                        ),
                    );
                }
                side = side.child(row);
            }
        }
        if !self.home.drives.is_empty() {
            side = side.child(heading(tr("此电脑", "This PC")));
            for (i, drive) in self.home.drives.iter().enumerate() {
                let active = self
                    .path
                    .get(..drive.path.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(&drive.path));
                let mut label = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .text_size(px(11.5))
                            .child(div().flex_none().child(path_title(&drive.path)))
                            .child(
                                div().min_w_0().truncate().child(
                                    drive
                                        .name
                                        .trim_end_matches(&format!(
                                            " ({})",
                                            path_title(&drive.path)
                                        ))
                                        .to_string(),
                                ),
                            ),
                    );
                if let Some(cap) = &drive.capacity {
                    label = label.child(self.capacity(cap, 2.));
                }
                side = side.child(
                    link(format!("file-drive-{i}"), drive.path.clone(), active)
                        .px(px(5.))
                        .gap(px(4.))
                        .h(px(36.))
                        .child(self.drive_icon(drive, true))
                        .child(label),
                );
            }
        }
        let mut seen = HashSet::new();
        let recent = self
            .history
            .iter()
            .take(self.history_index)
            .rev()
            .filter(|path| {
                !path.is_empty()
                    && !path.eq_ignore_ascii_case(&self.path)
                    && seen.insert(path.to_lowercase())
            })
            .take(6);
        for (i, path) in recent.enumerate() {
            if i == 0 {
                side = side.child(heading(tr("最近访问", "Recent")));
            }
            side = side.child(
                link(format!("file-recent-{i}"), path.clone(), false)
                    .h(px(29.))
                    .px(px(8.))
                    .child(self.tinted_icon("folder", "folder-closed", 14.))
                    .child(div().flex_1().min_w_0().truncate().child(path_title(path))),
            );
        }
        side
    }

    fn capacity(&self, cap: &file_browser::BrowserCapacity, height: f32) -> gpui::Div {
        let t = self.tokens.theme(self.dark);
        let used = if cap.total_bytes == 0 {
            0.
        } else {
            1. - cap.free_bytes.min(cap.total_bytes) as f32 / cap.total_bytes as f32
        };
        div()
            .h(px(height))
            .w_full()
            .rounded_full()
            .bg(color(&t.border))
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .w(relative(used))
                    .rounded_full()
                    .bg(color(if used >= 0.9 { &t.error } else { &t.accent })),
            )
    }

    fn address_bar(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let t = self.tokens.theme(self.dark);
        let mut row = div()
            .id("file-browser-address")
            .flex_1()
            .min_w_0()
            .h(px(30.))
            .px(px(3.))
            .rounded(px(6.))
            .overflow_hidden()
            .flex()
            .items_center()
            .border_1()
            .border_color(if self.address_editing {
                color(&t.accent)
            } else {
                gpui::transparent_black()
            })
            .bg(color(&t.search_background));
        if self.address_editing {
            return row.child(self.address.clone()).into_any_element();
        }
        row = row.child(
            self.tool("file-address-home", "desktop", tr("主页", "Home"), true)
                .w(px(24.))
                .on_click(cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.navigate(String::new(), true, window, cx);
                })),
        );
        let mut path = self.path.clone();
        let mut parts = Vec::new();
        let mut budget = (width - 54.).max(50.);
        while !path.is_empty() {
            let label = path_title(&path);
            let estimate = label
                .chars()
                .map(|ch| if ch.is_ascii() { 7. } else { 12. })
                .sum::<f32>()
                + 21.;
            if !parts.is_empty() && estimate > budget {
                break;
            }
            budget -= estimate;
            parts.push((label, path.clone()));
            path = parent_path(&path);
        }
        if !path.is_empty() && budget > 26. {
            row = row.child(
                self.icon_button("file-ellipsis", "more", true)
                    .w(px(22.))
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.edit_address(window, cx);
                    })),
            );
        }
        if self.path.is_empty() {
            row = row.child(div().text_size(px(12.)).child(tr("主页", "Home")));
        }
        for (i, (title, target)) in parts.into_iter().enumerate().rev() {
            row = row
                .child(
                    self.icon("chevron-right", 10.)
                        .text_color(color(&t.text_muted)),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("file-crumb-{i}")))
                        .min_w_0()
                        .px(px(5.))
                        .py(px(3.))
                        .truncate()
                        .text_size(px(12.))
                        .text_color(color(if i == 0 { &t.text } else { &t.text_secondary }))
                        .when(i == 0, |el| el.font_weight(FontWeight::SEMIBOLD))
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(&t.tertiary)))
                        .tooltip(crate::settings::settings_help(target.clone(), t.clone()))
                        .child(title)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            if i == 0 {
                                this.edit_address(window, cx);
                            } else {
                                this.navigate(target.clone(), true, window, cx);
                            }
                        })),
                );
        }
        row.child(div().flex_1().min_w_0())
            .child(
                self.icon("edit", 12.)
                    .text_color(color(&t.text_muted))
                    .mr(px(5.)),
            )
            .cursor_text()
            .on_click(cx.listener(|this, _, window, cx| this.edit_address(window, cx)))
            .into_any_element()
    }

    fn popup_button(
        &self,
        popup: Popup,
        id: &'static str,
        icon: &'static str,
        hint: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        let t = self.tokens.theme(self.dark);
        self.tool(id, icon, hint, true)
            .when(self.workspace.popup == Some(popup), |button| {
                button.bg(color(&t.selected))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if !this.current() || this.is_composing(cx) {
                    return;
                }
                this.workspace.popup = (this.workspace.popup != Some(popup)).then_some(popup);
                this.address_editing = false;
                this.focus.focus(window);
                cx.notify();
            }))
    }

    fn navigation(&self, layout: Layout, cx: &mut Context<Self>) -> gpui::Div {
        let t = self.tokens.theme(self.dark);
        let home = self.path.is_empty();
        let mut nav = div()
            .h(px(44.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(8.))
            .child(
                self.tool(
                    "file-browser-up",
                    "arrow-up",
                    tr("上一级  Alt+↑", "Up  Alt+↑"),
                    !home,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    if !this.path.is_empty() {
                        this.navigate(parent_path(&this.path), true, window, cx)
                    }
                })),
            )
            .child(self.address_bar(layout.main - if home { 52. } else { 217. }, cx));
        if !home {
            nav = nav.child(self.popup_button(
                Popup::Sort,
                "file-sort",
                "sort",
                tr("排序", "Sort"),
                cx,
            ));
            let mut modes = div()
                .flex()
                .p(px(2.))
                .rounded(px(6.))
                .bg(color(&t.search_background))
                .flex_none();
            for (view, id, hint) in [
                (
                    View::Details,
                    "file-details",
                    tr("详细信息  Ctrl+Shift+6", "Details  Ctrl+Shift+6"),
                ),
                (
                    View::List,
                    "file-list",
                    tr("紧凑列表  Ctrl+Shift+5", "List  Ctrl+Shift+5"),
                ),
                (
                    View::Grid,
                    "file-grid",
                    tr("大图标  Ctrl+Shift+2", "Large icons  Ctrl+Shift+2"),
                ),
            ] {
                let glyph =
                    match view {
                        View::Grid => self.icon("grid", 16.).into_any_element(),
                        View::List => self.icon("list", 16.).into_any_element(),
                        View::Details => div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .children((0..3).map(|_| {
                                div().flex().gap(px(2.)).children([2., 6., 3.].map(|w| {
                                    div().w(px(w)).h(px(1.5)).bg(color(&t.text_secondary))
                                }))
                            }))
                            .into_any_element(),
                    };
                modes = modes.child(
                    div()
                        .id(id)
                        .w(px(28.))
                        .h(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(&t.tertiary)))
                        .child(glyph)
                        .tooltip(crate::settings::settings_help(hint.into(), t.clone()))
                        .when(self.workspace.view == view, |el| {
                            el.bg(color(&t.selected))
                                .border_1()
                                .border_color(color(&t.accent).opacity(0.36))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| this.set_view(view, cx))),
                );
            }
            nav = nav.child(modes).child(
                self.tool(
                    "file-info",
                    "panel-right",
                    tr("预览和信息  空格", "Preview and info  Space"),
                    true,
                )
                .when(self.workspace.info, |el| el.bg(color(&t.selected)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.workspace.info = !this.workspace.info;
                    cx.notify();
                })),
            );
        }
        nav
    }

    fn popup(&self, popup: Popup, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.tokens.theme(self.dark);
        let is_sort = popup == Popup::Sort;
        let item = |id: &'static str, icon: &str, label: &'static str, enabled: bool| {
            div()
                .id(id)
                .h(px(30.))
                .flex_none()
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(5.))
                .text_size(px(12.))
                .opacity(if enabled { 1. } else { 0.4 })
                .when(enabled, |el| {
                    el.cursor_pointer().hover(|s| s.bg(color(&t.hover)))
                })
                .child(self.icon(icon, 14.))
                .child(label)
        };
        let mut menu = div()
            .id("file-popup")
            .occlude()
            .absolute()
            .top(px(
                self.tokens.file_browser_proposal.caption_height + if is_sort { 37. } else { -2. }
            ))
            .right(px(if is_sort { 126. } else { 34. }))
            .w(px(if is_sort { 158. } else { 185. }))
            .p(px(4.))
            .flex()
            .flex_col()
            .rounded(px(7.))
            .border_1()
            .border_color(color(&t.border))
            .bg(color(&t.surface))
            .shadow_lg()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            );
        if is_sort {
            for (field, id) in
                Field::ALL
                    .into_iter()
                    .zip(["sort-name", "sort-time", "sort-kind", "sort-size"])
            {
                let active = self.workspace.sort.field == field;
                menu = menu.child(
                    item(
                        id,
                        if !active {
                            "sort"
                        } else if self.workspace.sort.descending {
                            "arrow-down"
                        } else {
                            "arrow-up"
                        },
                        field.label(),
                        true,
                    )
                    .when(active, |el| {
                        el.text_color(color(&t.accent)).bg(color(&t.selected))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.change_sort(field, cx))),
                );
            }
        } else if let Some(panel) = &self.embedded {
            let enabled = !self.path.is_empty();
            menu = menu
                .child(
                    item(
                        "file-docked-copy",
                        "copy",
                        tr("复制路径", "Copy path"),
                        enabled,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.workspace.popup = None;
                        if !this.path.is_empty() && this.current() {
                            cx.emit(FileBrowserEvent::CopyPath(this.path.clone()));
                        }
                        cx.notify();
                    })),
                )
                .child(
                    item(
                        "file-docked-menu",
                        if panel.in_file_menu { "delete" } else { "star" },
                        if panel.in_file_menu {
                            tr("从文件菜单移除", "Remove from file menu")
                        } else {
                            tr("加入文件菜单", "Add to file menu")
                        },
                        enabled,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.workspace.popup = None;
                        if !this.path.is_empty() && this.current() {
                            cx.emit(FileBrowserEvent::ToggleFileMenu(this.path.clone()));
                        }
                        cx.notify();
                    })),
                );
        }
        menu
    }

    // Use the same widths and insets for the column headers and virtual rows.
    fn fields(width: f32) -> impl Iterator<Item = (Field, f32)> {
        [
            (Field::Name, 0.),
            (Field::Modified, if width >= 412. { 122. } else { 0. }),
            (Field::Kind, if width >= 525. { 76. } else { 0. }),
            (Field::Size, 68.),
        ]
        .into_iter()
        .filter(|(field, width)| *field == Field::Name || *width > 0.)
    }

    fn table_header(&self, width: f32, cx: &mut Context<Self>) -> gpui::Div {
        let t = self.tokens.theme(self.dark);
        let mut row = div()
            .w_full()
            .flex_none()
            .h(px(29.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(9.))
            .border_b_1()
            .border_color(color(&t.border).opacity(0.75));
        for (field, size) in Self::fields(width) {
            let active = self.workspace.sort.field == field;
            row = row.child(
                div()
                    .id(SharedString::from(format!("file-header-{field:?}")))
                    .when(field == Field::Name, |el| el.flex_1().min_w_0().pl(px(25.)))
                    .when(size > 0., |el| el.w(px(size)).flex_none())
                    .when(field == Field::Size, |el| el.justify_end())
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .h(px(24.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .text_size(px(11.))
                    .text_color(color(if active { &t.text } else { &t.text_muted }))
                    .hover(|s| s.bg(color(&t.tertiary)))
                    .child(field.label())
                    .when(active, |el| {
                        el.child(
                            self.icon(
                                if self.workspace.sort.descending {
                                    "arrow-down"
                                } else {
                                    "arrow-up"
                                },
                                11.,
                            )
                            .text_color(color(&t.accent)),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.change_sort(field, cx))),
            );
        }
        row
    }

    fn entry_cell(&self, position: usize, width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.tokens.theme(self.dark);
        let index = self.visible[position];
        let entry = &self.entries[index];
        let grid = self.workspace.view == View::Grid;
        let selected = self.cursor == Some(position);
        let mut cell = div()
            .id(("file-entry", index))
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(9.))
            .px(px(8.))
            .rounded(px(6.))
            .when(grid, |el| {
                el.flex_1().flex_col().justify_center().h(px(94.))
            })
            .when(!grid, |el| {
                el.w_full().h(px(if self.workspace.view == View::List {
                    26.
                } else {
                    31.
                }))
            })
            .when(selected, |el| el.bg(color(&t.selected)))
            .when(!selected, |el| el.hover(|s| s.bg(color(&t.hover))))
            .child(self.tinted_icon(&entry.kind, entry_icon(entry), if grid { 35. } else { 16. }))
            .child(
                div()
                    .min_w_0()
                    .when(grid, |el| {
                        // GPUI measures percentages as zero on the first pass of
                        // a flex-column grid tile. Give ellipsis a definite width.
                        let tile =
                            (width - 28. - (self.columns - 1) as f32 * 6.) / self.columns as f32;
                        el.w(px((tile - 16.).max(1.))).text_center()
                    })
                    .when(!grid, |el| el.flex_1())
                    .truncate()
                    .text_size(px(12.))
                    .child(entry.name.clone()),
            );
        if !grid {
            for (field, size) in Self::fields(width).skip(1) {
                if self.workspace.view == View::List && field != Field::Size {
                    continue;
                }
                let text = match field {
                    Field::Modified => display_time(entry.modified_unix_ms),
                    Field::Kind => kind_label(entry).to_string(),
                    Field::Size => entry.size_bytes.map(display_size).unwrap_or_default(),
                    Field::Name => unreachable!(),
                };
                cell = cell.child(
                    div()
                        .w(px(size))
                        .flex_none()
                        .text_color(color(&t.text_muted))
                        .text_size(px(11.))
                        .when(field == Field::Size, |el| el.text_right())
                        .truncate()
                        .child(text),
                );
            }
        }
        let epoch = self.epoch;
        let name_width = if grid {
            (width - 28.) / self.columns as f32 - 22.
        } else {
            let metadata = Self::fields(width)
                .filter(|(field, _)| {
                    *field == Field::Size
                        || (self.workspace.view == View::Details && *field != Field::Name)
                })
                .map(|(_, size)| size + 9.)
                .sum::<f32>();
            width - metadata - 68.
        };
        let may_truncate = entry
            .name
            .chars()
            .map(|c| if c.is_ascii() { 7. } else { 12. })
            .sum::<f32>()
            > name_width;
        cell.when(may_truncate, |el| {
            el.tooltip(crate::settings::settings_help(
                entry.name.clone(),
                t.clone(),
            ))
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                if !this.current()
                    || this.is_composing(cx)
                    || this.epoch != epoch
                    || this.visible.get(position) != Some(&index)
                {
                    return;
                }
                let open = &this.entries[index];
                if event.modifiers.control && open.is_dir && this.embedded.is_some() {
                    cx.emit(FileBrowserEvent::OpenPanel(open.path.clone()));
                    return;
                }
                this.cursor = Some(position);
                this.address_editing = false;
                this.focus.focus(window);
                cx.notify();
                if event.click_count == 2 {
                    this.open_entry(open.clone(), window, cx);
                }
            }),
        )
    }

    fn render_row(&self, index: usize, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(index) else {
            return div().into_any_element();
        };
        let t = self.tokens.theme(self.dark);
        let mut line = div().w_full().flex().gap(px(6.));
        let card = |id: String, path: String| {
            div()
                .id(SharedString::from(id))
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(12.))
                .rounded(px(7.))
                .bg(color(&t.search_background))
                .cursor_pointer()
                .hover(|s| s.bg(color(&t.tertiary)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.navigate(path.clone(), true, window, cx)
                }))
        };
        match row {
            Row::Entries(range) => {
                for pos in range.clone() {
                    line = line.child(self.entry_cell(pos, width, cx));
                }
                for _ in range.len()..self.columns {
                    line = line.child(div().flex_1());
                }
            }
            Row::Label(label, count) => {
                line = line
                    .h(px(37.))
                    .pl(px(5.))
                    .items_center()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(*label)
                    .child(
                        div()
                            .text_color(color(&t.text_muted))
                            .text_size(px(11.))
                            .child(count.to_string()),
                    );
            }
            Row::Places(places) => {
                line = line.pb(px(6.));
                for (cell, place) in places.iter().enumerate() {
                    line = line.child(
                        card(format!("home-place-{index}-{cell}"), place.path.clone())
                            .h(px(56.))
                            .child(self.tinted_icon(&place.kind, place_icon(&place.kind), 20.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(12.))
                                            .child(place.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(10.5))
                                            .text_color(color(&t.text_muted))
                                            .child(place.path.clone()),
                                    ),
                            ),
                    );
                }
                if places.len() == 1 {
                    line = line.child(div().flex_1());
                }
            }
            Row::Drives(drives) => {
                line = line.pb(px(6.));
                for (cell, drive) in drives.iter().enumerate() {
                    let mut desc = div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .truncate()
                                .child(drive.name.clone()),
                        );
                    let hint = if let Some(cap) = &drive.capacity {
                        desc = desc.child(self.capacity(cap, 4.));
                        format!(
                            "{} {} / {}",
                            display_size(cap.free_bytes),
                            tr("可用", "free"),
                            display_size(cap.total_bytes)
                        )
                    } else {
                        format!(
                            "{} · {}",
                            drive_kind(&drive.kind),
                            tr("容量未知", "Capacity unavailable")
                        )
                    };
                    line = line.child(
                        card(format!("home-drive-{index}-{cell}"), drive.path.clone())
                            .h(px(76.))
                            .child(self.drive_icon(drive, false))
                            .child(
                                desc.child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(color(&t.text_muted))
                                        .truncate()
                                        .child(hint),
                                ),
                            ),
                    );
                }
                if drives.len() < self.columns {
                    line = line.child(div().flex_1());
                }
            }
        }
        line.into_any_element()
    }

    fn info_pane(&self, layout: Layout, cx: &mut Context<Self>) -> impl IntoElement {
        let side = layout.side_info;
        let preview = self.preview_block(side, cx);
        let has_content = preview.is_some();
        let t = self.tokens.theme(self.dark);
        let selected = self.selected_entry();
        let (name, kind, icon, detail, path) = if let Some(entry) = selected {
            let size = entry
                .size_bytes
                .map(|size| format!(" · {}", display_size(size)))
                .unwrap_or_default();
            (
                entry.name.clone(),
                entry.kind.as_str(),
                entry_icon(entry),
                format!("{}{}", kind_label(entry), size),
                entry.path.clone(),
            )
        } else {
            (
                path_title(&self.path),
                "folder",
                "folder-open",
                format!(
                    "{} · {} {}",
                    tr("文件夹", "Folder"),
                    self.item_count(),
                    tr("项", "items")
                ),
                self.path.clone(),
            )
        };
        div()
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(13.))
            .overflow_hidden()
            .when(side, |el| {
                el.flex_col()
                    .w(px(layout.info_width))
                    .h_full()
                    .pt(px(32.))
                    .border_l_1()
            })
            .when(!side, |el| {
                el.w_full()
                    .h(px(if has_content { 164. } else { 82. }))
                    .max_h(relative(0.46))
                    .when(has_content, |el| el.py(px(10.)))
                    .border_t_1()
            })
            .border_color(color(&t.border))
            .text_size(px(11.))
            .text_color(color(&t.text_muted))
            .child(
                preview
                    .unwrap_or_else(|| self.tinted_icon(kind, icon, if side { 50. } else { 28. })),
            )
            .child(
                div()
                    .min_w_0()
                    .when(side, |el| el.w(px(layout.info_width - 28.)))
                    .when(!side, |el| el.flex_1().pr(px(20.)))
                    .flex()
                    .flex_col()
                    .gap(px(if side { 10. } else { 3. }))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(&t.text))
                            .child(name),
                    )
                    .when_some(self.preview_label(), |el, label| {
                        el.child(
                            div()
                                .truncate()
                                .text_color(color(&t.text_secondary))
                                .child(label),
                        )
                    })
                    .child(div().truncate().child(detail))
                    .when_some(selected, |el, entry| {
                        el.child(div().truncate().child(display_time(entry.modified_unix_ms)))
                    })
                    .child(
                        div()
                            .id("info-path")
                            .truncate()
                            .tooltip(crate::settings::settings_help(path.clone(), t.clone()))
                            .child(path),
                    ),
            )
            .child(
                self.icon_button("close-info", "close", true)
                    .size(px(22.))
                    .absolute()
                    .top(px(5.))
                    .right(px(5.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.workspace.info = false;
                        cx.notify();
                    })),
            )
    }

    fn contents(&self, width: f32, cx: &mut Context<Self>) -> gpui::Div {
        let t = self.tokens.theme(self.dark);
        let mut body = div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .px(px(8.));
        if self.loading || self.error.is_some() || self.rows.is_empty() {
            let text = if self.loading {
                tr("正在读取目录…", "Loading…")
            } else if self.error.is_some() {
                tr("无法访问此位置", "Unable to access this location")
            } else if self.query.is_empty() {
                tr("此文件夹为空", "Empty folder")
            } else {
                tr("没有匹配的项目", "No matches")
            };
            let mut state = div()
                .flex_1()
                .min_h_0()
                .px(px(20.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .text_color(color(&t.text_muted))
                .child(self.icon(
                    if self.query.is_empty() {
                        "folder-open"
                    } else {
                        "search"
                    },
                    28.0,
                ))
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(color(&t.text))
                        .child(text),
                );
            if let Some(error) = &self.error {
                state = state
                    .child(
                        div()
                            .max_w(px(280.0))
                            .text_size(px(11.0))
                            .child(error.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                self.button("file-browser-error-parent", tr("返回上一级", "Go up"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.navigate(parent_path(&this.path), true, window, cx)
                                    })),
                            )
                            .child(
                                self.button("file-browser-error-retry", tr("重试", "Retry"))
                                    .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
                            ),
                    );
            } else if !self.query.is_empty() && !self.loading {
                state = state.child(div().text_size(px(11.0)).child(tr(
                    "只筛选当前文件夹的名称，不搜索子文件夹。",
                    "Filters only this folder, without searching subfolders.",
                )));
            }
            body = body.child(state);
        } else {
            if self.workspace.view == View::Details && !self.path.is_empty() {
                body = body.child(self.table_header(width, cx));
            }
            let weak = cx.weak_entity();
            let virtual_list = list(self.list.clone(), move |index, _, cx| {
                weak.update(cx, |this, cx| this.render_row(index, width, cx))
                    .unwrap_or_else(|_| div().into_any_element())
            })
            .flex_1()
            .min_h_0()
            .w_full();
            let weak = cx.weak_entity();
            let changed = Rc::new(move |_: &mut Window, cx: &mut App| {
                let _ = weak.update(cx, |_, cx| cx.notify());
            });
            body = body.child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .pb(px(4.0))
                    .child(virtual_list)
                    .child(self.scrollbar.render(
                        "file-browser-scrollbar",
                        ScrollbarTarget::List(self.list.clone()),
                        self.epoch,
                        ScrollbarStyle {
                            ink: color(&t.text_muted),
                            metrics: self.tokens.scrollbar,
                            always_visible: false,
                        },
                        changed,
                    )),
            );
        }

        body
    }

    fn status(&self) -> String {
        if self.loading {
            tr("正在读取…", "Reading…").into()
        } else if self.error.is_some() {
            tr("位置不可用", "Location unavailable").into()
        } else if self.opening {
            tr("正在打开…", "Opening…").into()
        } else {
            let mut text = format!("{} {}", self.item_count(), tr("项", "items"));
            if !self.query.is_empty() && !self.path.is_empty() {
                text.push_str(&format!(" / {} {}", self.entries.len(), tr("项", "total")));
            }
            if let Some(item) = self.selected_entry() {
                text.push_str(&format!(
                    " · {}",
                    item.size_bytes.map(display_size).unwrap_or_else(|| tr(
                        "已选 1 项",
                        "1 selected"
                    )
                    .into())
                ));
            }
            text
        }
    }

    fn footer(&self, cx: &mut Context<Self>) -> gpui::Div {
        let t = self.tokens.theme(self.dark);
        let Some(panel) = &self.embedded else {
            return div()
                .flex_none()
                .h(px(self.tokens.file_browser_proposal.footer_height))
                .px(px(14.))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .text_size(px(11.))
                .text_color(color(&t.text_muted))
                .child(self.status())
                .child(div().min_w_0().truncate().child(if self.path.is_empty() {
                    tr(
                        "单击进入 · Ctrl+L 输入路径",
                        "Click to browse · Ctrl+L Enter path",
                    )
                } else {
                    tr(
                        "空格 预览 · 双击打开",
                        "Space Preview · Double-click to open",
                    )
                }));
        };
        let go_label = panel.go_label.clone();
        let target = self.go_target();
        let go_text = if go_label.is_empty() {
            tr("打开", "Open").to_string()
        } else {
            go_label
        };
        div()
            .h(px(40.0))
            .flex_none()
            .pl(px(12.0))
            .pr(px(6.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .border_t_1()
            .border_color(color(&t.border))
            .text_size(px(11.0))
            .text_color(color(&t.text_muted))
            .child(div().min_w_0().truncate().child(self.status()))
            .child(
                div()
                    .id("file-docked-go")
                    .min_w_0()
                    .h(px(28.0))
                    .px(px(12.0))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .rounded(px(5.0))
                    .bg(color(&t.accent))
                    .text_color(if self.dark {
                        color(&t.background)
                    } else {
                        gpui::white()
                    })
                    .text_size(px(12.0))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .opacity(if target.is_some() { 1.0 } else { 0.4 })
                    .when(target.is_some(), |button| {
                        button.cursor_pointer().hover(|style| style.opacity(0.88))
                    })
                    .child(self.icon("folder-open", 13.0).text_color(if self.dark {
                        color(&t.background)
                    } else {
                        gpui::white()
                    }))
                    .child(div().min_w_0().truncate().child(match &target {
                        Some(path) => format!("{go_text}「{}」", path_title(path)),
                        None => go_text,
                    }))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(path) = this
                            .go_target()
                            .filter(|_| this.current() && !this.is_composing(cx))
                        {
                            cx.emit(FileBrowserEvent::Go(path));
                        }
                    })),
            )
    }
}

impl Render for FileBrowserWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.tokens.theme(self.dark).clone();
        self.sync_preview(cx);
        let home = self.path.is_empty();
        let layout = self.workspace.layout(
            self.content_width(window),
            self.tokens.file_browser_proposal,
            !home,
        );
        let columns = self.workspace.columns(layout.list, home);
        if self.columns != columns {
            let first = self.list.logical_scroll_top().item_ix * self.columns;
            self.columns = columns;
            if home {
                self.reproject(cx);
            } else {
                self.wrap_entries();
                self.list.reset(self.rows.len());
                if !self.rows.is_empty() {
                    self.list.scroll_to_reveal_item(
                        self.cursor.unwrap_or(first).min(self.visible.len() - 1) / columns,
                    );
                }
            }
        }
        let mut main = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .mr(px(4.))
            .mb(px(4.))
            .when(layout.rail == 0., |el| el.ml(px(4.)))
            .rounded(px(9.))
            .bg(color(&t.surface))
            .border_1()
            .border_color(color(&t.border).opacity(0.75))
            .child(self.navigation(layout, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.contents(layout.list, cx))
                    .when(layout.side_info, |el| el.child(self.info_pane(layout, cx))),
            )
            .when(!home && self.workspace.info && !layout.side_info, |el| {
                el.child(self.info_pane(layout, cx))
            });
        if let Some(feedback) = &self.feedback {
            main = main.child(
                div()
                    .flex_none()
                    .min_h(px(32.0))
                    .px(px(12.0))
                    .py(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .border_t_1()
                    .border_color(color(&t.border))
                    .bg(color(&t.tab_active))
                    .text_size(px(11.0))
                    .child(div().flex_1().min_w_0().child(feedback.clone()))
                    .child(
                        self.icon_button("file-browser-dismiss-feedback", "close", true)
                            .w(px(22.0))
                            .h(px(22.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.feedback = None;
                                cx.notify();
                            })),
                    ),
            );
        }

        main = main.child(self.footer(cx));
        div()
            .id("file-browser-root")
            .when(self.embedded.is_some(), |el| el.rounded(px(11.)))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .track_focus(&self.focus)
            .font_family(self.tokens.typography.font_family.clone())
            .text_color(color(&t.text))
            .bg(color(&t.background))
            .capture_key_down(
                cx.listener(|this, event, window, cx| this.key_down(event, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.workspace.popup.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .child(self.title_bar(layout, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .when(layout.rail > 0., |body| {
                        body.child(self.sidebar(layout.rail, cx))
                    })
                    .child(main),
            )
            .when_some(self.workspace.popup, |root, popup| {
                root.child(self.popup(popup, cx))
            })
            .children(self.enlarged_picture(cx))
    }
}
