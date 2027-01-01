//! AppKit passes the preset's stable name, never a toolbar index. Only tools
//! with an equivalent native property participate. In particular no change to
//! a projected (and possibly irreversible) privacy filter is allowed here.
use crate::{
    annotation_tool::Tool,
    interaction::{whole_steps, Parameter},
};
use std::ffi::{c_char, CStr};

fn route(name: &[u8], shift: bool, control: bool) -> Option<(Tool, Parameter)> {
    let tool = match name {
        b"pen" => Tool::Pen,
        b"highlighter" => Tool::Highlighter,
        b"arrow" | b"line" => Tool::Arrow,
        b"rectangle" => Tool::Rectangle,
        b"ellipse" => Tool::Ellipse,
        b"triangle" => Tool::Triangle,
        b"diamond" => Tool::Diamond,
        b"star" => Tool::Star,
        b"polyline" => Tool::Polyline,
        b"text" => Tool::Text,
        b"serial" => Tool::Serial,
        b"spotlight" => Tool::Spotlight,
        b"highlighterRect" => Tool::HighlighterRect,
        _ => return None,
    };
    // Keep system gestures reserved outside tools with matching controls.
    if (shift && !tool.supports_radius()) || (control && tool != Tool::Spotlight) {
        return None;
    }
    Some((tool, Parameter::for_tool(tool, shift, control)?))
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
#[repr(C)]
struct Change {
    value: f64,
    parameter: u32,
}

// The pointer is a native preset key's UTF8String, valid for this call only.
// steps == 0 is a query for routing without touching a property.
#[no_mangle]
unsafe extern "C" fn rustshot_editor_wheel_value(
    key: *const c_char,
    shift: bool,
    control: bool,
    value: f64,
    steps: i32,
) -> Change {
    if key.is_null() || !value.is_finite() || !(0.0..=65535.).contains(&value) {
        return Change::default();
    }
    let name = unsafe { CStr::from_ptr(key) }.to_bytes();
    let Some((tool, parameter)) = route(name, shift, control) else {
        return Change::default();
    };
    let kind = match parameter {
        Parameter::Width => 1,
        Parameter::Font => 2,
        Parameter::Radius => 3,
        Parameter::Opacity => 4,
        _ => return Change::default(),
    };
    // Avoid rewriting a scaled CGFloat with a rounded f32 at the limit.
    let initial = value as f32;
    let next = parameter.stepped(tool, initial, steps.clamp(-32, 32));
    Change {
        value: if steps == 0 || initial == next {
            value
        } else {
            next.into()
        },
        parameter: kind,
    }
}

#[no_mangle]
unsafe extern "C" fn rustshot_editor_wheel_steps(remainder: *mut f32, notches: f32) -> i32 {
    let Some(remainder) = (unsafe { remainder.as_mut() }) else {
        return 0;
    };
    if !remainder.is_finite() || remainder.abs() >= 1. {
        *remainder = 0.;
    }
    whole_steps(remainder, notches)
}

#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
struct NumericSpec {
    kind: u32,
    min: f32,
    max: f32,
    integer: u32,
    panel_width: f32,
    panel_height: f32,
    count: u32,
    presets: [f32; 5],
}

fn numeric_spec(name: &[u8], current: f32) -> Option<NumericSpec> {
    use crate::parameter_values::{presets, POPUP_SIZE};
    use Tool::*;
    if !current.is_finite() || !(0.0..=65535.).contains(&current) {
        return None;
    }
    let (tool, parameter) = match name {
        b"eraser" => (Eraser, Parameter::Width),
        b"pixelEraser" => (PixelEraser, Parameter::Width),
        b"fillBrush" => (LocalFill, Parameter::Width),
        b"mosaic" => (Mosaic, Parameter::Block),
        b"blur" => (Blur, Parameter::Block),
        b"mosaicBrush" => (MosaicBrush, Parameter::Width),
        b"blurBrush" => (BlurBrush, Parameter::Width),
        b"spotlightWidth" => (Spotlight, Parameter::Width),
        b"spotlightRadius" => (Spotlight, Parameter::Radius),
        b"highlighterRectRadius" => (HighlighterRect, Parameter::Radius),
        // A property of the current selection, separate from tool wheel routing.
        b"opacity" => (Edit, Parameter::Opacity),
        _ => route(name, false, false)?,
    };
    let (mut min, mut max) = parameter.limits(tool)?;
    // Geometry can exceed its drawing range after scaling. Opacity cannot.
    if name == b"opacity" && !(min..=max).contains(&current) {
        return None;
    }
    // Keep the existing AppKit brush and privacy minima. A committed filter
    // never enters this interface, only the tool used for the next stroke.
    let kind = match (tool, parameter) {
        (LocalFill, _) => {
            (min, max) = (4., 80.);
            5
        }
        (Eraser | PixelEraser, _) => 5,
        (MosaicBrush | BlurBrush, _) => {
            min = 16.;
            5
        }
        (Mosaic, _) => {
            min = 8.;
            6
        }
        (Blur, _) => 6,
        (Spotlight | HighlighterRect, Parameter::Radius) => 3,
        (_, Parameter::Width) => 1,
        (_, Parameter::Font) => 2,
        (_, Parameter::Opacity) => 4,
        _ => return None,
    };
    let mut spec = NumericSpec {
        kind,
        min: min.min(current),
        max: max.max(current),
        integer: u32::from(kind >= 4 && tool != Spotlight),
        panel_width: POPUP_SIZE.0,
        panel_height: POPUP_SIZE.1,
        ..Default::default()
    };
    let choices: &[(&str, &str, f32)] = if parameter == Parameter::Radius {
        use crate::rectangle_corners::PRESETS;
        &[
            ("corner0", "0", PRESETS[0]),
            ("corner8", "8", PRESETS[1]),
            ("corner20", "20", PRESETS[2]),
        ]
    } else {
        presets(parameter, tool)
    };
    for (_, _, value) in choices {
        if (min..=max).contains(value) && spec.count < spec.presets.len() as u32 {
            spec.presets[spec.count as usize] = *value;
            spec.count += 1;
        }
    }
    Some(spec)
}

#[no_mangle]
unsafe extern "C" fn rustshot_editor_parameter_spec(
    key: *const c_char,
    current: f32,
    out: *mut NumericSpec,
) -> bool {
    if key.is_null() || out.is_null() {
        return false;
    }
    let name = unsafe { CStr::from_ptr(key) }.to_bytes();
    let Some(spec) = numeric_spec(name, current) else {
        return false;
    };
    unsafe { out.write(spec) };
    true
}

// A null input means map the slider fraction; a non-null input is always
// decoded by length so that a NUL pasted in a number cannot truncate it.
#[no_mangle]
unsafe extern "C" fn rustshot_editor_parameter_value(
    spec: *const NumericSpec,
    input: *const u8,
    len: usize,
    fraction: f32,
) -> f32 {
    use crate::parameter_values::{parse, slider_value};
    let Some(s) = (unsafe { spec.as_ref() }) else {
        return f32::NAN;
    };
    if !s.min.is_finite() || !s.max.is_finite() || s.min < 0. || s.max > 65535. || s.max <= s.min {
        return f32::NAN;
    }
    if input.is_null() {
        return slider_value(fraction, s.min, s.max, s.integer != 0).clamp(s.min, s.max);
    }
    if len == 0 || len > 128 {
        return f32::NAN;
    }
    let bytes = unsafe { std::slice::from_raw_parts(input, len) };
    std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| parse(text, s.min, s.max, s.integer != 0))
        .unwrap_or(f32::NAN)
}

