//! Width is a property of a single label, in original image pixels.
//! Returning inside the threshold resets a new label to automatic width.
pub(super) fn drag(start: f32, pointer: f32, font: f32) -> Option<(f32, f32)> {
    let distance = (pointer - start).abs();
    (distance >= 4.).then(|| (start.min(pointer), distance.max(font)))
}

#[cfg(any(target_os = "macos", test))]
#[repr(C)]
struct TextWidth {
    x: f64,
    width: f64,
}

#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_editor_text_wrap(
    start: f64,
    pointer: f64,
    font: f64,
    left: f64,
    right: f64,
) -> TextWidth {
    let auto = TextWidth {
        x: start,
        width: 0.,
    };
    if ![start, pointer, font, left, right]
        .iter()
        .all(|x| x.is_finite())
        || !(left <= start && start <= right && right > left && font > 0.)
    {
        return auto;
    }
    let pointer = pointer.clamp(left, right);
    let Some((_, width)) = drag(start as f32, pointer as f32, font as f32) else {
        return auto;
    };
    // Preserve AppKit's fractional coordinates. Fit the one-em minimum
    // inside the crop even when starting close to its right edge.
    let width = f64::from(width).min(right - left);
    TextWidth {
        x: start.min(pointer).min(right - width).max(left),
        width,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_text_wrap_threshold_reverse_and_return_to_auto() {
        assert_eq!(drag(34., 34., 18.), None);
        assert_eq!(drag(34., 38., 18.), Some((34., 18.)));
        assert_eq!(drag(34., 12., 18.), Some((12., 22.)));
        assert_eq!(drag(34., 30.01, 18.), None);
    }

    #[test]
    fn macos_text_wrap_handles_crop_limits_in_source_pixels() {
        let width = rustshot_editor_text_wrap;
        let rect = width(100.5, -50., 13., 30.5, 120.);
        assert_eq!((rect.x, rect.width), (30.5, 70.));
        let rect = width(115., 500., 20., 75., 120.);
        assert_eq!((rect.x, rect.width), (100., 20.));
        let rect = width(4., 9., 20., 4., 9.);
        assert_eq!((rect.x, rect.width), (4., 5.));
        assert_eq!(width(42., f64::NAN, 20., 0., 200.).width, 0.);
        assert_eq!(width(42., 100., 14., 50., 80.).width, 0.);
    }
}
