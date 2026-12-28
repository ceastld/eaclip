//! AppKit owns the frozen image and all edits. The view and the exported crop
//! use the same top-left, half-open physical pixel coordinates as RustShot.
use crate::{geometry::Rect, image_tool_geometry::ContentRect};
use std::{ffi::c_void, fmt};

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

type ByteSink = unsafe extern "C" fn(*mut c_void, *const u8, usize);

unsafe extern "C" fn copy_bytes(ctx: *mut c_void, bytes: *const u8, len: usize) {
    let result = unsafe { &mut *ctx.cast::<Vec<u8>>() };
    if !bytes.is_null() && len <= 1024 * 1024 && result.try_reserve_exact(len).is_ok() {
        result.extend_from_slice(unsafe { std::slice::from_raw_parts(bytes, len) });
    }
}

unsafe extern "C" {
    fn rustshot_macos_recognize_text(
        bytes: *const u8,
        length: usize,
        ctx: *mut c_void,
        sink: ByteSink,
    ) -> i32;
    fn rustshot_macos_pointer_display() -> u32;
    fn rustshot_macos_editor(bytes: *const u8, length: usize, display: u32) -> i32;
    fn rustshot_macos_editor_open(clipboard: bool) -> i32;
    fn rustshot_macos_multiscreen() -> i32;
    fn rustshot_quick_save_install(root: *const u8, len: usize) -> i32;
    fn rustshot_quick_save_choose() -> i32;
    fn rustshot_macos_quick_region(bytes: *const u8, length: usize, display: u32) -> i32;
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

/// Start only after the user has explicitly requested all displays.
pub fn capture_multiscreen() -> Result<(), EditorError> {
    check(unsafe { rustshot_macos_multiscreen() })
}

/// Bind the folder preference only in an interactive desktop session.
pub fn install_quick_save(root: &std::path::Path) -> Result<(), String> {
    use std::os::unix::ffi::OsStrExt;
    let bytes = root.as_os_str().as_bytes();
    if !root.is_absolute() || root.parent().is_none() || bytes.contains(&0) {
        return Err("快速保存需要有效的本地数据目录。".into());
    }
    match unsafe { rustshot_quick_save_install(bytes.as_ptr(), bytes.len()) } {
        0 => Ok(()),
        3 => Err("快速保存已绑定其他数据目录。".into()),
        _ => Err("当前数据目录无法启用快速保存。".into()),
    }
}

pub fn choose_quick_save_folder() -> Result<(), String> {
    match unsafe { rustshot_quick_save_choose() } {
        0 => Ok(()),
        3 => Err("请先完成当前的目录选择。".into()),
        _ => Err("无法设置快速保存目录，请检查保存权限。".into()),
    }
}

pub fn quick_region(bytes: &[u8], display: u32) -> Result<(), EditorError> {
    if bytes.is_empty() || display == 0 {
        return Err(EditorError::InvalidImage);
    }
    check(unsafe { rustshot_macos_quick_region(bytes.as_ptr(), bytes.len(), display) })
}

pub fn edit_clipboard() -> Result<(), EditorError> {
    check(unsafe { rustshot_macos_editor_open(true) })
}

/// Local Vision OCR on a worker thread. The caller must check the original
/// history or favorites ticket again before presenting the draft.
pub fn recognize_text(bytes: &[u8]) -> Result<String, String> {
    let text = read_text(bytes)?;
    if text.is_empty() {
        return Err("图片中没有识别到文字。".into());
    }
    Ok(text)
}

/// Only a successful Vision request may cache a negative result. Missing
/// engines, corrupt images and interrupted requests must remain retryable.
pub fn recognize_for_index(bytes: &[u8]) -> Option<String> {
    read_text(bytes).ok().map(index_prefix)
}

fn index_prefix(mut text: String) -> String {
    // Match the shared database ceiling without splitting a Unicode scalar.
    let mut limit = 64 * 1024;
    if text.len() > limit {
        while !text.is_char_boundary(limit) {
            limit -= 1;
        }
        text.truncate(limit);
    }
    text
}

fn read_text(bytes: &[u8]) -> Result<String, String> {
    let mut text = Vec::<u8>::new();
    // Both buffers live through the synchronous call. The native method
    // copies its input and calls the sink once before returning on success.
    let code = unsafe {
        rustshot_macos_recognize_text(
            bytes.as_ptr(),
            bytes.len(),
            std::ptr::from_mut(&mut text).cast(),
            copy_bytes,
        )
    };
    vision_result(code, text)
}

fn vision_result(code: i32, text: Vec<u8>) -> Result<String, String> {
    match code {
        0 if !text.is_empty() => String::from_utf8(text).map_err(|_| "无法读取识别结果。".into()),
        1 => Err(EditorError::InvalidImage.to_string()),
        2 => Ok(String::new()),
        3 => Err("识别内容超过 102400 个字符，请裁剪后再试。".into()),
        _ => Err("无法识别这张图片，请裁剪或缩小后再试。".into()),
    }
}

#[cfg(feature = "smoke-tests")]
pub fn sample_text_png(list: bool) -> Vec<u8> {
    unsafe extern "C" {
        fn rustshot_ocr_fixture(ctx: *mut c_void, sink: ByteSink, list: bool) -> bool;
    }
    let mut image = Vec::new();
    assert!(unsafe {
        rustshot_ocr_fixture(std::ptr::from_mut(&mut image).cast(), copy_bytes, list)
    });
    image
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
        fn rustshot_quick_save_test() -> bool;
    }

    #[test]
    fn quick_save_keeps_existing_files_and_rejects_unsafe_destinations() {
        assert!(install_quick_save(std::path::Path::new("./relative")).is_err());
        assert!(unsafe { rustshot_quick_save_test() });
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

    #[test]
    fn vision_index_distinguishes_blank_text_and_failed_requests() {
        assert_eq!(
            vision_result(0, "测试".as_bytes().to_vec()).unwrap(),
            "测试"
        );
        assert_eq!(vision_result(2, Vec::new()).unwrap(), "");
        for code in [0, 1, 3, 4] {
            assert!(vision_result(code, Vec::new()).is_err());
        }
        assert!(vision_result(0, vec![0xff]).is_err());
        assert!(recognize_for_index(b"corrupt").is_none());
        let long = "文字".repeat(11000);
        assert_eq!(index_prefix(long.clone()), &long[..65535]);
    }
}