#[cfg(test)]
mod numeric_tests {
    use super::*;
    #[test]
    fn macos_spotlight_wheel_uses_the_shared_parameter_routes() {
        let adjust = |shift, control, value, steps| {
            let change = unsafe {
                rustshot_editor_wheel_value(c"spotlight".as_ptr(), shift, control, value, steps)
            };
            (change.parameter, change.value)
        };
        assert_eq!(adjust(false, false, 50.4, 1), (4, 51.));
        assert_eq!(adjust(false, false, 0., -1), (4, 0.));
        assert_eq!(adjust(false, false, 98., 4), (4, 100.));
        assert_eq!(adjust(false, true, 1., -2), (1, 0.));
        assert_eq!(adjust(false, true, 19.5, 1), (1, 20.));
        assert_eq!(adjust(true, false, 49., 2), (3, 50.));
        assert_eq!(adjust(true, true, 80., -1), (3, 79.));
        assert_eq!(adjust(true, true, 80., 1), (3, 80.));
        assert!(route(b"rectangle", false, true).is_none());
        assert!(route(b"pen", true, true).is_none());
    }

    #[test]
    fn macos_spotlight_forms_allow_zero_fractional_and_scaled_values() {
        for (key, kind, max) in [
            (&b"spotlight"[..], 4, 100.),
            (b"spotlightWidth", 1, 20.),
            (b"spotlightRadius", 3, 50.),
        ] {
            let spec = numeric_spec(key, 0.).unwrap();
            assert_eq!(
                (spec.kind, spec.min, spec.max, spec.integer),
                (kind, 0., max, 0)
            );
            let parse = |t: &[u8]| unsafe {
                rustshot_editor_parameter_value(&spec, t.as_ptr(), t.len(), 0.)
            };
            assert_eq!(parse(b"0"), 0.);
            assert_eq!(parse(b"7.625"), 7.625);
            assert!(parse(b"-1").is_nan());
            assert!(parse(b"101").is_nan());
        }
        let spec = numeric_spec(b"spotlightRadius", 87.).unwrap();
        assert_eq!(spec.max, 87.);
        assert_eq!(
            &spec.presets[..spec.count as usize],
            &crate::rectangle_corners::PRESETS
        );
    }

