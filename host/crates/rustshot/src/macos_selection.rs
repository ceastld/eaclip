//! Immutable AppKit snapshots. Input, preview and output use the original
//! top-left pixel grid, even when disconnected regions move during export.
use crate::{
    capture::Image,
    crop_mask::Polygon,
    geometry::{Point, Rect},
    image_tools::{allocate_pixels, validate_output, ToolLimits},
    shape_draft::{Draft, Mode},
    Result,
};
use std::ffi::c_void;

const MAX_SIDE: u32 = 32_768;
const MAX_PIXELS: u64 = 40_000_000;
const MAX_VERTICES: usize = 256;
const MAX_LASSO_SAMPLES: usize = 2048;

struct Shape {
    canvas: Rect,
    draft: Draft,
    mask: Option<Polygon>,
}

// Matches RSShapeInfo. The caller releases exactly one state for each
// successful edit. Imprecise pointer events never mutate a prior snapshot.
#[repr(C)]
struct Info {
    state: *mut c_void,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    output_width: u32,
    output_height: u32,
    count: u32,
    polygon: u32,
}

impl Shape {
    fn crop(&self) -> Rect {
        if let Some(mask) = &self.mask {
            return mask
                .output_rect(self.canvas)
                .unwrap_or_else(|| Rect::full(0, 0));
        }
        self.draft
            .plan
            .selected()
            .reduce(|a, b| {
                let x = a.x.min(b.x);
                let y = a.y.min(b.y);
                Rect {
                    x,
                    y,
                    width: (a.x + a.width).max(b.x + b.width) - x,
                    height: (a.y + a.height).max(b.y + b.height) - y,
                }
            })
            .unwrap_or_else(|| Rect::full(0, 0))
    }

    fn count(&self) -> usize {
        match self.draft.mode {
            Mode::Polygon => self.draft.vertices.len(),
            Mode::Regions => self.draft.ops.len(),
        }
    }

    fn into_info(self) -> Info {
        let crop = self.crop();
        let polygon = self.draft.mode == Mode::Polygon;
        let plan = &self.draft.plan;
        Info {
            x: crop.x,
            y: crop.y,
            width: crop.width,
            height: crop.height,
            output_width: if polygon { crop.width } else { plan.width },
            output_height: if polygon { crop.height } else { plan.height },
            count: self.count() as u32,
            polygon: u32::from(polygon),
            state: Box::into_raw(Box::new(self)).cast(),
        }
    }

    // The source has already been composited (including solid covers). The
    // AppKit bitmap has premultiplied BGRA bytes. Multiplying just alpha would
    // leave invalid colors at antialiased edges and data outside the polygon.
    fn render(&self, source: &mut [u8]) -> Result<Option<Image>> {
        let crop = self.crop();
        if !crop.valid(self.canvas.width, self.canvas.height)
            || source.len() != crop.width as usize * crop.height as usize * 4
        {
            return Err("invalid source extent".into());
        }
        if let Some(mask) = &self.mask {
            for (pixel, coverage) in source.chunks_exact_mut(4).zip(mask.coverage(crop)) {
                for channel in pixel {
                    *channel = ((u16::from(*channel) * u16::from(coverage) + 127) / 255) as u8;
                }
            }
            return Ok(None);
        }
        let stride = crop.width as usize * 4;
        self.draft
            .plan
            .render(|rect| {
                let mut bgra = allocate_pixels(validate_output(
                    rect.width,
                    rect.height,
                    ToolLimits::default(),
                )?)?;
                let width = rect.width as usize * 4;
                let mut start =
                    (rect.y - crop.y) as usize * stride + (rect.x - crop.x) as usize * 4;
                for row in bgra.chunks_exact_mut(width) {
                    row.copy_from_slice(&source[start..start + width]);
                    start += stride;
                }
                Ok(Image {
                    width: rect.width,
                    height: rect.height,
                    bgra,
                    readback_ms: 0.,
                })
            })
            .map(Some)
    }
}

