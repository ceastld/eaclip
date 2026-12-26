//! 设置界面的卡片、设置行、开关、分段、按钮与键帽外观；状态和事件由各设置页挂接。
use crate::{
    capture_toolbar::Palette,
    theme::ThemeMode,
    toolbar_icons::{self, Icon},
};
use gpui::{
    div, prelude::*, px, rgb, AnyElement, App, Div, ElementId, FontWeight, SharedString, Stateful,
};

/// 设置窗口专用的层次底色；只影响辅助界面，不参与截图像素。
#[derive(Clone, Copy)]
pub(crate) struct Surface {
    pub page: u32,
    pub sidebar: u32,
    pub card: u32,
    pub raised: u32,
    pub line: u32,
    pub track: u32,
    pub nav_hover: u32,
    pub nav_selected: u32,
    pub on_accent: u32,
}

pub(crate) fn surface(cx: &App) -> Surface {
    let light = crate::theme::is_light(cx);
    let base = surface_for(light);
    if crate::theme::in_host(cx) {
        return Surface {
            page: if light { 0xf4f6fb } else { 0x1c1c1c },
            card: if light { 0xffffff } else { 0x252525 },
            line: if light { 0xd9e0ef } else { 0x383838 },
            track: if light { 0xf4f6fb } else { 0x1c1c1c },
            nav_selected: if light { 0xebf2ff } else { 0x2b333f },
            on_accent: crate::theme::palette(cx).on_accent,
            ..base
        };
    }
    base
}

/// 主窗口的次要文字也会出现在侧栏、分段底色与整行悬停底色上。
pub(crate) fn palette(cx: &App) -> Palette {
    if crate::theme::in_host(cx) {
        return crate::theme::palette(cx);
    }
    let light = crate::theme::is_light(cx);
    Palette {
        foreground: if light { 0x273340 } else { 0xe8edf3 },
        muted: if light { 0x576575 } else { 0xa2aebe },
        ..Palette::new(light)
    }
}

fn surface_for(light: bool) -> Surface {
    if light {
        Surface {
            page: 0xf7f8fa,
            sidebar: 0xeff2f5,
            card: 0xffffff,
            raised: 0xffffff,
            line: 0xdfe4e9,
            track: 0xeff2f5,
            nav_hover: 0xe5e9ee,
            nav_selected: 0xd4ede4,
            on_accent: 0xffffff,
        }
    } else {
        Surface {
            page: 0x16191e,
            sidebar: 0x111418,
            card: 0x20242b,
            raised: 0x333a44,
            line: 0x30363f,
            track: 0x161a20,
            nav_hover: 0x232830,
            nav_selected: 0x17372f,
            on_accent: 0x0d1f18,
        }
    }
}

/// 用设置窗口字体测量单行文字宽度（向上取整留出亚像素余量）。
pub(crate) fn text_width(
    window: &gpui::Window,
    text: &'static str,
    size: f32,
    weight: FontWeight,
) -> f32 {
    let font = gpui::Font {
        weight,
        ..gpui::font("Microsoft YaHei UI")
    };
    let line = window.text_system().shape_line(
        text.into(),
        px(size),
        &[gpui::TextRun {
            len: text.len(),
            font,
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        }],
        None,
    );
    f32::from(line.width).ceil() + 1.
}

