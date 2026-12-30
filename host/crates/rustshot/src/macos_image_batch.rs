//! The split preview and the saved rows use the same integer boundaries as
//! Windows. AppKit owns its input snapshots and encodes one output at a time.
use crate::{
    image_split::{parse_weights, AxisSplit, SplitOptions, SplitPlan},
    image_tools::ToolLimits,
};
use std::ffi::c_char;

const MAX_ITEMS: usize = 128;
const MIB: usize = 1024 * 1024;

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
    fn rustshot_batch_open(parts: *const Part, count: usize, planner: Planner) -> i32;
    fn rustshot_batch_busy() -> bool;
    #[cfg(test)]
    fn rustshot_batch_test(planner: Planner) -> i32;
    #[cfg(test)]
    fn rustshot_batch_sharpen_test() -> i32;
    #[cfg(test)]
    fn rustshot_batch_edits_test() -> i32;
}

#[cfg(target_os = "macos")]
pub fn is_busy() -> bool {
    unsafe { rustshot_batch_busy() }
}

/// One input opens Split. A selection of 2–128 opens ordered batch export.
#[cfg(target_os = "macos")]
pub fn open(images: &[Vec<u8>]) -> Result<(), String> {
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
    match unsafe { rustshot_batch_open(parts.as_ptr(), parts.len(), plan) } {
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
}
