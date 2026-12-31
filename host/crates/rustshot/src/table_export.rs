//! 表格的纯文本与富文本编码；CF_HTML 偏移均为 UTF-8 字节偏移。
use crate::table_grid::TableGrid;

pub fn tsv(grid: &TableGrid) -> Option<String> {
    let cells = anchors(grid)?;
    let mut output = String::new();
    for row in 0..grid.rows() {
        if row > 0 {
            output.push_str("\r\n");
        }
        for column in 0..grid.columns() {
            if column > 0 {
                output.push('\t');
            }
            if let Some(index) = cells[row * grid.columns() + column] {
                encode_tsv(&grid.cells[index].text, &mut output);
            }
        }
    }
    Some(output)
}

/// GFM 表格以首行为表头。合并格在锚点矩阵中留下覆盖位，改用 HTML 保留跨度。
pub(crate) fn markdown(grid: &TableGrid) -> Option<String> {
    let cells = anchors(grid)?;
    if cells.iter().any(Option::is_none) {
        return Some(html_table(grid, &cells, CellFormat::Html));
    }
    markdown_rect(grid.rows(), grid.columns(), |row, column| {
        let index = cells[row * grid.columns() + column]?;
        Some(grid.cells[index].text.as_str())
    })
}

/// A reviewed flat matrix has no image geometry or merged cells. Use the same
/// GFM header and literal-cell escaping as the full OCR grid.
pub(crate) fn markdown_rect<'a>(
    rows: usize,
    columns: usize,
    mut cell: impl FnMut(usize, usize) -> Option<&'a str>,
) -> Option<String> {
    if !(1..=crate::table_grid::MAX_ROWS).contains(&rows)
        || !(1..=crate::table_grid::MAX_COLUMNS).contains(&columns)
    {
        return None;
    }
    let mut output = String::new();
    for row in 0..rows {
        if row > 0 {
            output.push('\n');
        }
        output.push('|');
        for column in 0..columns {
            output.push(' ');
            encode_cell(cell(row, column)?, CellFormat::Gfm, &mut output);
            output.push_str(" |");
        }
        if row == 0 {
            output.push_str("\n|");
            for _ in 0..columns {
                output.push_str(" --- |");
            }
        }
    }
    Some(output)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CellFormat {
    Gfm,
    Html,
    Clipboard,
}

pub fn html(grid: &TableGrid) -> Option<String> {
    Some(html_table(grid, &anchors(grid)?, CellFormat::Clipboard))
}

fn html_table(grid: &TableGrid, cells: &[Option<usize>], format: CellFormat) -> String {
    let mut output = String::from("<table><tbody>");
    for row in 0..grid.rows() {
        if format == CellFormat::Html {
            output.push('\n');
        }
        output.push_str("<tr>");
        for column in 0..grid.columns() {
            let Some(index) = cells[row * grid.columns() + column] else {
                continue;
            };
            let cell = &grid.cells[index];
            output.push_str("<td");
            if cell.rowspan > 1 {
                output.push_str(&format!(" rowspan=\"{}\"", cell.rowspan));
            }
            if cell.colspan > 1 {
                output.push_str(&format!(" colspan=\"{}\"", cell.colspan));
            }
            if format == CellFormat::Clipboard {
                // 电子表格粘贴时按文本保护前导零与超出精度的数字。
                output.push_str(" style=\"mso-number-format:'\\@'\"");
            }
            output.push('>');
            encode_cell(&cell.text, format, &mut output);
            output.push_str("</td>");
        }
        output.push_str("</tr>");
    }
    output.push_str("</tbody></table>");
    output
}

pub fn cf_html(grid: &TableGrid) -> Option<String> {
    let fragment = html(grid)?;
    let prefix = "<html><head><meta charset=\"utf-8\"></head><body><!--StartFragment-->";
    let suffix = "<!--EndFragment--></body></html>";
    let placeholder = header(0, 0, 0, 0);
    let start_html = placeholder.len();
    let start_fragment = start_html.checked_add(prefix.len())?;
    let end_fragment = start_fragment.checked_add(fragment.len())?;
    let end_html = end_fragment.checked_add(suffix.len())?;
    if end_html > 9_999_999_999usize {
        return None;
    }
    Some(format!(
        "{}{prefix}{fragment}{suffix}",
        header(start_html, end_html, start_fragment, end_fragment)
    ))
}

fn anchors(grid: &TableGrid) -> Option<Vec<Option<usize>>> {
    if !grid.validate() {
        return None;
    }
    let mut anchors = vec![None; grid.rows() * grid.columns()];
    for (index, cell) in grid.cells.iter().enumerate() {
        anchors[cell.row * grid.columns() + cell.column] = Some(index);
    }
    Some(anchors)
}

fn encode_tsv(text: &str, output: &mut String) {
    if text.contains(['"', '\t', '\r', '\n']) {
        output.push('"');
        for character in text.chars() {
            output.push(character);
            if character == '"' {
                output.push('"');
            }
        }
        output.push('"');
    } else {
        output.push_str(text);
    }
}

fn encode_cell(text: &str, format: CellFormat, output: &mut String) {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    for (line, text) in normalized.split('\n').enumerate() {
        if line > 0 {
            output.push_str("<br>");
        }
        for (i, ch) in text.char_indices() {
            match ch {
                '&' => output.push_str("&amp;"),
                '<' => output.push_str("&lt;"),
                '>' => output.push_str("&gt;"),
                '"' if format != CellFormat::Gfm => output.push_str("&quot;"),
                '\'' if format != CellFormat::Gfm => output.push_str("&#39;"),
                // Markdown 裁去首尾空格，HTML 合并连续空格。普通词间空格仍保持可读。
                ' ' if format != CellFormat::Clipboard
                    && (i == 0 || i + 1 == text.len() || text.as_bytes()[i - 1] == b' ') =>
                {
                    output.push_str("&nbsp;");
                }
                '\t' if format != CellFormat::Clipboard => output.push_str("&#9;"),
                // 用实体避免转义方括号被数学解析器识别为公式定界符。
                '[' if format == CellFormat::Gfm => output.push_str("&#91;"),
                ']' if format == CellFormat::Gfm => output.push_str("&#93;"),
                '\\' | '|' | '*' | '_' | '~' | '$' | '`' if format == CellFormat::Gfm => {
                    output.push('\\');
                    output.push(ch);
                }
                _ => output.push(ch),
            }
        }
    }
}

/// Reviewed OCR prose is plain text too. Keep the user's paragraph breaks
/// instead of generating cell <br> tags. In particular, image syntax and
/// embedded HTML from a screenshot must not turn into active resources.
#[cfg(any(target_os = "macos", all(windows, test)))]
pub(crate) fn markdown_prose(text: &str) -> String {
    let mut output = String::new();
    for (index, line) in text.split('\n').enumerate() {
        if index != 0 {
            output.push('\n');
        }
        let value = line.trim_start();
        if value.starts_with(['=', '@'])
            || (value.starts_with(['+', '-'])
                && value[1..].contains(|ch: char| !ch.is_ascii_digit() && !".,% ".contains(ch)))
        {
            output.push('\'');
        }
        encode_cell(line, CellFormat::Gfm, &mut output);
    }
    output
}

fn header(
    start_html: usize,
    end_html: usize,
    start_fragment: usize,
    end_fragment: usize,
) -> String {
    format!("Version:1.0\r\nStartHTML:{start_html:010}\r\nEndHTML:{end_html:010}\r\nStartFragment:{start_fragment:010}\r\nEndFragment:{end_fragment:010}\r\n")
}

#[cfg(test)]
#[path = "table_export_tests.rs"]
mod tests;
