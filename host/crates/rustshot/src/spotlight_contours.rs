//! Spotlight holes and mesh boundaries in image coordinates. The capture
//! renderer and the native editor use the same non-zero fill and edge walk.
use crate::{
    geometry::{Bounds, Point},
    vector_path::VectorPath,
    Result,
};
use lyon_path::{math::point, Path};
use lyon_tessellation::{
    BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, VertexBuffers,
};
use std::collections::HashMap;

pub(crate) fn rounded_hole(
    bounds: Bounds,
    radius: f32,
    transform: impl Fn(Point) -> Point,
) -> Result<Vec<Point>> {
    let mut contour: Vec<_> = VectorPath::rectangle(bounds, radius)
        .flattened()
        .into_iter()
        .map(|(p, _)| transform(p))
        .collect();
    if contour.iter().any(|p| !p.x.is_finite() || !p.y.is_finite()) {
        return Err("聚光灯坐标不是有限数值".into());
    }
    if area(&contour) < 0. {
        contour.reverse();
    }
    Ok(contour)
}

fn area(contour: &[Point]) -> f32 {
    contour
        .iter()
        .zip(contour.iter().cycle().skip(1))
        .take(contour.len())
        .map(|(a, b)| a.x * b.y - a.y * b.x)
        .sum::<f32>()
        * 0.5
}

pub(crate) fn signed_area(a: Point, b: Point, c: Point) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

pub(crate) fn point_from(p: lyon_path::math::Point) -> Point {
    Point { x: p.x, y: p.y }
}

/// 一次填充所有同绕向轮廓，重叠区域只覆盖一次；不隐式增加描边。
pub(crate) fn fill_contours(contours: &[Vec<Point>]) -> Result<VertexBuffers<Point, u32>> {
    let mut builder = Path::builder();
    for contour in contours {
        if contour.len() < 3 {
            continue;
        }
        builder.begin(point(contour[0].x, contour[0].y));
        for p in &contour[1..] {
            builder.line_to(point(p.x, p.y));
        }
        builder.end(true);
    }
    let mut mesh = VertexBuffers::<Point, u32>::new();
    FillTessellator::new()
        .tessellate_path(
            &builder.build(),
            &FillOptions::default()
                .with_fill_rule(FillRule::NonZero)
                .with_tolerance(0.01),
            &mut BuffersBuilder::new(&mut mesh, |v: FillVertex| point_from(v.position())),
        )
        .map_err(|e| e.to_string())?;
    Ok(mesh)
}

/// Record each external edge in winding order. The Windows renderer also
/// relies on this pass normalizing the triangle indices before computing AA.
pub(crate) fn outer_edges(mesh: &mut VertexBuffers<Point, u32>) -> Vec<(u32, u32)> {
    let mut edges = HashMap::new();
    for t in mesh.indices.chunks_exact_mut(3) {
        if signed_area(
            mesh.vertices[t[0] as usize],
            mesh.vertices[t[1] as usize],
            mesh.vertices[t[2] as usize],
        ) < 0.
        {
            t.swap(1, 2);
        }
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let key = (a.min(b), a.max(b));
            match edges.entry(key) {
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(Some((a, b)));
                }
                std::collections::hash_map::Entry::Occupied(mut e) => {
                    e.insert(None);
                }
            }
        }
    }
    let mut edges: Vec<_> = edges.into_values().flatten().collect();
    edges.sort_unstable();
    edges
}

/// 已经消去内部交线的闭合边界，保留外环/内环绕向。
pub(crate) fn boundary_contours(
    vertices: &[Point],
    edges: &[(u32, u32)],
) -> Result<Vec<Vec<Point>>> {
    let mut outgoing = HashMap::<u32, Vec<u32>>::new();
    for &(a, b) in edges {
        outgoing.entry(a).or_default().push(b);
    }
    let mut contours = Vec::new();
    for &(start, _) in edges {
        while outgoing.get(&start).is_some_and(|v| !v.is_empty()) {
            let mut contour = Vec::new();
            let mut current = start;
            loop {
                contour.push(vertices[current as usize]);
                current = outgoing
                    .get_mut(&current)
                    .and_then(Vec::pop)
                    .ok_or("矢量边界未闭合")?;
                if current == start {
                    break;
                }
                if contour.len() > edges.len() {
                    return Err("矢量边界连接异常".into());
                }
            }
            if contour.len() >= 3 {
                contours.push(contour);
            }
        }
    }
    Ok(contours)
}

