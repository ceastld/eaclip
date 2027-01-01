//! The split preview and the saved rows use the same integer boundaries as
//! Windows. AppKit owns its input snapshots and encodes one output at a time.
#[path = "image_batch_dimensions.rs"]
mod dimensions;
use crate::{
    image_split::{parse_weights, AxisSplit, SplitOptions, SplitPlan},
    image_tools::ToolLimits,
    save_options::{file_name, FilenameTemplate, SaveFormat, SaveMoment, DATE_FORMATS},
};
use std::ffi::c_char;

const MAX_ITEMS: usize = 128;
const MIB: usize = 1024 * 1024;

// Same layout as ToolSize in macos_image_adjust.h. A zero pair in exact mode
// always rejects the draft, never falls back to the original dimensions.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ExactSize {
    width: u32,
    height: u32,
}

fn exact_size(width: &str, height: &str, count: usize) -> Option<ExactSize> {
    if !(2..=MAX_ITEMS).contains(&count) {
        return None;
    }
    let (width, height) = dimensions::parse_dimensions(width, height).ok()?;
    // Match BatchLimits::max_processed_pixels independently of input size.
    (u64::from(width) * u64::from(height) <= 256_000_000 / count as u64)
        .then_some(ExactSize { width, height })
}

// AppKit supplies two bounded, NUL-terminated UTF-8 field values.
#[cfg(target_os = "macos")]
#[no_mangle]
unsafe extern "C" fn rustshot_batch_exact_size(
    width: *const c_char,
    height: *const c_char,
    count: usize,
) -> ExactSize {
    if width.is_null() || height.is_null() {
        return ExactSize::default();
    }
    let (Ok(width), Ok(height)) = (unsafe {
        (
            std::ffi::CStr::from_ptr(width).to_str(),
            std::ffi::CStr::from_ptr(height).to_str(),
        )
    }) else {
        return ExactSize::default();
    };
    exact_size(width, height, count).unwrap_or_default()
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Piece {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    row: u32,
    column: u32,
}

fn axis(mode: u32, text: &str) -> Option<AxisSplit> {
    let text = text.trim();
    Some(match mode {
        0 => AxisSplit::EqualParts(text.parse().ok()?),
        1 => AxisSplit::Pixels(text.parse().ok()?),
        2 => AxisSplit::Weights(parse_weights(text, MAX_ITEMS).ok()?),
        _ => return None,
    })
}

fn layout(width: u32, height: u32, mode: u32, columns: &str, rows: &str) -> Option<SplitPlan> {
    let options = SplitOptions {
        columns: axis(mode, columns)?,
        rows: axis(mode, rows)?,
    };
    let limits = ToolLimits {
        max_items: MAX_ITEMS,
        ..ToolLimits::default()
    };
    SplitPlan::from_size(width, height, &options, limits, 0)
        .ok()
        .filter(|p| p.len() >= 2)
}

// The caller keeps both UTF-8 strings and the output array alive until return.
#[cfg_attr(target_os = "macos", export_name = "rustshot_adjust_split_plan")]
extern "C" fn plan(
    width: u32,
    height: u32,
    mode: u32,
    columns: *const c_char,
    rows: *const c_char,
    output: *mut Piece,
    capacity: usize,
) -> usize {
    if columns.is_null() || rows.is_null() || output.is_null() {
        return 0;
    }
    let (Ok(columns), Ok(rows)) = (unsafe {
        (
            std::ffi::CStr::from_ptr(columns).to_str(),
            std::ffi::CStr::from_ptr(rows).to_str(),
        )
    }) else {
        return 0;
    };
    let Some(plan) = layout(width, height, mode, columns, rows) else {
        return 0;
    };
    if plan.len() > capacity {
        return 0;
    }
    for index in 0..plan.len() {
        let Some(cell) = plan.piece(index) else {
            return 0;
        };
        unsafe {
            output.add(index).write(Piece {
                x: cell.x,
                y: cell.y,
                width: cell.width,
                height: cell.height,
                row: cell.row as u32 + 1,
                column: cell.column as u32 + 1,
            });
        }
    }
    plan.len()
}

fn valid_inputs(images: impl ExactSizeIterator<Item = usize>) -> bool {
    if !(1..=MAX_ITEMS).contains(&images.len()) {
        return false;
    }
    let mut remaining = 64 * MIB;
    for len in images {
        if len == 0 || len > 32 * MIB || len > remaining {
            return false;
        }
        remaining -= len;
    }
    true
}

// The adjustment window owns the encoded result. Preserve the input limits
// of the destination even when passing a decoded CGImage directly to it.
#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_adjust_handoff_allowed(
    tool: u32,
    width: u32,
    height: u32,
    bytes: usize,
) -> bool {
    let limits = ToolLimits::default();
    let pixels = u64::from(width) * u64::from(height);
    if pixels == 0 || pixels > limits.max_input_pixels || width.max(height) > limits.max_side {
        return false;
    }
    match tool {
        1 => pixels > 1 && valid_inputs([bytes].into_iter()), // split
        2 | 4 => (1..=64 * MIB).contains(&bytes),            // measure or PDF
        3 => (1..=32 * MIB).contains(&bytes),                // barcodes
        _ => false,
    }
}

