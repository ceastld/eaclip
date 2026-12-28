//! 视频窗口控制条的公共绘制与坐标换算。
use crate::{
    settings_widgets,
    toolbar_icons::{self, Icon},
};
use gpui::{canvas, div, prelude::*, px, rgb, App, Bounds, Div, Pixels, SharedString, Stateful};
use std::{cell::Cell, rc::Rc};

pub(crate) type SliderBounds = Rc<Cell<Option<Bounds<Pixels>>>>;

pub(crate) fn button(
    id: &'static str,
    label: impl Into<SharedString>,
    active: bool,
    cx: &App,
) -> Stateful<Div> {
    control(id, active, cx).px(px(8.)).child(label.into())
}

/// 图标和文字共用命中区域。窄窗收起文字时，悬停仍显示完整名称与快捷键。
pub(super) fn command(
    id: &'static str,
    icon: Icon,
    label: Option<&'static str>,
    hint: impl Into<SharedString>,
    active: bool,
    cx: &App,
) -> Stateful<Div> {
    let p = settings_widgets::palette(cx);
    control(id, active, cx)
        .tooltip(settings_widgets::hint(hint.into()))
        .gap(px(5.))
        .child(toolbar_icons::action(icon, p.foreground).size(px(16.)))
        .when_some(label, |item, label| item.px(px(8.)).child(label))
}

fn control(id: &'static str, active: bool, cx: &App) -> Stateful<Div> {
    let p = settings_widgets::palette(cx);
    let surface = settings_widgets::surface(cx);
    div()
        .id(id)
        .h(px(30.))
        .min_w(px(30.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .cursor_pointer()
        .text_size(px(12.))
        .whitespace_nowrap()
        .text_color(rgb(p.foreground))
        .when(active, |item| {
            item.bg(rgb(surface.nav_selected))
                .border_1()
                .border_color(rgb(p.accent))
                .font_weight(gpui::FontWeight::SEMIBOLD)
        })
        .hover(move |style| style.bg(rgb(p.hover)))
        .active(|style| style.opacity(0.75))
}

pub(crate) fn slider(
    id: &'static str,
    ratio: f32,
    bounds: SliderBounds,
    cx: &App,
) -> Stateful<Div> {
    let p = crate::theme::palette(cx);
    let ratio = if ratio.is_finite() {
        ratio.clamp(0., 1.)
    } else {
        0.
    };
    div()
        .id(id)
        .relative()
        .h(px(24.))
        .w_full()
        .cursor_pointer()
        .flex()
        .items_center()
        .child(
            div()
                .relative()
                .w_full()
                .h(px(4.))
                .rounded_full()
                .bg(rgb(p.border))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .h_full()
                        .w(gpui::relative(ratio))
                        .rounded_full()
                        .bg(rgb(p.accent))
                        .child(
                            div()
                                .absolute()
                                .right(px(-5.))
                                .top(px(-3.))
                                .size(px(10.))
                                .rounded_full()
                                .bg(rgb(p.accent)),
                        ),
                ),
        )
        .child(
            canvas(
                move |layout, _, _| bounds.set(Some(layout)),
                |_, _, _, _| (),
            )
            .absolute()
            .size_full(),
        )
}

pub(crate) fn ratio_at(bounds: &SliderBounds, x: Pixels) -> Option<f32> {
    let bounds = bounds.get()?;
    let width = f32::from(bounds.size.width);
    (width > 0.).then(|| ((f32::from(x) - f32::from(bounds.origin.x)) / width).clamp(0., 1.))
}
