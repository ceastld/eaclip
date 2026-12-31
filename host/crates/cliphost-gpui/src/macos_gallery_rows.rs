//! GPUI presentation for the embedded RustShot tab. No filesystem calls here.
use super::*;

impl Action {
    fn button(self, starred: bool) -> (&'static str, &'static str) {
        match self {
            Self::Preview => ("open-panel", tr("预览", "Preview")),
            Self::Copy => ("copy", tr("复制", "Copy")),
            Self::Pin => ("pin", tr("贴到屏幕", "Pin to screen")),
            Self::Edit => ("edit", tr("标注", "Annotate")),
            Self::Star if starred => ("star", tr("取消星标", "Remove star")),
            Self::Star => ("star", tr("加星标", "Star")),
            Self::Locate => ("desktop", tr("在屏幕上标出", "Locate on screen")),
            Self::Duplicate => ("plus", tr("再贴一张", "Pin another copy")),
            Self::Restore => ("history", tr("恢复贴图", "Restore pin")),
        }
    }
}

fn icon(
    tokens: &DesignTokens,
    name: &str,
    size: f32,
    color: gpui::Hsla,
) -> crate::crisp_svg::CrispSvg {
    svg()
        .path(tokens.icons[name].clone())
        .size(px(size))
        .flex_none()
        .text_color(color)
}

fn button(
    tokens: &DesignTokens,
    t: &ThemeTokens,
    id: &'static str,
    label: (&'static str, &'static str),
    on: bool,
) -> gpui::Stateful<gpui::Div> {
    let hover = color(&t.hover);
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(26.))
        .flex_none()
        .rounded(px(5.))
        .cursor_pointer()
        .when(on, |e| e.bg(color(&t.tab_active)))
        .hover(move |s| s.bg(hover))
        .child(icon(
            tokens,
            label.0,
            15.,
            color(if on { &t.accent } else { &t.text_secondary }),
        ))
        .tooltip(preference_tooltip(label.1.into(), t.clone()))
}

impl Panel {
    pub(super) fn columns(&self) -> usize {
        if self.list {
            1
        } else {
            (((self.width - 12.) / 126.).floor() as usize).clamp(1, 8)
        }
    }

    pub(super) fn keep_selection(&self) {
        if let Some(index) = self
            .selected
            .and_then(|i| self.visible.iter().position(|&x| x == i))
        {
            self.scroll
                .scroll_to_item(index / self.columns(), ScrollStrategy::Center);
        }
    }