// Returns an unchanged draft (0), a new snapshot (1), or requests closure
// without appending a duplicate vertex (2). Negative values are user errors.
fn step(
    old: Option<&Shape>,
    command: u32,
    values: [f64; 4],
    scale: f64,
) -> std::result::Result<Shape, i32> {
    if !values
        .iter()
        .all(|v| v.is_finite() && *v >= 0. && *v <= f64::from(MAX_SIDE))
    {
        return Err(-1);
    }
    let [x, y, w, h] = values;
    let rect = Rect {
        x: x as u32,
        y: y as u32,
        width: w as u32,
        height: h as u32,
    };
    if command == 1 || command == 2 {
        if x != 0.
            || y != 0.
            || !rect.valid(MAX_SIDE, MAX_SIDE)
            || u64::from(rect.width) * u64::from(rect.height) > MAX_PIXELS
        {
            return Err(-1);
        }
        let mode = if command == 1 {
            Mode::Polygon
        } else {
            Mode::Regions
        };
        return Ok(Shape {
            canvas: rect,
            draft: Draft::new(mode, None).map_err(|_| -1)?,
            mask: None,
        });
    }
    let previous = old.ok_or(-1)?;
    let canvas = previous.canvas;
    let mut draft = previous.draft.clone();
    let mut mask = None;
    match command {
        3 | 4 if draft.mode == Mode::Polygon => {
            if x > f64::from(canvas.width)
                || y > f64::from(canvas.height)
                || !scale.is_finite()
                || scale <= 0.
                || scale > 1_000_000.
            {
                return Err(-1);
            }
            if draft.vertex(
                Point {
                    x: x as f32,
                    y: y as f32,
                },
                command == 4,
                scale as f32,
            ) {
                return Err(2);
            }
            if draft.vertices.len() > MAX_VERTICES {
                return Err(-2);
            }
            if draft.vertices.len() == previous.count() {
                return Err(0);
            }
        }
        5 | 6 if draft.mode == Mode::Regions => {
            if !rect.valid(canvas.width, canvas.height) {
                return Err(-1);
            }
            draft.region(rect, command == 5).map_err(|_| -3)?;
            if draft.plan.width.max(draft.plan.height) > MAX_SIDE {
                return Err(-3);
            }
            if draft.ops.len() == previous.count() {
                return Err(0);
            }
        }
        7 if previous.count() > 0 => draft.undo(),
        7 => return Err(0),
        8 if draft.ready() => {
            if draft.mode == Mode::Polygon {
                mask = Some(draft.polygon(canvas).map_err(|_| -1)?.1);
            }
        }
        _ => return Err(-1),
    }
    Ok(Shape {
        canvas,
        draft,
        mask,
    })
}

// One whole freehand stroke, never a series of clicks: a near pass by
// the start does not close it. Use the same host-clipped, physical pixel
// coordinates and nonzero winding rule as the Windows lasso.
#[repr(C)]
#[derive(Clone, Copy)]
struct LassoPoint {
    x: f64,
    y: f64,
}

fn lasso(blank: &Shape, host: [f64; 4], raw: &[LassoPoint]) -> std::result::Result<Shape, i32> {
    let [x, y, width, height] = host;
    if blank.draft.mode != Mode::Polygon
        || blank.count() != 0
        || !(3..=MAX_LASSO_SAMPLES).contains(&raw.len())
        || host
            .iter()
            .any(|v| !v.is_finite() || *v < 0. || v.fract() != 0.)
        || width < 5.
        || height < 5.
        || x + width > f64::from(blank.canvas.width)
        || y + height > f64::from(blank.canvas.height)
    {
        return Err(-1);
    }
    let mut draft = Draft::new(Mode::Polygon, None).map_err(|_| -1)?;
    for &sample in raw {
        if !(x..=x + width).contains(&sample.x) || !(y..=y + height).contains(&sample.y) {
            return Err(-1);
        }
        let point = Point {
            x: sample.x as f32,
            y: sample.y as f32,
        };
        if draft
            .vertices
            .last()
            .is_none_or(|p| p.distance(point) >= 0.5)
        {
            draft.vertices.push(point);
        }
    }
    // Reject pathological scribbles before tessellation on the main thread.
    // Bounding-box overlap is a conservative upper bound on intersections.
    let points = &draft.vertices;
    let mut budget = 8192_u32;
    for (i, a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        for (j, c) in points.iter().enumerate().take(i.saturating_sub(1)) {
            let d = points[j + 1];
            if a.x.max(b.x) >= c.x.min(d.x)
                && c.x.max(d.x) >= a.x.min(b.x)
                && a.y.max(b.y) >= c.y.min(d.y)
                && c.y.max(d.y) >= a.y.min(b.y)
            {
                budget = budget.checked_sub(1).ok_or(-2)?;
            }
        }
    }
    let (crop, mask) = draft.polygon(blank.canvas).map_err(|_| -1)?;
    if u64::from(crop.height) * points.len() as u64 > 16_777_216 {
        return Err(-2);
    }
    Ok(Shape {
        canvas: blank.canvas,
        draft,
        mask: Some(mask),
    })
}

