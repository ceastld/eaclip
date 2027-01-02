//! Shared settings surfaces and spacing. Callers attach controls and events.

use gpui::{div, prelude::*, px, relative, AnyElement, Div, FontWeight, SharedString};
use gpui_rsx::rsx;

use super::settings_visual::SettingsPalette;
use crate::{
    preview::{SettingsTokens, ThemeTokens},
    view::color,
};

const CARD_INSET: f32 = 4.0;
pub(super) const COLUMN_WIDTH: f32 = 856.0;

pub(super) fn column_width(viewport: f32, tokens: &SettingsTokens) -> f32 {
    super::SettingsGeometry::new(viewport, tokens)
        .content_width
        .min(COLUMN_WIDTH)
}

pub(crate) fn row_width(viewport: f32, tokens: &SettingsTokens) -> f32 {
    (column_width(viewport, tokens) - 2.0 * (tokens.row_padding_x + 1.0)).max(0.0)
}

/// A miniature of the same sidebar and content panes used by the host.
pub(super) fn scheme_thumbnail(variant: &str, theme: &ThemeTokens, scheme: &str) -> Div {
    use crate::preview::{DesignTokens, TOKENS_JSON};
    static DEFAULTS: std::sync::LazyLock<DesignTokens> =
        std::sync::LazyLock::new(|| DesignTokens::from_json(TOKENS_JSON).unwrap());
    let pair = crate::custom_theme::preset(scheme).unwrap_or(&DEFAULTS.themes);
    theme_thumbnail(variant, theme, pair)
}

