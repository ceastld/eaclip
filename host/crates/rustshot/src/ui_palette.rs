//! These colors belong to the controls, never to the captured or exported image.
//! The CLI, native toolbar and GPUI windows all use the same embedded EaClip tokens.
use serde_json::Value;
use std::sync::LazyLock;

struct Design {
    light: Palette,
    dark: Palette,
    metrics: Metrics,
}

pub(crate) struct Metrics {
    pub card_radius: f32,
    pub title: f32,
    pub section: f32,
    pub padding: f32,
    pub switch_width: f32,
    pub switch_height: f32,
}

const TOKENS_JSON: &str = include_str!("../../../../ui-design/clip-main.tokens.json");
static DESIGN: LazyLock<Design> = LazyLock::new(|| {
    let data: Value = serde_json::from_str(TOKENS_JSON).expect("invalid EaClip design tokens");
    let metric = |name: &str| {
        data["settings"][name]
            .as_f64()
            .expect("missing settings metric") as f32
    };
    Design {
        light: Palette::from_tokens(&data["themes"]["light"]).expect("invalid light theme"),
        dark: Palette::from_tokens(&data["themes"]["dark"]).expect("invalid dark theme"),
        metrics: Metrics {
            card_radius: metric("cardRadius"),
            title: metric("pageTitleFontSize"),
            section: metric("groupTitleFontSize"),
            padding: metric("contentPaddingX"),
            switch_width: metric("switchWidth"),
            switch_height: metric("switchHeight"),
        },
    }
});

pub(crate) fn metrics() -> &'static Metrics {
    &DESIGN.metrics
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(all(windows, feature = "embedded-host"), derive(serde::Serialize, serde::Deserialize))]
pub(crate) struct Palette {
    pub page: u32,
    pub background: u32,
    pub foreground: u32,
    pub muted: u32,
    pub border: u32,
    pub hover: u32,
    pub selected: u32,
    pub accent: u32,
    pub on_accent: u32,
    pub accent_hover: u32,
    pub danger: u32,
    pub warning: u32,
    pub track: u32,
    pub track_hover: u32,
    pub ring: u32,
    pub canvas: u32,
    // Translucent controls and overlays use RGBA (0xRRGGBBAA), not RGB.
    pub swatch_edge: u32,
    pub danger_bg: u32,
    pub hint_bg: u32,
    pub hint_border: u32,
    pub hint_fg: u32,
    pub hint_muted: u32,
    pub hint_chip: u32,
}

pub(crate) fn blend(base: u32, tint: u32, percent: u32) -> u32 {
    let channel = |shift: u32| {
        let a = (base >> shift) & 255;
        let b = (tint >> shift) & 255;
        ((a * (100 - percent) + b * percent + 50) / 100) << shift
    };
    channel(16) | channel(8) | channel(0)
}

