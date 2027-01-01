//! Rotation handles use the same top-left, Y-down coordinate space as the
//! pointer. Map both ends of the connector through the object's own frame.
use crate::{
    geometry::{Bounds, Point},
    transform::{center, Rotation},
};

#[derive(Clone, Copy)]
pub struct RotationControl {
    pub anchor: Point,
    pub position: Point,
    #[cfg_attr(target_os = "macos", allow(dead_code))] // AppKit keeps a stable group pivot.
    pub pivot: Point,
}

pub(crate) fn control(b: Bounds, rotation: Rotation, canvas: Bounds, gap: f32) -> RotationControl {
    let pivot = center(b);
    let candidates = [
        (pivot.x, b.y, 0., -gap),
        (pivot.x, b.y + b.height, 0., gap),
        (b.x + b.width, pivot.y, gap, 0.),
        (b.x, pivot.y, -gap, 0.),
    ]
    .map(|(x, y, dx, dy)| RotationControl {
        anchor: rotation.map(Point { x, y }),
        position: rotation.map(Point {
            x: x + dx,
            y: y + dy,
        }),
        pivot,
    });

    // Prefer the local top edge, then the bottom, right and left. Even if
    // the object fills the canvas, keep the control itself within reach.
    let margin = gap / 4.;
    let mx = margin.min(canvas.width / 2.);
    let my = margin.min(canvas.height / 2.);
    let left = canvas.x + mx;
    let top = canvas.y + my;
    let right = canvas.x + (canvas.width - mx);
    let bottom = canvas.y + (canvas.height - my);
    candidates
        .into_iter()
        .find(|c| {
            c.position.x >= left
                && c.position.x <= right
                && c.position.y >= top
                && c.position.y <= bottom
        })
        .unwrap_or_else(|| {
            let mut c = candidates[0];
            c.position.x = c.position.x.clamp(left, right);
            c.position.y = c.position.y.clamp(top, bottom);
            c
        })
}

pub(crate) fn bearing(pivot: Point, p: Point) -> f32 {
    (p.y - pivot.y).atan2(p.x - pivot.x).to_degrees()
}

// Shift snaps relative to the original press, not to the last preview or the
// world axis. Preserve the radius for the editor's constrained pointer.
pub(crate) fn snapped(pivot: Point, angle: f32, p: Point) -> Point {
    let delta = bearing(pivot, p) - angle;
    let next = (angle + (delta / 15.).round() * 15.).to_radians();
    let radius = p.distance(pivot);
    Point {
        x: pivot.x + radius * next.cos(),
        y: pivot.y + radius * next.sin(),
    }
}

pub(crate) fn delta(pivot: Point, angle: f32, p: Point) -> Option<f32> {
    if p.distance(pivot) < 1. {
        return None;
    }
    Some((bearing(pivot, p) - angle + 180.).rem_euclid(360.) - 180.)
}

/// Both the initial frame and the pointer are in the object's local axes.
/// The opposite edge stays in place on crossing. As in the Windows editor,
/// normalize before applying the two-pixel minimum. See Bounds::handles.
pub(crate) fn resize_bounds(r: Bounds, handle: usize, p: Point) -> Bounds {
    let (mut x, mut y, mut right, mut bottom) = (r.x, r.y, r.x + r.width, r.y + r.height);
    if [0, 3, 5].contains(&handle) {
        x = p.x;
    }
    if [2, 4, 7].contains(&handle) {
        right = p.x;
    }
    if [0, 1, 2].contains(&handle) {
        y = p.y;
    }
    if [5, 6, 7].contains(&handle) {
        bottom = p.y;
    }
    Bounds {
        x: x.min(right),
        y: y.min(bottom),
        width: (right - x).abs().max(2.),
        height: (bottom - y).abs().max(2.),
    }
}

#[cfg(any(target_os = "macos", test))]
fn valid(values: &[f64]) -> bool {
    // Leave room for offsets, rotation and point subtraction in f32.
    values.iter().all(|x| x.abs() <= f64::from(f32::MAX / 16.))
}

