//! Vision supplies observations for the actual rendered selection. The desktop
//! engines share table rules, foreground-line detection and grapheme placement.
use crate::{
    geometry::{Point, Rect},
    recognition::{
        HorizontalDirection, RecognizedLine, RecognizedText, RecognizedWord, TextGeometry,
    },
    table_grid::{TableGrid, TableSource},
    table_layout, table_lines,
};
use std::ffi::c_void;

const MAX_PIXELS: usize = 32_000_000;
const MAX_SIDE: usize = 16_384;
const MAX_BYTES: usize = 1_048_576;
const MAX_BOXES: usize = 32_768;
const MAX_ROWS: usize = 256;
const MAX_COLUMNS: usize = 16;
const MAX_CELL_BYTES: usize = 4096;

// UTF-8 text, top-left pixel box [x,y,width,height], and the measured
// whitespace-separated substrings of a multiword observation. No character
// offsets cross the UTF-16/UTF-8 boundary.
type PixelBox = [u32; 4];
type Observation = (String, PixelBox, Vec<(String, PixelBox)>);
type Rows = Vec<Vec<String>>;
type Sink = unsafe extern "C" fn(*mut c_void, *const u8, usize);

// The editable grid forbids tabs and newlines. This wire format uses a tab
// between cells and a final LF per row, including a single empty cell. Quotes
// are literal, unlike clipboard TSV. Only the chosen rows cross the bridge.
fn reviewed_markdown(data: &[u8], rows: usize, columns: usize) -> Option<String> {
    if !(1..=MAX_ROWS).contains(&rows) || !(1..=MAX_COLUMNS).contains(&columns) {
        return None;
    }
    let text = std::str::from_utf8(data).ok()?.strip_suffix('\n')?;
    let mut cells = Vec::with_capacity(rows * columns);
    let mut budget = MAX_BYTES;
    for line in text.split('\n') {
        let start = cells.len();
        for cell in line.split('\t') {
            // AppKit adds one protective apostrophe to formula-like cells
            // after validating the original against the preview limits.
            let source = cell.strip_prefix('\'').unwrap_or(cell);
            if cells.len() >= rows * columns
                || source.len() > MAX_CELL_BYTES
                || source
                    .chars()
                    .any(|ch| ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}'))
            {
                return None;
            }
            budget = budget.checked_sub(source.len())?;
            cells.push(cell);
        }
        if cells.len() - start != columns {
            return None;
        }
    }
    crate::table_export::markdown_rect(rows, columns, |row, column| {
        cells.get(row * columns + column).copied()
    })
}

#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_macos_table_markdown(
    data: *const u8,
    len: usize,
    rows: usize,
    columns: usize,
    ctx: *mut c_void,
    sink: Option<Sink>,
) -> bool {
    let Some(sink) = sink else {
        return false;
    };
    // At most one separator and one protective apostrophe per cell.
    if data.is_null()
        || ctx.is_null()
        || !(1..=MAX_BYTES + 2 * MAX_ROWS * MAX_COLUMNS).contains(&len)
    {
        return false;
    }
    // Both buffers are borrowed only for this synchronous call.
    let data = unsafe { std::slice::from_raw_parts(data, len) };
    let Ok(Some(output)) = std::panic::catch_unwind(|| reviewed_markdown(data, rows, columns))
    else {
        return false;
    };
    unsafe { sink(ctx, output.as_ptr(), output.len()) };
    true
}

fn geometry(r: Rect) -> TextGeometry {
    let x = r.x as f32;
    let y = r.y as f32;
    let u = (r.x + r.width) as f32;
    let v = (r.y + r.height) as f32;
    TextGeometry {
        quad: [
            Point { x, y },
            Point { x: u, y },
            Point { x: u, y: v },
            Point { x, y: v },
        ],
    }
}

fn valid_text(text: &str) -> bool {
    !text.trim().is_empty()
        && text.len() <= 65_536
        && !text.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
                )
        })
}

