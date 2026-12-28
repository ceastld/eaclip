//! AppKit owns the frozen image and all edits. The view and the exported crop
//! use the same top-left, half-open physical pixel coordinates as RustShot.
use crate::{geometry::Rect, image_tool_geometry::ContentRect};
use std::fmt;

#[repr(C)]
#[derive(Default, Clone, Copy, Debug, PartialEq)]
struct Frame {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[no_mangle]
extern "C" fn rustshot_editor_fit(bounds: Frame, width: u32, height: u32) -> Frame {
    ContentRect {
        x: bounds.x,
        y: bounds.y,
        width: bounds.width,
        height: bounds.height,
    }
    .contain(width, height)
    .map(|r| Frame {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    })
    .unwrap_or_default()
}

#[no_mangle]
extern "C" fn rustshot_editor_crop(
    ax: f64,
    ay: f64,
    bx: f64,
    by: f64,
    width: u32,
    height: u32,
) -> Frame {
    if width > i32::MAX as u32
        || height > i32::MAX as u32
        || ![ax, ay, bx, by].iter().all(|v| v.is_finite())
    {
        return Frame::default();
    }
    let r = Rect::drag(
        (ax.round() as i32, ay.round() as i32),
        (bx.round() as i32, by.round() as i32),
        width,
        height,
    );
    if !r.valid(width, height) {
        return Frame::default();
    }
    Frame {
        x: r.x.into(),
        y: r.y.into(),
        width: r.width.into(),
        height: r.height.into(),
    }
}

unsafe extern "C" {
    fn rustshot_macos_pointer_display() -> u32;
    fn rustshot_macos_editor(bytes: *const u8, length: usize, display: u32) -> i32;
    fn rustshot_macos_editor_open(clipboard: bool) -> i32;
    fn rustshot_macos_editor_active() -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorError {
    InvalidImage,
    NoScreen,
    Busy,
    Unavailable,
}

impl fmt::Display for EditorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidImage => "请使用不超过 64 MB、4000 万像素的静态图片。",
            Self::NoScreen => "显示器已变更，请重试。",
            Self::Busy => "请先完成当前标注或按 Esc 取消。",
            Self::Unavailable => "无法打开标注窗口，请检查图片和访问权限。",
        })
    }
}

fn check(code: i32) -> Result<(), EditorError> {
    Err(match code {
        0 => return Ok(()),
        1 => EditorError::InvalidImage,
        2 => EditorError::NoScreen,
        3 => EditorError::Busy,
        _ => EditorError::Unavailable,
    })
}

/// Resolve the pointer once, before starting the background capture.
pub fn pointer_display() -> Result<u32, EditorError> {
    let id = unsafe { rustshot_macos_pointer_display() };
    (id != 0).then_some(id).ok_or(EditorError::NoScreen)
}

/// Use an explicit display for a full-screen selection, or None to annotate
/// a static image in a normal document window. Caller must run on the UI thread.
pub fn edit(bytes: &[u8], display: Option<u32>) -> Result<(), EditorError> {
    if bytes.is_empty() || display == Some(0) {
        return Err(EditorError::InvalidImage);
    }
    // AppKit copies the buffer before returning and never retains the pointer.
    check(unsafe { rustshot_macos_editor(bytes.as_ptr(), bytes.len(), display.unwrap_or(0)) })
}

pub fn edit_clipboard() -> Result<(), EditorError> {
    check(unsafe { rustshot_macos_editor_open(true) })
}

pub fn open_file() -> Result<(), EditorError> {
    check(unsafe { rustshot_macos_editor_open(false) })
}

/// A document can own an unsaved selection or a pending write. Main thread only.
pub fn is_active() -> bool {
    unsafe { rustshot_macos_editor_active() }
}

#[cfg(feature = "smoke-tests")]
pub fn check_offscreen_canvas() -> i32 {
    unsafe extern "C" {
        fn rustshot_macos_canvas_smoke() -> i32;
    }
    unsafe { rustshot_macos_canvas_smoke() }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" {
        fn rustshot_macos_editor_test() -> bool;
    }

    #[test]
    fn pixel_crop_clamps_reverse_drag_without_losing_bottom_edge() {
        assert_eq!(
            rustshot_editor_crop(400.8, 900., 2.5, -0.1, 512, 384),
            Frame {
                x: 3.,
                y: 0.,
                width: 398.,
                height: 384.
            }
        );
        assert_eq!(rustshot_editor_crop(1., 1., 1., 2., 3, 4), Frame::default());
        assert_eq!(
            rustshot_editor_crop(0., f64::NAN, 2., 2., 3, 4),
            Frame::default()
        );
        let bounds = Frame {
            x: 0.,
            y: 0.,
            width: 500.,
            height: 500.,
        };
        assert_eq!(
            rustshot_editor_fit(bounds, 1000, 600),
            Frame {
                x: 0.,
                y: 100.,
                width: 500.,
                height: 300.
            }
        );
    }

    #[test]
    fn cropped_annotations_preserve_pixels_without_a_window() {
        assert!(unsafe { rustshot_macos_editor_test() });
    }
}
