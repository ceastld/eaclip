//! Style defaults shared by the GPUI property strip and the AppKit canvas.
//! A style saved before blend modes existed keeps its original alpha behaviour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum HighlighterShape {
    #[default]
    Freehand = 0,
    Line = 1,
}

/// The gesture is latched on mouse down. In freehand mode keep the original
/// Mac Shift shortcut (a straight stroke locked to 45-degree increments).
/// Explicit line mode can acquire and release the constraint during a drag.
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_highlighter_gesture(shape: u32, shift: bool) -> u32 {
    if shape == HighlighterShape::Line as u32 {
        HighlighterShape::Line as u32
    } else if shift {
        2
    } else {
        HighlighterShape::Freehand as u32
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HighlighterBlend {
    #[default]
    Alpha,
    Multiply,
}

impl HighlighterBlend {
    pub const INITIAL: Self = Self::Multiply;
    pub const YELLOW: u32 = 0xffd43b;
    pub const LEGACY_OPACITY: f32 = 0.35;

    pub const fn opacity(self) -> f32 {
        match self {
            Self::Alpha => 96. / 255.,
            Self::Multiply => 1.,
        }
    }

    // Re-selecting the active button must not discard a custom opacity.
    #[cfg(any(windows, test))]
    pub fn switch_to(&mut self, next: Self, opacity: &mut f32) -> bool {
        if *self == next {
            return false;
        }
        *self = next;
        *opacity = next.opacity();
        true
    }
}

#[cfg(any(target_os = "macos", test))]
#[repr(C)]
struct BlendStyle {
    multiply: u32,
    rgb: u32,
    percent: u32,
    alpha: f32,
}

#[cfg(any(target_os = "macos", test))]
#[no_mangle]
extern "C" fn rustshot_highlighter_style(mode: u32) -> BlendStyle {
    use HighlighterBlend as Blend;
    let (blend, alpha) = match mode {
        1 => (Blend::Multiply, Blend::Multiply.opacity()),
        2 => (Blend::Alpha, Blend::Alpha.opacity()),
        3 => (Blend::INITIAL, Blend::INITIAL.opacity()),
        _ => (Blend::default(), Blend::LEGACY_OPACITY),
    };
    BlendStyle {
        multiply: u32::from(blend == Blend::Multiply),
        rgb: Blend::YELLOW,
        percent: (alpha * 100.).round() as u32,
        alpha,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlighter_shape_keeps_legacy_shift_and_explicit_line_distinct() {
        assert_eq!(HighlighterShape::default(), HighlighterShape::Freehand);
        for freehand in [HighlighterShape::Freehand as u32, 2, u32::MAX] {
            assert_eq!(rustshot_highlighter_gesture(freehand, false), 0);
            assert_eq!(rustshot_highlighter_gesture(freehand, true), 2);
        }
        for shift in [false, true] {
            assert_eq!(
                rustshot_highlighter_gesture(HighlighterShape::Line as u32, shift),
                1
            );
        }
    }

    #[test]
    fn highlighter_blend_keeps_custom_opacity_and_matches_both_property_strips() {
        let initial = rustshot_highlighter_style(3);
        assert_eq!(
            (initial.multiply, initial.rgb, initial.percent),
            (1, 0xffd43b, 100)
        );
        let mut blend = HighlighterBlend::INITIAL;
        let mut amount = 0.53;
        assert!(!blend.switch_to(HighlighterBlend::Multiply, &mut amount));
        assert_eq!(amount, 0.53);
        assert!(blend.switch_to(HighlighterBlend::Alpha, &mut amount));
        let overlay = rustshot_highlighter_style(2);
        assert_eq!((overlay.multiply, overlay.percent), (0, 38));
        assert_eq!(amount, 96. / 255.);
        assert_eq!(amount, overlay.alpha);
        assert!(blend.switch_to(HighlighterBlend::Multiply, &mut amount));
        assert_eq!(amount, rustshot_highlighter_style(1).alpha);
        assert_eq!(amount, 1.);
    }

    #[test]
    fn highlighter_blend_keeps_legacy_and_unknown_styles_translucent() {
        for mode in [0, u32::MAX] {
            let old = rustshot_highlighter_style(mode);
            assert_eq!((old.multiply, old.percent, old.alpha), (0, 35, 0.35));
        }
    }
}
