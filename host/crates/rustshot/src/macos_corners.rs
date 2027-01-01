//! Fixed-size bridges for the same local curves, corner edits and handles as GPUI.
use crate::geometry::Bounds;
use crate::rectangle_corners::{self as corners, RectangleCornerChange, Span};

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Corners {
    values: [f32; 4],
    independent: u32,
}

impl Corners {
    fn valid(self) -> bool {
        self.independent <= 1
            && self.values.iter().all(|v| v.is_finite() && *v >= 0.)
            && (self.independent == 1 || self.values == [self.values[0]; 4])
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub(crate) struct Segment {
    pub(crate) cubic: u32,
    pub(crate) controls: [f32; 4],
    pub(crate) end: [f32; 2],
}

impl From<&Span> for Segment {
    fn from(span: &Span) -> Self {
        let end = span.end();
        let mut segment = Segment {
            end: [end.x, end.y],
            ..Self::default()
        };
        if let Span::Cubic {
            control1: a,
            control2: b,
            ..
        } = span
        {
            segment.cubic = 1;
            segment.controls = [a.x, a.y, b.x, b.y];
        }
        segment
    }
}

fn bounds(x: f32, y: f32, width: f32, height: f32) -> Option<Bounds> {
    (width > 0.
        && height > 0.
        && [x, y, width, height]
            .iter()
            .all(|v| v.is_finite() && v.abs() <= 1e7))
    .then_some(Bounds {
        x,
        y,
        width,
        height,
    })
}

#[no_mangle]
unsafe extern "C" fn rustshot_corner_path(
    input: *const Corners,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    out: *mut [Segment; 12],
) -> usize {
    let (Some(style), Some(b)) = (unsafe { input.as_ref() }, bounds(x, y, w, h)) else {
        return 0;
    };
    if !style.valid() || out.is_null() {
        return 0;
    }
    let spans = corners::path(b, style.values);
    if spans.len() > 12 {
        return 0;
    }
    let mut segments = [Segment::default(); 12];
    for (slot, span) in segments.iter_mut().zip(&spans) {
        *slot = Segment::from(span);
    }
    unsafe { out.write(segments) };
    spans.len()
}

#[no_mangle]
unsafe extern "C" fn rustshot_corner_handles(
    input: *const Corners,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    tolerance: f32,
    out: *mut [f32; 8],
) -> bool {
    let (Some(style), Some(b)) = (unsafe { input.as_ref() }, bounds(x, y, w, h)) else {
        return false;
    };
    if !style.valid() || out.is_null() {
        return false;
    }
    let Some((p, _)) = corners::positions(b, style.values, tolerance) else {
        return false;
    };
    unsafe {
        out.write([
            p[0].x, p[0].y, p[1].x, p[1].y, p[2].x, p[2].y, p[3].x, p[3].y,
        ])
    };
    true
}

#[no_mangle]
unsafe extern "C" fn rustshot_corner_drag(
    style: *mut Corners,
    corner: usize,
    w: f32,
    h: f32,
    dx: f32,
    dy: f32,
) -> bool {
    let (Some(style), Some(b)) = (unsafe { style.as_mut() }, bounds(0., 0., w, h)) else {
        return false;
    };
    if !style.valid() || corner >= 4 || !dx.is_finite() || !dy.is_finite() {
        return false;
    }
    let old = style.values[corner];
    let new = corners::drag_radius(b, old, corners::drag_delta(corner, dx, dy));
    if style.independent == 0 {
        style.values.fill(new);
    } else {
        style.values[corner] = new;
    }
    new != old
}

#[no_mangle]
unsafe extern "C" fn rustshot_corner_apply(
    target: *mut Corners,
    input: *const Corners,
    mask: u32,
    limit: f32,
) -> bool {
    let (Some(style), Some(change)) = (unsafe { target.as_mut() }, unsafe { input.as_ref() })
    else {
        return false;
    };
    if !style.valid() || mask > 15 || !limit.is_finite() || limit < 0. {
        return false;
    }
    let draft = RectangleCornerChange {
        linked: match change.independent {
            0 => Some(true),
            1 => Some(false),
            2 => None,
            _ => return false,
        },
        values: std::array::from_fn(|i| (mask & (1 << i) != 0).then_some(change.values[i])),
    };
    if draft
        .values
        .iter()
        .flatten()
        .any(|v| !(0. ..=limit).contains(v))
    {
        return false;
    }
    let (values, linked) = draft.apply(style.values, style.independent == 0);
    style.values = values;
    style.independent = u32::from(!linked);
    true
}

#[no_mangle]
unsafe extern "C" fn rustshot_corner_controls(
    index: usize,
    chinese: bool,
    text: *mut [u8; 16],
) -> f32 {
    let Some((_, _, zh, en)) = corners::CONTROLS.get(index) else {
        return -1.;
    };
    let label = if chinese { zh } else { en };
    if text.is_null() || label.len() >= 16 {
        return -1.;
    }
    let mut buffer = [0; 16];
    buffer[..label.len()].copy_from_slice(label.as_bytes());
    unsafe { text.write(buffer) };
    corners::PRESETS.get(index).copied().unwrap_or(-1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_rectangle_corner_bridge_rejects_invalid_changes_without_partial_writes() {
        let mut target = Corners {
            values: [8.; 4],
            independent: 0,
        };
        let mut change = Corners {
            values: [12., f32::NAN, 8., 6.],
            independent: 1,
        };
        let original = target;
        let mut path = [Segment::default(); 12];
        unsafe {
            assert!(!rustshot_corner_apply(&mut target, &change, 15, 50.));
            assert_eq!(target, original);
            assert_eq!(
                rustshot_corner_path(&change, 0., 0., 100., 50., &mut path),
                0
            );
            change.values[1] = 20.;
            assert!(rustshot_corner_apply(&mut target, &change, 2, 50.));
            assert_eq!(target.values, [8., 20., 8., 8.]);
            assert!(rustshot_corner_drag(&mut target, 0, 120., 80., 6., 6.));
            assert_eq!(target.values[1..], [20., 8., 8.]);
            assert_eq!(
                rustshot_corner_path(&target, 10., 9., 100., 80., &mut path),
                12
            );
            assert_eq!(path[0].end, [90., 9.]);
            assert_eq!(path[2].end, [110., 29.]);
            let mut label = [0; 16];
            assert_eq!(rustshot_corner_controls(2, false, &mut label), 20.);
            assert_eq!(&label[..3], b"BR\0");
        }
    }
}