#[cfg(any(target_os = "macos", test))]
fn valid_outputs(outputs: &[*mut f64; 4]) -> bool {
    outputs
        .iter()
        .enumerate()
        .all(|(i, &out)| !out.is_null() && out.is_aligned() && !outputs[..i].contains(&out))
}

// SAFETY: the four output addresses must each accept one double. Only
// AppKit maps these local bounds back to the displayed rotation frame.
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_editor_resize_bounds(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    handle: u32,
    px: f64,
    py: f64,
    left: *mut f64,
    top: *mut f64,
    out_width: *mut f64,
    out_height: *mut f64,
) -> bool {
    let outputs = [left, top, out_width, out_height];
    if handle >= 8 || !valid(&[x, y, width, height, px, py]) || !valid_outputs(&outputs) {
        return false;
    }
    let frame = Bounds {
        x: x as f32,
        y: y as f32,
        width: width as f32,
        height: height as f32,
    };
    if frame.x + frame.width <= frame.x || frame.y + frame.height <= frame.y {
        return false;
    }
    let p = Point {
        x: px as f32,
        y: py as f32,
    };
    let b = resize_bounds(frame, handle as usize, p);
    for (out, value) in outputs.into_iter().zip([b.x, b.y, b.width, b.height]) {
        unsafe { out.write(f64::from(value)) };
    }
    true
}

// SAFETY: AppKit supplies four writable, distinct doubles for this call only.
// A single object supplies its unrotated size about its displayed center.
// Groups use the displayed axis-aligned bounds and an angle of zero.
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_editor_rotation_handle(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    rotation: f64,
    canvas_x: f64,
    canvas_y: f64,
    canvas_width: f64,
    canvas_height: f64,
    gap: f64,
    anchor_x: *mut f64,
    anchor_y: *mut f64,
    position_x: *mut f64,
    position_y: *mut f64,
) -> bool {
    let outputs = [anchor_x, anchor_y, position_x, position_y];
    if !valid_outputs(&outputs)
        || !valid(&[
            x,
            y,
            width,
            height,
            rotation,
            canvas_x,
            canvas_y,
            canvas_width,
            canvas_height,
            gap,
        ])
        || width < 0.
        || height < 0.
        || width.max(height) <= 0.
        || canvas_width < f64::from(f32::MIN_POSITIVE)
        || canvas_height < f64::from(f32::MIN_POSITIVE)
        || gap <= 0.
    {
        return false;
    }
    let frame = Bounds {
        x: x as f32,
        y: y as f32,
        width: width as f32,
        height: height as f32,
    };
    let canvas = Bounds {
        x: canvas_x as f32,
        y: canvas_y as f32,
        width: canvas_width as f32,
        height: canvas_height as f32,
    };
    let transform = Rotation::new(center(frame), (rotation % 360.) as f32);
    let c = control(frame, transform, canvas, gap as f32);
    let coords = [c.anchor.x, c.anchor.y, c.position.x, c.position.y];
    for (out, value) in outputs.into_iter().zip(coords) {
        unsafe { out.write(f64::from(value)) };
    }
    true
}