    fn header(&self, tokens: &DesignTokens, t: &ThemeTokens, cx: &mut Context<Self>) -> gpui::Div {
        let narrow = self.width < 395.;
        let tabs = [
            (Category::Library, tr("图库", "Library")),
            (Category::Pins, tr("贴图", "Pins")),
            (
                Category::Closed,
                if narrow {
                    tr("关闭", "Recent")
                } else {
                    tr("最近关闭", "Closed")
                },
            ),
            (Category::Starred, tr("星标", "Starred")),
        ];
        let mut bar = div()
            .w_full()
            .flex()
            .items_center()
            .flex_none()
            .px(px(7.))
            .h(px(36.))
            .gap(px(2.));
        for (i, (category, label)) in tabs.into_iter().enumerate() {
            let active = self.category == category;
            let hover = color(&t.hover);
            bar = bar.child(
                div()
                    .id(("gallery-source", i))
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(24.))
                    .px(px(if narrow { 4. } else { 8. }))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(if narrow { 11. } else { 12. }))
                    .whitespace_nowrap()
                    .text_color(color(if active { &t.text } else { &t.text_secondary }))
                    .when(active, |e| e.bg(color(&t.neutral_active)))
                    .hover(move |style| style.bg(hover))
                    .child(label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.search.read(cx).is_composing() || !this.current(cx) {
                            return;
                        }
                        this.focus.focus(window);
                        if this.category != category {
                            this.category = category;
                            this.reload(cx);
                        }
                    })),
            );
        }
        bar = bar.child(div().flex_1().min_w_0());
        for (list, name, label) in [
            (false, "grid", tr("缩略图", "Thumbnails")),
            (true, "list", tr("列表", "List")),
        ] {
            bar = bar.child(
                button(tokens, t, name, (name, label), self.list == list).on_click(cx.listener(
                    move |this, _, window, cx| {
                        if !this.current(cx) || this.search.read(cx).is_composing() {
                            return;
                        }
                        this.focus.focus(window);
                        this.list = list;
                        this.keep_selection();
                        cx.notify();
                    },
                )),
            );
        }
        bar
    }

    fn card(
        &self,
        index: usize,
        tokens: &DesignTokens,
        t: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let row = &self.entries[index];
        let selected = self.selected == Some(index);
        let generation = self.view_generation;
        let hover = color(&t.hover);
        let mut image = div()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(5.))
            .bg(color(&t.secondary))
            .overflow_hidden()
            .when(self.list, |e| e.w(px(66.)).h(px(46.)).flex_none())
            .when(!self.list, |e| e.w_full().h(px(92.)).flex_none());
        if let Some(Some(render)) = self.cache.get(&index) {
            image = image.child(
                img(render.clone())
                    .size_full()
                    .object_fit(gpui::ObjectFit::Contain),
            );
        } else {
            let symbol = match row.kind {
                Kind::Movie => "record",
                Kind::ImagePin => "pin",
                Kind::TextPin => "text",
                _ => "image",
            };
            image = image.child(icon(
                tokens,
                symbol,
                if self.list { 19. } else { 26. },
                color(&t.text_muted),
            ));
        }
        if row.starred {
            image = image.child(
                div()
                    .absolute()
                    .right(px(3.))
                    .top(px(3.))
                    .rounded(px(4.))
                    .p(px(3.))
                    .bg(color(&t.surface))
                    .child(icon(tokens, "star", 12., color(&t.pin))),
            );
        }
        let mut details = row.date();
        if self.list && !row.is_pin() {
            let size = if row.size < 1024 * 1024 {
                format!("{} KB", row.size.div_ceil(1024))
            } else {
                format!("{:.1} MB", row.size as f64 / 1048576.)
            };
            details = format!("{}  ·  {}  ·  {size}", details, row.description());
        }
        let text = div()
            .flex()
            .flex_col()
            .justify_center()
            .min_w_0()
            .overflow_hidden()
            .when(self.list, |e| e.flex_1().pl(px(8.)))
            .when(!self.list, |e| e.w_full())
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(color(&t.text))
                    .child(row.label.clone()),
            )
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(10.))
                    .line_height(px(15.))
                    .text_color(color(&t.text_muted))
                    .child(details),
            );
        div()
            .id(("gallery-card", index))
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .when(self.list, |e| e.items_center())
            .when(!self.list, |e| e.flex_col().gap(px(3.)))
            .p(px(5.))
            .rounded(px(8.))
            .cursor_pointer()
            .border_1()
            .border_color(gpui::transparent_black())
            .when(selected, |e| {
                e.bg(color(&t.selected))
                    .border_color(color(&t.accent).opacity(0.62))
            })
            .when(!selected, |e| e.hover(move |s| s.bg(hover)))
            .child(image)
            .child(text)
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    if this.view_generation != generation
                        || !this.current(cx)
                        || this.search.read(cx).is_composing()
                    {
                        return;
                    }
                    this.focus.focus(window);
                    let twice = this.selected == Some(index) && event.click_count() == 2;
                    if this.selected != Some(index) {
                        this.cancel();
                    }
                    this.selected = Some(index);
                    this.message = None;
                    if twice {
                        let action = this.entries[index].actions()[0];
                        this.perform(action, generation, index, window, cx);
                    }
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    fn render_range(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<gpui::Div> {
        if !self.current(cx) {
            return Vec::new();
        }
        // UniformList measures row zero before it asks for the visible rows.
        // Only the last range of the frame should change the thumbnail cache.
        if self
            .next_viewport
            .replace((self.view_generation, range.clone()))
            .is_none()
        {
            let weak = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = weak.update(cx, |panel, cx| {
                    if let Some((generation, range)) = panel.next_viewport.take() {
                        if generation == panel.view_generation && panel.current(cx) {
                            panel.request(range, cx);
                        }
                    }
                });
            });
        }
        let tokens = self.tokens.as_ref().unwrap();
        let t = tokens.theme(self.dark);
        let columns = self.columns();
        range
            .map(|n| {
                let mut line = div()
                    .flex()
                    .w_full()
                    .px(px(7.))
                    .pb(px(4.))
                    .gap(px(4.))
                    .h(px(if self.list { 64. } else { 146. }));
                for col in 0..columns {
                    line = match self.visible.get(n * columns + col) {
                        Some(&index) => line.child(self.card(index, tokens, t, cx)),
                        None => line.child(div().flex_1().min_w_0()),
                    };
                }
                line
            })
            .collect()
    }

    fn footer(&self, tokens: &DesignTokens, t: &ThemeTokens, cx: &mut Context<Self>) -> gpui::Div {
        let mut footer = div()
            .w_full()
            .flex()
            .items_center()
            .flex_none()
            .px(px(7.))
            .h(px(34.))
            .gap(px(2.))
            .border_t_1()
            .border_color(color(&t.border))
            .bg(color(&t.surface));
        let counter = format!("{} / {}", self.visible.len(), self.entries.len());
        footer = footer
            .child(
                button(
                    tokens,
                    t,
                    "gallery-refresh",
                    ("refresh", tr("刷新", "Refresh")),
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if !this.loading && this.pending.is_none() {
                        this.reload(cx);
                    }
                })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(color(&t.text_muted))
                    .text_size(px(11.))
                    .child(counter),
            );
        let generation = self.view_generation;
        if let Some(index) = self.selected {
            let row = &self.entries[index];
            for &action in row.actions() {
                let label = action.button(row.starred);
                footer = footer.child(
                    button(
                        tokens,
                        t,
                        label.0,
                        label,
                        action == Action::Star && row.starred,
                    )
                    .when(self.pending.is_some(), |e| e.opacity(0.45))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.perform(action, generation, index, window, cx)
                    })),
                );
            }
        }
        if !self.category.pins() {
            footer = footer.child(
                button(
                    tokens,
                    t,
                    "gallery-tools",
                    (
                        "folder-open",
                        tr(
                            "打开完整图库，导入或批量处理",
                            "Open gallery to import or batch edit",
                        ),
                    ),
                    false,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    if !this.current(cx) || this.pending.is_some() || !window.is_window_active() {
                        return;
                    }
                    #[cfg(any(test, debug_assertions))]
                    if this.fixture {
                        return;
                    }
                    #[cfg(target_os = "macos")]
                    if let Err(e) = rustshot::macos_gallery::show() {
                        this.message = Some(e);
                        cx.notify();
                    }
                })),
            );
        }
        footer
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .overflow_hidden();
        let Some(tokens) = self.tokens.as_ref() else {
            return body;
        };
        if !self.current(cx) {
            return body;
        }
        let t = tokens.theme(self.dark);
        #[cfg(target_os = "macos")]
        let body = body.when_some(
            self.selected
                .filter(|&i| self.entries[i].actions().contains(&Action::Copy)),
            |body, index| {
                let generation = self.view_generation;
                body.on_action(
                    cx.listener(move |panel, _: &crate::input::Copy, window, cx| {
                        if panel.focus.is_focused(window) {
                            panel.perform(Action::Copy, generation, index, window, cx);
                        }
                    }),
                )
            },
        );
        let mut body = body.child(self.header(tokens, t, cx));
        if let Some(message) = self
            .message
            .as_deref()
            .or_else(|| self.pending.map(|_| tr("正在处理…", "Working…")))
        {
            body = body.child(
                div()
                    .w_full()
                    .px(px(10.))
                    .pb(px(4.))
                    .text_size(px(12.))
                    .text_color(color(&t.text_secondary))
                    .child(message.to_owned()),
            );
        }
        if self.visible.is_empty() {
            let info = if self.loading {
                tr("正在读取图库…", "Loading gallery…")
            } else if !self.query.is_empty() || self.range != (None, None) {
                tr("没有符合条件的项目", "No matching items")
            } else {
                match self.category {
                    Category::Library => tr(
                        "用右下角的图库按钮导入图片或视频",
                        "Open the gallery below to import media",
                    ),
                    Category::Starred => tr("还没有星标项目", "No starred items yet"),
                    Category::Pins => tr("当前没有可用的贴图", "No available pins"),
                    Category::Closed => tr("没有可恢复的贴图", "No pins to restore"),
                }
            };
            body = body.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .text_size(px(12.))
                    .text_color(color(&t.text_muted))
                    .child(icon(
                        tokens,
                        if self.category.pins() {
                            "pins"
                        } else {
                            "image"
                        },
                        32.,
                        color(&t.text_muted),
                    ))
                    .child(info),
            );
        } else {
            let weak = cx.weak_entity();
            let generation = self.view_generation;
            body = body.child(
                gpui::uniform_list(
                    "mac-media-items",
                    self.visible.len().div_ceil(self.columns()),
                    move |range, _, cx| {
                        weak.update(cx, |panel, cx| {
                            if panel.view_generation == generation {
                                panel.render_range(range, cx)
                            } else {
                                Vec::new()
                            }
                        })
                        .unwrap_or_default()
                    },
                )
                .track_scroll(self.scroll.clone())
                .w_full()
                .flex_1()
                .min_h_0(),
            );
        }
        body.child(self.footer(tokens, t, cx))
    }
}