/// 分组标题及其下方内容。
pub(crate) fn section(title: impl Into<SharedString>, palette: Palette) -> Div {
    div().flex().flex_col().flex_shrink_0().gap_2().child(
        div()
            .text_size(px(15.))
            .line_height(px(24.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(palette.foreground))
            .child(title.into()),
    )
}

/// 圆角卡片；行之间插入内缩分隔线。
pub(crate) fn card(surface: Surface, rows: impl IntoIterator<Item = AnyElement>) -> Div {
    let mut card = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .p_1()
        .rounded(px(12.))
        .border_1()
        .border_color(rgb(surface.line))
        .bg(rgb(surface.card));
    for (index, row) in rows.into_iter().enumerate() {
        if index > 0 {
            card = card.child(div().h(px(1.)).mx_3().bg(rgb(surface.line)));
        }
        card = card.child(row);
    }
    card
}

/// 左侧标题与说明、右侧控件的设置行；调用者追加控件和事件。
pub(crate) fn row(
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    palette: Palette,
) -> Div {
    row_layout().child(row_text(title.into(), description, palette))
}

/// 常规页的图标和文字始终成组，窄窗可将整组选项移到下一行。
pub(crate) fn general_row(
    icon: Icon,
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    palette: Palette,
) -> Div {
    row_layout().px_4().py(px(14.)).min_h(px(72.)).child(
        div()
            .min_w(px(0.))
            .flex_grow()
            .flex()
            .items_center()
            .gap_3()
            .child(toolbar_icons::action(icon, palette.muted).size(px(20.)))
            .child(row_text(title.into(), description, palette)),
    )
}

fn row_text(title: SharedString, description: Option<SharedString>, palette: Palette) -> Div {
    let mut text = div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(px(14.))
                .line_height(px(21.))
                .text_color(rgb(palette.foreground))
                .child(title),
        );
    if let Some(description) = description {
        text = text.child(
            div()
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(rgb(palette.muted))
                .child(description),
        );
    }
    text
}

fn row_layout() -> Div {
    div()
        .relative()
        .flex()
        .items_center()
        .gap_4()
        .min_h(px(56.))
        .px_3()
        .py(px(10.))
        .rounded_lg()
}

/// 纵向排列的表单块：小标题在上，输入或选项在下。
pub(crate) fn field_block(title: impl Into<SharedString>, palette: Palette) -> Div {
    div().flex().flex_col().gap_2().px_3().py_3().child(
        div()
            .text_size(px(13.))
            .text_color(rgb(palette.foreground))
            .child(title.into()),
    )
}

pub(crate) fn note(text: impl Into<SharedString>, palette: Palette) -> Div {
    div()
        .px_1()
        .text_size(px(12.))
        .line_height(px(18.))
        .text_color(rgb(palette.muted))
        .child(text.into())
}

/// 两种状态保持相同的滑块大小；切换由整行处理。
pub(crate) fn switch(checked: bool, palette: Palette, surface: Surface) -> Div {
    div()
        .relative()
        .w(px(40.))
        .h(px(22.))
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(if checked {
            palette.accent
        } else {
            palette.muted
        }))
        .child(
            div()
                .absolute()
                .top(px(3.))
                .left(px(if checked { 21. } else { 3. }))
                .size(px(16.))
                .rounded_full()
                .bg(rgb(if checked {
                    surface.on_accent
                } else {
                    surface.page
                })),
        )
}

pub(crate) fn segmented(surface: Surface) -> Div {
    div()
        .flex()
        .flex_wrap()
        .flex_shrink_0()
        .items_center()
        .gap(px(2.))
        .p(px(3.))
        .rounded_lg()
        .border_1()
        .border_color(rgb(surface.line))
        .bg(rgb(surface.track))
}

/// 用主窗口的实际配色绘制缩略图。系统模式同时展示浅色侧栏与深色正文。
fn theme_preview(mode: ThemeMode) -> Div {
    let sidebar = surface_for(mode != ThemeMode::Dark);
    let body = surface_for(mode == ThemeMode::Light);
    let nav_palette = Palette::new(mode != ThemeMode::Dark);
    let body_palette = Palette::new(mode == ThemeMode::Light);
    let bar = |width, color| {
        div()
            .w(gpui::relative(width))
            .h(px(4.))
            .rounded_full()
            .bg(rgb(color))
    };
    div()
        .size_full()
        .rounded(px(5.))
        .overflow_hidden()
        .flex()
        .child(
            div()
                .w(gpui::relative(0.34))
                .rounded_l(px(5.))
                .bg(rgb(sidebar.sidebar))
                .p(px(6.))
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(div().flex().gap(px(2.)).mb_1().children(
                    (0..3).map(|_| div().size(px(3.)).rounded_full().bg(rgb(nav_palette.muted))),
                ))
                .child(bar(1., nav_palette.accent))
                .child(bar(0.8, sidebar.line))
                .child(bar(0.6, sidebar.line)),
        )
        .child(
            div()
                .flex_1()
                .rounded_r(px(5.))
                .bg(rgb(body.page))
                .p_2()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(bar(0.5, body_palette.muted))
                .children([body_palette.accent, body.line].map(|color| {
                    div()
                        .h(px(12.))
                        .rounded(px(3.))
                        .bg(rgb(body.card))
                        .px_1()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(bar(0.45, body.line))
                        .child(bar(0.25, color))
                })),
        )
}