fn contrast(a: u32, b: u32) -> f64 {
    let luminance = |c: u32| {
        let channel = |shift: u32| {
            let x = ((c >> shift) & 255) as f64 / 255.;
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        channel(16) * 0.2126 + channel(8) * 0.7152 + channel(0) * 0.0722
    };
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

impl Palette {
    pub(crate) fn new(light: bool) -> Self {
        // Native controls and the capture toolbar may render without a GPUI App.
        #[cfg(all(windows, feature = "embedded-host"))]
        if let Some(palette) = crate::embedded_appearance::palette(light) {
            return palette;
        }
        if light {
            DESIGN.light
        } else {
            DESIGN.dark
        }
    }

    pub(crate) fn from_tokens(tokens: &Value) -> Option<Self> {
        // Host-derived CSS colors can carry trailing alpha. Opaque controls
        // use the RGB channels; the host owns the wallpaper and its opacity.
        let color = |name: &str| {
            let hex = tokens[name].as_str()?.strip_prefix('#')?;
            match hex.len() {
                6 => u32::from_str_radix(hex, 16).ok(),
                8 => u32::from_str_radix(hex, 16).ok().map(|rgba| rgba >> 8),
                _ => None,
            }
        };
        let page = color("background")?;
        let background = color("surface")?;
        let foreground = color("text")?;
        let muted = color("textMuted")?;
        let border = color("border")?;
        let accent = color("accent")?;
        let danger = color("error")?;
        // Favor the theme's own surface ink. Custom accents can be too close
        // to that surface, in which case choose a contrasting neutral.
        let light_surface = contrast(background, 0) > contrast(background, 0xffffff);
        let light_accent = contrast(accent, 0) > contrast(accent, 0xffffff);
        let on_accent = if contrast(accent, background) >= 4.5 {
            background
        } else if light_accent {
            0
        } else {
            0xffffff
        };
        Some(Self {
            page,
            background,
            foreground,
            muted,
            border,
            hover: color("hover")?,
            selected: color("selected")?,
            accent,
            on_accent,
            accent_hover: blend(accent, if light_accent { 0xffffff } else { 0 }, 12),
            danger,
            warning: color("warning")?,
            track: color("secondary")?,
            track_hover: color("tertiary")?,
            ring: color("textSecondary")?,
            canvas: blend(page, 0, if light_surface { 5 } else { 22 }),
            swatch_edge: if light_surface {
                0x0000_0029
            } else {
                0xffff_ff33
            },
            danger_bg: (danger << 8) | 0x1a,
            hint_bg: (background << 8) | 0xf2,
            hint_border: (border << 8) | 0xe0,
            hint_fg: (foreground << 8) | 0xff,
            hint_muted: (muted << 8) | 0xff,
            hint_chip: (foreground << 8) | 0x12,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_themes_keep_text_and_surfaces_neutral() {
        let data: Value = serde_json::from_str(TOKENS_JSON).unwrap();
        for mode in ["light", "dark"] {
            let theme = &data["themes"][mode];
            for key in [
                "background", "surface", "secondary", "tertiary", "text", "textSecondary",
                "textMuted", "border", "borderSecondary", "selected", "hover", "tabActive",
                "searchBackground", "titleActive", "scrollbarThumb", "neutralActive",
            ] {
                let hex = theme[key].as_str().unwrap().strip_prefix('#').unwrap();
                assert_eq!(hex, hex[..2].repeat(3), "{mode}.{key}");
            }
        }
    }

    #[test]
    fn toolbar_menu_and_button_text_stays_readable_in_both_themes() {
        for light in [true, false] {
            let p = Palette::new(light);
            assert_ne!(p.selected, p.hover);
            for bg in [p.background, p.page, p.selected, p.hover, p.track] {
                for fg in [p.foreground, p.muted, p.accent] {
                    assert!(contrast(fg, bg) >= 4.5, "{fg:06x} on {bg:06x}");
                }
            }
            for bg in [p.accent, p.accent_hover, p.danger] {
                assert!(contrast(p.on_accent, bg) >= 4.5);
            }
            assert!(contrast(p.warning, p.background) >= 4.5);
            assert_eq!(p.hint_bg >> 8, p.background);
            assert_eq!(p.hint_fg >> 8, p.foreground);
            assert_eq!(p.danger_bg >> 8, p.danger);
        }
    }

    #[test]
    fn embedded_custom_theme_accepts_css_alpha_and_rejects_partial_palettes() {
        let data: Value = serde_json::from_str(TOKENS_JSON).unwrap();
        let mut tokens = data["themes"]["light"].clone();
        tokens["accent"] = "#8035EFCC".into();
        tokens["surface"] = "#FFF8EFFF".into();
        let p = Palette::from_tokens(&tokens).unwrap();
        assert_eq!(p.accent, 0x8035ef);
        assert_eq!(p.background, 0xfff8ef);
        assert_ne!(p.accent, Palette::new(true).accent);
        for custom in ["#139F00", "#FFFFAA", "#090943"] {
            tokens["accent"] = custom.into();
            let p = Palette::from_tokens(&tokens).unwrap();
            assert!(contrast(p.on_accent, p.accent) >= 4.5);
            assert!(contrast(p.on_accent, p.accent_hover) >= 4.5);
        }
        tokens["text"] = Value::Null;
        assert_eq!(Palette::from_tokens(&tokens), None);
    }

    #[cfg(windows)]
    #[test]
    fn long_editor_uses_the_same_controls_as_the_capture_toolbar() {
        for light in [true, false] {
            let p = Palette::new(light);
            let clip = crate::long_clip_chrome::ClipTheme::new(light);
            assert_eq!(clip.panel, p.background);
            assert_eq!(clip.canvas, p.canvas);
            assert_eq!(clip.accent, p.accent);
            assert_eq!(clip.accent_soft, p.selected);
            assert_eq!(clip.cut, p.danger);
        }
    }
}
