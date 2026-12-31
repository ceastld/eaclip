//! Display a reviewed result only after the history owner and image have
//! been checked a second time. The panel never owns the original image.
pub use crate::macos_table::{recognize_document as recognize, RecognizedTable};

unsafe extern "C" {
    fn rustshot_macos_table_preview_json(data: *const u8, length: usize) -> i32;
    fn rustshot_macos_table_preview_active() -> bool;
}

/// An independent history or favorites panel can still have uncommitted edits.
/// Preview sheets in the screenshot editor are covered by its own quit guard.
pub fn is_active() -> bool {
    unsafe { rustshot_macos_table_preview_active() }
}

fn encode(rows: &[Vec<String>]) -> Option<Vec<u8>> {
    let width = rows.first()?.len();
    if rows.len() > 256 || !(1..=16).contains(&width) {
        return None;
    }
    let mut budget = 1024 * 1024usize;
    for row in rows {
        if row.len() != width {
            return None;
        }
        for s in row {
            if s.len() > 4096
                || s.chars()
                    .any(|ch| ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}'))
            {
                return None;
            }
            budget = budget.checked_sub(s.len())?;
        }
    }
    serde_json::to_vec(rows).ok()
}

impl RecognizedTable {
    /// Main-thread presentation, after the caller has rechecked the ticket.
    pub fn open(self) -> Result<(), String> {
        present(&self.0)
    }
}

pub fn open(rows: &[Vec<String>]) -> Result<(), String> {
    let bytes = encode(rows).ok_or_else(|| {
        tr!(
            "表格过大或包含无效的单元格。",
            "The table is too large or has invalid cells."
        )
        .to_owned()
    })?;
    present(&bytes)
}

fn present(bytes: &[u8]) -> Result<(), String> {
    // The main-thread bridge copies and validates every string synchronously.
    match unsafe { rustshot_macos_table_preview_json(bytes.as_ptr(), bytes.len()) } {
        0 => Ok(()),
        2 => Err(tr!(
            "请先处理已打开的表格预览。",
            "Finish the current table preview first."
        )
        .into()),
        _ => Err(tr!("无法显示表格预览。", "Could not display the table preview.").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_table_mixed_preview_handoff_does_not_log_the_ocr_text() {
        fn transferable<T: Send + Sync>() {}
        transferable::<RecognizedTable>();
        let document = RecognizedTable(br#"["private",[["secret"]],"sensitive"]"#.to_vec());
        assert_eq!(format!("{document:?}"), "RecognizedTable { .. }");
    }

    #[test]
    fn macos_table_preview_keeps_blank_and_quoted_cells_and_bounds_the_entire_grid() {
        let rows = vec![
            vec![String::new(), "金额".into()],
            vec!["\"小明\"".into(), "001.20".into()],
        ];
        let data = encode(&rows).unwrap();
        assert_eq!(
            serde_json::from_slice::<Vec<Vec<String>>>(&data).unwrap(),
            rows
        );
        for s in ["a\0b", "a\tb", "a\nb", "a\u{2029}b"] {
            assert!(encode(&[vec![s.into()]]).is_none());
        }
        assert!(encode(&[]).is_none());
        assert!(encode(&[vec![]]).is_none());
        assert!(encode(&[rows[0].clone(), vec!["one".into()]]).is_none());
        assert!(encode(&[vec!["x".repeat(4097)]]).is_none());
        assert!(encode(&[vec![String::new(); 17]]).is_none());
        assert!(encode(&vec![vec![String::new()]; 257]).is_none());
        let mut full = vec![vec!["a".repeat(4096), String::new()]; 256];
        assert!(encode(&full).is_some());
        full[255][1].push('1');
        assert!(encode(&full).is_none());
    }
}
