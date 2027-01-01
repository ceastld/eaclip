//! AppKit passes the preset's stable name, never a toolbar index. Only tools
//! with an equivalent native property participate. In particular no change to
//! a projected (and possibly irreversible) privacy filter is allowed here.
use crate::{
    annotation_tool::Tool,
    interaction::{whole_steps, Parameter},
};
use std::ffi::{c_char, CStr};

fn route(name: &[u8], shift: bool) -> Option<(Tool, Parameter)> {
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
        b"highlighterRect" => Tool::HighlighterRect,
        _ => return None,
    };
    // Shift may translate vertical scroll to horizontal pan in AppKit. Keep
    // that gesture reserved except where there are actual corner controls.
    if shift && tool != Tool::Rectangle {
        return None;
    }
    Some((tool, Parameter::for_tool(tool, shift, false)?))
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
    value: f64,
    steps: i32,
) -> Change {
    if key.is_null() || !value.is_finite() || !(0.0..=65535.).contains(&value) {
        return Change::default();
    }
    let name = unsafe { CStr::from_ptr(key) }.to_bytes();
    let Some((tool, parameter)) = route(name, shift) else {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_routes_resize_text_strokes_corners_and_highlight_opacity() {
        fn change(name: &CStr, shift: bool, value: f64, steps: i32) -> (u32, f64) {
            let out = unsafe { rustshot_editor_wheel_value(name.as_ptr(), shift, value, steps) };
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
                unsafe { rustshot_editor_wheel_value(key.as_ptr(), false, 10., 2) },
                Change::default()
            );
        }
        assert!(route(b"text", true).is_none());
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
