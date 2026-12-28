//! Transactional polygon and multi-region drafts shared by both native canvases.
use crate::{
    crop_mask::Polygon,
    geometry::{Point, Rect},
    region_stitch::{self, Plan},
    Result,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Polygon,
    Regions,
}

#[derive(Clone)]
pub(crate) struct Draft {
    pub(crate) mode: Mode,
    pub(crate) vertices: Vec<Point>,
    pub(crate) ops: Vec<(Rect, bool)>,
    pub(crate) plan: Plan,
    pub(crate) subtract: bool,
    pub(crate) drag_add: bool,
    pub(crate) bar_top: bool,
}

impl Draft {
    pub(crate) fn new(mode: Mode, initial: Option<Rect>) -> Result<Self> {
        let mut draft = Self {
            mode,
            vertices: Vec::new(),
            ops: Vec::new(),
            plan: Plan::default(),
            subtract: false,
            drag_add: true,
            bar_top: false,
        };
        if mode == Mode::Regions {
            if let Some(rect) = initial {
                draft.region(rect, true)?;
            }
        }
        Ok(draft)
    }

    // 双击的第一击已落点，第二击和吸附起点都不再增加顶点。
    pub(crate) fn vertex(&mut self, point: Point, double: bool, scale: f32) -> bool {
        if self.vertices.len() >= 3 && (double || self.vertices[0].distance(point) <= 6. * scale) {
            return true;
        }
        if self
            .vertices
            .last()
            .is_none_or(|p| p.distance(point) > 0.25)
        {
            self.vertices.push(point);
        }
        false
    }

    pub(crate) fn region(&mut self, rect: Rect, add: bool) -> Result<()> {
        if rect.width == 0 || rect.height == 0 {
            return Ok(());
        }
        if self.ops.len() >= region_stitch::MAX_REGIONS {
            return Err(tr!(
                "已达到选区操作上限，请撤销或完成拼接",
                "Selection limit reached. Undo or finish stitching."
            )
            .into());
        }
        // 先试算。超预算、重复框选、在空白处减选都保留原草稿和撤销历史。
        let mut ops = self.ops.clone();
        ops.push((rect, add));
        let plan = region_stitch::plan(&ops)?;
        let area = |plan: &Plan| {
            plan.selected()
                .map(|r| u64::from(r.width) * u64::from(r.height))
                .sum::<u64>()
        };
        if area(&self.plan) != area(&plan) {
            self.ops = ops;
            self.plan = plan;
        }
        Ok(())
    }

    pub(crate) fn undo(&mut self) {
        match self.mode {
            Mode::Polygon => {
                self.vertices.pop();
            }
            Mode::Regions => {
                self.ops.pop();
                self.plan =
                    region_stitch::plan(&self.ops).expect("only validated operations are recorded");
            }
        }
    }

    pub(crate) fn ready(&self) -> bool {
        match self.mode {
            Mode::Polygon => self.vertices.len() >= 3,
            Mode::Regions => self.plan.width > 0,
        }
    }

    pub(crate) fn polygon(&self, canvas: Rect) -> Result<(Rect, Polygon)> {
        let mask = Polygon::new(&self.vertices).ok_or(tr!(
            "请点出至少三个不共线的顶点，选区宽高至少 5 像素",
            "Select at least three non-collinear points spanning 5 px in each direction"
        ))?;
        let crop = mask
            .output_rect(canvas)
            .ok_or(tr!("选区超出截图范围", "Selection outside the screen"))?;
        Ok((crop, mask))
    }
}

#[cfg(all(test, target_os = "macos"))]
#[path = "capture_shapes_tests.rs"]
mod tests;