pub(crate) fn theme_choice(
    id: &'static str,
    mode: ThemeMode,
    selected: bool,
    palette: Palette,
) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .flex_1()
        .min_w(px(0.))
        .cursor_pointer()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.))
        .text_size(px(13.))
        .text_color(rgb(if selected {
            palette.accent
        } else {
            palette.foreground
        }))
        .when(selected, |choice| choice.font_weight(FontWeight::SEMIBOLD))
        .when(!selected, |choice| {
            choice.hover(move |s| s.text_color(rgb(palette.accent)))
        })
        .active(|s| s.opacity(0.8))
        .child(
            div()
                .relative()
                .w_full()
                .h(px(64.))
                .rounded(px(9.))
                .border_2()
                .border_color(rgb(if selected {
                    palette.accent
                } else {
                    palette.border
                }))
                .p(px(2.))
                .child(theme_preview(mode))
                .when(selected, |frame| {
                    frame.child(
                        div()
                            .absolute()
                            .right(px(5.))
                            .bottom(px(5.))
                            .size(px(16.))
                            .rounded_full()
                            .bg(rgb(palette.accent))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                toolbar_icons::action(Icon::Check, palette.on_accent).size(px(14.)),
                            ),
                    )
                }),
        )
        .child(mode.label())
}

pub(crate) fn segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    palette: Palette,
    surface: Surface,
) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .h(px(28.))
        .px_3()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded_md()
        .cursor_pointer()
        .text_size(px(13.))
        .when(active, |segment| {
            segment
                .bg(rgb(surface.raised))
                .text_color(rgb(palette.foreground))
                .font_weight(FontWeight::SEMIBOLD)
                .shadow_sm()
        })
        .when(!active, |segment| {
            segment.text_color(rgb(palette.muted)).hover(move |style| {
                style
                    .bg(rgb(surface.nav_hover))
                    .text_color(rgb(palette.foreground))
            })
        })
        .active(|style| style.opacity(0.8))
        .child(label.into())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ButtonKind {
    Primary,
    Secondary,
}

pub(crate) fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    kind: ButtonKind,
    palette: Palette,
    surface: Surface,
) -> Stateful<Div> {
    let primary = kind == ButtonKind::Primary;
    div()
        .id(id)
        .relative()
        .h(px(32.))
        .px(px(14.))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded_md()
        .cursor_pointer()
        .text_size(px(13.))
        .border_1()
        .when(primary, |button| {
            button
                .border_color(rgb(palette.accent))
                .bg(rgb(palette.accent))
                .text_color(rgb(surface.on_accent))
                .font_weight(FontWeight::SEMIBOLD)
                .hover(|style| style.opacity(0.9))
        })
        .when(!primary, |button| {
            button
                .border_color(rgb(palette.border))
                .bg(rgb(surface.raised))
                .text_color(rgb(palette.foreground))
                .hover(move |style| {
                    style
                        .border_color(rgb(palette.muted))
                        .bg(rgb(palette.hover))
                })
        })
        .active(|style| style.opacity(0.8))
        .child(label.into())
}

/// 可选中的小标签，用于预设、插入变量与日期格式。
pub(crate) fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    palette: Palette,
    surface: Surface,
) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .h(px(28.))
        .px(px(10.))
        .flex()
        .flex_shrink_0()
        .items_center()
        .rounded_md()
        .cursor_pointer()
        .text_size(px(12.))
        .border_1()
        .border_color(rgb(if active { palette.accent } else { surface.line }))
        .bg(rgb(if active {
            palette.selected
        } else {
            surface.raised
        }))
        .text_color(rgb(if active {
            palette.accent
        } else {
            palette.foreground
        }))
        .hover(move |style| {
            if active {
                style
            } else {
                style.bg(rgb(palette.hover))
            }
        })
        .child(label.into())
}

