//! 截图选区的临时覆盖层，只绘制在冻结画面上，不进入标注和导出。
use crate::{annotation::Point, crop_mask::Polygon, geometry::Rect, selection_chrome::COLOR};
use gpui::{canvas, fill, point, prelude::*, px, rgb, rgba, size, AnyElement, Bounds, PathBuilder};
use std::collections::{BTreeMap, BTreeSet};

const SHADE: u32 = 0x00000077;
const CLOSE: u32 = 0x39e0b6;

pub(super) fn polygon(vertices: &[Point], pointer: Point, scale: f32) -> AnyElement {
    let snap = vertices.len() >= 3 && vertices[0].distance(pointer) <= 6. * scale;
    let tip = if snap { vertices[0] } else { pointer };
    let mut points = Vec::with_capacity(vertices.len() + 1);
    points.extend_from_slice(vertices);
    points.push(tip);
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let screen = |p: Point| bounds.origin + point(px(p.x / scale), px(p.y / scale));
            let vertices = &points[..points.len() - 1];

            // 与套索输出共用非零环绕填充，凹陷和自交区域按实际截图预览。
            let shade = Polygon::new(&points).and_then(|mask| {
                let mut dim = PathBuilder::fill().with_style(gpui::PathStyle::Fill(
                    gpui::FillOptions::default().with_fill_rule(gpui::FillRule::EvenOdd),
                ));
                dim.move_to(bounds.origin);
                dim.line_to(bounds.top_right());
                dim.line_to(bounds.bottom_right());
                dim.line_to(bounds.bottom_left());
                dim.close();
                for triangle in mask.triangles.iter() {
                    dim.move_to(screen(triangle[0]));
                    dim.line_to(screen(triangle[1]));
                    dim.line_to(screen(triangle[2]));
                    dim.close();
                }
                dim.build().ok()
            });
            if let Some(path) = shade {
                window.paint_path(path, rgba(SHADE));
            } else {
                window.paint_quad(fill(bounds, rgba(SHADE)));
            }

            let Some(&first) = vertices.first() else {
                return;
            };
            let mut path = PathBuilder::stroke(px(2.));
            path.move_to(screen(first));
            for &p in &points[1..] {
                path.line_to(screen(p));
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, rgb(COLOR));
            }
            // 指针到起点的虚线只表示预闭合，不是已落下的边。
            if vertices.len() >= 2 && tip != first {
                let mut guide = PathBuilder::stroke(px(1.5)).dash_array(&[px(5.), px(4.)]);
                guide.move_to(screen(first));
                guide.line_to(screen(tip));
                if let Ok(path) = guide.build() {
                    window.paint_path(path, rgb(0xffd34d));
                }
            }
            for (i, &vertex) in vertices.iter().enumerate().rev() {
                let radius = if i == 0 { 6. } else { 3.5 };
                let color = if i == 0 && snap { CLOSE } else { COLOR };
                for (r, c) in [(radius, color), (radius - 2., 0xffffff)] {
                    let rect = Bounds::new(
                        screen(vertex) - point(px(r), px(r)),
                        size(px(2. * r), px(2. * r)),
                    );
                    window.paint_quad(fill(rect, rgb(c)).corner_radii(px(r)));
                }
            }
        },
    )
    .absolute()
    .left_0()
    .top_0()
    .size_full()
    .into_any_element()
}

/// 分片互不重叠。每个角表示水平和垂直边界各翻转一次，共边的角成对抵消。
/// 先去掉与拖框重叠的部分，添加模式下再放回整个拖框。
fn corners(selected: impl Iterator<Item = Rect>, drag: Option<(Rect, bool)>) -> Vec<(u32, u32)> {
    let mut events = BTreeSet::new();
    let mut toggle = |r: Rect| {
        for y in [r.y, r.y + r.height] {
            for x in [r.x, r.x + r.width] {
                if !events.insert((y, x)) {
                    events.remove(&(y, x));
                }
            }
        }
    };
    for r in selected {
        toggle(r);
        if let Some(overlap) = drag.and_then(|(d, _)| r.intersection(d)) {
            toggle(overlap);
        }
    }
    if let Some((r, true)) = drag {
        toggle(r);
    }
    events.into_iter().collect()
}

