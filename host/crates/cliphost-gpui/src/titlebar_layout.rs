//! Shared titlebar search sizing. Caption hit regions still use painted bounds.

use crate::preview::DesignTokens;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TitlebarLayout {
    pub search_width: f32,
    pub drag_width: f32,
}

pub struct TitlebarControls {
    pub gap: f32,
    pub nav_gap: f32,
    pub chrome_gap: f32,
    pub search_left: f32,
    pub controls_left: f32,
    pub sizing: TitlebarLayout,
}

/// The update button is a fourth caption control. At 300 DIP reclaim only
/// gaps, keeping the 24 DIP targets, 90 DIP search and 48 DIP drag region.
pub fn history_controls(width: f32, tokens: &DesignTokens, update: bool) -> TitlebarControls {
    clipboard_controls(width, tokens, update, false)
}

/// The gallery can add a third navigation button at runtime. Reclaim gaps
/// first, then let the search field shrink before losing the caption drag area.
pub fn clipboard_controls(
    width: f32,
    tokens: &DesignTokens,
    update: bool,
    gallery: bool,
) -> TitlebarControls {
    let layout = &tokens.layout;
    let b = tokens.titlebar_search.button_size;
    let compact = (update || gallery) && width < if update && gallery { 370. } else { 340. };
    let gap = if compact { 2. } else { layout.title_bar_gap };
    let nav_gap = if compact { 0. } else { layout.chip_gap };
    let chrome_gap = if compact { 0. } else { layout.chrome_button_gap };
    let nav = if gallery { 3. } else { 2. };
    let search_left = layout.title_bar_padding_x + nav * b + (nav - 1.) * nav_gap + gap;
    let buttons = if update { 4. } else { 3. };
    let controls_left = width - layout.title_bar_padding_x - buttons * b - (buttons - 1.) * chrome_gap;
    let available = controls_left - search_left - 2. * gap;
    let sizing = size_search(available, tokens, 128., if gallery && update { 66. } else { 90. });
    TitlebarControls { gap, nav_gap, chrome_gap, search_left, controls_left, sizing }
}

impl TitlebarLayout {
    /// Move spare caption space before the search, keeping the minimum drag area after it.
    pub fn centered_search_offset(&self, width: f32, tokens: &DesignTokens) -> f32 {
        let left = tokens.layout.title_bar_padding_x + 2. * tokens.titlebar_search.button_size
            + tokens.layout.chip_gap + tokens.layout.title_bar_gap;
        self.center_offset(width, left, tokens)
    }

    pub fn center_offset(&self, width: f32, left: f32, tokens: &DesignTokens) -> f32 {
        let spare = (self.drag_width - tokens.titlebar_search.min_drag_width).max(0.0);
        ((width - self.search_width) / 2.0 - left).max(0.0).min(spare)
    }
}

/// Reserve two navigation buttons, three window buttons and the gaps between
/// navigation, search, drag area and window controls before sizing the search.
/// Below the supported window width, search yields its minimum before controls
/// overflow; this calculation does not change the product's minimum window size.
pub fn titlebar_layout(width: f32, tokens: &DesignTokens) -> TitlebarLayout {
    let controls = history_controls(width, tokens, false);
    size_search(
        controls.controls_left - controls.search_left - 2. * controls.gap,
        tokens,
        tokens.titlebar_search.preferred_search_width,
        tokens.titlebar_search.min_search_width,
    )
}

/// Confirmed history search: compact at rest and while focused. Favorites keep
/// the shared search tokens above (frontend `.next-titlebar--keyboard-preview`).
pub fn history_titlebar_layout(width: f32, tokens: &DesignTokens) -> TitlebarLayout {
    history_controls(width, tokens, false).sizing
}