fn observations(data: &[u8], width: u32, height: u32) -> Option<RecognizedText> {
    let mut rows: Vec<Observation> = serde_json::from_slice(data).ok()?;
    if !(2..=MAX_ROWS * MAX_COLUMNS).contains(&rows.len()) {
        return None;
    }
    let bounds = |[x, y, w, h]: PixelBox| {
        let rect = Rect {
            x,
            y,
            width: w,
            height: h,
        };
        rect.valid(width, height).then_some(rect)
    };
    // Vision can report a column at a time. Reestablish reading order across
    // observations without changing the order of words within each one.
    rows.sort_by_key(|(_, [x, y, _, h], _)| (y.saturating_add(h / 2), *x));
    let mut first = 0;
    while first < rows.len() {
        let anchor = bounds(rows[first].1)?;
        let center = anchor.y + anchor.height / 2;
        let mut end = first + 1;
        while end < rows.len() {
            let next = bounds(rows[end].1)?;
            if (next.y + next.height / 2).abs_diff(center) > anchor.height.min(next.height) / 2 {
                break;
            }
            end += 1;
        }
        rows[first..end].sort_by_key(|(_, r, _)| r[0]);
        first = end;
    }

    let mut source = RecognizedText {
        text: String::new(),
        regions: Vec::new(),
        words: Vec::new(),
        lines: Vec::with_capacity(rows.len()),
    };
    let ltr = HorizontalDirection::LeftToRight;
    for (line, (text, raw, mut words)) in rows.into_iter().enumerate() {
        let rect = bounds(raw)?;
        if !valid_text(&text) {
            return None;
        }
        if line != 0 {
            source.text.push('\n');
        }
        if source.text.len() + text.len() > MAX_BYTES {
            return None;
        }
        source.text.push_str(&text);
        if words.is_empty() {
            words.push((text.clone(), raw));
        }
        if source.words.len() + words.len() > MAX_BOXES {
            return None;
        }
        let mut cursor = 0;
        let mut last = 0;
        for (word, position) in words {
            let region = bounds(position)?;
            // A detached or mismatched word must not substitute its text or
            // coordinates for the displayed OCR result.
            let start = cursor + text.get(cursor..)?.find(&word)?;
            if !valid_text(&word)
                || !text[cursor..start].trim().is_empty()
                || region.x < last
                || region.intersection(rect) != Some(region)
            {
                return None;
            }
            last = region.x + region.width;
            cursor = start + word.len();
            source.regions.push(region);
            source.words.push(RecognizedWord {
                text: word,
                rect: region,
                line,
                horizontal_direction: ltr,
                geometry: Some(geometry(region)),
            });
        }
        if !text.get(cursor..)?.trim().is_empty() {
            return None;
        }
        source.lines.push(RecognizedLine {
            text,
            rect: Some(rect),
            horizontal_direction: ltr,
            geometry: Some(geometry(rect)),
            graphemes: None,
        });
    }
    Some(source)
}

// A full-line box gives no evidence of how wide a space is. In particular,
// approximate glyph widths in a paragraph must not manufacture a column.
// Require two measured gaps at each inferred separator, or real grid lines.
fn measured_columns(source: &RecognizedText, grid: &TableGrid) -> bool {
    if grid.source == TableSource::Lines {
        return true;
    }
    for &cut in &grid.column_edges[1..grid.columns()] {
        let mut sides = vec![0u8; grid.rows()];
        for word in &source.words {
            let r = word.rect;
            let mid = r.y + r.height / 2;
            let row = grid.row_edges.partition_point(|&y| y <= mid);
            if row > 0 && row <= sides.len() {
                sides[row - 1] |= if r.x >= cut {
                    1
                } else if r.x + r.width <= cut {
                    2
                } else {
                    4
                };
            }
        }
        if sides.iter().filter(|&&side| side == 3).count() < 2 {
            return false;
        }
    }
    true
}

fn plain_grid(source: &RecognizedText, grid: TableGrid) -> Option<Rows> {
    if !(2..=MAX_ROWS).contains(&grid.rows())
        || !(2..=MAX_COLUMNS).contains(&grid.columns())
        || !grid.validate()
        || !measured_columns(source, &grid)
    {
        return None;
    }
    let mut out = vec![vec![String::new(); grid.columns()]; grid.rows()];
    // Like TSV, leave nonanchor slots of merged cells empty. A wrapped cell
    // stays on one line so it cannot add spreadsheet rows on paste.
    for cell in grid.cells {
        let text = cell.text.replace('\n', " ");
        if text.len() > MAX_CELL_BYTES || (!text.is_empty() && !valid_text(&text)) {
            return None;
        }
        out[cell.row][cell.column] = text;
    }
    let used_rows = out
        .iter()
        .filter(|row| row.iter().any(|s| !s.is_empty()))
        .count();
    let used_columns = (0..out[0].len())
        .filter(|&col| out.iter().any(|row| !row[col].is_empty()))
        .count();
    (used_rows >= 2 && used_columns >= 2).then_some(out)
}