// This follows BatchPlan::output_path, including the unconditional sequence
// suffix. Snapshots never infer a source name from a title, path or metadata.
fn batch_name(
    rule: &str,
    source: Option<&str>,
    moment: SaveMoment,
    format: SaveFormat,
    (width, height): (u32, u32),
    number: usize,
) -> crate::Result<String> {
    if !(1..=MAX_ITEMS).contains(&number)
        || width == 0
        || height == 0
        || rule.len() > 1024
        || rule.contains(['/', '\\'])
        || rule.chars().any(char::is_control)
    {
        return Err(tr!(
            "请输入不含路径、控制字符且不超过 1024 字节的命名规则。",
            "Use up to 1024 bytes without paths or control characters."
        )
        .into());
    }
    let stem = match source {
        Some(leaf) => {
            let invalid = tr!(
                "原名不可用，请改用模板或序号。",
                "Source name unavailable. Use a template or numbers."
            );
            if leaf.is_empty()
                || leaf.starts_with('.')
                || leaf.contains(['/', '\\', ':'])
                || leaf.chars().any(char::is_control)
            {
                return Err(invalid.into());
            }
            let stem = std::path::Path::new(leaf)
                .file_stem()
                .and_then(std::ffi::OsStr::to_str)
                .ok_or(invalid)?;
            format!("{stem}{rule}")
        }
        None => FilenameTemplate {
            filename_template: rule,
            date_format: DATE_FORMATS[0],
            format,
        }
        .suggested_stem_at(width, height, moment)?,
    };
    let name = file_name(&format!("{stem}_{number:04}"), format)?;
    if name.starts_with('.') || name.len() > 240 {
        return Err(tr!(
            "文件名不能以点开头，含序号和扩展名最多 240 字节。",
            "Avoid a leading dot. The name including number and extension must fit in 240 bytes."
        )
        .into());
    }
    Ok(name)
}

// AppKit owns both UTF-8 inputs and a separate output buffer until return.
// A null source means template mode. An empty suffix is valid.
#[cfg(target_os = "macos")]
#[no_mangle]
unsafe extern "C" fn rustshot_batch_filename(
    input: *const u8,
    len: usize,
    source: *const u8,
    source_len: usize,
    moment: SaveMoment,
    format: u32,
    width: u32,
    height: u32,
    number: usize,
    output: *mut u8,
    capacity: usize,
) -> bool {
    if output.is_null()
        || capacity == 0
        || len > 1024
        || source_len > 1024
        || (input.is_null() && len != 0)
        || (source.is_null() && source_len != 0)
    {
        return false;
    }
    let input = if len == 0 {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(input, len) }
    };
    let Ok(rule) = std::str::from_utf8(input) else {
        return false;
    };
    let leaf = if source.is_null() {
        None
    } else {
        let bytes = unsafe { std::slice::from_raw_parts(source, source_len) };
        let Ok(name) = std::str::from_utf8(bytes) else {
            return false;
        };
        Some(name)
    };
    let format = match format {
        0 => SaveFormat::Png,
        1 => SaveFormat::Jpeg,
        2 | 3 => SaveFormat::Webp,
        _ => return false,
    };
    let (valid, text) = match batch_name(rule, leaf, moment, format, (width, height), number) {
        Ok(name) => (true, name),
        Err(error) => (false, error.to_string()),
    };
    if text.len() >= capacity {
        return false;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(text.as_ptr(), output, text.len());
        output.add(text.len()).write(0);
    }
    valid
}

#[cfg(target_os = "macos")]
type Planner =
    extern "C" fn(u32, u32, u32, *const c_char, *const c_char, *mut Piece, usize) -> usize;