    #[test]
    fn macos_highlight_radius_form_keeps_fractional_values_and_presets() {
        let mut spec = NumericSpec::default();
        let key = c"highlighterRectRadius".as_ptr();
        assert!(unsafe { rustshot_editor_parameter_spec(key, 0., &mut spec) });
        assert_eq!(
            (spec.kind, spec.min, spec.max, spec.integer),
            (3, 0., 50., 0)
        );
        assert_eq!(
            &spec.presets[..spec.count as usize],
            &crate::rectangle_corners::PRESETS
        );
        let parse =
            |t: &[u8]| unsafe { rustshot_editor_parameter_value(&spec, t.as_ptr(), t.len(), 0.) };
        assert_eq!(parse(b"0"), 0.);
        assert_eq!(parse(b"8.125"), 8.125);
        assert!(parse(b"51").is_nan());
        assert!(unsafe { rustshot_editor_parameter_spec(key, 72.25, &mut spec) });
        assert_eq!(spec.max, 72.25);
        let opacity = numeric_spec(b"highlighterRect", 38.).unwrap();
        assert_eq!((opacity.kind, opacity.integer), (4, 1));
    }

    #[test]
    fn macos_parameter_opacity_uses_shared_presets_and_whole_percentages() {
        let mut spec = NumericSpec::default();
        let key = c"opacity".as_ptr();
        assert!(unsafe { rustshot_editor_parameter_spec(key, 38., &mut spec) });
        assert_eq!((spec.kind, spec.integer), (4, 1));
        assert_eq!((spec.min, spec.max), (0., 100.));
        assert_eq!(&spec.presets[..spec.count as usize], &[35., 65., 100.]);
        let parse =
            |t: &[u8]| unsafe { rustshot_editor_parameter_value(&spec, t.as_ptr(), t.len(), 0.) };
        assert_eq!(parse(b"0"), 0.);
        assert_eq!(parse(b"100"), 100.);
        for invalid in ["-1", "101", "37.5", "NaN"] {
            assert!(parse(invalid.as_bytes()).is_nan());
        }
        let slide = |v| unsafe { rustshot_editor_parameter_value(&spec, std::ptr::null(), 0, v) };
        assert_eq!((slide(-1.), slide(0.386), slide(2.)), (0., 39., 100.));
        assert!(numeric_spec(b"opacity", 101.).is_none());
        assert!(numeric_spec(b"opacity", -1.).is_none());
        assert!(route(b"opacity", false, false).is_none());
    }