/// 快捷键各段显示为键帽。
pub(crate) fn keycaps(parts: &[String], palette: Palette, surface: Surface) -> Div {
    let mut keys = div().flex().flex_shrink_0().items_center().gap_1();
    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            keys = keys.child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(palette.muted))
                    .child("+"),
            );
        }
        keys = keys.child(
            div()
                .h(px(26.))
                .min_w(px(26.))
                .px_2()
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .border_1()
                .border_b_2()
                .border_color(rgb(surface.line))
                .bg(rgb(surface.raised))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(palette.foreground))
                .child(part.clone()),
        );
    }
    keys
}

pub(crate) fn badge(text: impl Into<SharedString>, palette: Palette, surface: Surface) -> Div {
    div()
        .h(px(22.))
        .px_2()
        .flex()
        .flex_shrink_0()
        .items_center()
        .rounded_md()
        .bg(rgb(surface.track))
        .text_size(px(12.))
        .text_color(rgb(palette.muted))
        .child(text.into())
}

/// 28×28 图标按钮；不可用时降低对比且不响应悬停。
pub(crate) fn icon_button(
    id: impl Into<ElementId>,
    icon: crate::toolbar_icons::Icon,
    enabled: bool,
    palette: Palette,
) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .size(px(28.))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded_md()
        .when(enabled, |button| {
            button
                .cursor_pointer()
                .hover(move |style| style.bg(rgb(palette.hover)))
        })
        .child(
            crate::toolbar_icons::action(
                icon,
                if enabled {
                    palette.foreground
                } else {
                    palette.border
                },
            )
            .size(px(16.)),
        )
}

/// 页眉右侧的页面级操作按钮；固定宽度（取各状态文案最宽者），不可用时变灰且不响应悬停。
pub(crate) fn header_button(
    id: impl Into<ElementId>,
    icon: crate::toolbar_icons::Icon,
    label: &'static str,
    width: f32,
    enabled: bool,
    palette: Palette,
    surface: Surface,
) -> Stateful<Div> {
    let color = if enabled {
        palette.foreground
    } else {
        palette.muted
    };
    div()
        .id(id)
        .relative()
        .h(px(32.))
        .w(px(width))
        .px(px(12.))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .rounded_md()
        .border_1()
        .border_color(rgb(surface.line))
        .bg(rgb(surface.raised))
        .text_size(px(13.))
        .text_color(rgb(color))
        .child(crate::toolbar_icons::action(icon, color).size(px(16.)))
        .child(label)
        .when(enabled, |button| {
            button
                .cursor_pointer()
                .hover(move |style| style.bg(rgb(palette.hover)))
        })
        .when(!enabled, |button| button.opacity(0.6))
}

/// `header_button` 的宽度：左右内边距 12、图标 16、间距 6、边框 2。
pub(crate) fn header_button_width(window: &gpui::Window, labels: &[&'static str]) -> f32 {
    let label = labels
        .iter()
        .map(|text| text_width(window, text, 13., FontWeight::NORMAL))
        .fold(0., f32::max);
    label + 24. + 16. + 6. + 2.
}

/// 悬停说明浮层的内容。
struct Hint(SharedString);
impl gpui::Render for Hint {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let palette = crate::theme::palette(cx);
        let surface = surface(cx);
        div()
            .max_w(px(420.))
            .px_3()
            .py_2()
            .rounded_md()
            .border_1()
            .border_color(rgb(surface.line))
            .bg(rgb(surface.raised))
            .text_size(px(12.))
            .line_height(px(18.))
            .text_color(rgb(palette.foreground))
            .child(self.0.clone())
    }
}

pub(crate) fn hint(
    text: impl Into<SharedString>,
) -> impl Fn(&mut gpui::Window, &mut App) -> gpui::AnyView {
    let text = text.into();
    move |_, cx| cx.new(|_| Hint(text.clone())).into()
}

/// 带悬停说明的“?”小圆标，用来收起次要的长说明。
pub(crate) fn help_badge(
    id: impl Into<ElementId>,
    text: &'static str,
    palette: Palette,
    surface: Surface,
) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(18.))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(rgb(surface.line))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(palette.muted))
        .hover(move |style| style.text_color(rgb(palette.foreground)))
        .child("?")
        .tooltip(hint(text))
}