#[cfg(target_os = "macos")]
#[repr(C)]
struct Part {
    bytes: *const u8,
    len: usize,
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn rustshot_batch_open(
        parts: *const Part,
        count: usize,
        planner: Planner,
        leaves: *const std::ffi::c_void,
    ) -> i32;
    fn rustshot_batch_busy() -> bool;
    #[cfg(test)]
    fn rustshot_batch_test(planner: Planner) -> i32;
    #[cfg(test)]
    fn rustshot_batch_sharpen_test() -> i32;
    #[cfg(test)]
    fn rustshot_batch_edits_test() -> i32;
    #[cfg(test)]
    fn rustshot_batch_naming_test() -> i32;
    #[cfg(test)]
    fn rustshot_batch_exact_test() -> i32;
    #[cfg(test)]
    fn rustshot_batch_webp_test() -> i32;
}

#[cfg(target_os = "macos")]
pub fn is_busy() -> bool {
    unsafe { rustshot_batch_busy() }
}

/// One input opens Split. A selection of 2–128 opens ordered batch export.
#[cfg(target_os = "macos")]
pub fn open(images: &[Vec<u8>]) -> Result<(), String> {
    unsafe { open_with_names(images, std::ptr::null()) }
}

/// The gallery retains its immutable NSArray of base names until this call
/// returns. AppKit copies it synchronously. History passes a null pointer.
#[cfg(target_os = "macos")]
pub(crate) unsafe fn open_with_names(
    images: &[Vec<u8>],
    leaves: *const std::ffi::c_void,
) -> Result<(), String> {
    if !valid_inputs(images.iter().map(Vec::len)) {
        return Err(tr!(
            "请选择 1 至 128 张静态图片，每张最多 32 MiB，合计最多 64 MiB。",
            "Choose 1–128 still images, up to 32 MiB each and 64 MiB in total."
        )
        .into());
    }
    let parts = images
        .iter()
        .map(|image| Part {
            bytes: image.as_ptr(),
            len: image.len(),
        })
        .collect::<Vec<_>>();
    match unsafe { rustshot_batch_open(parts.as_ptr(), parts.len(), plan, leaves) } {
        0 => Ok(()),
        1 => Err(tr!(
            "请在主线程打开图片导出窗口。",
            "Open image export on the main thread."
        )
        .into()),
        2 => Err(tr!(
            "已有图片分割或批量导出任务。",
            "An image split or batch export is in progress."
        )
        .into()),
        _ => Err(tr!("无法打开图片导出窗口。", "Could not open image export.").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_adjust_handoff_enforces_tool_budgets_and_oriented_split_axes() {
        let allowed = rustshot_adjust_handoff_allowed;
        for tool in 1..=4 {
            let cap = if tool == 1 || tool == 3 { 32 * MIB } else { 64 * MIB };
            assert!(allowed(tool, 8_000, 4_000, cap));
            assert!(!allowed(tool, 8_000, 4_000, cap + 1));
            assert!(!allowed(tool, 8_000, 4_001, cap));
            assert!(!allowed(tool, 65_536, 1, 1));
            assert!(!allowed(tool, 1, 0, 1));
            assert!(!allowed(tool, 1, 2, 0));
        }
        assert!(!allowed(1, 1, 1, 1));
        assert!(allowed(2, 1, 1, 1));
        assert!(!allowed(0, 1, 2, 1));
        assert!(!allowed(5, 1, 2, 1));
        let mut output = [Piece::default(); 2];
        assert_eq!(
            plan(1, 40, 0, c"1".as_ptr(), c"2".as_ptr(), output.as_mut_ptr(), 2),
            2
        );
        let part = output[1];
        assert_eq!((part.x, part.y, part.width, part.height), (0, 20, 1, 20));
    }

    #[test]
    fn macos_batch_exact_dimensions_share_limits_and_check_total_pixels() {
        for (width, height, count) in [
            (1024, 768, 128),
            (1920, 1080, 123),
            (65_535, 1, 2),
            (8000, 4000, 8),
            (901, 603, 5),
        ] {
            assert_eq!(
                exact_size(&format!(" {width} "), &height.to_string(), count),
                Some(ExactSize { width, height })
            );
        }
        for (width, height, count) in [
            ("1920", "1080", 124),
            ("8000", "4000", 9),
            ("8000", "4001", 2),
            ("1", "65536", 2),
            ("4294967296", "1", 2),
            ("-3", "1", 2),
            (" ", "1", 2),
            ("1", "0", 2),
            ("4.5", "2", 2),
            ("1", "12\0px", 2),
            ("1", "1", 0),
            ("1", "1", 1),
            ("1", "1", 129),
            ("1", "1", usize::MAX),
        ] {
            assert_eq!(exact_size(width, height, count), None);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_batch_exact_export_matches_preview_names_and_watermark() {
        assert_eq!(unsafe { rustshot_batch_exact_test() }, 0);
    }

    #[test]
    fn macos_batch_naming_uses_shared_templates_and_verified_source_leaves() {
        let moment = SaveMoment {
            year: 2026,
            month: 2,
            day: 3,
            hour: 4,
            minute: 5,
            second: 6,
            millisecond: 7,
        };
        let name = |rule: &str, source: Option<&str>, i| {
            batch_name(rule, source, moment, SaveFormat::Jpeg, (240, 360), i)
        };
        assert_eq!(
            name("青屿_{date}_{time}_{width}x{height}", None, 1).unwrap(),
            "青屿_20260203_040506007_240x360_0001.jpg"
        );
        assert_eq!(
            name("{date:yyyy-MM-dd}", None, 128).unwrap(),
            "2026-02-03_0128.jpg"
        );
        for i in [1, 2] {
            assert_eq!(
                name("_成品", Some("海报 A.v2.PNG"), i).unwrap(),
                format!("海报 A.v2_成品_{i:04}.jpg")
            );
        }
        assert_eq!(
            name("", Some("海报{date}.png"), 12).unwrap(),
            "海报{date}_0012.jpg"
        );
        for leaf in ["", "a/b.jpg", "../a.png", ".hidden", "a\\b.png", "a:\0"] {
            assert!(name("", Some(leaf), 1).is_err());
        }
        for rule in [
            "",
            "..",
            ".secret",
            "/test",
            "a/b",
            "x\\y",
            "a\0b",
            "a\nb",
            "{unknown}",
            "{date",
        ] {
            assert!(name(rule, None, 1).is_err());
        }
        assert!(name("/file", Some("a.png"), 1).is_err());
        assert!(name(&"图".repeat(78), None, 1).is_err());
        assert!(name("photo", None, 0).is_err());
        assert!(name("photo", None, MAX_ITEMS + 1).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_batch_naming_preview_matches_files_and_cleans_up() {
        assert_eq!(unsafe { rustshot_batch_naming_test() }, 0);
        println!(
            "macos_batch_naming: preview, export, exclusive publication and cancellation passed"
        );
    }

    #[test]
    fn macos_split_shares_rounding_ratios_pixel_remainders_and_refuses_empty_cells() {
        let mut cells = [Piece::default(); 6];
        assert_eq!(
            plan(7, 5, 0, c"3".as_ptr(), c"2".as_ptr(), cells.as_mut_ptr(), 5),
            0
        );
        assert_eq!(cells[0], Piece::default());
        assert_eq!(
            plan(7, 5, 0, c"3".as_ptr(), c"2".as_ptr(), cells.as_mut_ptr(), 6),
            6
        );
        assert_eq!(
            cells[5],
            Piece {
                x: 4,
                y: 2,
                width: 3,
                height: 3,
                row: 2,
                column: 3
            }
        );
        assert_eq!(cells.iter().map(|p| p.width * p.height).sum::<u32>(), 35);
        assert_eq!(
            layout(7, 5, 1, "3", "5").unwrap().piece(2).unwrap().width,
            1
        );
        assert_eq!(
            layout(7, 5, 2, "1:2", "1，1")
                .unwrap()
                .piece(3)
                .unwrap()
                .width,
            5
        );
        for (mode, x, y) in [
            (0, "0", "1"),
            (0, "9", "1"),
            (1, "0", "1"),
            (2, "1:99", "1"),
            (2, "1::2", "1"),
            (3, "2", "1"),
        ] {
            assert!(layout(7, 5, mode, x, y).is_none());
        }
        assert!(layout(10, 10, 0, "1", "1").is_none());
        assert!(layout(15, 10, 0, "15", "10").is_none());
        assert!(layout(10_000, 10_000, 0, "2", "2").is_none());
        assert!(valid_inputs([32 * MIB, 32 * MIB].into_iter()));
        assert!(valid_inputs(std::iter::repeat_n(1, 128)));
        assert!(!valid_inputs(std::iter::repeat_n(1, 129)));
        assert!(!valid_inputs([32 * MIB, 32 * MIB, 1].into_iter()));
        assert!(!valid_inputs([0, 1].into_iter()));
        assert!(!valid_inputs([usize::MAX].into_iter()));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_batch_and_split_preserve_order_edges_alpha_and_exclusive_publication() {
        assert_eq!(unsafe { rustshot_batch_test(plan) }, 0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_sharpen_single_and_batch_previews_match_encoded_pixels() {
        assert_eq!(unsafe { rustshot_batch_sharpen_test() }, 0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_batch_rotations_flips_and_color_match_preview_before_watermark() {
        assert_eq!(unsafe { rustshot_batch_edits_test() }, 0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_webp_batch_preview_split_names_and_atomic_publication() {
        assert_eq!(unsafe { rustshot_batch_webp_test() }, 0);
    }
}