#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_editor_rotation_delta(
    pivot_x: f64,
    pivot_y: f64,
    start_x: f64,
    start_y: f64,
    x: f64,
    y: f64,
    shift: bool,
) -> f64 {
    if !valid(&[pivot_x, pivot_y, start_x, start_y, x, y]) {
        return 0.;
    }
    let point = |x: f64, y: f64| Point {
        x: x as f32,
        y: y as f32,
    };
    let pivot = point(pivot_x, pivot_y);
    let start = point(start_x, start_y);
    let mut p = point(x, y);
    if start.distance(pivot) < 1. || p.distance(start) < 4. {
        return 0.;
    }
    let angle = bearing(pivot, start);
    if shift {
        p = snapped(pivot, angle, p);
    }
    // AppKit stores integer degrees. Zero always means no drag, not reset.
    f64::from(delta(pivot, angle, p).unwrap_or_default().round())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Bounds = Bounds {
        x: 10.,
        y: 20.,
        width: 40.,
        height: 60.,
    };

    fn resized(index: usize, px: f32, py: f32) -> Bounds {
        let mut result = [f64::NAN; 4];
        let [x, y, w, h] = &mut result;
        assert!(unsafe {
            rustshot_editor_resize_bounds(
                FRAME.x.into(),
                FRAME.y.into(),
                FRAME.width.into(),
                FRAME.height.into(),
                index as u32,
                px.into(),
                py.into(),
                x,
                y,
                w,
                h,
            )
        });
        let [x, y, width, height] = result.map(|v| v as f32);
        Bounds {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn macos_rotation_resize_keeps_opposite_grips_for_all_eight_handles() {
        // Deliberately drag side grips off-axis. Their orthogonal axis must not move.
        let targets = [
            (4., 13., 4., 13.),
            (100., 13., 30., 13.),
            (57., 13., 57., 13.),
            (4., -100., 4., 50.),
            (57., 140., 57., 50.),
            (4., 89., 4., 89.),
            (100., 89., 30., 89.),
            (57., 89., 57., 89.),
        ];
        for angle in [0., 23., -90.] {
            let rotation = Rotation::new(center(FRAME), angle);
            for (i, (px, py, x, y)) in targets.into_iter().enumerate() {
                let pointer = rotation.map(Point { x: px, y: py });
                let p = rotation.inverse().map(pointer);
                let handles = resized(i, p.x, p.y).handles();
                let fixed = rotation.map(FRAME.handles()[7 - i]);
                let moved = rotation.map(Point { x, y });
                assert!(
                    rotation.map(handles[7 - i]).distance(fixed) < 0.001,
                    "fixed {i} at {angle}"
                );
                assert!(
                    rotation.map(handles[i]).distance(moved) < 0.001,
                    "dragged {i} at {angle}"
                );
            }
        }
    }

    #[test]
    fn macos_rotation_resize_normalizes_crossings_and_applies_windows_minimum() {
        let bounds = |i, px, py| {
            let b = resized(i, px, py);
            [b.x, b.y, b.width, b.height]
        };
        assert_eq!(bounds(0, 60., 95.), [50., 80., 10., 15.]);
        assert_eq!(bounds(2, 2., 100.), [2., 80., 8., 20.]);
        assert_eq!(bounds(4, -20., -10.), [-20., 20., 30., 60.]);
        assert_eq!(bounds(0, 50., 80.), [50., 80., 2., 2.]);
        assert_eq!(bounds(3, 49., 20.), [49., 20., 2., 60.]);
    }

    #[test]
    fn macos_rotation_resize_rejects_invalid_inputs_without_writes() {
        let mut out = [1., 2., 3., 4.];
        let [a, b, c, d] = out.each_mut().map(std::ptr::from_mut);
        let drag = |w, h, i, x, y, last| unsafe {
            rustshot_editor_resize_bounds(10., 20., w, h, i, x, y, a, b, c, last)
        };
        assert!(!drag(40., 60., 8, 12., 15., d));
        assert!(!drag(40., 60., u32::MAX, 12., 15., d));
        assert!(!drag(0., 60., 0, 12., 15., d));
        assert!(!drag(40., -1., 0, 12., 15., d));
        assert!(!drag(40., 60., 0, f64::NAN, 15., d));
        assert!(!drag(40., 60., 0, 12., f64::INFINITY, d));
        assert!(!drag(40., 60., 0, 12., 15., b));
        assert!(!drag(40., 60., 0, 12., 15., std::ptr::null_mut()));
        assert_eq!(out, [1., 2., 3., 4.]);
    }

    fn handle([x, y, w, h, angle]: [f64; 5], [cx, cy, cw, ch]: [f64; 4]) -> [f64; 4] {
        let mut result = [f64::NAN; 4];
        let [ax, ay, hx, hy] = &mut result;
        assert!(unsafe {
            rustshot_editor_rotation_handle(x, y, w, h, angle, cx, cy, cw, ch, 24., ax, ay, hx, hy)
        });
        result
    }

    #[test]
    fn macos_rotation_handle_turns_both_ends_about_the_displayed_center() {
        let frame = [60., 70., 80., 40., 0.];
        let canvas = [10., 20., 200., 150.];
        assert_eq!(handle(frame, canvas), [100., 70., 100., 46.]);
        for degrees in [90_f64, 37., -23., 180.] {
            let [ax, ay, hx, hy] = handle([60., 70., 80., 40., degrees], canvas);
            let (sin, cos) = degrees.to_radians().sin_cos();
            assert!((ax - (100. + 20. * sin)).abs() < 0.001);
            assert!((ay - (90. - 20. * cos)).abs() < 0.001);
            assert!((hx - (100. + 44. * sin)).abs() < 0.001);
            assert!((hy - (90. - 44. * cos)).abs() < 0.001);
        }
    }

    #[test]
    fn macos_rotation_handle_switches_edges_inside_offset_and_tiny_viewports() {
        let frame = [170., 59., 80., 50., 0.];
        assert_eq!(
            handle(frame, [120., 50., 200., 160.]),
            [210., 109., 210., 133.]
        );
        let narrow = [120., 50., 200., 70.];
        assert_eq!(handle(frame, narrow), [250., 84., 274., 84.]);
        assert_eq!(
            handle([230., 59., 80., 50., 0.], narrow),
            [230., 84., 206., 84.]
        );
        assert_eq!(
            handle([-50., 65., 4., 6., 0.], [-50., 65., 4., 6.]),
            [-48., 65., -48., 68.]
        );
    }

    #[test]
    fn macos_rotation_delta_snaps_relative_to_press_and_wraps_across_the_seam() {
        let drag = |from: f64, to: f64, shift| {
            let point = |a: f64| {
                let (sin, cos) = a.to_radians().sin_cos();
                (123. + 500. * cos, 45. + 500. * sin)
            };
            let (sx, sy) = point(from);
            let (x, y) = point(to);
            rustshot_editor_rotation_delta(123., 45., sx, sy, x, y, shift)
        };
        assert_eq!(drag(-90., 0., false), 90.);
        assert_eq!(drag(37., 60.2, false), 23.);
        assert_eq!(drag(37., 60.2, true), 30.);
        assert_eq!(drag(37., 16., true), -15.);
        assert_eq!(drag(37., 42., true), 0.);
        assert_eq!(drag(179., -179., false), 2.);
        assert_eq!(drag(-179., 179., false), -2.);
        assert_eq!(drag(174., -162., true), 30.);
        let pivot = Point { x: 3., y: 4. };
        let p = Point { x: 15., y: 9. };
        let snap = snapped(pivot, 0., p);
        assert!((snap.distance(pivot) - 13.).abs() < 0.001);
        assert!((delta(pivot, 0., snap).unwrap() - 30.).abs() < 0.001);
    }

    #[test]
    fn macos_rotation_rejects_invalid_outputs_clicks_and_pivot_crossings() {
        let mut out = [1., 2., 3., 4.];
        let [a, b, c, d] = out.each_mut().map(std::ptr::from_mut);
        let place = |angle, width, y| unsafe {
            rustshot_editor_rotation_handle(
                5., 8., 2., 2., angle, 0., 0., width, 40., 24., a, b, c, y,
            )
        };
        assert!(!place(0., 60., std::ptr::null_mut()));
        assert!(!place(0., 60., b));
        assert!(!place(f64::NAN, 60., d));
        assert!(!place(0., -1., d));
        assert_eq!(out, [1., 2., 3., 4.]);
        let drag = rustshot_editor_rotation_delta;
        assert_eq!(drag(0., 0., 10., 0., 10., 3., false), 0.);
        assert_eq!(drag(0., 0., 10., 0., 10., 4., false), 22.);
        assert_eq!(drag(0., 0., 10., 0., 0., 0.5, true), 0.);
        assert_eq!(drag(0., 0., 0., 0., 14., 8., false), 0.);
        assert_eq!(drag(0., 0., 10., 0., 12., f64::INFINITY, true), 0.);
    }
}
