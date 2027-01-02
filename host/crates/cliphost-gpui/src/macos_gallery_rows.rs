//! GPUI presentation for the embedded RustShot tab. No filesystem calls here.
use super::*;

impl Action {
    pub(super) fn button(self, starred: bool) -> (&'static str, &'static str) {
        match self {
            Self::Preview => ("open-panel", tr("预览", "Preview")),
            Self::Convert => (
                "record",
                tr("截帧或制作 GIF…", "Extract Frame or Make GIF…"),
            ),
            Self::SaveMovie => ("file", tr("另存视频副本…", "Save Video Copy…")),
            Self::Copy => ("copy", tr("复制", "Copy")),
            Self::Pin => ("pin", tr("贴到屏幕", "Pin to screen")),
            Self::Edit => ("edit", tr("标注", "Annotate")),
            Self::Star if starred => ("star", tr("取消星标", "Remove star")),
            Self::Star => ("star", tr("加星标", "Star")),
            Self::Locate => ("desktop", tr("在屏幕上标出", "Locate on screen")),
            Self::Duplicate => ("plus", tr("再贴一张", "Pin another copy")),
            Self::Restore => ("history", tr("恢复贴图", "Restore pin")),
            Self::Pick(Batch::Inspect) => ("panel-right", tr("选择另一张图片对比…", "Choose another image to compare…")),
            Self::Pick(Batch::Stitch) => ("grid", tr("选择图片拼接…", "Select images to stitch…")),
            Self::Pick(Batch::Gif) => ("record", tr("选择图片制作 GIF…", "Select images for GIF…")),
            Self::Batch(command) | Self::Pick(command) => command.button(false),
        }
    }
}

impl Batch {
    pub(super) fn button(self, single: bool) -> (&'static str, &'static str) {
        match self {
            Self::Star => ("star", tr("全部加星标", "Star selection")),
            Self::Unstar => ("star", tr("全部取消星标", "Unstar selection")),
            Self::Reveal => ("folder", tr("在 Finder 中显示", "Show in Finder")),
            Self::Adjust => ("sliders", tr("调整图片…", "Adjust Image…")),
            Self::Inspect if single => ("panel-right", tr("查看与测量…", "Inspect and Measure…")),
            Self::Inspect => ("panel-right", tr("对比两张图片", "Compare two images")),
            Self::Stitch => ("grid", tr("按选择顺序拼接", "Stitch in selection order")),
            Self::Gif => (
                "record",
                tr("按选择顺序制作 GIF…", "Make GIF in Selection Order…"),
            ),
            Self::Pin => ("pin", tr("按选择顺序贴到屏幕", "Pin in selection order")),
            Self::Pdf if single => ("file", tr("生成 PDF…", "Create PDF…")),
            Self::Pdf => (
                "file",
                tr("按选择顺序生成 PDF", "Create PDF in selection order"),
            ),
            Self::Export if single => ("grid", tr("分割图片…", "Split Image…")),
            Self::Export => ("image", tr("导出所选图片", "Export selected images")),
        }
    }

    pub(super) fn is_tool(self) -> bool {
        !matches!(self, Self::Star | Self::Unstar | Self::Reveal)
    }

    fn tool_label(self, single: bool) -> Option<&'static str> {
        Some(match self {
            Self::Adjust => tr("调整", "Adjust"),
            Self::Inspect if single => tr("测量", "Measure"),
            Self::Inspect => tr("对比", "Compare"),
            Self::Stitch => tr("拼接", "Stitch"),
            Self::Gif => "GIF",
            Self::Pin => tr("贴图", "Pin"),
            Self::Pdf => "PDF",
            Self::Export if single => tr("分割", "Split"),
            Self::Export => tr("导出", "Export"),
            _ => return None,
        })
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

impl Category {
    pub(super) const TABS: [Self; 6] = [
        Self::Library,
        Self::Images,
        Self::Pins,
        Self::Videos,
        Self::Closed,
        Self::Starred,
    ];

    pub(super) fn tab_width(self, width: f32) -> f32 {
        if width < 296. || (width < 496. && matches!(self, Self::Closed | Self::Starred)) {
            return 26.;
        }
        let tight = width < 382.;
        match self {
            Self::Library => {
                if tight {
                    32.
                } else {
                    51.
                }
            }
            Self::Images | Self::Videos => {
                if tight {
                    48.
                } else {
                    62.
                }
            }
            Self::Pins => {
                if tight {
                    34.
                } else {
                    45.
                }
            }
            Self::Closed => 76.,
            Self::Starred => 63.,
        }
    }

