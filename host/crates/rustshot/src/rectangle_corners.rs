//! Local rectangle geometry. All consumers use TL, TR, BR, BL before rotation.
use crate::geometry::{Bounds, Point};

pub(crate) const CONTROLS: [(usize, &str, &str, &str); 4] = [
    (0, "rectangle-radius-tl", "左上", "TL"),
    (1, "rectangle-radius-tr", "右上", "TR"),
    (2, "rectangle-radius-br", "右下", "BR"),
    (3, "rectangle-radius-bl", "左下", "BL"),
];
pub(crate) const PRESETS: [f32; 3] = [0., 8., 20.];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Span {
    Line {
        start: Point,
        end: Point,
    },
    Cubic {
        start: Point,
        control1: Point,
        control2: Point,
        end: Point,
    },
}
impl Span {
    pub fn start(self) -> Point {
        match self {
            Self::Line { start, .. } | Self::Cubic { start, .. } => start,
        }
    }
    pub fn end(self) -> Point {
        match self {
            Self::Line { end, .. } | Self::Cubic { end, .. } => end,
        }
    }
}

pub(crate) fn append_arc(
    spans: &mut Vec<Span>,
    center: Point,
    rx: f32,
    ry: f32,
    start: f32,
    sweep: f32,
    count: usize,
) {
    let step = sweep / count as f32;
    let handle = 4. / 3. * (step / 4.).tan();
    for i in 0..count {
        let a = start + i as f32 * step;
        let b = a + step;
        let p = |t: f32| Point {
            x: center.x + rx * t.cos(),
            y: center.y + ry * t.sin(),
        };
        let (start, end) = (p(a), p(b));
        spans.push(Span::Cubic {
            start,
            control1: Point {
                x: start.x - rx * a.sin() * handle,
                y: start.y + ry * a.cos() * handle,
            },
            control2: Point {
                x: end.x + rx * b.sin() * handle,
                y: end.y - ry * b.cos() * handle,
            },
            end,
        });
    }
}

pub(crate) fn path(b: Bounds, radii: [f32; 4]) -> Vec<Span> {
    let radii = radii.map(|r| r.max(0.).min(b.width / 2.).min(b.height / 2.));
    let uniform = radii.iter().all(|&r| r == radii[0]);
    let [tl, tr, br, bl] = radii;
    let (x, y, right, bottom) = (b.x, b.y, b.x + b.width, b.y + b.height);
    let first = Point { x: x + tl, y };
    let mut last = first;
    let mut spans = Vec::with_capacity(if uniform && tl == 0. { 4 } else { 12 });
    for (end, center, radius, angle, next) in [
        (
            Point { x: right - tr, y },
            Point {
                x: right - tr,
                y: y + tr,
            },
            tr,
            -std::f32::consts::FRAC_PI_2,
            Point {
                x: right,
                y: y + tr,
            },
        ),
        (
            Point {
                x: right,
                y: bottom - br,
            },
            Point {
                x: right - br,
                y: bottom - br,
            },
            br,
            0.,
            Point {
                x: right - br,
                y: bottom,
            },
        ),
        (
            Point {
                x: x + bl,
                y: bottom,
            },
            Point {
                x: x + bl,
                y: bottom - bl,
            },
            bl,
            std::f32::consts::FRAC_PI_2,
            Point { x, y: bottom - bl },
        ),
        (
            Point { x, y: y + tl },
            Point {
                x: x + tl,
                y: y + tl,
            },
            tl,
            std::f32::consts::PI,
            first,
        ),
    ] {
        spans.push(Span::Line { start: last, end });
        last = end;
        if radius > 0. {
            let first_arc = spans.len();
            append_arc(
                &mut spans,
                center,
                radius,
                radius,
                angle,
                std::f32::consts::FRAC_PI_2,
                2,
            );
            // Retain the original linked path, including its trigonometric
            // rounding. Independent corners use exact tangent joins.
            if uniform {
                last = spans.last().unwrap().end();
            } else {
                if let Span::Cubic { start, .. } = &mut spans[first_arc] {
                    *start = end;
                }
                if let Some(Span::Cubic { end, .. }) = spans.last_mut() {
                    *end = next;
                }
                last = next;
            }
        }
    }
    if let Some(Span::Line { end, .. } | Span::Cubic { end, .. }) = spans.last_mut() {
        *end = first;
    }
    spans
}

/// None 表示保留该角／模式，混合多选的空输入不会强行统一对象。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct RectangleCornerChange {
    pub(crate) linked: Option<bool>,
    pub(crate) values: [Option<f32>; 4],
}

impl RectangleCornerChange {
    pub(crate) fn apply(self, mut corners: [f32; 4], linked: bool) -> ([f32; 4], bool) {
        for (corner, value) in corners.iter_mut().zip(self.values) {
            if let Some(value) = value {
                *corner = value;
            }
        }
        let link = self
            .linked
            .unwrap_or_else(|| self.values.iter().all(Option::is_none) && linked);
        if link {
            corners = [corners[0]; 4];
        }
        (corners, link)
    }
}

const MIN_DIAGONAL_INSET: f32 = 18.;
const HANDLE_GAP: f32 = 2.;
const HANDLE_RADIUS: f32 = 5.;

