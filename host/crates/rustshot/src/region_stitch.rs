//! 多孔截图。只搬动互不连通的块，块内像素、孔洞和相对位置保持不变。
use crate::{
    capture::Image,
    geometry::Rect,
    image_tools::{allocate_pixels, validate_input, validate_output, ToolLimits},
    Result,
};

pub(crate) const MAX_REGIONS: usize = 32;
const AREA_WEIGHT: u64 = 32;

#[derive(Default, Debug, Clone)]
pub(crate) struct Plan {
    pub(crate) width: u32,
    pub(crate) height: u32,
    // 每个源矩形仅出现一次，预览遮罩与成品使用完全相同的集合。
    pieces: Vec<(Rect, u32, u32)>,
}

impl Plan {
    pub(crate) fn selected(&self) -> impl Iterator<Item = Rect> + '_ {
        self.pieces.iter().map(|&(rect, _, _)| rect)
    }

    pub(crate) fn render(&self, mut read: impl FnMut(Rect) -> Result<Image>) -> Result<Image> {
        let limits = ToolLimits::default();
        let bytes = validate_output(self.width, self.height, limits)?;
        let mut read_piece = |rect: Rect| -> Result<Image> {
            let image = read(rect)?;
            validate_input(&image, limits)?;
            if (image.width, image.height) != (rect.width, rect.height) {
                return Err(tr!(
                    "截图尺寸与选区不一致",
                    "Capture size differs from the selection"
                )
                .into());
            }
            Ok(image)
        };
        if let &[(rect, 0, 0)] = self.pieces.as_slice() {
            return read_piece(rect);
        }
        // 只读选中像素，透明处保持全零，拼接时最多临时持有一个源矩形。
        let mut bgra = allocate_pixels(bytes)?;
        let mut readback_ms = 0.;
        for &(src, x, y) in &self.pieces {
            let image = read_piece(src)?;
            readback_ms += image.readback_ms;
            let mut offset = (y * self.width + x) as usize * 4;
            for row in image.bgra.chunks_exact(src.width as usize * 4) {
                bgra[offset..offset + row.len()].copy_from_slice(row);
                offset += self.width as usize * 4;
            }
        }
        Ok(Image {
            width: self.width,
            height: self.height,
            bgra,
            readback_ms,
        })
    }
}

struct Block {
    bounds: Rect,
    strips: Vec<Rect>,
}

/// true 表示增加，false 表示扣除。空集合可用于预览，不能导出。
pub(crate) fn plan(ops: &[(Rect, bool)]) -> Result<Plan> {
    if ops.len() > MAX_REGIONS || ops.iter().any(|(rect, _)| !rect.valid(u32::MAX, u32::MAX)) {
        return Err(tr!(
            "选区尺寸无效或操作次数过多",
            "Invalid selection or too many regions"
        )
        .into());
    }
    let mut blocks = connected_blocks(ops);
    if blocks.is_empty() {
        return Ok(Plan::default());
    }
    // 按阅读顺序分行，同一行允许顶边稍有偏差，但必须有公共的水平扫描线。
    blocks.sort_by_key(|b| b.bounds.y);
    let mut rest = &mut blocks[..];
    while let Some(first) = rest.first() {
        let mut bottom = first.bounds.y + first.bounds.height;
        let mut count = 1;
        while count < rest.len() && rest[count].bounds.y < bottom {
            let r = rest[count].bounds;
            bottom = bottom.min(r.y + r.height);
            count += 1;
        }
        rest[..count].sort_by_key(|b| b.bounds.x);
        rest = &mut rest[count..];
    }
    let limits = ToolLimits::default();
    if blocks
        .iter()
        .any(|b| b.bounds.width > limits.max_side || b.bounds.height > limits.max_side)
    {
        return Err(tr!("单块选区过大，请缩小范围", "A selected area is too large").into());
    }
    let mut layout = compact_axes(&blocks);
    let selected: u64 = blocks
        .iter()
        .flat_map(|b| &b.strips)
        .map(|r| u64::from(r.width) * u64::from(r.height))
        .sum();
    // 原布局已经没有空白且比例合适时，任何重排都不可能更优。
    if blocks.len() > 1 && score(layout.width, layout.height, limits) > AREA_WEIGHT * selected {
        let natural = (layout.width, layout.height);
        optimize_lines(&blocks, false, &mut layout, natural, limits);
        optimize_lines(&blocks, true, &mut layout, natural, limits);
    }
    validate_output(layout.width, layout.height, limits)?;
    let mut plan = Plan {
        width: layout.width,
        height: layout.height,
        pieces: Vec::new(),
    };
    for (block, (x, y)) in blocks.into_iter().zip(layout.origins) {
        for src in block.strips {
            plan.pieces.push((
                src,
                x + (src.x - block.bounds.x),
                y + (src.y - block.bounds.y),
            ));
        }
    }
    Ok(plan)
}

