//! Stateless GPUI settings controls. Callers own focus, animation and event handlers.
use gpui::{div, prelude::*, px, AnyElement, Div, Hsla};

pub(crate) fn switch(
    width: f32,
    height: f32,
    progress: f32,
    border: Hsla,
    track: Hsla,
    thumb: Hsla,
) -> Div {
    let knob = (height - 6.).max(1.);
    let travel = (width - 6. - knob).max(0.);
    div()
        .flex_none()
        .w(px(width))
        .h(px(height))
        .rounded_full()
        .border_1()
        .border_color(border)
        .p(px(2.))
        .flex()
        .bg(track)
        .child(
            div()
                .relative()
                .left(px(travel * progress.clamp(0., 1.)))
                .flex_none()
                .size(px(knob))
                .rounded_full()
                .bg(thumb),
        )
}

pub(crate) fn segmented(border: Hsla, track: Hsla) -> Div {
    div()
        .flex()
        .flex_wrap()
        .min_w_0()
        .items_center()
        .gap(px(2.))
        .p(px(3.))
        .rounded(px(8.))
        .border_1()
        .border_color(border)
        .bg(track)
}

pub(crate) fn card_rows(
    rows: impl IntoIterator<Item = AnyElement>,
    inset: f32,
    separator: Hsla,
) -> Div {
    let mut card = div().w_full().min_w_0().flex_none().flex().flex_col();
    for (index, row) in rows.into_iter().enumerate() {
        if index > 0 {
            card = card.child(
                div()
                    .h(px(1.))
                    .flex_none()
                    .mx(px(inset.max(0.)))
                    .bg(separator),
            );
        }
        card = card.child(row);
    }
    card
}

pub(crate) fn card(rows: Div, radius: f32, border: Hsla, background: Hsla) -> Div {
    rows.p(px(4.))
        .rounded(px(radius))
        .border_1()
        .border_color(border)
        .bg(background)
}