    #[test]
    fn numeric_panels_share_bounds_presets_and_slider_precision() {
        let spec = numeric_spec(b"rectangle", 4.).unwrap();
        assert_eq!((spec.panel_width, spec.panel_height), (300., 232.));
        assert_eq!(spec.presets, [2., 4., 8., 24., 48.]);
        let slide = |v| unsafe { rustshot_editor_parameter_value(&spec, std::ptr::null(), 0, v) };
        assert_eq!((slide(-0.1), slide(0.5), slide(2.)), (1., 25.5, 50.));
        let label = numeric_spec(b"text", 90.).unwrap();
        assert_eq!(label.max, 90.);
        assert_eq!(&label.presets[..4], &[18., 28., 40., 56.]);
        assert_eq!(numeric_spec(b"mosaic", 8.).unwrap().min, 8.);
        assert_eq!(numeric_spec(b"blurBrush", 16.).unwrap().min, 16.);
        assert!(numeric_spec(b"cover", 1.).is_none());
        assert!(numeric_spec(b"pen", f32::NAN).is_none());
    }
    #[test]
    fn numeric_panels_reject_nonfinite_fractional_diameters_and_partial_input() {
        let line = numeric_spec(b"line", 4.).unwrap();
        let brush = numeric_spec(b"fillBrush", 16.).unwrap();
        let parse = |s: &NumericSpec, t: &[u8]| unsafe {
            rustshot_editor_parameter_value(s, t.as_ptr(), t.len(), 0.)
        };
        assert_eq!(parse(&line, b" 17.125 "), 17.125);
        assert_eq!(parse(&brush, b"80"), 80.);
        assert!(parse(&brush, b"17.125").is_nan());
        for invalid in ["", "NaN", "inf", "1\0x", "51", "-1", "2,0"] {
            assert!(parse(&line, invalid.as_bytes()).is_nan());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_routes_resize_text_strokes_corners_and_highlight_opacity() {
        fn change(name: &CStr, shift: bool, value: f64, steps: i32) -> (u32, f64) {
            let out =
                unsafe { rustshot_editor_wheel_value(name.as_ptr(), shift, false, value, steps) };
            (out.parameter, out.value)
        }
        for key in [
            c"pen",
            c"arrow",
            c"line",
            c"polyline",
            c"rectangle",
            c"ellipse",
            c"star",
            c"triangle",
            c"diamond",
        ] {
            assert_eq!(change(key, false, 4., 1), (1, 5.));
            assert_eq!(change(key, false, 1., -1), (1, 1.));
            assert_eq!(change(key, false, 49., 4), (1, 50.));
        }
        for key in [c"text", c"serial"] {
            assert_eq!(change(key, false, 8., -3), (2, 8.));
            assert_eq!(change(key, false, 70., 5), (2, 72.));
            assert_eq!(change(key, false, 90., -1), (2, 89.));
            assert_eq!(change(key, false, 90.123, 1), (2, 90.123));
        }
        assert_eq!(change(c"rectangle", true, 49.75, 2), (3, 50.));
        assert_eq!(change(c"highlighter", false, 5., -2), (1, 4.));
        assert_eq!(change(c"highlighterRect", false, 98., 10), (4, 100.));
        assert_eq!(change(c"highlighterRect", false, 2., -8), (4, 0.));
    }

    #[test]
    fn macos_highlight_radius_wheel_routes_shift_without_stealing_control() {
        let adjust = |shift, control, value, steps| {
            let key = c"highlighterRect".as_ptr();
            let change = unsafe { rustshot_editor_wheel_value(key, shift, control, value, steps) };
            (change.parameter, change.value)
        };
        assert_eq!(adjust(false, false, 38., 1), (4, 39.));
        assert_eq!(adjust(true, false, 0., 0), (3, 0.));
        assert_eq!(adjust(true, false, 7.25, 2), (3, 9.25));
        assert_eq!(adjust(true, false, 72.123, 1), (3, 72.123));
        assert_eq!(adjust(true, false, 72.25, -1), (3, 71.25));
        for shift in [false, true] {
            assert_eq!(adjust(shift, true, 8., 1), (0, 0.));
        }
        assert!(route(b"highlighter", true, false).is_none());
        assert!(route(b"highlighterRectRadius", true, false).is_none());
    }

    #[test]
    fn gesture_steps_respect_direction_limits_and_ineligible_tools() {
        for key in [
            c"cover",
            c"mosaic",
            c"blur",
            c"mosaicBrush",
            c"blurBrush",
            c"fillBrush",
            c"unknown",
        ] {
            assert_eq!(
                unsafe { rustshot_editor_wheel_value(key.as_ptr(), false, false, 10., 2) },
                Change::default()
            );
        }
        assert!(route(b"text", true, false).is_none());
        let mut rest = 0.;
        for (delta, expected) in [
            (0.5, 0),
            (0.5, 1),
            (-0.7, 0),
            (0.3, 0),
            (0.7, 1),
            (100., 32),
            (f32::NAN, 0),
        ] {
            assert_eq!(
                unsafe { rustshot_editor_wheel_steps(&mut rest, delta) },
                expected
            );
        }
        assert_eq!(
            unsafe { rustshot_editor_wheel_steps(std::ptr::null_mut(), 1.) },
            0
        );
    }
}