#[no_mangle]
unsafe extern "C" fn rustshot_shape_lasso(
    state: *const c_void,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    points: *const LassoPoint,
    count: usize,
    out: *mut Info,
) -> i32 {
    if state.is_null()
        || points.is_null()
        || !points.is_aligned()
        || out.is_null()
        || !(3..=MAX_LASSO_SAMPLES).contains(&count)
    {
        return -1;
    }
    std::panic::catch_unwind(|| {
        // AppKit keeps both the blank snapshot and the sample storage alive
        // until this synchronous call returns. Only owned points escape.
        let blank = unsafe { &*state.cast::<Shape>() };
        let samples = unsafe { std::slice::from_raw_parts(points, count) };
        match lasso(blank, [x, y, width, height], samples) {
            Ok(shape) => {
                unsafe { out.write(shape.into_info()) };
                1
            }
            Err(status) => status,
        }
    })
    .unwrap_or(-1)
}

#[no_mangle]
unsafe extern "C" fn rustshot_shape_step(
    old: *const c_void,
    command: u32,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    scale: f64,
    out: *mut Info,
) -> i32 {
    if out.is_null() {
        return -1;
    }
    std::panic::catch_unwind(|| {
        let previous = unsafe { old.cast::<Shape>().as_ref() };
        match step(previous, command, [x, y, w, h], scale) {
            Ok(shape) => {
                unsafe { out.write(shape.into_info()) };
                1
            }
            Err(status) => status,
        }
    })
    .unwrap_or(-1)
}

#[no_mangle]
unsafe extern "C" fn rustshot_shape_drop(state: *mut c_void) {
    if !state.is_null() {
        drop(unsafe { Box::from_raw(state.cast::<Shape>()) });
    }
}

type OutlineSink = unsafe extern "C" fn(*mut c_void, f64, f64, f64, f64);

#[no_mangle]
unsafe extern "C" fn rustshot_shape_outline(
    state: *const c_void,
    ctx: *mut c_void,
    emit: OutlineSink,
) {
    let Some(s) = (unsafe { state.cast::<Shape>().as_ref() }) else {
        return;
    };
    if s.draft.mode == Mode::Polygon {
        for p in &s.draft.vertices {
            unsafe { emit(ctx, p.x.into(), p.y.into(), 0., 0.) }
        }
    } else {
        for r in s.draft.plan.selected() {
            unsafe { emit(ctx, r.x.into(), r.y.into(), r.width.into(), r.height.into()) }
        }
    }
}

#[no_mangle]
unsafe extern "C" fn rustshot_shape_render(
    state: *const c_void,
    src: *mut u8,
    len: usize,
    output: *mut *mut u8,
    output_len: *mut usize,
) -> i32 {
    if src.is_null() || len > MAX_PIXELS as usize * 4 || output.is_null() || output_len.is_null() {
        return 0;
    }
    let Some(s) = (unsafe { state.cast::<Shape>().as_ref() }) else {
        return 0;
    };
    std::panic::catch_unwind(|| {
        let pixels = unsafe { std::slice::from_raw_parts_mut(src, len) };
        match s.render(pixels) {
            Ok(None) => 1,
            Ok(Some(image)) => {
                let data = image.bgra.into_boxed_slice();
                unsafe {
                    output_len.write(data.len());
                    output.write(Box::into_raw(data).cast::<u8>());
                }
                2
            }
            Err(_) => 0,
        }
    })
    .unwrap_or(0)
}