pub(super) fn theme_thumbnail(
    variant: &str,
    theme: &ThemeTokens,
    pair: &crate::preview::ThemeVariants,
) -> Div {
    let (light, dark) = (&pair.light, &pair.dark);
    let (left, right) = match variant {
        "auto" => (light, dark),
        "dark" => (dark, dark),
        "custom" => (theme, theme),
        _ => (light, light),
    };
    let line = |width, fill| {
        div()
            .flex_none()
            .w(relative(width))
            .h(px(3.))
            .rounded_full()
            .bg(fill)
    };
    let content = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(color(&right.background))
        .p(px(5.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(line(0.44, color(&right.text_secondary)))
        .children([true, false].map(|selected| {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_between()
                .bg(color(&right.surface))
                .px(px(5.))
                .rounded(px(3.))
                .child(line(0.53, color(&right.border_secondary)))
                .child(div().w(px(11.)).h(px(5.)).rounded_full().bg(color(if selected {
                    &right.accent
                } else {
                    &right.border_secondary
                })))
        }));
    div()
        .w_full()
        .min_w_0()
        .h(px(54.))
        .flex_none()
        .flex()
        .rounded(px(5.))
        .overflow_hidden()
        .border_1()
        .border_color(color(&theme.border))
        .child(
            div()
                .w(relative(0.33))
                .h_full()
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(5.))
                .pt(px(8.))
                .bg(color(&left.surface))
                .border_r_1()
                .border_color(color(&left.border))
                .child(line(0.78, color(&left.accent)))
                .child(line(0.92, color(&left.border_secondary)))
                .child(line(0.63, color(&left.border_secondary)))
                .child(line(0.81, color(&left.border_secondary))),
        )
        .child(content)
}

pub(super) fn switch(on: bool, s: &SettingsTokens, t: &ThemeTokens, palette: SettingsPalette) -> Div {
    let knob = (s.switch_height - 6.0).max(1.0);
    let travel = (s.switch_width - 6.0 - knob).max(0.0);
    div()
        .flex_none()
        .w(px(s.switch_width))
        .h(px(s.switch_height))
        .rounded_full()
        .border_1()
        .border_color(if on {
            color(&t.accent)
        } else {
            palette.control_border
        })
        .p(px(2.0))
        .flex()
        .bg(color(if on { &t.accent } else { &t.tertiary }))
        .child(
            div()
                .relative()
                .left(px(if on { travel } else { 0.0 }))
                .flex_none()
                .size(px(knob))
                .rounded_full()
                .bg(if on {
                    color(&t.surface)
                } else {
                    color(&t.text_muted)
                }),
        )
}

/// Route tabs keep a visible selection marker independent of hover and focus.
pub(super) fn tab(id: SharedString, active: bool, t: &ThemeTokens, p: SettingsPalette) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .relative()
        .flex_none()
        .h(px(32.))
        .px(px(10.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .text_size(px(13.))
        .whitespace_nowrap()
        .text_color(color(if active { &t.text } else { &t.text_secondary }))
        .when(active, |tab| {
            tab.font_weight(FontWeight::SEMIBOLD).child(
                div()
                    .absolute()
                    .bottom(px(0.))
                    .w(px(18.))
                    .h(px(3.))
                    .rounded_full()
                    .bg(color(&t.accent)),
            )
        })
        .when(!active, |tab| {
            tab.cursor_pointer().hover(move |style| style.bg(p.control_hover))
        })
}

/// One bounded content column serves every category and search.
pub(super) fn page_column() -> Div {
    rsx! {
        <div w_full max_w={px(COLUMN_WIDTH)} min_w_0 flex_none flex flex_col gap={px(20.0)} />
    }
}

pub(super) fn navigation_row(tokens: &SettingsTokens) -> Div {
    rsx! {
        <div relative min_h={px(tokens.sidebar_item_height)} px={px(10.0)} py={px(7.0)} flex
            items_center gap={px(9.0)} flex_none rounded={px(6.0)} text_size={px(14.0)}
            cursor_pointer />
    }
}

pub(super) fn navigation_marker(theme: &ThemeTokens) -> Div {
    rsx! {
        <div absolute left={px(0.0)} w={px(3.0)} h={px(16.0)} rounded_full
            bg={color(&theme.accent)} />
    }
}

/// Short enumerations share one track rather than separate outlined buttons.
pub(super) fn segmented(palette: SettingsPalette) -> Div {
    rsx! {
        <div flex flex_wrap min_w_0 items_center gap={px(2.0)} p={px(3.0)} rounded={px(8.0)}
            border_1 border_color={palette.card_border} bg={palette.control_hover} />
    }
}

/// A group heading followed by a card or another settings surface.
pub(crate) fn section(title: impl Into<SharedString>, tokens: &SettingsTokens, theme: &ThemeTokens) -> Div {
    let title = title.into();
    rsx! { <div w_full min_w_0 flex_none flex flex_col gap={px(8.0)} /> }.when(!title.is_empty(), |section| {
        section.child(rsx! {
            <div text_size={px(tokens.group_title_font_size)}
                font_weight={FontWeight::SEMIBOLD} text_color={color(&theme.text)}>
                {title}
            </div>
        })
    })
}

/// Keep separators outside hoverable rows, including translucent backgrounds.
pub(crate) fn card(
    rows: impl IntoIterator<Item = AnyElement>,
    tokens: &SettingsTokens,
    palette: SettingsPalette,
) -> Div {
    card_rows(rows, tokens, palette)
        .p(px(CARD_INSET))
        .rounded(px(tokens.card_radius))
        .border_1()
        .border_color(palette.card_border)
        .bg(palette.card)
}

pub(super) fn card_rows(
    rows: impl IntoIterator<Item = AnyElement>,
    tokens: &SettingsTokens,
    palette: SettingsPalette,
) -> Div {
    let mut card = div().w_full().min_w_0().flex_none().flex().flex_col();
    for (index, row) in rows.into_iter().enumerate() {
        if index > 0 {
            card = card.child(rsx! {
                <div h={px(1.0)} flex_none
                    mx={px((tokens.row_padding_x - CARD_INSET).max(0.0))}
                    bg={palette.row_border} />
            });
        }
        card = card.child(row);
    }
    card
}

/// The compact popover keeps its original row height and vertical padding.
pub(crate) fn row(stacked: bool, compact: bool, tokens: &SettingsTokens) -> Div {
    let padding_y = if compact { tokens.row_padding_y } else { 8.0 };
    let min_height = if compact {
        tokens.control_height + 2.0 * tokens.row_padding_y
    } else {
        48.0
    };
    rsx! {
        <div w_full min_w_0 flex_none flex min_h={px(min_height)} py={px(padding_y)} />
    }
    .gap(px(if stacked { 8.0 } else { tokens.row_gap }))
    .when(!compact, |row| {
        row.px(px((tokens.row_padding_x - CARD_INSET).max(0.0)))
            .rounded(px((tokens.card_radius - CARD_INSET).max(0.0)))
    })
    .when(stacked, |row| row.flex_col())
    .when(!stacked, |row| row.items_center())
}

pub(super) fn label_column(stacked: bool) -> Div {
    rsx! {
        <div min_w_0 flex flex_col gap={px(2.0)} />
    }
    .when(stacked, |column| column.w_full().flex_none())
    .when(!stacked, |column| column.flex_1())
}

/// The caller supplies label content, help icons and tooltip handling.
pub(super) fn label(compact: bool, theme: &ThemeTokens) -> Div {
    rsx! {
        <div w_full min_w_0 flex_none flex items_center gap={px(6.0)} />
    }
    .text_size(px(if compact { 13.0 } else { 14.0 }))
    .line_height(relative(1.45))
    .text_color(color(&theme.text))
}

pub(crate) fn description(palette: SettingsPalette) -> Div {
    rsx! {
        <div min_w_0 flex_none text_size={px(12.0)} line_height={px(18.0)}
            text_color={palette.description} />
    }
}

pub(super) fn note(text: impl Into<SharedString>, palette: SettingsPalette) -> Div {
    description(palette).px(px(CARD_INSET)).child(text.into())
}
