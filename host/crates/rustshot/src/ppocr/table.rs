//! 独立表格任务：按需加载 SLANet_plus，在后台识别结构，再将原分辨率 OCR 文字填入单元格。
use super::{runtime, table_structure, threads, OcrProfile, Tensor};
use crate::{
    capture::Image,
    recognition::{
        task::{is_cancelled, wait_for_lock, TaskToken},
        RecognizedText,
    },
    table_grid::{TableCell, TableGrid, TableSource},
    Result,
};
use parking_lot::Mutex;
use std::sync::OnceLock;

pub(crate) struct TableRecognition {
    pub recognized: RecognizedText,
    pub grid: Option<TableGrid>,
    pub region: Option<Vec<usize>>,
    pub warning: Option<String>,
}

#[derive(Default)]
pub(crate) struct TableResult {
    pub grid: Option<TableGrid>,
    pub region: Option<Vec<usize>>,
    pub warning: Option<String>,
}

impl TableRecognition {
    pub(crate) fn into_parts(self) -> (RecognizedText, TableResult) {
        (
            self.recognized,
            TableResult {
                grid: self.grid,
                region: self.region,
                warning: self.warning,
            },
        )
    }
}

struct Engine {
    session: runtime::CpuSession,
    characters: Vec<String>,
    threads: usize,
}
static ENGINE: OnceLock<Mutex<Option<Engine>>> = OnceLock::new();

fn structure(image: &Image, task: &TaskToken) -> Result<TableGrid> {
    super::validate_image(image)?;
    let mut state = wait_for_lock(ENGINE.get_or_init(|| Mutex::new(None)), task)?;
    let threads = threads::current();
    if state
        .as_ref()
        .is_none_or(|engine| engine.threads != threads)
    {
        let assets = super::assets::ensure_table_cancellable(task)?;
        runtime::initialize(&assets.runtime)?;
        task.checkpoint()?;
        let session = runtime::CpuSession::new(&assets.model, threads)?;
        task.checkpoint()?;
        let metadata = session
            .custom_metadata("character")?
            .ok_or("表格模型缺少字符表")?;
        let characters = table_structure::read_characters(&metadata)?;
        task.checkpoint()?;
        *state = Some(Engine {
            session,
            characters,
            threads,
        });
    }
    let engine = state.as_mut().ok_or("表格模型未初始化")?;
    let input = table_structure::preprocess(image)?;
    task.checkpoint()?;
    let run = runtime::TaskRunContext::new(task)?;
    let outputs = run.runner(&mut engine.session).run_named(input)?;
    let (probabilities, boxes) = model_outputs(&outputs, engine.characters.len())?;
    let grid = table_structure::decode(
        probabilities,
        boxes,
        &engine.characters,
        image.width,
        image.height,
    )?;
    if grid.confidence < 0.35 {
        return Err(tr!("表格结构模型置信度不足", "Low table structure confidence").into());
    }
    task.checkpoint()?;
    Ok(grid)
}

fn model_outputs(outputs: &[(String, Tensor)], vocabulary: usize) -> Result<(&Tensor, &Tensor)> {
    let select = |last| {
        let mut matches = outputs.iter().filter(|(_, tensor)| {
            tensor.shape.len() == 3 && tensor.shape[0] == 1 && tensor.shape[2] == last
        });
        let first = matches.next().map(|(_, tensor)| tensor);
        if matches.next().is_some() {
            None
        } else {
            first
        }
    };
    let probabilities = select(vocabulary).ok_or("表格模型缺少唯一结构输出")?;
    let boxes = select(8).ok_or("表格模型缺少唯一四角框输出")?;
    if probabilities.shape[1] != boxes.shape[1] {
        return Err("表格模型结构与四角框序列不一致".into());
    }
    Ok((probabilities, boxes))
}