#[derive(Default)]
struct RegionMask {
    shade: Vec<Rect>,
    // 每条边的宽或高为零，绘制时再按显示缩放补上描边宽度。
    edges: Vec<Rect>,
}

/// 只在边界变化的行分带，避免多屏桌面上逐像素处理或上传全屏蒙版。
fn region_mask(corners: &[(u32, u32)], width: u32, height: u32) -> RegionMask {
    let mut result = RegionMask::default();
    let mut active = BTreeMap::new();
    let mut top = 0;
    for row in corners.chunk_by(|a, b| a.0 == b.0) {
        let y = row[0].0;
        if top < y {
            let mut limits = active.keys().copied().chain([width]);
            let mut left = 0;
            while let Some(right) = limits.next() {
                if right > left {
                    result.shade.push(Rect {
                        x: left,
                        y: top,
                        width: right - left,
                        height: y - top,
                    });
                }
                let Some(next) = limits.next() else { break };
                left = next;
            }
        }
        for pair in row.chunks_exact(2) {
            let x = pair[0].1;
            result.edges.push(Rect {
                x,
                y,
                width: pair[1].1 - x,
                height: 0,
            });
        }
        for &(_, x) in row {
            if let Some(start) = active.remove(&x) {
                result.edges.push(Rect {
                    x,
                    y: start,
                    width: 0,
                    height: y - start,
                });
            } else {
                active.insert(x, y);
            }
        }
        top = y;
    }
    if top < height {
        result.shade.push(Rect {
            x: 0,
            y: top,
            width,
            height: height - top,
        });
    }
    result
}

pub(super) fn regions(
    selected: impl Iterator<Item = Rect>,
    drag: Option<(Rect, bool)>,
    scale: f32,
) -> AnyElement {
    let corners = corners(selected, drag);
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let mask = region_mask(
                &corners,
                (f32::from(bounds.size.width) * scale).round() as u32,
                (f32::from(bounds.size.height) * scale).round() as u32,
            );
            let screen = |r: Rect, pad: f32| {
                Bounds::new(
                    bounds.origin
                        + point(px(r.x as f32 / scale - pad), px(r.y as f32 / scale - pad)),
                    size(
                        px(r.width as f32 / scale + pad * 2.),
                        px(r.height as f32 / scale + pad * 2.),
                    ),
                )
            };
            for r in mask.shade {
                window.paint_quad(fill(screen(r, 0.), rgba(SHADE)));
            }
            for edge in mask.edges {
                window.paint_quad(fill(screen(edge, 1.), rgb(COLOR)));
            }
            if let Some((r, add)) = drag.filter(|(r, _)| r.width > 0 && r.height > 0) {
                let c = if add { CLOSE } else { 0xff5959 };
                window.paint_quad(fill(screen(r, 0.), rgba((c << 8) | 0x20)));
                window.paint_quad(gpui::outline(
                    screen(r, 0.),
                    rgb(c),
                    gpui::BorderStyle::Solid,
                ));
            }
        },
    )
    .absolute()
    .left_0()
    .top_0()
    .size_full()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joined_pieces_have_no_internal_frame_and_drag_is_applied_once() {
        let pieces = [
            Rect::full(4, 6),
            Rect {
                x: 4,
                y: 0,
                width: 4,
                height: 3,
            },
            Rect {
                x: 4,
                y: 3,
                width: 4,
                height: 3,
            },
        ];
        let events = corners(pieces.into_iter(), None);
        assert_eq!(events, [(0, 0), (0, 8), (6, 0), (6, 8)]);
        assert_eq!(region_mask(&events, 10, 8).edges.len(), 4);
        for r in [
            Rect {
                x: 2,
                y: 1,
                width: 4,
                height: 4,
            },
            Rect {
                x: 3,
                y: 2,
                width: 7,
                height: 6,
            },
            Rect::full(10, 8),
        ] {
            for add in [true, false] {
                let events = corners(pieces.into_iter(), Some((r, add)));
                let mask = region_mask(&events, 10, 8);
                for x in 0..10 {
                    for y in 0..8 {
                        let p = (x, y);
                        let selected = if r.contains(p) { add } else { x < 8 && y < 6 };
                        let shade = mask.shade.iter().filter(|rect| rect.contains(p)).count();
                        assert_eq!(shade, usize::from(!selected), "{p:?} {r:?} {add}");
                    }
                }
            }
        }
    }
}