/// 每条边只引入一个坐标。最多 63 × 63 个单元，与屏幕分辨率和屏幕间距无关。
fn connected_blocks(ops: &[(Rect, bool)]) -> Vec<Block> {
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    for &(r, _) in ops {
        xs.extend([r.x, r.x + r.width]);
        ys.extend([r.y, r.y + r.height]);
    }
    for axis in [&mut xs, &mut ys] {
        axis.sort_unstable();
        axis.dedup();
    }
    let mut grid = vec![vec![false; xs.len()]; ys.len()];
    for &(r, add) in ops {
        let left = xs.binary_search(&r.x).unwrap();
        let right = xs.binary_search(&(r.x + r.width)).unwrap();
        let top = ys.binary_search(&r.y).unwrap();
        let bottom = ys.binary_search(&(r.y + r.height)).unwrap();
        for row in &mut grid[top..bottom] {
            row[left..right].fill(add);
        }
    }
    let mut blocks = Vec::new();
    for y in 0..ys.len() {
        for x in 0..xs.len() {
            if !grid[y][x] {
                continue;
            }
            // 按水平连续段做四邻域填充。末行末列恒为空，边界单元也有右/下端点。
            let mut pending = vec![(x, y)];
            let mut strips = Vec::new();
            let (mut left, mut right, mut bottom) = (x, x, y);
            while let Some((i, j)) = pending.pop() {
                if !grid[j][i] {
                    continue;
                }
                let mut start = i;
                while start > 0 && grid[j][start - 1] {
                    start -= 1;
                }
                let mut end = start;
                while grid[j][end] {
                    grid[j][end] = false;
                    if j > 0 && grid[j - 1][end] {
                        pending.push((end, j - 1));
                    }
                    if grid[j + 1][end] {
                        pending.push((end, j + 1));
                    }
                    end += 1;
                }
                left = left.min(start);
                right = right.max(end);
                bottom = bottom.max(j + 1);
                strips.push(Rect {
                    x: xs[start],
                    y: ys[j],
                    width: xs[end] - xs[start],
                    height: ys[j + 1] - ys[j],
                });
            }
            // 合并连续且左右对齐的条带，避免因无关选区的边界增加纹理回读次数。
            strips.sort_unstable_by_key(|r| (r.x, r.width, r.y));
            strips.dedup_by(|next, prev| {
                let merge =
                    next.x == prev.x && next.width == prev.width && next.y == prev.y + prev.height;
                if merge {
                    prev.height += next.height;
                }
                merge
            });
            let bounds = Rect {
                x: xs[left],
                y: ys[y],
                width: xs[right] - xs[left],
                height: ys[bottom] - ys[y],
            };
            blocks.push(Block { bounds, strips });
        }
    }
    blocks
}

struct Layout {
    width: u32,
    height: u32,
    origins: Vec<(u32, u32)>,
}

