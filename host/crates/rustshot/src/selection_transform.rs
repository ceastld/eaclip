//! 多对象手势只变换对象几何，文档在结束时统一提交一次。
use crate::{
    annotation::{Annotation, Bounds, Point},
    document::ObjectId,
    geometry::Rect,
};
#[derive(Clone, Copy)]
pub enum Manipulation {
    Move,
    Scale { bounds: Bounds, handle: usize },
    Rotate { pivot: Point, angle: f32 },
}
impl Manipulation {
    pub fn scale_factor(self, p: Point) -> f32 {
        let Self::Scale { bounds, handle } = self else {
            return 1.;
        };
        let h = bounds.handles();
        let anchor = h[7 - handle];
        let (dx, dy) = (h[handle].x - anchor.x, h[handle].y - anchor.y);
        // 对象可以大于画布；64 只限制一次手势的放大倍数，避免角点拖出无界网格。
        (((p.x - anchor.x) * dx + (p.y - anchor.y) * dy) / (dx * dx + dy * dy).max(1.))
            .clamp(0.02, 64.)
    }
}
pub fn bounds(items: &[(ObjectId, Annotation)]) -> Bounds {
    crate::transform::bounds(
        items
            .iter()
            .flat_map(|(_, a)| crate::transform::corners(a.bounds())),
    )
}
/// 单对象沿自身坐标系旋转；多对象保留共同的水平外接框。
fn frame(items: &[(ObjectId, Annotation)]) -> (Bounds, crate::transform::Rotation) {
    if let [(_, a)] = items {
        (a.local_bounds(), a.rotation_transform())
    } else {
        let b = bounds(items);
        (
            b,
            crate::transform::Rotation::new(crate::transform::center(b), 0.),
        )
    }
}
pub fn pivot(items: &[(ObjectId, Annotation)]) -> Point {
    frame(items).1.center
}
pub use crate::selection_rotation::RotationControl;
pub fn rotation_control(
    items: &[(ObjectId, Annotation)],
    canvas: Rect,
    gap: f32,
) -> RotationControl {
    let (b, rotation) = frame(items);
    // GPUI pointer coordinates are relative to the capture canvas.
    crate::selection_rotation::control(
        b,
        rotation,
        Bounds {
            x: 0.,
            y: 0.,
            width: canvas.width as f32,
            height: canvas.height as f32,
        },
        gap,
    )
}
pub fn preview(
    before: &[(ObjectId, Annotation)],
    current: &mut [(ObjectId, Annotation)],
    start: Point,
    p: Point,
    mode: Manipulation,
) {
    // 每帧只从手势基准推导，不能再次缩放上一帧已缩放的样式。
    for (a, original) in current.iter_mut().zip(before) {
        *a = original.clone();
    }
    if p.distance(start) < 4. {
        return;
    }
    match mode {
        Manipulation::Move => {
            let dx = p.x - start.x;
            let dy = p.y - start.y;
            for (_, a) in current.iter_mut() {
                a.translate(dx, dy);
            }
        }
        Manipulation::Rotate { pivot, angle } => {
            let Some(delta) = crate::selection_rotation::delta(pivot, angle, p) else {
                return;
            };
            for (_, a) in current.iter_mut() {
                a.rotate_about(pivot, delta);
            }
        }
        Manipulation::Scale { bounds, handle } => {
            let h = bounds.handles();
            let anchor = h[7 - handle];
            let scale = mode.scale_factor(p);
            for (_, a) in current.iter_mut() {
                a.scale_about(anchor, scale);
            }
        }
    }
}
