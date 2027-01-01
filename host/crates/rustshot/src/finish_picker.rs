//! Shared appearance picker for the selection toolbar and its flyout.
use crate::selection_finish::{FinishPreset, SelectionFinishStyle};

/// Down selects the next look. Stop at either end, including for large
/// deltas. Fractions belong to just one direction and one gesture.
pub(crate) fn wheel(
    current: FinishPreset,
    remainder: &mut f32,
    notches: f32,
) -> Option<FinishPreset> {
    if !remainder.is_finite() || remainder.abs() >= 1. {
        *remainder = 0.;
    }
    let steps = crate::interaction::whole_steps(remainder, notches);
    if steps == 0 {
        return None;
    }
    let all = FinishPreset::ALL;
    let index = all.iter().position(|p| *p == current)? as i32;
    Some(all[(index - steps).clamp(0, all.len() as i32 - 1) as usize])
}

#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_finish_wheel(index: u32, remainder: *mut f32, notches: f32) -> u32 {
    let Some(&current) = FinishPreset::ALL.get(index as usize) else {
        return u32::MAX;
    };
    // AppKit passes a writable float owned by the current canvas.
    let Some(remainder) = (unsafe { remainder.as_mut() }) else {
        return u32::MAX;
    };
    wheel(current, remainder, notches).map_or(u32::MAX, |p| p as u32)
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Thumbnail {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub stroke: f32,
    pub offset: f32,
    pub blur: f32,
    pub opacity: f32,
    pub face: u32,
    pub border: u32,
    pub shadow: u32,
}

pub(crate) fn thumbnail(style: SelectionFinishStyle, large: bool) -> Thumbnail {
    let k = if large { 1.8 } else { 1. };
    let height = 10. * k;
    Thumbnail {
        width: 15. * k,
        height,
        radius: if style.corner_enabled {
            (style.corner_radius * 0.25 * k).clamp(1.5 * k, height / 2.)
        } else {
            0.
        },
        stroke: if !style.has_border() {
            0.
        } else if large && style.border_thickness >= 3. {
            2.
        } else {
            1.
        },
        offset: 1.2 * k,
        blur: (style.shadow_blur * 0.18 * k).clamp(2. * k, 5. * k),
        opacity: if style.has_shadow() {
            (style.shadow_opacity + 0.3).min(0.95)
        } else {
            0.
        },
        face: 0x7aa0c8,
        border: style.border_color,
        shadow: style.shadow_color,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_finish_picker_wheel_accumulates_reverses_and_stops_at_endpoints() {
        let mut fraction = 0.;
        let mut next = |current, n| unsafe { rustshot_finish_wheel(current, &mut fraction, n) };
        assert_eq!(next(0, -0.6), u32::MAX);
        assert_eq!(next(0, -0.4), 1);
        assert_eq!(next(1, -8.), 4);
        assert_eq!(next(4, -1.), 4);
        assert_eq!(next(4, -0.9), u32::MAX);
        assert_eq!(next(4, 0.9), u32::MAX);
        assert_eq!(next(4, 0.1), 3);
        assert_eq!(next(3, 2.), 1);
        assert_eq!(next(1, f32::MAX), 0);
        assert_eq!(next(0, f32::NAN), u32::MAX);
        assert_eq!(next(5, -1.), u32::MAX);
        assert_eq!(
            unsafe { rustshot_finish_wheel(1, std::ptr::null_mut(), 1.) },
            u32::MAX
        );
    }

    #[test]
    fn shared_finish_picker_thumbnails_reflect_each_saved_style() {
        for look in FinishPreset::ALL {
            let style = look.defaults();
            let icon = thumbnail(style, false);
            assert_eq!((icon.width, icon.height), (15., 10.));
            assert_eq!(icon.radius > 0., style.corner_enabled);
            assert_eq!(icon.stroke > 0., style.has_border());
            assert_eq!(icon.opacity > 0., style.has_shadow());
        }
        let mut style = FinishPreset::Window.defaults();
        style.border_thickness = 5.;
        style.border_color = 0xff123456;
        style.shadow_color = 0xff654321;
        style.shadow_opacity = 0.95;
        let icon = thumbnail(style, true);
        assert_eq!((icon.stroke, icon.opacity), (2., 0.95));
        assert_eq!((icon.border, icon.shadow), (0xff123456, 0xff654321));
    }
}
