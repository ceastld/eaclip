//! 表格预览按内容排版，原图坐标只用于识别与悬停联动。
use crate::table_grid::TableGrid;
use unicode_segmentation::UnicodeSegmentation;

// 12.5 DIP 正文，左右各 6、上下各 5，另留边线和字宽估算余量。
const INSET: f32 = 18.;
const MIN_COLUMN: f32 = 56.;
const MAX_COLUMN: f32 = 260.;
const MIN_ROW: f32 = 32.;
const LINE_HEIGHT: f32 = 18.;

pub(super) struct Layout {
    pub(super) columns: Vec<f32>,
    pub(super) rows: Vec<f32>,
}

fn advance(grapheme: &str) -> f32 {
    match grapheme {
        "\t" => 28.,
        " " | "." | "," | ":" | ";" | "i" | "l" | "I" | "!" | "'" => 4.,
        "W" | "M" | "w" | "m" | "@" | "%" => 12.,
        _ if grapheme.as_bytes()[0].is_ascii_uppercase() => 9.,
        _ if grapheme.is_ascii() => 7.5,
        _ => 13.,
    }
}

// 按字素计宽。英文优先在词间断行，连续长编号仍可在格内折行。
fn wrapped_lines(text: &str, width: f32) -> usize {
    let mut lines = 1;
    let mut used = 0.;
    let mut word = 0.;
    for g in text.graphemes(true) {
        if matches!(g, "\n" | "\r\n") {
            lines += 1;
            used = 0.;
            word = 0.;
            continue;
        }
        let size = advance(g);
        word = if g.as_bytes()[0].is_ascii_alphanumeric() {
            word + size
        } else {
            0.
        };
        used += size;
        if used > width {
            lines += 1;
            if word > width {
                word = size;
            }
            used = word.max(size);
        }
    }
    lines
}

// 先排普通单元格。合并格只将尚缺的宽度或高度分摊到覆盖范围内。
fn grow(sizes: &mut [f32], target: f32) {
    let extra = target - sizes.iter().sum::<f32>();
    if extra > 0. {
        let share = extra / sizes.len() as f32;
        for size in sizes {
            *size += share;
        }
    }
}

fn column_widths(grid: &TableGrid) -> Vec<f32> {
    let mut widths = vec![MIN_COLUMN; grid.columns()];
    for merged in [false, true] {
        for cell in grid.cells.iter().filter(|c| (c.colspan > 1) == merged) {
            let longest = cell
                .text
                .lines()
                .map(|line| line.graphemes(true).map(advance).sum::<f32>())
                .fold(0., f32::max);
            grow(
                &mut widths[cell.column..cell.column + cell.colspan],
                (longest + INSET).min(MAX_COLUMN * cell.colspan as f32),
            );
        }
    }
    widths
}

pub(super) fn preferred_width(grid: &TableGrid) -> f32 {
    column_widths(grid).iter().sum()
}

fn edges(sizes: Vec<f32>) -> Vec<f32> {
    let mut result = Vec::with_capacity(sizes.len() + 1);
    result.push(0.);
    let mut offset = 0.;
    for size in sizes {
        offset += size;
        result.push(offset);
    }
    result
}

pub(super) fn layout(grid: &TableGrid, available: f32) -> Layout {
    let mut widths = column_widths(grid);
    let natural = widths.iter().sum::<f32>();
    let minimum = MIN_COLUMN * widths.len() as f32;
    if available < natural && natural > minimum {
        // 只压缩超过可读下限的部分。比下限还窄时由面板水平滚动。
        let scale = (available - minimum).max(0.) / (natural - minimum);
        for width in &mut widths {
            *width = MIN_COLUMN + (*width - MIN_COLUMN) * scale;
        }
    } else if available.is_finite() {
        grow(&mut widths, available);
    }
    let columns = edges(widths);
    let mut heights = vec![MIN_ROW; grid.rows()];
    for merged in [false, true] {
        for cell in grid.cells.iter().filter(|c| (c.rowspan > 1) == merged) {
            let width = columns[cell.column + cell.colspan] - columns[cell.column];
            let lines = wrapped_lines(&cell.text, width - INSET);
            grow(
                &mut heights[cell.row..cell.row + cell.rowspan],
                MIN_ROW + (lines - 1) as f32 * LINE_HEIGHT,
            );
        }
    }
    Layout {
        columns,
        rows: edges(heights),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table_grid::{TableCell, TableSource};

    fn grid(rows: &[&[&str]]) -> TableGrid {
        let mut grid = TableGrid {
            row_edges: (0..=rows.len() as u32).map(|i| i * 40).collect(),
            // 原图首列故意设得很窄，预览仍须按文字分配宽度。
            column_edges: (0..=rows[0].len() as u32).map(|i| i * i * 10).collect(),
            cells: Vec::new(),
            confidence: 1.,
            source: TableSource::Model,
        };
        for (row, texts) in rows.iter().enumerate() {
            for (column, text) in texts.iter().enumerate() {
                grid.cells.push(TableCell {
                    row,
                    column,
                    rowspan: 1,
                    colspan: 1,
                    text: text.to_string(),
                    rect: grid.cell_rect(row, column, 1, 1).unwrap(),
                    confidence: 1.,
                });
            }
        }
        assert!(grid.validate());
        grid
    }

    #[test]
    fn table_preview_fits_three_columns_without_wrapping_short_labels() {
        let grid = grid(&[
            &["指标", "优化前", "优化后"],
            &["手动复制文本完全匹配", "8 / 14", "14 / 14"],
        ]);
        assert!(preferred_width(&grid) <= 310.);
        let view = layout(&grid, 310.);
        assert_eq!(view.columns.len(), 4);
        assert_eq!(view.columns[0], 0.);
        assert!(view.columns[1] >= 148.);
        assert!((view.columns[3] - 310.).abs() < 0.01);
        assert_eq!(view.rows, [0., 32., 64.]);
    }

    #[test]
    fn table_preview_wide_tables_scroll_and_long_cells_wrap() {
        let grid = grid(&[
            &["WWWW", "iiii", "A", "B", "C", "D"],
            &["Long English text", "甲\n乙", "1", "2", "3", "4"],
        ]);
        let small = layout(&grid, 310.);
        assert!(small.columns[6] > 310.);
        assert!(small.columns.windows(2).all(|w| w[1] - w[0] >= MIN_COLUMN));
        assert!(small.rows[2] - small.rows[1] > 50.);
        let full = layout(&grid, 720.);
        assert!((full.columns[6] - 720.).abs() < 0.01);
        assert_eq!(full.rows, [0., 32., 82.]);
    }

    #[test]
    fn table_preview_spans_use_the_sum_of_the_covered_rows_and_columns() {
        let mut grid = grid(&[&["", "", "A"], &["", "", "B"]]);
        grid.cells.retain(|cell| cell.column == 2);
        grid.cells.push(TableCell {
            row: 0,
            column: 0,
            rowspan: 2,
            colspan: 2,
            text: "手动复制文本完全匹配\n第二行\n第三行".into(),
            rect: grid.cell_rect(0, 0, 2, 2).unwrap(),
            confidence: 1.,
        });
        assert!(grid.validate());
        let view = layout(&grid, preferred_width(&grid));
        assert_eq!(view.columns, [0., 74., 148., 204.]);
        assert_eq!(view.rows, [0., 34., 68.]);
    }
}