pub(crate) fn positions(b: Bounds, radii: [f32; 4], tolerance: f32) -> Option<([Point; 4], f32)> {
    if !tolerance.is_finite() || tolerance <= 0. || radii.iter().any(|v| !v.is_finite()) {
        return None;
    }
    if [b.x, b.y, b.width, b.height].iter().any(|v| !v.is_finite())
        || b.width <= 0.
        || b.height <= 0.
    {
        return None;
    }
    // 与现有 6 DIP resize 命中容差同源，GPUI 的视口缩放/DPI 不另行猜测。
    let scale = tolerance / 6.;
    let minimum = MIN_DIAGONAL_INSET * scale;
    let separation = tolerance * 2. + HANDLE_GAP * scale;
    let shortest = b.width.min(b.height);
    // 四个柄在大圆角时也不能挤到中心：相邻柄命中范围之间留 2 DIP。
    let maximum = (shortest / 2. - separation / 2.) * std::f32::consts::SQRT_2;
    if maximum < minimum {
        return None;
    }
    let insets = radii.map(|r| {
        let radius = r.max(0.).min(shortest / 2.);
        let diagonal = (minimum + radius).min(maximum);
        diagonal * std::f32::consts::FRAC_1_SQRT_2
    });
    // 可见点整体留在对象内部，10 DIP 菱形不会穿过对面的边。
    if insets.iter().any(|&inset| inset < HANDLE_RADIUS * scale) {
        return None;
    }
    let positions = [
        Point {
            x: b.x + insets[0],
            y: b.y + insets[0],
        },
        Point {
            x: b.x + b.width - insets[1],
            y: b.y + insets[1],
        },
        Point {
            x: b.x + b.width - insets[2],
            y: b.y + b.height - insets[2],
        },
        Point {
            x: b.x + insets[3],
            y: b.y + b.height - insets[3],
        },
    ];
    Some((positions, separation - 0.001 * scale))
}

pub(crate) fn drag_delta(corner: usize, dx: f32, dy: f32) -> f32 {
    let delta = match corner {
        0 => dx + dy,
        1 => -dx + dy,
        2 => -dx - dy,
        3 => dx - dy,
        _ => return 0.,
    } * std::f32::consts::FRAC_1_SQRT_2;
    if delta.is_finite() {
        delta
    } else {
        0.
    }
}

pub(crate) fn drag_radius(b: Bounds, before: f32, delta: f32) -> f32 {
    if !b.width.is_finite() || !b.height.is_finite() {
        return before;
    }
    let before = before.max(0.);
    let limit = b.width.min(b.height).max(0.) / 2.;
    // 缩放可留下 >50 或超过实际半边的值；不在按下或反向首帧突然截断。
    // 普通值受 50 与短边限制，已有大值向外不增大、向内逐步回调。
    (before + delta).clamp(0., before.max(limit.min(50.)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn box_at(width: f32, height: f32) -> Bounds {
        Bounds {
            x: 13.,
            y: 19.,
            width,
            height,
        }
    }

    #[test]
    fn rectangle_corners_close_local_curves_and_clamp_each_side() {
        let bounds = box_at(120., 64.);
        let rectangle = path(bounds, [0.; 4]);
        assert_eq!(rectangle.len(), 4);
        assert_eq!(rectangle[0].start(), Point { x: 13., y: 19. });
        let spans = path(bounds, [100., 0., 8., 13.]);
        assert_eq!(spans, path(bounds, [32., 0., 8., 13.]));
        assert_eq!(spans.len(), 10);
        assert_eq!(spans[0].start(), Point { x: 45., y: 19. });
        assert_eq!(spans[0].end(), Point { x: 133., y: 19. });
        assert_eq!(spans[1].end(), Point { x: 133., y: 75. });
        for i in 0..spans.len() {
            assert_eq!(spans[i].end(), spans[(i + 1) % spans.len()].start());
        }
        let uniform = path(bounds, [8.; 4]);
        assert_eq!(uniform.len(), 12);
        assert_eq!(uniform.last().unwrap().end(), uniform[0].start());
    }

    #[test]
    fn rectangle_corner_mixed_edits_keep_untouched_values_and_handle_identity() {
        let change = RectangleCornerChange {
            linked: None,
            values: [None, None, Some(13.), None],
        };
        assert_eq!(change.apply([4.; 4], true), ([4., 4., 13., 4.], false));
        let (edited, linked) = change.apply([12., 7., 9., 0.], false);
        assert_eq!((edited, linked), ([12., 7., 13., 0.], false));
        let link = RectangleCornerChange {
            linked: Some(true),
            values: [None; 4],
        };
        assert_eq!(link.apply(edited, linked), ([12.; 4], true));
        assert!(positions(box_at(39., 200.), edited, 6.).is_none());
        let b = box_at(120., 100.);
        let (pts, _) = positions(b, edited, 6.).unwrap();
        assert!(pts[0].x < pts[1].x && pts[1].y < pts[2].y && pts[3].x < pts[2].x);
        for (index, x, y) in [(0, 1., 1.), (1, -1., 1.), (2, -1., -1.), (3, 1., -1.)] {
            assert!((drag_delta(index, x, y) - std::f32::consts::SQRT_2).abs() < 1e-5);
        }
        assert_eq!(drag_radius(b, 92., 1.), 92.);
        assert_eq!(drag_radius(b, 92., -2.), 90.);
        assert_eq!(drag_radius(b, 8., 400.), 50.);
        assert_eq!(PRESETS, [0., 8., 20.]);
        assert_eq!(CONTROLS.map(|item| item.0), [0, 1, 2, 3]);
    }
}
