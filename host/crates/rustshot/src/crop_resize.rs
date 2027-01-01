//! Physical-pixel selection geometry shared by the GPUI and AppKit editors.
//! Bits 1/2/4/8 indicate left/right/top/bottom, locked when the drag starts.
use crate::geometry::{aspect_point, Point, Rect};

pub(crate) fn crop_corner_aspect(r: Rect, edges: u8, p: Point, canvas: Rect) -> Point {
    let anchor = Point {
        x: if edges & 1 != 0 { r.x + r.width } else { r.x } as f32,
        y: if edges & 4 != 0 { r.y + r.height } else { r.y } as f32,
    };
    aspect_point(
        anchor,
        p,
        r.width as f32 / r.height.max(1) as f32,
        Some(canvas),
    )
}

pub(crate) fn crop_resize(r: Rect, edges: u8, p: (i32, i32), canvas: Rect) -> Rect {
    // 与原 Resize 分支相同；内部偏移与既有绝对点路线共用规范化和画布夹紧。
    Rect::drag(
        (
            if edges & 1 != 0 { p.0 } else { r.x as i32 },
            if edges & 4 != 0 { p.1 } else { r.y as i32 },
        ),
        (
            if edges & 2 != 0 {
                p.0
            } else {
                (r.x + r.width) as i32
            },
            if edges & 8 != 0 {
                p.1
            } else {
                (r.y + r.height) as i32
            },
        ),
        canvas.width,
        canvas.height,
    )
}
pub(crate) fn crop_resize_inside_point(
    r: Rect,
    edges: u8,
    start: (i32, i32),
    p: (i32, i32),
) -> (i32, i32) {
    let x = if edges & 1 != 0 { r.x } else { r.x + r.width };
    let y = if edges & 4 != 0 { r.y } else { r.y + r.height };
    let delta = |edge: u32, from: i32, to: i32| {
        (i64::from(edge) + i64::from(to) - i64::from(from))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    };
    (delta(x, start.0, p.0), delta(y, start.1, p.1))
}
pub(crate) fn crop_edges(r: Rect, p: (i32, i32), t: f32) -> u8 {
    let (x, y, right, bottom) = (
        r.x as i32,
        r.y as i32,
        (r.x + r.width) as i32,
        (r.y + r.height) as i32,
    );
    let t = t.ceil() as i32;
    if p.0 < x - t || p.0 > right + t || p.1 < y - t || p.1 > bottom + t {
        return 0;
    }
    // 控制点已外置：外侧单边格不应因小选区的容差重叠变成角点。
    // 精确边界点仍沿用下面的近边命中；外侧采用内容的右/下开区间。
    if p.0 < x || p.0 > right || p.1 < y || p.1 > bottom {
        let horizontal = if p.0 < x {
            1
        } else if p.0 >= right {
            2
        } else {
            0
        };
        let vertical = if p.1 < y {
            4
        } else if p.1 >= bottom {
            8
        } else {
            0
        };
        return horizontal | vertical;
    }
    let mut edges = 0;
    // 小选区两侧命中容差可能重叠，按最近的边选择，避免右/下控制点被左/上抢走。
    if (p.0 - x).abs() <= t && (p.0 - x).abs() <= (p.0 - right).abs() {
        edges |= 1;
    } else if (p.0 - right).abs() <= t {
        edges |= 2;
    }
    if (p.1 - y).abs() <= t && (p.1 - y).abs() <= (p.1 - bottom).abs() {
        edges |= 4;
    } else if (p.1 - bottom).abs() <= t {
        edges |= 8;
    }
    edges
}
/// 外部八格固定被拖动的边；随后仍可收缩或穿过原对边。
pub(crate) fn crop_outside_edges(r: Rect, p: (i32, i32)) -> u8 {
    let horizontal = if p.0 <= r.x as i32 {
        1
    } else if p.0 >= (r.x + r.width) as i32 {
        2
    } else {
        0
    };
    let vertical = if p.1 <= r.y as i32 {
        4
    } else if p.1 >= (r.y + r.height) as i32 {
        8
    } else {
        0
    };
    horizontal | vertical
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_crop_resize_locks_eight_zones_and_clamps_crossed_edges() {
        let canvas = Rect::full(400, 300);
        let crop = Rect::drag((80, 60), (240, 140), 400, 300);
        for (down, mask, first, last) in [
            ((20, 20), 5, (50, 40), (240, 140)),
            ((120, 20), 4, (80, 40), (240, 140)),
            ((300, 20), 6, (50, 40), (80, 140)),
            ((20, 110), 1, (50, 60), (240, 140)),
            ((300, 110), 2, (50, 60), (80, 140)),
            ((20, 210), 9, (50, 40), (240, 60)),
            ((120, 210), 8, (80, 40), (240, 60)),
            ((300, 210), 10, (50, 40), (80, 60)),
        ] {
            assert_eq!(crop_outside_edges(crop, down), mask);
            assert_eq!(
                crop_resize(crop, mask, (50, 40), canvas),
                Rect::drag(first, last, 400, 300)
            );
        }
        assert_eq!(
            crop_resize(crop, 6, (450, -90), canvas),
            Rect::drag((80, 0), (400, 140), 400, 300)
        );
        let tiny = Rect::drag((20, 10), (23, 12), 400, 300);
        assert_eq!(crop_edges(tiny, (22, 8), 6.), 4);
        assert_eq!(crop_edges(tiny, (22, 12), 6.), 10);
    }

    #[test]
    fn shared_crop_resize_keeps_inside_offset_and_shift_ratio_at_canvas_edge() {
        let canvas = Rect::full(400, 200);
        let crop = Rect::drag((80, 60), (240, 140), 400, 200);
        let start = (236, 135);
        let mask = crop_edges(crop, start, 6.);
        assert_eq!(mask, 10);
        let edge = crop_resize_inside_point(crop, mask, start, (386, 155));
        assert_eq!(edge, (390, 160));
        let point = crop_corner_aspect(crop, mask, Point::from_tuple(edge), canvas);
        assert_eq!(point.rounded(), (360, 200));
        let reverse = crop_corner_aspect(crop, 5, Point::from_tuple((290, 200)), canvas);
        assert_eq!(reverse.rounded(), (360, 200));
    }
}