#[cfg(any(target_os = "macos", test))]
mod native {
    use super::*;
    use std::ffi::c_void;

    // 64 committed holes and one live drag. Width and height can still be
    // below the minimum size for committing a new mark.
    const MAX_HOLES: usize = 65;

    fn outlines(holes: &[[f64; 5]]) -> Result<Vec<Vec<[f32; 2]>>> {
        let mut contours = Vec::with_capacity(holes.len());
        for &record in holes {
            if !record.iter().all(|v| v.is_finite() && v.abs() <= 1e7) || record[4] < 0. {
                return Err("Invalid spotlight coordinates".into());
            }
            let [x, y, width, height, radius] = record.map(|v| v as f32);
            if width <= 0. || height <= 0. || x + width <= x || y + height <= y {
                return Err("Empty spotlight".into());
            }
            let bounds = Bounds {
                x,
                y,
                width,
                height,
            };
            contours.push(rounded_hole(bounds, radius, |p| p)?);
        }
        let mut mesh = fill_contours(&contours)?;
        let edges = outer_edges(&mut mesh);
        let rings = boundary_contours(&mesh.vertices, &edges)?;
        if rings.is_empty() {
            return Err("Missing spotlight boundary".into());
        }
        // Finish and validate every loop before invoking any callback. Point
        // has Rust layout, so export explicit pairs of consecutive floats.
        let mut result = Vec::with_capacity(rings.len());
        for ring in rings {
            if ring.iter().any(|p| !p.x.is_finite() || !p.y.is_finite()) {
                return Err("Non-finite spotlight boundary".into());
            }
            result.push(ring.into_iter().map(|p| [p.x, p.y]).collect());
        }
        Ok(result)
    }

    type Emit = unsafe extern "C" fn(*mut c_void, *const f32, usize);