    fn tab(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Library => (
                "all",
                tr("图库", "All"),
                tr("图库全部文件", "All gallery files"),
            ),
            Self::Images => (
                "image",
                tr("截图", "Images"),
                tr("截图、图片和 GIF", "Screenshots, images and GIFs"),
            ),
            Self::Pins => ("pins", tr("贴图", "Pins"), tr("活动贴图", "Active pins")),
            Self::Videos => (
                "record",
                tr("录屏", "Videos"),
                tr("录屏和视频", "Recordings and videos"),
            ),
            Self::Closed => (
                "history",
                tr("最近关闭", "Closed"),
                tr("最近关闭的贴图", "Recently closed pins"),
            ),
            Self::Starred => (
                "star",
                tr("星标", "Starred"),
                tr("星标文件", "Starred files"),
            ),
        }
    }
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
            .selection
            .active
            .and_then(|i| self.visible.iter().position(|&x| x == i))
        {
            self.scroll
                .scroll_to_item(index / self.columns(), ScrollStrategy::Center);
        }
    }

    fn header(&self, tokens: &DesignTokens, t: &ThemeTokens, cx: &mut Context<Self>) -> gpui::Div {
        let narrow = self.width < 382.;
        let generation = self.view_generation;
        let mut bar = div()
            .w_full()
            .flex()
            .items_center()
            .flex_none()
            .px(px(7.))
            .h(px(36.))
            .gap(px(2.));
        for (i, category) in Category::TABS.into_iter().enumerate() {
            if !self.page.is_some_and(|page| page.allows(category)) {
                continue;
            }
            let (symbol, label, help) = category.tab();
            let width = category.tab_width(self.width);
            let active = self.category == category;
            let hover = color(&t.hover);
            let ink = color(if active { &t.text } else { &t.text_secondary });
            bar = bar.child(
                div()
                    .id(("gallery-source", i))
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(24.))
                    .w(px(width))
                    .flex_none()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(if narrow { 11. } else { 12. }))
                    .whitespace_nowrap()
                    .text_color(ink)
                    .when(active, |e| e.bg(color(&t.neutral_active)))
                    .hover(move |style| style.bg(hover))
                    .when(width == 26., |e| e.child(icon(tokens, symbol, 15., ink)))
                    .when(width > 26., |e| e.child(label))
                    .tooltip(preference_tooltip(help.into(), t.clone()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.view_generation != generation
                            || this.menu.is_some()
                            || this.search.read(cx).is_composing()
                            || !this.current(cx)
                        {
                            return;
                        }
                        this.focus.focus(window);
                        if this.category != category {
                            let same_source = this.category.pins() == category.pins();
                            this.category = category;
                            if same_source && !this.entries.is_empty() {
                                this.filter(None, cx);
                            } else {
                                this.stamp = None;
                                this.reload(cx);
                            }
                        }
                    })),
            );
        }
        bar = bar.child(div().flex_1().min_w_0());
        if !self.category.pins() && self.width >= 350. {
            bar = bar.child(
                button(
                    tokens,
                    t,
                    "gallery-select-all",
                    (
                        "all",
                        tr(
                            "全选 ⌘A · ⌘点击多选 · ⇧点击选择范围",
                            "Select all ⌘A · ⌘-click to toggle · ⇧-click for a range",
                        ),
                    ),
                    false,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.view_generation == generation
                        && this.current(cx)
                        && !this.search.read(cx).is_composing()
                    {
                        this.focus.focus(window);
                        this.select_all(generation, window, cx);
                    }
                })),
            );
        }
        for (list, name, label) in [
            (false, "grid", tr("缩略图", "Thumbnails")),
            (true, "list", tr("列表", "List")),
        ] {
            bar = bar.child(
                button(tokens, t, name, (name, label), self.list == list).on_click(cx.listener(
                    move |this, _, window, cx| {
                        if this.view_generation != generation
                            || this.menu.is_some()
                            || !this.current(cx)
                            || this.search.read(cx).is_composing()
                        {
                            return;
                        }
                        this.focus.focus(window);
                        if this.list != list {
                            this.view_generation = this.view_generation.wrapping_add(1);
                            this.list = list;
                        }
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
        let ordinal = self.selection.order.iter().position(|i| *i == index);
        let selected = ordinal.is_some();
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
            if matches!(row.kind, Kind::Movie | Kind::Gif) {
                image = image.child(
                    div()
                        .absolute()
                        .right(px(3.))
                        .bottom(px(3.))
                        .rounded(px(4.))
                        .px(px(4.))
                        .h(px(16.))
                        .flex()
                        .items_center()
                        .bg(color(&t.surface))
                        .text_color(color(&t.text))
                        .text_size(px(10.))
                        .when(row.kind == Kind::Gif, |badge| badge.child("GIF"))
                        .when(row.kind == Kind::Movie, |badge| {
                            badge.child(icon(tokens, "play", 11., color(&t.text)))
                        }),
                );
            }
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
        if let Some(n) = ordinal.filter(|_| self.selection.order.len() > 1 || self.pick.is_some()) {
            image = image.child(
                div()
                    .absolute()
                    .left(px(3.))
                    .top(px(3.))
                    .rounded(px(5.))
                    .px(px(5.))
                    .min_w(px(18.))
                    .bg(color(&t.accent))
                    .text_color(gpui::rgb(0xffffff))
                    .text_size(px(11.))
                    .line_height(px(18.))
                    .text_center()
                    .child((n + 1).to_string()),
            );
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
        if let Some((w, h)) = self.dimensions.get(&index) {
            details = format!("{w}×{h}  ·  {details}");
        }
        let title = gpui::StyledText::new(row.label.clone());
        let metadata = gpui::StyledText::new(details);
        #[cfg(all(target_os = "macos", debug_assertions))]
        if self.fixture && self.visible.first() == Some(&index) {
            self.sample_labels.replace(Some((title.layout().clone(), metadata.layout().clone())));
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
                    .child(title),
            )
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(10.))
                    .line_height(px(15.))
                    .text_color(color(&t.text_muted))
                    .child(metadata),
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
                    .border_color(color(&t.accent).opacity(
                        if self.selection.active == Some(index) {
                            1.
                        } else {
                            0.55
                        },
                    ))
            })
            .when(!selected, |e| e.hover(move |s| s.bg(hover)))
            .when(self.pick.as_ref().is_some_and(|p| p.cursor == index), |e| {
                e.border_color(color(&t.accent))
            })
            .when(self.pick.is_some() && row.kind != Kind::Image, |e| {
                e.opacity(0.5).cursor_default()
            })
            .child(image)
            .child(text)
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    this.open_menu(index, generation, window, cx);
                }),
            )
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                    if event.modifiers.control {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.open_menu(index, generation, window, cx);
                    }
                }),
            )
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    if this.view_generation != generation
                        || this.menu.is_some()
                        || matches!(event, gpui::ClickEvent::Mouse(e)
                            if e.down.button != gpui::MouseButton::Left || e.down.modifiers.control
                                || e.up.button != gpui::MouseButton::Left || e.up.modifiers.control)
                        || !this.current(cx)
                        || this.search.read(cx).is_composing()
                    {
                        return;
                    }
                    this.focus.focus(window);
                    let modifiers = event.modifiers();
                    if this.pick.is_some() && event.click_count() > 1 {
                        return;
                    }
                    let twice = this.selection.sole() == Some(index)
                        && !modifiers.modified()
                        && event.click_count() == 2;
                    this.choose(index, modifiers.platform, modifiers.shift, cx);
                    if twice {
                        let action = this.entries[index].actions(this.masked())[0];
                        this.perform(action, generation, index, window, cx);
                    }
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

    fn tool_strip(
        &self,
        t: &ThemeTokens,
        choices: &[Batch],
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let n = self.selection.order.len();
        if n <= 1 && !self.tools_open {
            return None;
        }
        let generation = self.view_generation;
        let mut strip = div()
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .flex_wrap()
            .px(px(5.))
            .py(px(3.))
            .gap(px(3.))
            .bg(color(&t.surface))
            .text_size(px(12.))
            .text_color(color(&t.text_secondary));
        let mut any = false;
        let picks = selection::pick_options(&self.entries, &self.visible, &self.selection, self.masked());
        for (command, picking) in choices.iter().copied().map(|op| (op, false))
            .chain(picks.into_iter().map(|op| (op, true)))
        {
            let Some(label) = command.tool_label(n == 1 && !picking) else {
                continue;
            };
            any = true;
            let hover = color(&t.hover);
            strip = strip.child(
                div()
                    .id((if picking { "gallery-pick" } else { "gallery-image-action" }, command as usize))
                    .rounded(px(5.))
                    .bg(color(&t.secondary))
                    .px(px(if self.width < 360. { 6. } else { 10. }))
                    .line_height(px(24.))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .hover(move |e| e.bg(hover))
                    .when(self.pending.is_some(), |e| e.opacity(0.45))
                    .child(label)
                    .tooltip(preference_tooltip(
                        if picking { Action::Pick(command).button(false).1 } else { command.button(n == 1).1 }.into(),
                        t.clone(),
                    ))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if picking {
                            if this.tools_open {
                                this.start_pick(command, generation, window, cx);
                            }
                        } else {
                            this.batch(command, generation, window, cx);
                        }
                    })),
            );
        }
        if !any {
            let note = if n > 128 {
                tr(
                    "每批最多 128 项，请缩小选择范围。",
                    "Select up to 128 items per batch.",
                )
            } else if self.stamp.is_some_and(|s| s.masked) {
                tr(
                    "遮挡开启时仅可批量调整星标。",
                    "While masking is on, only stars can be changed in bulk.",
                )
            } else if self
                .selection
                .order
                .iter()
                .all(|i| self.entries[*i].kind == Kind::Image)
            {
                tr(
                    "图片工具每批最多 64 MB。",
                    "Image tools accept up to 64 MB per batch.",
                )
            } else {
                tr(
                    "仅静态图片可拼接或导出。",
                    "Select still images only to stitch or export.",
                )
            };
            strip = strip.child(note);
        }
        Some(strip)
    }

    fn footer(
        &self,
        tokens: &DesignTokens,
        t: &ThemeTokens,
        choices: &[Batch],
        cx: &mut Context<Self>,
    ) -> gpui::Div {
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
        let n = self.selection.order.len();
        let counter = if n > 1 {
            if cliphost_core::i18n::is_english() {
                format!("{n} selected")
            } else {
                format!("已选 {n} 项")
            }
        } else {
            format!("{} / {}", self.visible.len(), self.entries.len())
        };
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
        if let Some(index) = self.selection.sole() {
            let row = &self.entries[index];
            for &action in row.actions(self.masked()) {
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
        for &command in choices.iter().filter(|op| !op.is_tool()) {
            let label = command.button(n == 1);
            footer = footer.child(
                button(tokens, t, label.0, label, command == Batch::Unstar)
                    .when(self.pending.is_some(), |e| e.opacity(0.45))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.batch(command, generation, window, cx);
                    })),
            );
        }
        if n == 1 && choices.contains(&Batch::Pdf) {
            footer = footer.child(
                button(
                    tokens,
                    t,
                    "gallery-more",
                    ("more", tr("图片工具", "Image tools")),
                    self.tools_open,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.view_generation == generation
                        && this.current(cx)
                        && !this.search.read(cx).is_composing()
                    {
                        this.focus.focus(window);
                        this.tools_open = !this.tools_open;
                        this.view_generation = this.view_generation.wrapping_add(1);
                        cx.notify();
                    }
                })),
            );
        }
        if n > 1 {
            footer = footer.child(
                button(
                    tokens,
                    t,
                    "gallery-clear",
                    ("close", tr("取消选择 Esc", "Clear selection Esc")),
                    false,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.view_generation == generation
                        && this.current(cx)
                        && !this.search.read(cx).is_composing()
                    {
                        this.focus.focus(window);
                        this.select(Selection::default(), cx);
                    }
                })),
            );
        }
        if !self.category.pins() && self.page == Some(Page::Clipboard) {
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            self.selection.sole().filter(|&i| {
                self.entries[i]
                    .actions(self.masked())
                    .contains(&Action::Copy)
            }),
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
        #[cfg(target_os = "macos")]
        let body = body.when(!self.category.pins(), |body| {
            let generation = self.view_generation;
            body.on_action(
                cx.listener(move |panel, _: &crate::input::SelectAll, window, cx| {
                    panel.select_all(generation, window, cx);
                }),
            )
        });
        #[cfg(target_os = "macos")]
        let body = if let Some(Page::Settings { pins }) = self.page {
            body.child(self.settings_header(pins, tokens, t, cx))
        } else {
            body
        };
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
            } else if self.measurement.is_some() {
                tr(
                    "正在匹配图片和视频尺寸…",
                    "Checking image and video dimensions…",
                )
            } else if !self.query.is_empty() || self.range != (None, None) {
                tr("没有符合条件的项目", "No matching items")
            } else {
                match self.category {
                    Category::Library if self.page != Some(Page::Clipboard) => tr(
                        "用右上角的“导入与管理”添加图片或视频",
                        "Use Import & manage above to add images or videos",
                    ),
                    Category::Library => tr(
                        "用右下角的图库按钮导入图片或视频",
                        "Open the gallery below to import media",
                    ),
                    Category::Images => tr("还没有截图或图片", "No saved images yet"),
                    Category::Videos => tr("还没有录屏或视频", "No recordings or videos yet"),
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
                        } else if self.category == Category::Videos {
                            "record"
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
        let choices = self.choices();
        if let Some(pick) = &self.pick {
            return body.child(self.pick_bar(t, pick, &choices, cx));
        }
        if let Some(strip) = self.tool_strip(t, &choices, cx) {
            body = body.child(strip);
        }
        let body = body.child(self.footer(tokens, t, &choices, cx));
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        let body = body.children(self.inline_menu.as_ref().and_then(|menu| menu.layer(_window, cx)));
        body
    }
}
