#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn full(width: u32, height: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    pub fn drag(a: (i32, i32), b: (i32, i32), w: u32, h: u32) -> Self {
        let x1 = a.0.min(b.0).clamp(0, w as i32) as u32;
        let y1 = a.1.min(b.1).clamp(0, h as i32) as u32;
        let x2 = a.0.max(b.0).clamp(0, w as i32) as u32;
        let y2 = a.1.max(b.1).clamp(0, h as i32) as u32;
        Self {
            x: x1,
            y: y1,
            width: x2 - x1,
            height: y2 - y1,
        }
    }

    pub fn valid(self, w: u32, h: u32) -> bool {
        self.width > 0
            && self.height > 0
            && self.x.checked_add(self.width).is_some_and(|v| v <= w)
            && self.y.checked_add(self.height).is_some_and(|v| v <= h)
    }

    pub fn intersection(self, other: Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = (self.x + self.width).min(other.x + other.width);
        let bottom = (self.y + self.height).min(other.y + other.height);
        (right > x && bottom > y).then(|| Self {
            x,
            y,
            width: right - x,
            height: bottom - y,
        })
    }

    pub fn contains(self, p: (i32, i32)) -> bool {
        p.0 >= self.x as i32
            && p.1 >= self.y as i32
            && p.0 < (self.x + self.width) as i32
            && p.1 < (self.y + self.height) as i32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenRect {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
}

impl ScreenRect {
    pub fn union(screens: &[Self]) -> Option<Self> {
        let left = screens.iter().map(|r| r.left).min()?;
        let top = screens.iter().map(|r| r.top).min()?;
        let right = screens
            .iter()
            .map(|r| r.left as i64 + r.width as i64)
            .max()?;
        let bottom = screens
            .iter()
            .map(|r| r.top as i64 + r.height as i64)
            .max()?;
        let width = u32::try_from(right - left as i64).ok()?;
        let height = u32::try_from(bottom - top as i64).ok()?;
        (width > 0 && height > 0 && width <= i32::MAX as u32 && height <= i32::MAX as u32)
            .then_some(Self {
                left,
                top,
                width,
                height,
            })
    }

    pub fn local(self, desktop: Self) -> Rect {
        Rect {
            x: (self.left as i64 - desktop.left as i64) as u32,
            y: (self.top as i64 - desktop.top as i64) as u32,
            width: self.width,
            height: self.height,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Rotation {
    Identity,
    R90,
    R180,
    R270,
}

impl Rotation {
    pub fn size(self, w: u32, h: u32) -> (u32, u32) {
        match self {
            Self::R90 | Self::R270 => (h, w),
            _ => (w, h),
        }
    }

    pub fn raw_pixel(self, x: u32, y: u32, w: u32, h: u32) -> (u32, u32) {
        match self {
            Self::Identity => (x, y),
            Self::R90 => (y, h - 1 - x),
            Self::R180 => (w - 1 - x, h - 1 - y),
            Self::R270 => (w - 1 - y, x),
        }
    }

    pub fn raw_rect(self, r: Rect, w: u32, h: u32) -> Rect {
        let (a, b) = self.raw_pixel(r.x, r.y, w, h);
        let (c, d) = self.raw_pixel(r.x + r.width - 1, r.y + r.height - 1, w, h);
        Rect {
            x: a.min(c),
            y: b.min(d),
            width: a.abs_diff(c) + 1,
            height: b.abs_diff(d) + 1,
        }
    }
}

pub fn distance_to_segment(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length = dx * dx + dy * dy;
    let t = if length > 0. {
        ((p.x - a.x) * dx + (p.y - a.y) * dy) / length
    } else {
        0.
    }
    .clamp(0., 1.);
    (p.x - a.x - t * dx).hypot(p.y - a.y - t * dy)
}

// Physical, top-left coordinates shared by annotations and selection masks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}
impl Point {
    pub fn from_tuple(p: (i32, i32)) -> Self {
        Self {
            x: p.0 as f32,
            y: p.1 as f32,
        }
    }
    pub fn rounded(self) -> (i32, i32) {
        (self.x.round() as i32, self.y.round() as i32)
    }
    pub fn within(self, canvas: Rect) -> Self {
        Self {
            x: self
                .x
                .clamp(canvas.x as f32, (canvas.x + canvas.width) as f32),
            y: self
                .y
                .clamp(canvas.y as f32, (canvas.y + canvas.height) as f32),
        }
    }
    pub fn distance(self, other: Self) -> f32 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}
impl Bounds {
    pub fn contains(self, p: Point, margin: f32) -> bool {
        p.x >= self.x - margin
            && p.x <= self.x + self.width + margin
            && p.y >= self.y - margin
            && p.y <= self.y + self.height + margin
    }
    pub fn pixels(self, canvas: Rect) -> Option<Rect> {
        let rect = Rect::drag(
            (self.x.floor() as i32, self.y.floor() as i32),
            (
                (self.x + self.width).ceil() as i32,
                (self.y + self.height).ceil() as i32,
            ),
            canvas.width,
            canvas.height,
        );
        rect.intersection(canvas)
    }
    pub fn handles(self) -> [Point; 8] {
        let (x, y, r, b) = (self.x, self.y, self.x + self.width, self.y + self.height);
        [
            Point { x, y },
            Point { x: (x + r) / 2., y },
            Point { x: r, y },
            Point { x, y: (y + b) / 2. },
            Point {
                x: r,
                y: (y + b) / 2.,
            },
            Point { x, y: b },
            Point {
                x: (x + r) / 2.,
                y: b,
            },
            Point { x: r, y: b },
        ]
    }
}

// Endpoint constraints are expressed in image pixels, independent of the
// host's view scale or pointer events.
pub(crate) fn pen_line_point(anchor: Point, p: Point) -> Point {
    constrained_line_point(anchor, p, std::f32::consts::PI / 8.)
}
pub(crate) fn constrained_line_point(anchor: Point, p: Point, step: f32) -> Point {
    let (dx, dy) = (p.x - anchor.x, p.y - anchor.y);
    let angle = (dy.atan2(dx) / step).round() * step;
    let length = dx.hypot(dy);
    Point {
        x: anchor.x + angle.cos() * length,
        y: anchor.y + angle.sin() * length,
    }
}
pub(crate) fn snap_angle(anchor: Point, p: Point) -> Point {
    let (dx, dy) = (p.x - anchor.x, p.y - anchor.y);
    let angle = (dy.atan2(dx) / std::f32::consts::FRAC_PI_4).round() * std::f32::consts::FRAC_PI_4;
    let length = dx.hypot(dy);
    Point {
        x: anchor.x + length * angle.cos(),
        y: anchor.y + length * angle.sin(),
    }
}
pub(crate) fn aspect_point(anchor: Point, p: Point, ratio: f32, canvas: Option<Rect>) -> Point {
    let (dx, dy) = (p.x - anchor.x, p.y - anchor.y);
    let sx = if dx < 0. { -1. } else { 1. };
    let sy = if dy < 0. { -1. } else { 1. };
    let mut width = dx.abs().max(dy.abs() * ratio);
    // 选区仍停在画布边上；标注传入 None，比例吸附可以伸出画布。
    if let Some(canvas) = canvas {
        let max_x = if sx < 0. {
            anchor.x
        } else {
            canvas.width as f32 - anchor.x
        };
        let max_y = if sy < 0. {
            anchor.y
        } else {
            canvas.height as f32 - anchor.y
        };
        width = width.min(max_x).min(max_y * ratio);
    }
    Point {
        x: anchor.x + sx * width,
        y: anchor.y + sy * width / ratio,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_clamps_negative_and_reverse_coordinates() {
        assert_eq!(
            Rect::drag((110, 70), (-8, -9), 100, 60),
            Rect::full(100, 60)
        );
        assert_eq!(
            Rect::drag((40, 50), (10, 20), 100, 60),
            Rect {
                x: 10,
                y: 20,
                width: 30,
                height: 30
            }
        );
        assert!(!Rect {
            x: u32::MAX,
            y: 0,
            width: 2,
            height: 1
        }
        .valid(100, 60));
    }

    #[test]
    fn all_rotations_crop_only_selected_pixels() {
        for rotation in [
            Rotation::Identity,
            Rotation::R90,
            Rotation::R180,
            Rotation::R270,
        ] {
            let (w, h) = rotation.size(7, 5);
            for y in 0..h {
                for x in 0..w {
                    let r = Rect {
                        x,
                        y,
                        width: w - x,
                        height: h - y,
                    };
                    let raw = rotation.raw_rect(r, 7, 5);
                    assert!(raw.valid(7, 5));
                    assert_eq!(raw.width * raw.height, r.width * r.height);
                    for sy in y..h {
                        for sx in x..w {
                            let (rx, ry) = rotation.raw_pixel(sx, sy, 7, 5);
                            assert!((raw.x..raw.x + raw.width).contains(&rx));
                            assert!((raw.y..raw.y + raw.height).contains(&ry));
                        }
                    }
                }
            }
        }
        assert_eq!(Rotation::R90.raw_pixel(0, 0, 7, 5), (0, 4));
        assert_eq!(Rotation::R270.raw_pixel(0, 0, 7, 5), (6, 0));
    }
}
