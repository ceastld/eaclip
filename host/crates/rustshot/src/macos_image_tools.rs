//! Geometry is calculated once in physical pixels. ImageIO handles the
//! orientation-aware decode and PNG/JPEG encoding. GIFs use the shared
//! bounded palette encoder on the same background queue.
use crate::{
    image_collage::{CollageAlignment, CollageDirection, CollageOptions, CollagePlan, CollageSizing},
    image_tool_geometry::ContentRect,
    image_tools::ToolLimits,
};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageToolsError {
    MainThread,
    Busy,
    Selection,
    Unavailable,
}

impl fmt::Display for ImageToolsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::MainThread => tr!("请在主线程打开图片工具。", "Open image tools on the main thread."),
            Self::Busy => tr!("图片工具正在运行。", "Image tools are already running."),
            Self::Selection => tr!("请检查所选静态图片的数量和大小，合计不超过 64 MiB。",
                "Check the number and size of the selected still images. The total limit is 64 MiB."),
            Self::Unavailable => tr!("无法打开图片工具。", "Could not open image tools."),
        })
    }
}
impl std::error::Error for ImageToolsError {}

#[repr(C)]
#[derive(Clone, Copy)]
struct Limits {
    items: usize,
    pixels: u64,
    side: u32,
}

// Match image_tools::ToolLimits. Its Windows image/save types are not needed
// for the Mac layout or for ImageIO's preflight.
const LIMITS: Limits = Limits {
    items: 4096,
    pixels: 32_000_000,
    side: 65_535,
};

// PDF decodes one page at a time. The native decoder independently caps
// each page at the same 32 MP as the collage input.
const PDF_LIMITS: Limits = Limits {
    items: 128,
    pixels: 256_000_000,
    side: LIMITS.side,
};

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Size {
    width: u32,
    height: u32,
}