type Candidate = (TableGrid, Option<Vec<usize>>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RulePreference {
    MoreText,
    VisibleGrid,
    TextAlignment,
}

/// 跨行、跨列的非空格覆盖整个跨度，不能把其余位置算成模型凭空增加的空行列。
fn occupied_axes(grid: &TableGrid) -> (usize, usize) {
    let mut rows = vec![false; grid.rows()];
    let mut columns = vec![false; grid.columns()];
    for cell in grid
        .cells
        .iter()
        .filter(|cell| !cell.text.trim().is_empty())
    {
        rows[cell.row..cell.row + cell.rowspan].fill(true);
        columns[cell.column..cell.column + cell.colspan].fill(true);
    }
    (
        rows.iter().filter(|r| **r).count(),
        columns.iter().filter(|c| **c).count(),
    )
}

/// 只有不同列的文本能按顺序拼回模型中的整行或整格，才把它算作丢列证据。
/// 保留词边界，避免把同一串数字拆成多列；不拆模型给出的合并格。
fn confirmed_column_split(model: &TableGrid, rules: &TableGrid) -> bool {
    if rules.rows() < 3
        || rules.columns() <= model.columns()
        || (model.columns() > 1
            && (model.rows() != rules.rows() || model.columns() + 1 != rules.columns()))
        || model.cells.iter().any(|c| c.rowspan != 1 || c.colspan != 1)
    {
        return false;
    }
    let matches = |text: &str, cells: &[TableCell]| {
        text.split_whitespace()
            .eq(cells.iter().flat_map(|cell| cell.text.split_whitespace()))
    };
    let mut lines = model.cells.iter().flat_map(|cell| cell.text.lines());
    let mut split = None;
    let mut support = 0;
    for row in rules.cells.chunk_by(|a, b| a.row == b.row) {
        if row.len() != rules.columns()
            || row
                .iter()
                .any(|c| c.rowspan != 1 || c.text.trim().is_empty())
        {
            continue;
        }
        if model.columns() == 1 {
            // 单列模型可能把标题、说明和表格塞在同一格，逐视觉行核对。
            if !lines.any(|line| matches(line, row)) {
                return false;
            }
        } else {
            // 多列只纠正各行在相同位置粘连的相邻两格，其他格也要逐一对应。
            let start = row[0].row * model.columns();
            let original = &model.cells[start..start + model.columns()];
            let Some(index) = original.iter().zip(row).position(|(a, b)| a.text != b.text) else {
                return false;
            };
            if split.is_some_and(|previous| previous != index)
                || !matches(&original[index].text, &row[index..index + 2])
                || original[index + 1..]
                    .iter()
                    .zip(&row[index + 2..])
                    .any(|(a, b)| a.text != b.text)
            {
                return false;
            }
            split = Some(index);
        }
        support += 1;
    }
    support >= 2 && support * 2 >= rules.rows()
}

/// 同样的文字可能被高置信模型压进一列，或整体下移一行。只在多行都有独立列证据、
/// 且规则表能解释每个行列时，才用文字对齐纠正结构错误。
fn alignment_corrects_model(model: &TableGrid, rules: &TableGrid) -> bool {
    if rules.rows() < 3
        || rules.columns() < 2
        || !matches!(rules.source, TableSource::Alignment | TableSource::Legacy)
    {
        return false;
    }
    let (rows, columns) = occupied_axes(model);
    if rows > rules.rows() || columns > rules.columns() {
        return false;
    }
    let collapsed = rows <= 1 || columns <= 1;
    let extra_blank = (model.rows() > rules.rows() && rows < model.rows())
        || (model.columns() > rules.columns() && columns < model.columns());
    if occupied_axes(rules) != (rules.rows(), rules.columns()) {
        return false;
    }
    if !(collapsed || extra_blank) {
        return confirmed_column_split(model, rules);
    }
    let mut counts = vec![0usize; rules.rows()];
    for cell in &rules.cells {
        if cell.colspan == 1 && !cell.text.trim().is_empty() {
            counts[cell.row] += 1;
        }
    }
    counts.iter().filter(|&&count| count >= 2).count() >= 2
}

/// 只比较可信规则候选。强制单列表是失败兜底，不能用来压过模型结果。
fn prefer_rules(
    model: &Candidate,
    rules: &Candidate,
    total_lines: usize,
    wired: bool,
) -> Option<RulePreference> {
    let coverage = |region: &Option<Vec<usize>>| {
        let mut covered = vec![region.is_none(); total_lines];
        if let Some(lines) = region {
            if lines.is_empty() || lines.windows(2).any(|pair| pair[0] >= pair[1]) {
                return None;
            }
            for &line in lines {
                *covered.get_mut(line)? = true;
            }
        }
        Some(covered)
    };
    let model_lines = coverage(&model.1)?;
    let rule_lines = coverage(&rules.1)?;
    // 两个候选各自包含不同正文时没有充分证据替换模型。
    if model_lines
        .iter()
        .zip(&rule_lines)
        .any(|(model, rules)| *model && !rules)
    {
        // 唯一例外是模型把整页正文和表格压成一列。核实规则区域内的多列文字后，
        // 保留该区域的原始行号，标题和注释仍作为正文显示。
        if model.1.is_none() && model.0.columns() == 1 && confirmed_column_split(&model.0, &rules.0)
        {
            return match rules.0.source {
                TableSource::Lines if wired => Some(RulePreference::VisibleGrid),
                TableSource::Alignment | TableSource::Legacy => Some(RulePreference::TextAlignment),
                _ => None,
            };
        }
        return None;
    }
    if model_lines
        .iter()
        .zip(&rule_lines)
        .any(|(model, rules)| !model && *rules)
    {
        return Some(RulePreference::MoreText);
    }
    // 相同文字覆盖且有完整真实线网格时，以像素边界及缺线跨度为准。
    if wired && rules.0.source == TableSource::Lines {
        return Some(RulePreference::VisibleGrid);
    }
    alignment_corrects_model(&model.0, &rules.0).then_some(RulePreference::TextAlignment)
}

/// 仅显式表格入口调用；模型失败保留 OCR 和可信规则结果，取消仍为有类型的取消错误。
pub(crate) fn recognize_cancellable(
    image: &Image,
    profile: OcrProfile,
    task: &TaskToken,
) -> Result<TableRecognition> {
    task.checkpoint()?;
    let recognized = super::recognize_profile_cancellable(image, profile, task)?;
    let detected = crate::table_lines::detect(image);
    task.checkpoint()?;
    let trusted = crate::table_layout::recognize_candidate(&recognized, detected.as_ref());
    task.checkpoint()?;
    let model = structure(image, task).and_then(|grid| {
        crate::table_layout::fill_structure(&recognized, grid, detected.as_ref()).ok_or_else(|| {
            tr!(
                "表格结构未完整覆盖识别文字",
                "Table structure does not fully cover the text"
            )
            .into()
        })
    });
    task.checkpoint()?;
    let warning = match model {
        Ok(candidate) => {
            let preference = trusted.as_ref().and_then(|rules| {
                prefer_rules(
                    &candidate,
                    rules,
                    recognized.lines.len(),
                    detected
                        .as_ref()
                        .is_some_and(|lines| lines.kind == crate::table_lines::LineKind::Wired),
                )
            });
            let ((grid, region), warning) = match preference {
                Some(preference) => (
                    trusted.unwrap(),
                    Some(match preference {
                        RulePreference::MoreText => tr!(
                            "结构模型未覆盖完整表格，已保留覆盖更完整的表格",
                            "Kept the more complete table; the model missed some text"
                        )
                        .to_owned(),
                        RulePreference::VisibleGrid => tr!(
                            "已按原图表格线保留行列及合并单元格",
                            "Kept rows, columns and merged cells from visible table lines"
                        )
                        .to_owned(),
                        RulePreference::TextAlignment => tr!(
                            "已按文字对齐位置修正表格行列",
                            "Adjusted rows and columns using text alignment"
                        )
                        .to_owned(),
                    }),
                ),
                None => (candidate, None),
            };
            task.checkpoint()?;
            return Ok(TableRecognition {
                recognized,
                grid: Some(grid),
                region,
                warning,
            });
        }
        Err(error) if is_cancelled(error.as_ref()) => return Err(error),
        Err(error) => trf!(
            "结构模型不可用，已保留文字及可用表格：{}",
            "Structure model unavailable; kept text and available table: {}",
            error
        ),
    };
    task.checkpoint()?;
    let fallback = trusted.or_else(|| {
        crate::table_layout::recognize_forced(&recognized, detected.as_ref())
            .map(|grid| (grid, None))
    });
    let (grid, region) = fallback.map_or((None, None), |(grid, region)| (Some(grid), region));
    task.checkpoint()?;
    Ok(TableRecognition {
        recognized,
        grid,
        region,
        warning: Some(warning),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recognition::task::CancelOwner;

    fn candidate(source: TableSource, region: Option<Vec<usize>>) -> Candidate {
        (
            TableGrid {
                row_edges: vec![0, 10],
                column_edges: vec![0, 10],
                cells: vec![crate::table_grid::TableCell {
                    row: 0,
                    column: 0,
                    rowspan: 1,
                    colspan: 1,
                    text: String::new(),
                    rect: crate::geometry::Rect {
                        x: 0,
                        y: 0,
                        width: 10,
                        height: 10,
                    },
                    confidence: 1.,
                }],
                confidence: 1.,
                source,
            },
            region,
        )
    }

    fn filled(source: TableSource, rows: usize, columns: usize) -> Candidate {
        let (mut grid, _) = candidate(source, None);
        grid.row_edges = (0..=rows as u32).map(|y| y * 30).collect();
        grid.column_edges = (0..=columns as u32).map(|x| x * 100).collect();
        let cell = grid.cells.pop().unwrap();
        for row in 0..rows {
            for column in 0..columns {
                grid.cells.push(TableCell {
                    row,
                    column,
                    text: "内容".into(),
                    rect: grid.cell_rect(row, column, 1, 1).unwrap(),
                    ..cell.clone()
                });
            }
        }
        assert!(grid.validate());
        (grid, None)
    }

    #[test]
    fn table_model_single_column_page_keeps_aligned_region_and_surrounding_prose() {
        let mut rules = filled(TableSource::Alignment, 4, 3);
        rules.1 = Some((2..14).collect());
        let mut model = filled(TableSource::Model, 6, 1);
        let rows = [
            ["指标", "优化前", "优化后"],
            ["自动识别", "11/14", "14/14"],
            ["行列正确", "8/14", "14/14"],
            ["文本匹配", "7/14", "13/14"],
        ];
        model.0.cells[0].text = "标题\n说明".into();
        model.0.cells[5].text = "表后备注".into();
        for (index, row) in rows.into_iter().enumerate() {
            model.0.cells[index + 1].text = row.join(" ");
            for (cell, text) in rules.0.cells[index * 3..].iter_mut().zip(row) {
                cell.text = text.into();
            }
        }
        assert_eq!(
            prefer_rules(&model, &rules, 15, false),
            Some(RulePreference::TextAlignment)
        );
        model.1 = Some((0..14).collect());
        assert_eq!(prefer_rules(&model, &rules, 15, false), None);
        model.1 = None;
        model.0.cells[2].text = "自动识别 11/1414/14".into();
        assert_eq!(prefer_rules(&model, &rules, 15, false), None);
    }

    #[test]
    fn table_model_split_needs_consistent_column_and_preserves_spans() {
        let rules = filled(TableSource::Alignment, 3, 3);
        let mut model = filled(TableSource::Model, 3, 2);
        for row in model.0.cells.chunks_exact_mut(2) {
            row[1].text = "内容 内容".into();
        }
        assert_eq!(
            prefer_rules(&model, &rules, 9, false),
            Some(RulePreference::TextAlignment)
        );
        model.0.cells[2].text = "内容 内容".into();
        model.0.cells[3].text = "内容".into();
        assert_eq!(prefer_rules(&model, &rules, 9, false), None);
        model.0.cells[2].text = "内容".into();
        model.0.cells[3].text = "内容 内容".into();
        model.0.cells.remove(1);
        model.0.cells[0].colspan = 2;
        model.0.cells[0].rect.width = 200;
        model.0.cells[0].text = "内容 内容 内容".into();
        assert!(model.0.validate());
        assert_eq!(prefer_rules(&model, &rules, 9, false), None);
    }

    #[test]
    fn table_model_uses_repeated_alignment_for_collapsed_or_extra_blank_axes_only() {
        let rules = filled(TableSource::Alignment, 3, 3);
        let collapsed = filled(TableSource::Model, 3, 1);
        let mut extra = filled(TableSource::Model, 4, 3);
        assert_eq!(prefer_rules(&extra, &rules, 9, false), None);
        for cell in &mut extra.0.cells[..3] {
            cell.text.clear();
        }
        for model in [&collapsed, &extra] {
            assert_eq!(
                prefer_rules(model, &rules, 9, false),
                Some(RulePreference::TextAlignment)
            );
        }
        let narrower = filled(TableSource::Alignment, 3, 2);
        assert_eq!(prefer_rules(&extra, &narrower, 9, false), None);
        let single_row = filled(TableSource::Model, 1, 4);
        assert_eq!(prefer_rules(&single_row, &rules, 9, false), None);
        // 不忽略模型覆盖的正文，不用同样稀疏的候选去掉空行。
        let mut partial = rules.clone();
        partial.1 = Some(vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(prefer_rules(&collapsed, &partial, 9, false), None);
        partial.1 = None;
        for cell in &mut partial.0.cells[..3] {
            cell.text.clear();
        }
        assert_eq!(prefer_rules(&extra, &partial, 9, false), None);
        // 横跨两行的文字不产生空行。
        extra.0.cells.drain(..3);
        for cell in &mut extra.0.cells[..3] {
            cell.row = 0;
            cell.rowspan = 2;
            cell.rect.y = 0;
            cell.rect.height = 60;
        }
        assert!(extra.0.validate());
        assert_eq!(prefer_rules(&extra, &rules, 9, false), None);
    }

    #[test]
    fn table_model_keeps_complete_trusted_table_when_model_misses_rows() {
        let model = candidate(TableSource::Model, Some(vec![1, 2]));
        let rules = candidate(TableSource::Alignment, Some(vec![1, 2, 3]));
        assert_eq!(
            prefer_rules(&model, &rules, 5, false),
            Some(RulePreference::MoreText)
        );
        let whole = candidate(TableSource::Lines, None);
        assert_eq!(
            prefer_rules(&model, &whole, 5, true),
            Some(RulePreference::MoreText)
        );
    }

    #[test]
    fn table_model_keeps_wireless_model_when_it_covers_more_or_different_rows() {
        let model = candidate(TableSource::Model, Some(vec![1, 2, 3]));
        let rules = candidate(TableSource::Alignment, Some(vec![1, 2]));
        assert_eq!(prefer_rules(&model, &rules, 5, false), None);
        let different = candidate(TableSource::Lines, Some(vec![0, 1, 2]));
        assert_eq!(prefer_rules(&model, &different, 5, true), None);
        let with_more_body = candidate(TableSource::Lines, Some(vec![0, 1, 2, 4]));
        assert_eq!(prefer_rules(&model, &with_more_body, 5, true), None);
    }

    #[test]
    fn table_model_prefers_visible_grid_only_with_same_text_coverage() {
        let model = candidate(TableSource::Model, Some(vec![1, 2, 3]));
        let wired = candidate(TableSource::Lines, Some(vec![1, 2, 3]));
        assert_eq!(
            prefer_rules(&model, &wired, 5, true),
            Some(RulePreference::VisibleGrid)
        );
        assert_eq!(prefer_rules(&model, &wired, 5, false), None);
        let aligned = candidate(TableSource::Alignment, Some(vec![1, 2, 3]));
        assert_eq!(prefer_rules(&model, &aligned, 5, true), None);
        let whole_model = candidate(TableSource::Model, None);
        let whole_wired = candidate(TableSource::Lines, Some(vec![0, 1, 2]));
        assert_eq!(
            prefer_rules(&whole_model, &whole_wired, 3, true),
            Some(RulePreference::VisibleGrid)
        );
    }

    #[test]
    fn table_recognition_cancelled_before_start_does_not_load_assets() {
        let owner = CancelOwner::new();
        owner.cancel().unwrap();
        let image = Image {
            width: 0,
            height: 0,
            bgra: Vec::new(),
            readback_ms: 0.,
        };
        let error = recognize_cancellable(&image, OcrProfile::Tiny, &owner.token())
            .err()
            .unwrap();
        assert!(is_cancelled(error.as_ref()));
    }

    #[test]
    #[ignore = "需要下载表格与 OCR 依赖；可用 RUSTSHOT_TABLE_IMAGE 指定图片，不打开窗口"]
    fn table_model_real_image() {
        let path = std::env::var("RUSTSHOT_TABLE_IMAGE")
            .unwrap_or_else(|_| "fixtures/table/images/wireless-light.png".into());
        let image = crate::export::read_image(std::path::Path::new(&path)).unwrap();
        let owner = CancelOwner::new();
        let raw = structure(&image, &owner.token()).expect("需要真实结构模型推理成功");
        assert!(raw.validate());
        println!(
            "raw model rows={} columns={} confidence={}",
            raw.rows(),
            raw.columns(),
            raw.confidence
        );
        let result = recognize_cancellable(&image, OcrProfile::Tiny, &owner.token()).unwrap();
        println!("warning={:?} region={:?}", result.warning, result.region);
        let grid = result.grid.expect("需要可用表格");
        println!(
            "source={:?} rows={} columns={} confidence={}\n{}",
            grid.source,
            grid.rows(),
            grid.columns(),
            grid.confidence,
            crate::table_export::tsv(&grid).unwrap()
        );
        assert!(grid.validate());
    }
}