fn infer(data: &[u8], width: u32, height: u32, bgra: &[u8]) -> Option<Rows> {
    let source = observations(data, width, height)?;
    let lines = table_lines::detect_bgra(width as usize, height as usize, bgra);
    if let Some(grid) = table_layout::recognize_detected(&source, lines.as_ref()) {
        return plain_grid(&source, grid);
    }
    // A manually requested two-row table may not have the three rows needed
    // for automatic alignment. Do not turn an ordinary paragraph into a
    // single-column table, or silently drop text outside a detected grid.
    let grid = table_layout::recognize_forced(&source, None)?;
    if grid.rows() != 2 || grid.cells.iter().any(|c| c.text.is_empty()) {
        return None;
    }
    plain_grid(&source, grid)
}

#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_macos_table_data(
    data: *const u8,
    len: usize,
    bgra: *const u8,
    bytes: usize,
    width: u32,
    height: u32,
    ctx: *mut c_void,
    sink: Option<Sink>,
) -> i32 {
    let Some(sink) = sink else {
        return 4;
    };
    let (w, h) = (width as usize, height as usize);
    if data.is_null()
        || bgra.is_null()
        || ctx.is_null()
        || len == 0
        || len > 4 * MAX_BYTES
        || !(8..=MAX_SIDE).contains(&w)
        || !(8..=MAX_SIDE).contains(&h)
        || w * h > MAX_PIXELS
        || bytes != w * h * 4
    {
        return 1;
    }
    // AppKit holds both input buffers until this synchronous call returns.
    let data = unsafe { std::slice::from_raw_parts(data, len) };
    let bgra = unsafe { std::slice::from_raw_parts(bgra, bytes) };
    let Ok(result) = std::panic::catch_unwind(|| infer(data, width, height, bgra)) else {
        return 4;
    };
    let Some(rows) = result else {
        return 2;
    };
    let Ok(encoded) = serde_json::to_vec(&rows) else {
        return 4;
    };
    if encoded.len() > 4 * MAX_BYTES {
        return 3;
    }
    unsafe {
        sink(ctx, encoded.as_ptr(), encoded.len());
    }
    0
}

/// Recognize an already-authorized image without accessing a path, window or
/// pasteboard. The host rechecks its history or favorite ticket before review.
#[cfg(target_os = "macos")]
pub fn recognize_table(bytes: &[u8]) -> Result<Rows, String> {
    let _reading = crate::macos_capture::recognition_guard();
    unsafe extern "C" {
        fn rustshot_macos_recognize_table(
            bytes: *const u8,
            len: usize,
            ctx: *mut c_void,
            sink: Sink,
        ) -> i32;
    }
    unsafe extern "C" fn collect(ctx: *mut c_void, bytes: *const u8, len: usize) {
        if !bytes.is_null() && (1..=4 * MAX_BYTES).contains(&len) {
            let output = unsafe { &mut *ctx.cast::<Vec<u8>>() };
            if output.is_empty() && output.try_reserve_exact(len).is_ok() {
                output.extend_from_slice(unsafe { std::slice::from_raw_parts(bytes, len) });
            }
        }
    }
    let mut output = Vec::<u8>::new();
    let status = unsafe {
        rustshot_macos_recognize_table(
            bytes.as_ptr(),
            bytes.len(),
            std::ptr::from_mut(&mut output).cast(),
            collect,
        )
    };
    let failed = || {
        tr!(
            "无法识别表格，请缩小选区后重试。",
            "Could not recognize the table. Try a smaller selection."
        )
        .to_owned()
    };
    match status {
        0 => serde_json::from_slice(&output).map_err(|_| failed()),
        1 => Err(tr!(
            "请使用不超过 3200 万像素、单边不超过 16384 像素的静态图片。",
            "Use a still image up to 32 megapixels and 16,384 pixels per side."
        )
        .into()),
        2 => Err(tr!(
            "没有找到可靠的行列。请只框选表格，或改用普通识字。",
            "No reliable rows and columns. Select just the table, or use text recognition."
        )
        .into()),
        3 => Err(tr!(
            "表格过大，请裁剪后再试。",
            "The table is too large. Crop and try again."
        )
        .into()),
        _ => Err(failed()),
    }
}

#[cfg(test)]
#[path = "macos_table_tests.rs"]
mod tests;