// Passed directly to CGDataProviderCreateWithData. The provider may release
// the immutable packed output from any thread, independently of its editor.
#[no_mangle]
unsafe extern "C" fn rustshot_shape_release(_: *mut c_void, data: *const c_void, size: usize) {
    if !data.is_null() {
        let slice = std::ptr::slice_from_raw_parts_mut(data.cast_mut().cast::<u8>(), size);
        drop(unsafe { Box::from_raw(slice) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_lasso_offset_concavity_and_premultiplied_alpha_through_ffi() {
        let blank = step(None, 1, [0., 0., 160., 120.], 1.).unwrap().into_info();
        let points = [
            (40.25, 20.25),
            (60., 20.25),
            (60., 30.),
            (50., 30.),
            (50., 40.),
            (40.25, 40.),
        ]
        .map(|(x, y)| LassoPoint { x, y });
        let mut result = std::mem::MaybeUninit::<Info>::uninit();
        let status = unsafe {
            rustshot_shape_lasso(
                blank.state,
                40.,
                20.,
                20.,
                20.,
                points.as_ptr(),
                points.len(),
                result.as_mut_ptr(),
            )
        };
        unsafe { rustshot_shape_drop(blank.state) };
        assert_eq!(status, 1);
        let info = unsafe { result.assume_init() };
        assert_eq!(
            (info.x, info.y, info.width, info.height, info.count),
            (40, 20, 20, 20, 6)
        );
        let mut pixels = [50, 60, 70, 128].repeat(400);
        let mut unused = std::ptr::null_mut();
        let mut len = 0;
        let status = unsafe {
            rustshot_shape_render(
                info.state,
                pixels.as_mut_ptr(),
                pixels.len(),
                &mut unused,
                &mut len,
            )
        };
        unsafe { rustshot_shape_drop(info.state) };
        assert_eq!(status, 1);
        assert!(unused.is_null());
        let at = |x: usize, y: usize| {
            let i = 4 * (y * 20 + x);
            &pixels[i..i + 4]
        };
        assert_eq!(at(15, 5), &[50, 60, 70, 128]);
        assert_eq!(at(5, 15), &[50, 60, 70, 128]);
        assert_eq!(at(15, 15), &[0; 4]);
        assert!((1..128).contains(&at(0, 0)[3]));
        assert!(pixels
            .chunks_exact(4)
            .all(|p| p[..3].iter().all(|c| *c <= p[3])));
    }

    #[test]
    fn macos_lasso_dense_stroke_does_not_snap_or_close_on_returning_near_start() {
        let bounds = [0., 0., 400., 400.];
        let blank = step(None, 1, bounds, 1.).unwrap();
        // Draw the same loop twice. A click-polygon would close prematurely;
        // an even-odd mask would punch a transparent hole through the center.
        let points = (0..720)
            .map(|n| {
                let angle = f64::from(n % 360).to_radians();
                LassoPoint {
                    x: 200. + angle.cos() * 150.,
                    y: 200. + angle.sin() * 150.,
                }
            })
            .collect::<Vec<_>>();
        let shape = lasso(&blank, bounds, &points).unwrap();
        assert_eq!(shape.count(), 720);
        assert_eq!(blank.count(), 0);
        let rect = Rect {
            x: 199,
            y: 199,
            width: 2,
            height: 2,
        };
        assert_eq!(shape.mask.unwrap().coverage(rect), vec![255; 4]);
    }

    #[test]
    fn macos_lasso_rejects_degenerate_unbounded_and_pathological_traces() {
        let blank = step(None, 1, [0., 0., 100., 100.], 1.).unwrap();
        let bounds = [10., 10., 30., 30.];
        let p = |x, y| LassoPoint { x, y };
        for points in [
            [p(11., 11.), p(12., 12.), p(30., 30.)],
            [p(11., 11.), p(11.1, 11.1), p(30., 20.)],
            [p(11., 11.), p(14., 11.), p(11., 32.)],
            [p(9., 11.), p(28., 11.), p(11., 32.)],
            [p(11., 11.), p(28., 11.), p(f64::NAN, 32.)],
            [p(11., 11.), p(28., 11.), p(11., 41.)],
        ] {
            assert!(lasso(&blank, bounds, &points).is_err());
        }
        let points = [p(11., 11.), p(39., 39.), p(11., 39.), p(39., 11.)];
        assert!(lasso(&blank, [10., 10., 120., 120.], &points).is_err());
        assert!(lasso(&blank, bounds, &points.repeat(MAX_LASSO_SAMPLES / 4 + 1)).is_err());
        assert_eq!(lasso(&blank, bounds, &points.repeat(80)).err(), Some(-2));
        assert!(lasso(&blank, bounds, &points[..3]).is_ok());
        assert!(blank.mask.is_none() && blank.count() == 0);
    }

    #[test]
    fn polygon_masks_premultiplied_colors_with_fractional_edges() {
        let mut s = step(None, 1, [0., 0., 80., 60.], 1.).unwrap();
        for (x, y) in [(12.25, 10.25), (52.75, 10.25), (12.25, 40.75)] {
            s = step(Some(&s), 3, [x, y, 0., 0.], 2.).unwrap();
        }
        assert_eq!(step(Some(&s), 3, [14., 10., 0., 0.], 2.).err(), Some(2));
        assert_eq!(s.count(), 3);
        let s = step(Some(&s), 8, [0.; 4], 1.).unwrap();
        assert_eq!(
            s.crop(),
            Rect {
                x: 12,
                y: 10,
                width: 41,
                height: 31
            }
        );
        let mut pixels = [100, 50, 25, 128].repeat(41 * 31);
        assert!(s.render(&mut pixels).unwrap().is_none());
        assert!(pixels.chunks_exact(4).any(|p| p == [0; 4]));
        assert!(pixels.chunks_exact(4).any(|p| p == [100, 50, 25, 128]));
        assert!(pixels.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 128));
        assert!(pixels
            .chunks_exact(4)
            .all(|p| p[..3].iter().all(|v| *v <= p[3])));
        assert!(s.render(&mut pixels[4..]).is_err());
    }

    #[test]
    fn packed_pixels_preserve_holes_offsets_and_row_order_through_the_ffi() {
        let s = step(None, 2, [0., 0., 30., 20.], 1.).unwrap();
        let a = step(Some(&s), 5, [3., 4., 4., 4.], 1.).unwrap();
        assert_eq!(step(Some(&a), 5, [3., 4., 4., 4.], 1.).err(), Some(0));
        assert_eq!(step(Some(&a), 6, [22., 9., 2., 2.], 1.).err(), Some(0));
        let b = step(Some(&a), 5, [11., 4., 4., 4.], 1.).unwrap();
        let hole = step(Some(&b), 6, [4., 5., 2., 2.], 1.).unwrap();
        assert_eq!(step(Some(&hole), 7, [0.; 4], 1.).unwrap().count(), 2);
        assert_eq!(hole.count(), 3);
        let state = step(Some(&hole), 8, [0.; 4], 1.).unwrap().into_info();
        assert_eq!((state.x, state.y, state.width, state.height), (3, 4, 12, 4));
        assert_eq!((state.output_width, state.output_height), (8, 4));
        let mut pixels = Vec::new();
        for y in 0..4 {
            for x in 0..12 {
                pixels.extend_from_slice(&[x, y, 90, 128]);
            }
        }
        let mut output = std::ptr::null_mut();
        let mut length = 0;
        unsafe {
            let result = rustshot_shape_render(
                state.state,
                pixels.as_mut_ptr(),
                pixels.len(),
                &mut output,
                &mut length,
            );
            rustshot_shape_drop(state.state);
            assert_eq!(result, 2);
            assert_eq!(length, 8 * 4 * 4);
            let bytes = std::slice::from_raw_parts(output, length);
            for (i, p) in bytes.chunks_exact(4).enumerate() {
                let (x, y) = ((i % 8) as u8, (i / 8) as u8);
                let expected = if (1..=2).contains(&x) && (1..=2).contains(&y) {
                    [0; 4]
                } else {
                    [if x < 4 { x } else { x + 4 }, y, 90, 128]
                };
                assert_eq!(p, expected);
            }
            rustshot_shape_release(std::ptr::null_mut(), output.cast(), length);
        }
    }

    #[test]
    fn invalid_and_empty_plans_do_not_commit_or_change_the_draft() {
        let empty = step(None, 2, [0., 0., 320., 240.], 1.).unwrap();
        assert!(step(Some(&empty), 8, [0.; 4], 1.).is_err());
        assert!(step(Some(&empty), 5, [319., 0., 2., 2.], 1.).is_err());
        assert!(step(Some(&empty), 5, [f64::NAN, 0., 2., 2.], 1.).is_err());
        let kept = step(Some(&empty), 5, [10., 10., 50., 50.], 1.).unwrap();
        let cleared = step(Some(&kept), 6, [10., 10., 50., 50.], 1.).unwrap();
        assert!(step(Some(&cleared), 8, [0.; 4], 1.).is_err());
        assert_eq!(kept.crop().width, 50);
        assert!(step(None, 1, [0., 0., 32768., 32768.], 1.).is_err());
    }
}