fn size_search(
    available: f32,
    tokens: &DesignTokens,
    preferred_search_width: f32,
    min_search_width: f32,
) -> TitlebarLayout {
    let titlebar = tokens.titlebar_search;
    let available = if available.is_finite() {
        available.max(0.0)
    } else {
        0.0
    };
    let search_width = preferred_search_width
        .min((available - titlebar.min_drag_width).max(min_search_width))
        .min(available);
    TitlebarLayout {
        search_width,
        drag_width: (available - search_width).max(0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::TOKENS_JSON;

    #[test]
    fn gallery_reserves_a_real_caption_target_even_with_an_update() {
        let tokens = DesignTokens::from_json(TOKENS_JSON).unwrap();
        for update in [false, true] {
            for width in [300., 320., 339., 340., 369., 370., 420., 560.] {
                let bar = clipboard_controls(width, &tokens, update, true);
                let offset = bar.sizing.center_offset(width, bar.search_left, &tokens);
                assert_eq!(bar.search_left, 6. + 3. * 24. + 2. * bar.nav_gap + bar.gap);
                assert!(bar.sizing.search_width >= if update { 66. } else { 90. });
                assert!(bar.sizing.drag_width - offset >= 48.);
                assert_eq!(bar.search_left + bar.sizing.search_width + bar.sizing.drag_width
                    + 2. * bar.gap, bar.controls_left);
            }
        }
    }

    #[test]
    fn update_fits_without_clipping_window_buttons_or_losing_drag_space() {
        let tokens = DesignTokens::from_json(TOKENS_JSON).unwrap();
        for width in [300., 320., 339., 340., 420., 480., 560.] {
            let bar = history_controls(width, &tokens, true);
            let offset = bar.sizing.center_offset(width, bar.search_left, &tokens);
            assert!(bar.sizing.search_width >= 90.);
            assert!(bar.sizing.drag_width - offset >= 48.);
            assert_eq!(bar.controls_left + 4. * 24. + 3. * bar.chrome_gap, width - 6.);
            if width >= 480. {
                assert_eq!(bar.search_left + offset + bar.sizing.search_width / 2., width / 2.);
            }
        }
    }

    #[test]
    fn confirmed_titlebar_widths_keep_search_stable_and_reserve_native_drag_space() {
        let tokens = DesignTokens::from_json(TOKENS_JSON).unwrap();
        for (width, search_width, drag_width) in [
            (300.0, 96.0, 48.0),
            (320.0, 116.0, 48.0),
            (420.0, 180.0, 84.0),
            (560.0, 180.0, 224.0),
        ] {
            assert_eq!(
                titlebar_layout(width, &tokens),
                TitlebarLayout {
                    search_width,
                    drag_width
                },
                "titlebar layout at {width} DIP"
            );
        }
    }

    #[test]
    fn compact_history_search_shares_the_navigation_and_window_control_reservation() {
        let tokens = DesignTokens::from_json(TOKENS_JSON).unwrap();
        for (width, search_width, drag_width) in [
            (294.0, 90.0, 48.0),
            (300.0, 96.0, 48.0),
            (320.0, 116.0, 48.0),
            (420.0, 128.0, 136.0),
            (560.0, 128.0, 276.0),
        ] {
            let history = history_titlebar_layout(width, &tokens);
            assert_eq!(history, TitlebarLayout { search_width, drag_width }, "history at {width} DIP");
            let favorites = titlebar_layout(width, &tokens);
            assert_eq!(history.search_width + history.drag_width,
                favorites.search_width + favorites.drag_width,
                "history must preserve the same navigation/window-control reservation at {width} DIP");
        }
    }

    #[test]
    fn split_search_centers_on_the_divider_until_the_drag_area_reaches_its_minimum() {
        let tokens = DesignTokens::from_json(TOKENS_JSON).unwrap();
        for width in [300.0, 320.0, 360.0, 420.0, 480.0, 560.0, 761.0] {
            let layout = history_titlebar_layout(width, &tokens);
            let offset = layout.centered_search_offset(width, &tokens);
            let center = 62.0 + offset + layout.search_width / 2.0;
            let trailing = layout.drag_width - offset;
            assert!(center <= width / 2.0 && trailing >= 48.0);
            if width >= 420.0 {
                assert_eq!(center, width / 2.0);
            } else {
                assert_eq!(trailing, 48.0);
            }
        }
    }

    #[test]
    fn titlebar_layout_clamps_unsupported_and_invalid_window_widths() {
        let tokens = DesignTokens::from_json(TOKENS_JSON).unwrap();
        assert_eq!(
            titlebar_layout(240.0, &tokens),
            TitlebarLayout {
                search_width: 84.0,
                drag_width: 0.0
            }
        );
        assert_eq!(history_titlebar_layout(240.0, &tokens), TitlebarLayout {
            search_width: 84.0,
            drag_width: 0.0,
        });
        for width in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(
                titlebar_layout(width, &tokens),
                TitlebarLayout {
                    search_width: 0.0,
                    drag_width: 0.0
                },
                "titlebar layout at {width} DIP"
            );
            assert_eq!(history_titlebar_layout(width, &tokens), TitlebarLayout {
                search_width: 0.0,
                drag_width: 0.0,
            }, "history at {width}");
        }
    }
}
