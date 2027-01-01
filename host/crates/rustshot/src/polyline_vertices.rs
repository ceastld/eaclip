//! Hit the same editable polyline spans that the two renderers draw.
use crate::{geometry::Point, vector_path::VectorPath};

pub(crate) fn insertion(
    vertices: &[Point],
    smooth: bool,
    closed: bool,
    p: Point,
    tolerance: f32,
    width: f32,
) -> Option<(usize, Point)> {
    if vertices.iter().any(|v| v.distance(p) <= tolerance) {
        return None;
    }
    // Keep the parent index through subdivision. A hit on the closing
    // span inserts after the last stored vertex.
    VectorPath::polyline(vertices, smooth, closed)
        .spans
        .iter()
        .enumerate()
        .flat_map(|(i, span)| {
            VectorPath {
                spans: vec![*span],
                ..Default::default()
            }
            .flattened()
            .into_iter()
            .map(move |(a, b)| {
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                let t = (((p.x - a.x) * dx + (p.y - a.y) * dy)
                    / (dx * dx + dy * dy).max(0.0001))
                .clamp(0., 1.);
                let q = Point {
                    x: a.x + t * dx,
                    y: a.y + t * dy,
                };
                (i + 1, q, p.distance(q))
            })
        })
        .min_by(|a, b| a.2.total_cmp(&b.2))
        .filter(|(_, _, d)| *d <= tolerance + width / 2.)
        .map(|(i, q, _)| (i, q))
}

// AppKit supplies local vertices after resize, before rotation. As with
// rustshot_editor_smooth_relative, reduce precision only after rebasing.
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_polyline_insert(
    vertices: *const [f64; 2],
    count: usize,
    smooth: bool,
    closed: bool,
    x: f64,
    y: f64,
    tolerance: f64,
    width: f64,
    projected: *mut [f64; 2],
) -> usize {
    if vertices.is_null()
        || projected.is_null()
        || !(2..512).contains(&count)
        || (closed && count < 3)
        || !(0.0..=1e7).contains(&tolerance)
        || !(width > 0.0 && width <= 1e7)
    {
        return 0;
    }
    std::panic::catch_unwind(|| {
        // The caller supplies count complete pairs and one writable pair.
        let points = unsafe { std::slice::from_raw_parts(vertices, count) };
        if points
            .iter()
            .flatten()
            .copied()
            .chain([x, y])
            .any(|v| !v.is_finite() || v.abs() > 1e7)
        {
            return 0;
        }
        let [ox, oy] = points[0];
        let local = |[x, y]: [f64; 2]| Point {
            x: (x - ox) as f32,
            y: (y - oy) as f32,
        };
        let points: Vec<_> = points.iter().copied().map(local).collect();
        let Some((index, q)) = insertion(
            &points,
            smooth,
            closed,
            local([x, y]),
            tolerance as f32,
            width as f32,
        ) else {
            return 0;
        };
        let output = [ox + f64::from(q.x), oy + f64::from(q.y)];
        if output.iter().any(|v| !v.is_finite() || v.abs() > 1e7) {
            return 0;
        }
        unsafe { projected.write(output) };
        index
    })
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polyline_vertices_project_onto_the_original_span_including_closure() {
        let points = [
            Point { x: 0., y: 0. },
            Point { x: 96., y: 0. },
            Point { x: 96., y: 96. },
        ];
        let hit = |p, smooth, closed| insertion(&points, smooth, closed, p, 2., 2.);
        assert_eq!(
            hit(Point { x: 32., y: 3. }, false, false),
            Some((1, Point { x: 32., y: 0. }))
        );
        assert!(hit(Point { x: 32., y: 3.25 }, false, false).is_none());
        assert!(hit(Point { x: 95., y: 1. }, true, true).is_none());
        let midpoint = Point { x: 48., y: 48. };
        assert!(hit(midpoint, false, false).is_none());
        assert_eq!(hit(midpoint, false, true), Some((3, midpoint)));
        for closed in [false, true] {
            let path = VectorPath::polyline(&points, true, closed);
            for (i, span) in path.spans.iter().enumerate() {
                let p = span.at(0.375);
                let (index, q) = hit(p, true, closed).unwrap();
                assert_eq!(index, i + 1);
                assert!(p.distance(q) < 0.04);
            }
        }
    }

    #[test]
    fn polyline_vertices_rebase_large_offsets_and_reject_unsafe_inputs() {
        let ox = 4_000_000.125;
        let oy = -3_000_000.625;
        let pair = [[ox, oy], [ox + 96., oy]];
        let mut output = [0., 0.];
        let mut project = |points: &[[f64; 2]], closed, x| unsafe {
            rustshot_polyline_insert(
                points.as_ptr(),
                points.len(),
                false,
                closed,
                x,
                oy + 1.,
                2.,
                1.,
                &mut output,
            )
        };
        assert_eq!(project(&pair, false, ox + 20.0625), 1);
        assert_eq!(project(&pair, true, ox + 40.), 0);
        assert_eq!(project(&pair, false, f64::NAN), 0);
        assert_eq!(project(&pair[..1], false, ox + 20.), 0);
        assert_eq!(project(&[[0., 0.]; 512], false, 20.), 0);
        assert_eq!(project(&[[2., f64::INFINITY], pair[1]], false, ox + 20.), 0);
        assert_eq!(output, [ox + 20.0625, oy]);
    }
}