impl Size {
    fn pixels(self) -> Option<u64> {
        let pixels = u64::from(self.width) * u64::from(self.height);
        (pixels > 0 && pixels <= LIMITS.pixels && self.width.max(self.height) <= LIMITS.side)
            .then_some(pixels)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct Placement {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

const VERTICAL: u32 = 0;
const HORIZONTAL: u32 = 1;
const GRID: u32 = 2;
const LONG: u32 = 3;
const GIF: u32 = 4;
const PDF: u32 = 5;

fn plan_sized(
    input: &[Size],
    mode: u32,
    columns: usize,
    gap: u32,
    sizing: u32,
    alignment: u32,
    output: &mut [Placement],
) -> Option<Size> {
    if input.len() < 2 || input.len() > LIMITS.items || output.len() != input.len() {
        return None;
    }
    let mut pixels = 0;
    let mut widest = 0;
    let mut tallest = 0;
    let mut narrowest = u32::MAX;
    for &size in input {
        pixels += size.pixels()?;
        if pixels > LIMITS.pixels {
            return None;
        }
        widest = widest.max(size.width);
        tallest = tallest.max(size.height);
        narrowest = narrowest.min(size.width);
    }

    if mode == GIF {
        let canvas = Size {
            width: widest,
            height: tallest,
        };
        if canvas.pixels()?.checked_mul(input.len() as u64)? > LIMITS.pixels {
            return None;
        }
        let frame = ContentRect {
            x: 0.,
            y: 0.,
            width: widest.into(),
            height: tallest.into(),
        };
        for (size, dst) in input.iter().zip(output.iter_mut()) {
            let fit = frame.contain(size.width, size.height)?;
            let width = (fit.width.round() as u32).clamp(1, widest);
            let height = (fit.height.round() as u32).clamp(1, tallest);
            *dst = Placement {
                x: (widest - width) / 2,
                y: (tallest - height) / 2,
                width,
                height,
            };
        }
        return Some(canvas);
    }

    let direction = match mode {
        VERTICAL | LONG => CollageDirection::Vertical,
        HORIZONTAL => CollageDirection::Horizontal,
        GRID => CollageDirection::Grid { columns: columns.try_into().ok()? },
        _ => return None,
    };
    let sizing = match (mode, sizing) {
        (LONG, 0) => CollageSizing::EqualWidth(narrowest),
        (LONG, _) => return None,
        (_, 0) => CollageSizing::Original,
        (_, 1) => CollageSizing::EqualWidth(720),
        (_, 2) => CollageSizing::EqualHeight(480),
        _ => return None,
    };
    let alignment = match alignment {
        0 => CollageAlignment::Center,
        1 => CollageAlignment::Start,
        2 => CollageAlignment::End,
        _ => return None,
    };
    let plan = CollagePlan::from_dimensions(
        input.iter().map(|s| Ok((s.width, s.height))),
        CollageOptions { direction, sizing, gap, alignment, ..Default::default() },
        ToolLimits::default(),
    )
    .ok()?;
    for (dst, cell) in output.iter_mut().zip(plan.placements()) {
        *dst = Placement {
            x: cell.x,
            y: cell.y,
            width: cell.width,
            height: cell.height,
        };
    }
    let (width, height) = plan.size();
    Some(Size { width, height })
}

type Planner =
    unsafe extern "C" fn(*const Size, usize, u32, u32, u32, u32, u32, *mut Placement, *mut Size) -> bool;

unsafe extern "C" fn layout(
    input: *const Size,
    count: usize,
    mode: u32,
    columns: u32,
    gap: u32,
    sizing: u32,
    alignment: u32,
    output: *mut Placement,
    canvas: *mut Size,
) -> bool {
    if count < 2 || count > LIMITS.items || input.is_null() || output.is_null() || canvas.is_null()
    {
        return false;
    }
    // Native code supplies separate, initialized arrays with exactly count
    // entries. They are borrowed only during this synchronous callback.
    let input = unsafe { std::slice::from_raw_parts(input, count) };
    let output = unsafe { std::slice::from_raw_parts_mut(output, count) };
    let Some(size) = plan_sized(input, mode, columns as usize, gap, sizing, alignment, output) else {
        return false;
    };
    unsafe { canvas.write(size) };
    true
}

#[repr(C)]
struct ImagePart {
    bytes: *const u8,
    len: usize,
}

unsafe extern "C" {
    fn rustshot_image_tools_open(planner: Planner, limits: Limits, pdf: bool) -> i32;
    fn rustshot_image_tools_adjust(limits: Limits, bytes: *const u8, len: usize) -> i32;
    fn rustshot_image_tools_history(
        planner: Planner,
        limits: Limits,
        parts: *const ImagePart,
        count: usize,
        initial_mode: u32,
    ) -> i32;
    fn rustshot_image_tools_busy() -> bool;
    #[cfg(all(test, target_os = "macos"))]
    fn rustshot_image_tools_fixture(planner: Planner, limits: Limits) -> i32;
    #[cfg(all(test, target_os = "macos"))]
    fn rustshot_image_adjust_fixture(limits: Limits) -> i32;
    #[cfg(all(test, target_os = "macos"))]
    fn rustshot_image_adjust_webp_fixture(limits: Limits) -> i32;
}

/// Present the picker, order controls and export dialog from the main thread.
pub fn open() -> Result<(), ImageToolsError> {
    check(unsafe { rustshot_image_tools_open(layout, LIMITS, false) })
}

pub fn open_pdf() -> Result<(), ImageToolsError> {
    check(unsafe { rustshot_image_tools_open(layout, PDF_LIMITS, true) })
}

/// Pick one local still image and adjust a new copy on the application main thread.
pub fn open_adjust() -> Result<(), ImageToolsError> {
    check(unsafe { rustshot_image_tools_adjust(LIMITS, std::ptr::null(), 0) })
}

/// Adjust a managed history or favorite snapshot, without opening its original
/// path. The native side copies the encoded bytes before returning.
pub fn adjust_image(bytes: &[u8]) -> Result<(), ImageToolsError> {
    if !(1..=64 * 1024 * 1024).contains(&bytes.len()) {
        return Err(ImageToolsError::Selection);
    }
    check(unsafe { rustshot_image_tools_adjust(LIMITS, bytes.as_ptr(), bytes.len()) })
}

fn check(status: i32) -> Result<(), ImageToolsError> {
    match status {
        0 => Ok(()),
        1 => Err(ImageToolsError::MainThread),
        2 => Err(ImageToolsError::Busy),
        _ => Err(ImageToolsError::Unavailable),
    }
}

fn valid_inputs(lengths: impl ExactSizeIterator<Item = usize>, pdf: bool) -> bool {
    let allowed = if pdf {
        1..=PDF_LIMITS.items
    } else {
        2..=LIMITS.items
    };
    if !allowed.contains(&lengths.len()) {
        return false;
    }
    let mut remaining = 64usize * 1024 * 1024;
    for size in lengths {
        if size == 0 || size > remaining {
            return false;
        }
        remaining -= size;
    }
    true
}

/// The caller holds a validated list ticket. AppKit copies each snapshot
/// synchronously and decodes thumbnails on a worker before displaying a panel.
pub fn open_images(images: &[Vec<u8>]) -> Result<(), ImageToolsError> {
    present_images(images, VERTICAL)
}

/// Same ordered, in-memory selection as Combine, with GIF preselected.
pub(crate) fn make_gif(images: &[Vec<u8>]) -> Result<(), ImageToolsError> {
    present_images(images, GIF)
}

pub fn images_to_pdf(images: &[Vec<u8>]) -> Result<(), ImageToolsError> {
    present_images(images, PDF)
}

fn present_images(images: &[Vec<u8>], initial_mode: u32) -> Result<(), ImageToolsError> {
    let pdf = initial_mode == PDF;
    if !valid_inputs(images.iter().map(Vec::len), pdf) {
        return Err(ImageToolsError::Selection);
    }
    let inputs = images
        .iter()
        .map(|data| ImagePart {
            bytes: data.as_ptr(),
            len: data.len(),
        })
        .collect::<Vec<_>>();
    let limits = if pdf { PDF_LIMITS } else { LIMITS };
    check(unsafe {
        rustshot_image_tools_history(layout, limits, inputs.as_ptr(), inputs.len(), initial_mode)
    })
}

pub fn is_busy() -> bool {
    unsafe { rustshot_image_tools_busy() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_image_inputs_respect_encoded_and_item_limits() {
        fn history_size_ok(lengths: impl ExactSizeIterator<Item = usize>) -> bool {
            valid_inputs(lengths, false)
        }
        let max = 64usize * 1024 * 1024;
        assert!(history_size_ok([1, max - 1].into_iter()));
        assert!(!history_size_ok([1, max].into_iter()));
        assert!(!history_size_ok([1, usize::MAX].into_iter()));
        assert!(!history_size_ok([1, 0].into_iter()));
        assert!(!history_size_ok([1].into_iter()));
        assert!(history_size_ok(std::iter::repeat_n(1, LIMITS.items)));
        assert!(!history_size_ok(std::iter::repeat_n(1, LIMITS.items + 1)));
    }

    #[test]
    fn pdf_accepts_a_single_image_and_bounds_ordered_pages() {
        assert!(!valid_inputs(std::iter::empty(), true));
        assert!(valid_inputs([1].into_iter(), true));
        assert!(valid_inputs(std::iter::repeat_n(1, 128), true));
        assert!(!valid_inputs(std::iter::repeat_n(1, 129), true));
        assert!(!valid_inputs([0].into_iter(), true));
        assert!(!valid_inputs([64 * 1024 * 1024, 1].into_iter(), true));
    }

    const fn size(width: u32, height: u32) -> Size {
        Size { width, height }
    }

    fn plan(input: &[Size], mode: u32, columns: usize, gap: u32, output: &mut [Placement]) -> Option<Size> {
        plan_sized(input, mode, columns, gap, 0, 0, output)
    }

    #[test]
    fn macos_collage_sizing_preserves_long_images_and_rejects_bad_controls() {
        let sizes = [size(3, 2), size(1, 3)];
        let mut out = [Placement::default(); 2];
        assert_eq!(plan_sized(&sizes, VERTICAL, 1, 8, 1, 1, &mut out), Some(size(720, 2648)));
        assert_eq!(plan_sized(&sizes, HORIZONTAL, 1, 8, 2, 2, &mut out), Some(size(888, 480)));
        assert_eq!(out[1].x, 728);
        assert_eq!(plan_sized(&sizes, LONG, 1, 0, 0, 0, &mut out), Some(size(1, 4)));
        assert!(plan_sized(&sizes, LONG, 1, 0, 1, 0, &mut out).is_none());
        assert!(plan_sized(&sizes, VERTICAL, 1, 0, 9, 0, &mut out).is_none());
        assert!(plan_sized(&sizes, GRID, 2, 0, 0, 9, &mut out).is_none());
    }

    #[test]
    fn preserves_order_and_centers_nonuniform_cells() {
        let sizes = [size(3, 1), size(2, 5), size(1, 3)];
        let mut cells = [Placement::default(); 3];
        assert_eq!(plan(&sizes, GRID, 2, 1, &mut cells), Some(size(6, 9)));
        assert_eq!(cells.map(|p| (p.x, p.y)), [(0, 2), (4, 0), (1, 6)]);
        assert_eq!(plan(&sizes, HORIZONTAL, 2, 0, &mut cells), Some(size(6, 5)));
        assert_eq!(plan(&sizes, VERTICAL, 2, 0, &mut cells), Some(size(3, 9)));
        assert_eq!(plan(&sizes, LONG, 2, 0, &mut cells), Some(size(1, 7)));
        assert_eq!(plan(&sizes, GIF, 2, 0, &mut cells), Some(size(3, 5)));
        assert_eq!(cells[0].y, 2);
    }

    #[test]
    fn rejects_oversized_sources_canvas_and_animation_before_rendering() {
        let mut cells = [Placement::default(); 2];
        let tiny = [size(1, 1); 2];
        assert!(plan(&tiny, GRID, 0, 0, &mut cells).is_none());
        assert!(plan(&tiny, VERTICAL, 1, u32::MAX, &mut cells).is_none());
        assert!(plan(&[size(4000, 4001); 2], LONG, 0, 0, &mut cells).is_none());
        assert!(plan(&[size(1, 40_000); 2], VERTICAL, 0, 0, &mut cells).is_none());
        let wide_tall = [size(5000, 1), size(1, 5000)];
        assert!(plan(&wide_tall, GIF, 1, 0, &mut cells).is_none());
        assert!(plan(&wide_tall, HORIZONTAL, 1, 0, &mut cells).is_some());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn synthetic_images_export_ordered_pdf_pages_png_and_animated_gif() {
        assert_eq!(unsafe { rustshot_image_tools_fixture(layout, LIMITS) }, 0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn adjustment_renders_and_saves_verified_copies_without_ui() {
        assert_eq!(adjust_image(&[]), Err(ImageToolsError::Selection));
        assert_eq!(unsafe { rustshot_image_adjust_fixture(LIMITS) }, 0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_webp_adjustment_preview_saves_verified_bytes_without_ui() {
        assert_eq!(unsafe { rustshot_image_adjust_webp_fixture(LIMITS) }, 0);
    }
}
