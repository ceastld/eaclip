//! macOS draws the GPUI pencil fit and interpolated polyline as native CGPaths.
use crate::{geometry::Point, macos_corners::Segment, pencil, vector_path::VectorPath};

const PEN: u32 = 1;
const OPEN: u32 = 2;
const CLOSED: u32 = 3;

#[no_mangle]
unsafe extern "C" fn rustshot_editor_smooth_relative(
    points: *const [f64; 2],
    count: usize,
    kind: u32,
    out: *mut Segment,
    capacity: usize,
) -> usize {
    if points.is_null()
        || out.is_null()
        || !(2..=8194).contains(&count)
        || !(PEN..=CLOSED).contains(&kind)
        || (kind == CLOSED && count < 3)
    {
        return 0;
    }
    std::panic::catch_unwind(|| {
        // The caller supplies bounded, contiguous x/y pairs including both ends.
        let pairs = unsafe { std::slice::from_raw_parts(points, count) };
        if pairs
            .iter()
            .flatten()
            .any(|x| !x.is_finite() || x.abs() > 1e7)
        {
            return 0;
        }
        // Remove the origin before reducing precision. Moving a stroke into
        // a cropped pin must not change the fit or the polyline controls.
        let [ox, oy] = pairs[0];
        let samples: Vec<_> = pairs
            .iter()
            .map(|&[x, y]| Point {
                x: (x - ox) as f32,
                y: (y - oy) as f32,
            })
            .collect();
        let path = if kind == PEN {
            pencil::fit(&samples)
        } else {
            VectorPath::polyline(&samples, true, kind == CLOSED)
        };
        if path.spans.len() > capacity {
            return 0;
        }
        for (i, span) in path.spans.iter().enumerate() {
            unsafe { out.add(i).write(Segment::from(span)) };
        }
        path.spans.len()
    })
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit(points: &[[f64; 2]], kind: u32, out: &mut [Segment]) -> usize {
        unsafe {
            rustshot_editor_smooth_relative(
                points.as_ptr(),
                points.len(),
                kind,
                out.as_mut_ptr(),
                out.len(),
            )
        }
    }

    #[test]
    fn pen_keeps_sharp_turns_while_polylines_interpolate_each_vertex() {
        let points = [[0., 0.], [30., 0.], [30., 30.]];
        let mut out = [Segment::default(); 3];
        assert_eq!(fit(&points, PEN, &mut out), 2);
        assert_eq!(out[0].end, [30., 0.]);
        assert_eq!(out[1].end, [30., 30.]);
        assert_eq!(fit(&points, OPEN, &mut out), 2);
        assert_eq!(out[0].cubic, 1);
        assert_eq!(out[0].controls, [5., 0., 25., -5.]);
        assert_eq!(out[1].end, [30., 30.]);
        assert_eq!(fit(&points, CLOSED, &mut out), 3);
        assert_eq!(out[2].end, [0., 0.]);
        assert!(out.iter().all(|s| s.cubic == 1));
    }

    #[test]
    fn rebasing_a_layered_pin_preserves_subpixel_strokes_and_vertices() {
        let raw = [[0., 0.], [30.0625, 0.625], [55., 32.125], [86.25, 14.5]];
        let moved = raw.map(|[x, y]| [x + 2_000_000.25, y - 3_000_000.5]);
        for kind in [PEN, OPEN] {
            let mut a = [Segment::default(); 4];
            let mut b = a;
            let n = fit(&raw, kind, &mut a);
            assert!(n > 0);
            assert_eq!(fit(&moved, kind, &mut b), n);
            assert_eq!(&a[..n], &b[..n]);
            assert_eq!(b[n - 1].end, [86.25, 14.5]);
        }
    }

    #[test]
    fn invalid_samples_and_short_buffers_leave_output_untouched() {
        let points = [[0., 0.], [1., 0.], [2., 0.]];
        let mut out = [Segment::default(); 2];
        assert_eq!(fit(&points, CLOSED, &mut out), 0);
        assert_eq!(fit(&points, 0, &mut out), 0);
        assert_eq!(fit(&points[..2], CLOSED, &mut out), 0);
        assert_eq!(fit(&[[7., f64::NAN], points[2]], PEN, &mut out), 0);
        assert_eq!(fit(&vec![[0., 1.]; 8195], PEN, &mut out), 0);
        assert_eq!(out, [Segment::default(); 2]);
    }
}