/// 第一候选保持相对位置，仅移除完全空白的行列。尤其适用于表格及相互嵌套的选区。
fn compact_axes(blocks: &[Block]) -> Layout {
    let mut origins = vec![(0, 0); blocks.len()];
    let mut axis = |vertical| {
        let mut order: Vec<_> = blocks
            .iter()
            .enumerate()
            .map(|(i, block)| {
                let r = block.bounds;
                if vertical {
                    (r.y, r.height, i)
                } else {
                    (r.x, r.width, i)
                }
            })
            .collect();
        order.sort_unstable();
        let (mut removed, mut end) = (0, 0);
        for (start, length, i) in order {
            removed += start.saturating_sub(end);
            if vertical {
                origins[i].1 = start - removed;
            } else {
                origins[i].0 = start - removed;
            }
            end = end.max(start + length);
        }
        end - removed
    };
    Layout {
        width: axis(false),
        height: axis(true),
        origins,
    }
}

// 面积衡量空白；超过 4:1 后额外计入超长部分平方的 1/32，避免为省几个空白
// 像素把多行文字拼成极长的一行。评分随宽高单调增加，仍可只求各行宽下的最小总高。
fn score(width: u32, height: u32, limits: ToolLimits) -> u64 {
    let area = u64::from(width) * u64::from(height);
    if area > limits.max_output_pixels || width.max(height) > limits.max_side {
        return u64::MAX;
    }
    let excess = width.max(height).saturating_sub(4 * width.min(height));
    AREA_WEIGHT * area + u64::from(excess).pow(2)
}

/// 固定阅读顺序，枚举连续块的行宽，用动态规划求每个宽度下的最小总高；
/// 交换两轴即为列布局。大量交叉减选可分裂出数百块，此时只试倍增的宽度。
fn optimize_lines(
    blocks: &[Block],
    vertical: bool,
    best: &mut Layout,
    natural: (u32, u32),
    limits: ToolLimits,
) {
    let axes = |x, y| if vertical { (y, x) } else { (x, y) };
    // 同分时优先接近去掉空行列后的原布局比例，允许同一行或列轻微错位。
    let rank = |(w, h): (u32, u32)| {
        let a = u64::from(w) * u64::from(natural.1);
        let b = u64::from(h) * u64::from(natural.0);
        (score(w, h, limits), a.abs_diff(b))
    };
    let sizes: Vec<_> = blocks
        .iter()
        .map(|b| axes(b.bounds.width, b.bounds.height))
        .collect();
    let n = sizes.len();
    let widest = sizes.iter().map(|s| s.0).max().unwrap();
    let mut widths = Vec::new();
    if n <= MAX_REGIONS {
        for start in 0..n {
            let mut length = 0;
            for &(w, _) in &sizes[start..] {
                length += w;
                if length > limits.max_side {
                    break;
                }
                if length >= widest {
                    widths.push(length);
                }
            }
        }
        widths.sort_unstable();
        widths.dedup();
    } else {
        let mut width = widest;
        while width < limits.max_side {
            widths.push(width);
            width *= 2;
        }
        widths.push(limits.max_side);
    }
    let mut height = vec![0u32; n + 1];
    let mut used = vec![0u32; n + 1];
    let mut previous = vec![0; n + 1];
    for width in widths {
        for end in 1..=n {
            height[end] = u32::MAX;
            let (mut length, mut line_height) = (0, 0);
            for start in (0..end).rev() {
                length += sizes[start].0;
                if length > width {
                    break;
                }
                line_height = line_height.max(sizes[start].1);
                let candidate = (height[start] + line_height, used[start].max(length));
                if candidate < (height[end], used[end]) {
                    (height[end], used[end]) = candidate;
                    previous[end] = start;
                }
            }
        }
        let size = axes(used[n], height[n]);
        if rank(size) >= rank((best.width, best.height)) {
            continue;
        }
        (best.width, best.height) = size;
        let mut end = n;
        while end > 0 {
            let start = previous[end];
            let mut x = 0;
            for i in start..end {
                best.origins[i] = axes(x, height[start]);
                x += sizes[i].0;
            }
            end = start;
        }
    }
}

#[cfg(test)]
#[path = "region_stitch_tests.rs"]
mod tests;
