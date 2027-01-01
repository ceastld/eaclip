//! Pin sizes and the visible work area must use the same coordinate system.
//! AppKit supplies points (including fractional Retina sizes), Windows pixels.

pub(crate) fn fit(image: (f64, f64), work: (f64, f64)) -> f32 {
    // Keep Windows' saturating margin and f32 division for integer sizes.
    let axis = |size: f64, available: f64| (available - 32.).max(0.) as f32 / size.max(1.) as f32;
    axis(image.0, work.0)
        .min(axis(image.1, work.1))
        .clamp(0.0001, 1.)
}

/// Zero selects Fit. Absolute presets may fill the work area but never put a
/// control off-screen. AppKit applies its minimum hit area and point rounding.
#[cfg(any(target_os = "macos", test))]
#[no_mangle]
extern "C" fn rustshot_pin_screen_zoom(
    width: f64,
    height: f64,
    work_width: f64,
    work_height: f64,
    percent: i32,
) -> f64 {
    if [width, height, work_width, work_height]
        .iter()
        .any(|&n| !n.is_finite() || n <= 0. || n > 1_000_000.)
    {
        return 0.;
    }
    let requested = match percent {
        0 => f64::from(fit((width, height), (work_width, work_height))),
        25 | 50 | 100 | 150 | 200 | 400 => f64::from(percent) / 100.,
        _ => return 0.,
    };
    requested.min(work_width / width).min(work_height / height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_pin_fit_keeps_windows_margin_and_long_image_ratio() {
        assert_eq!(fit((200., 80.), (800., 600.)), 1.);
        assert_eq!(fit((1024., 1536.), (800., 800.)), 0.5);
        assert_eq!(fit((0., 0.), (1., 31.)), 0.0001);
        let long = rustshot_pin_screen_zoom(128., 30_000., 1920., 1040., 0);
        assert!(long < 0.05 && (long * 30_000. - 1008.).abs() < 0.001);
        let retina = rustshot_pin_screen_zoom(1000.5, 500.5, 832., 732., 0);
        assert!((retina * 1000.5 - 800.).abs() < 0.001);
    }

    #[test]
    fn macos_pin_fit_caps_presets_and_rejects_invalid_geometry() {
        for percent in [25, 50, 100, 150, 200, 400] {
            assert_eq!(
                rustshot_pin_screen_zoom(200., 100., 1000., 700., percent),
                f64::from(percent) / 100.
            );
        }
        assert_eq!(rustshot_pin_screen_zoom(800., 600., 1000., 900., 400), 1.25);
        assert_eq!(rustshot_pin_screen_zoom(800., 600., 1000., 450., 100), 0.75);
        for value in [f64::NAN, f64::INFINITY, -1., 0., 1_000_001.] {
            assert_eq!(rustshot_pin_screen_zoom(value, 1., 200., 200., 0), 0.);
            assert_eq!(rustshot_pin_screen_zoom(100., 50., 200., value, 50), 0.);
        }
        for invalid in [-1, 1, 75, 500, i32::MAX] {
            assert_eq!(rustshot_pin_screen_zoom(100., 100., 500., 500., invalid), 0.);
        }
    }
}