    /// # Safety
    /// `holes` addresses `count` readable (x, y, width, height, radius) records.
    /// `context` is passed through unchanged. The callback must not unwind or
    /// retain its borrowed (x, y) pairs. Its count is in points, with implicit
    /// closure. Oppositely wound inner loops are emitted separately.
    #[cfg_attr(target_os = "macos", no_mangle)]
    unsafe extern "C" fn rustshot_spotlight_contours(
        holes: *const f64,
        count: usize,
        context: *mut c_void,
        emit: Option<Emit>,
    ) -> bool {
        let Some(emit) = emit else { return false };
        if holes.is_null()
            || !holes.is_aligned()
            || context.is_null()
            || !(1..=MAX_HOLES).contains(&count)
        {
            return false;
        }
        let Ok(Ok(rings)) = std::panic::catch_unwind(|| {
            let records = unsafe { std::slice::from_raw_parts(holes.cast::<[f64; 5]>(), count) };
            outlines(records)
        }) else {
            return false;
        };
        for ring in rings {
            unsafe { emit(context, ring.as_ptr().cast(), ring.len()) };
        }
        true
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::ptr;

        type Rings = Vec<Vec<Point>>;

        unsafe extern "C" fn collect(context: *mut c_void, points: *const f32, count: usize) {
            let out = unsafe { &mut *context.cast::<Rings>() };
            let coords = unsafe { std::slice::from_raw_parts(points, count * 2) };
            out.push(
                coords
                    .chunks_exact(2)
                    .map(|xy| Point { x: xy[0], y: xy[1] })
                    .collect(),
            );
        }

        fn query(holes: &[[f64; 5]]) -> Rings {
            let mut rings = Rings::new();
            let ok = unsafe {
                rustshot_spotlight_contours(
                    holes.as_ptr().cast(),
                    holes.len(),
                    ptr::from_mut(&mut rings).cast(),
                    Some(collect),
                )
            };
            assert!(ok);
            assert!(!rings.is_empty());
            for ring in &rings {
                assert!(ring.len() >= 3);
                assert_ne!(ring.first(), ring.last());
                assert!(ring.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
            }
            rings
        }

        fn intersections(ring: &[Point], y: f32) -> Vec<f32> {
            let mut xs: Vec<_> = ring
                .iter()
                .zip(ring.iter().cycle().skip(1))
                .filter(|(a, b)| (a.y > y) != (b.y > y))
                .map(|(a, b)| a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y))
                .collect();
            xs.sort_by(f32::total_cmp);
            xs
        }

        #[test]
        fn shared_spotlight_rounded_overlap_has_no_internal_seam() {
            let rings = query(&[[8., 8., 40., 32., 8.], [30., 12., 36., 26., 6.]]);
            assert_eq!(rings.len(), 1);
            // The overlapping edges at x = 30 and 48 must disappear.
            assert_eq!(intersections(&rings[0], 24.), [8., 66.]);
            let top = intersections(&rings[0], 9.);
            assert_eq!(top.len(), 2);
            assert!(8. < top[0] && top[0] < 16. && 40. < top[1] && top[1] < 48.);
        }

        #[test]
        fn shared_spotlight_enclosed_island_keeps_opposite_winding() {
            let rings = query(&[
                [8., 8., 48., 12., 0.],
                [8., 44., 48., 12., 0.],
                [8., 16., 12., 32., 0.],
                [44., 16., 12., 32., 0.],
            ]);
            assert_eq!(rings.len(), 2);
            let mut areas = [area(&rings[0]), area(&rings[1])];
            areas.sort_by(f32::total_cmp);
            assert_eq!(areas, [-576., 2304.]);
        }

        #[test]
        fn shared_spotlight_live_drags_preserve_negative_origins_and_scaled_radii() {
            let rings = query(&[[-4., -2., 6., 4., 85.]]);
            assert_eq!(rings.len(), 1);
            let middle = intersections(&rings[0], 0.);
            assert_eq!(middle.len(), 2);
            assert!((middle[0] + 4.).abs() < 0.001 && (middle[1] - 2.).abs() < 0.001);
            // The scaled radius is clamped to the smaller half-extent.
            assert!(area(&rings[0]) > 20. && area(&rings[0]) < 21.);
            let holes: Vec<_> = (0..MAX_HOLES)
                .map(|i| [i as f64 * 16., 10., 8., 8., 0.])
                .collect();
            assert_eq!(query(&holes).len(), 65);
        }

        #[test]
        fn shared_spotlight_rejects_invalid_input_before_any_callback() {
            let mut rings = Rings::new();
            let context = ptr::from_mut(&mut rings).cast();
            let good = [2., 1., 20., 15., 5.];
            for (field, value) in [
                (0, f64::NAN),
                (1, f64::INFINITY),
                (2, 0.),
                (2, f64::MAX),
                (3, -2.),
                (3, f64::MIN_POSITIVE),
                (4, -0.1),
                (4, f64::NAN),
            ] {
                let mut holes = [good, good];
                holes[1][field] = value;
                assert!(!unsafe {
                    rustshot_spotlight_contours(holes.as_ptr().cast(), 2, context, Some(collect))
                });
            }
            let holes = [good; MAX_HOLES + 1];
            let data = holes.as_ptr().cast();
            let call = rustshot_spotlight_contours;
            unsafe {
                assert!(!call(data, 0, context, Some(collect)));
                assert!(!call(data, holes.len(), context, Some(collect)));
                assert!(!call(ptr::null(), 1, context, Some(collect)));
                assert!(!call(data, 1, ptr::null_mut(), Some(collect)));
                assert!(!call(data, 1, context, None));
            }
            assert!(rings.is_empty());
        }
    }
}
