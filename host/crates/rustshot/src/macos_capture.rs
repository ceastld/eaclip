//! Single-display ScreenCaptureKit snapshots. Run blocking calls on a worker,
//! with the main thread free to process the system's events.
use std::{
    ffi::c_void,
    fmt,
    sync::atomic::{AtomicUsize, Ordering},
};

/// The origin is in desktop points. Width and height are output pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Display {
    pub id: u32,
    pub is_main: bool,
    pub x: f64,
    pub y: f64,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptureError {
    Unsupported,
    MainThread,
    PermissionDenied,
    NoDisplays,
    DisplayNotFound,
    Timeout,
    InvalidSize,
    CaptureFailed,
    EncodingFailed,
    ClipboardChanged,
    ClipboardUnavailable,
    InvalidPng,
    ClipboardWriteFailed,
    ClipboardMainThread,
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unsupported => tr!(
                "截图需要 macOS 14 或更高版本。",
                "Screen capture requires macOS 14 or later."
            ),
            Self::MainThread => tr!(
                "请从后台线程调用截图服务。",
                "Start screen capture on a background thread."
            ),
            Self::PermissionDenied => tr!(
                "请在系统设置的“隐私与安全性”中允许此应用录制屏幕。",
                "Allow this app to record the screen in System Settings > Privacy & Security."
            ),
            Self::NoDisplays => tr!("没有可用的显示器。", "No displays are available."),
            Self::DisplayNotFound => tr!(
                "所选显示器已断开，请重新选择。",
                "The selected display was disconnected. Choose another display."
            ),
            Self::Timeout => tr!(
                "等待屏幕截图超时，请重试。",
                "Screen capture timed out. Try again."
            ),
            Self::InvalidSize => tr!(
                "无法确定显示器的像素尺寸。",
                "Could not determine the display resolution."
            ),
            Self::CaptureFailed => tr!(
                "ScreenCaptureKit 无法读取屏幕内容。",
                "ScreenCaptureKit could not read the screen."
            ),
            Self::EncodingFailed => tr!(
                "无法将屏幕截图编码为 PNG。",
                "Could not encode the screenshot as PNG."
            ),
            Self::ClipboardChanged => tr!(
                "截图期间剪贴板已更新，已取消复制。",
                "Copy canceled because the clipboard changed during capture."
            ),
            Self::ClipboardUnavailable => tr!(
                "无法连接到 macOS 剪贴板服务。",
                "Could not connect to the macOS clipboard service."
            ),
            Self::InvalidPng => tr!(
                "截图的 PNG 数据无效。",
                "The screenshot contains invalid PNG data."
            ),
            Self::ClipboardWriteFailed => tr!(
                "未能把截图写入剪贴板。",
                "Could not copy the screenshot to the clipboard."
            ),
            Self::ClipboardMainThread => tr!(
                "请在主线程上访问系统剪贴板。",
                "Access the system clipboard on the main thread."
            ),
        })
    }
}

impl std::error::Error for CaptureError {}

fn check(status: i32) -> Result<(), CaptureError> {
    Err(match status {
        0 => return Ok(()),
        1 => CaptureError::Unsupported,
        2 => CaptureError::MainThread,
        3 => CaptureError::PermissionDenied,
        4 => CaptureError::NoDisplays,
        5 => CaptureError::DisplayNotFound,
        6 => CaptureError::Timeout,
        7 => CaptureError::InvalidSize,
        9 => CaptureError::EncodingFailed,
        10 => CaptureError::ClipboardChanged,
        11 => CaptureError::ClipboardUnavailable,
        12 => CaptureError::InvalidPng,
        13 => CaptureError::ClipboardWriteFailed,
        14 => CaptureError::ClipboardMainThread,
        _ => CaptureError::CaptureFailed,
    })
}

unsafe extern "C" {
    fn rustshot_capture_idle_on_main() -> bool;
    fn rustshot_multiscreen_idle() -> bool;
    fn rustshot_scroll_idle() -> bool;
    fn rustshot_movie_idle() -> bool;
    fn rustshot_pins_idle() -> bool;
    fn rustshot_gallery_idle() -> bool;
    fn rustshot_gallery_media_idle() -> bool;
    fn rustshot_inspector_idle() -> bool;
    fn rustshot_macos_permission(request: bool) -> bool;
    fn rustshot_macos_read(
        requested: u32,
        output: *mut c_void,
        list: Option<unsafe extern "C" fn(*mut c_void, Display)>,
        image: Option<unsafe extern "C" fn(*mut c_void, *const u8, usize)>,
    ) -> i32;
    fn rustshot_macos_clipboard_version(version: *mut i64) -> i32;
    fn rustshot_macos_copy_png(bytes: *const u8, length: usize, expected: i64) -> i32;
    #[cfg(test)]
    fn rustshot_macos_pixels(points: f64, scale: f64) -> u32;
    #[cfg(test)]
    fn rustshot_macos_private_roundtrip() -> i32;
}

// Explicit recognition can run on a host worker before the user sees any
// review window. The independent clipboard search index does not take a slot.
static RECOGNIZING: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn recognition_guard() -> impl Drop {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            RECOGNIZING.fetch_sub(1, Ordering::AcqRel);
        }
    }
    RECOGNIZING.fetch_add(1, Ordering::AcqRel);
    Guard
}

/// Synchronous AppKit-thread check before turning off the capture feature.
/// Open, hidden and minimized tool windows count even when they have no
/// unsaved work. Does not initialize tools or query access to the screen.
/// The host must also guard work it has queued but not delivered to RustShot.
pub fn can_disable() -> bool {
    // Keep the aggregation in Rust. Individual native smoke fixtures compile
    // a subset of the Objective-C sources without linking the other tools.
    unsafe {
        rustshot_capture_idle_on_main()
            && RECOGNIZING.load(Ordering::Acquire) == 0
            && rustshot_movie_idle()
            && rustshot_multiscreen_idle()
            && rustshot_scroll_idle()
            && !crate::macos_editor::is_active()
            && rustshot_pins_idle()
            && rustshot_gallery_idle()
            && rustshot_gallery_media_idle()
            && rustshot_inspector_idle()
            && !crate::macos_image_tools::is_busy()
            && !crate::macos_image_batch::is_busy()
            && !crate::macos_table_preview::is_active()
    }
}

#[cfg(feature = "smoke-tests")]
pub fn check_offscreen_capture_switch() -> i32 {
    unsafe extern "C" {
        fn rustshot_pin_disable_smoke(idle: extern "C" fn() -> bool) -> i32;
    }
    extern "C" fn idle() -> bool {
        can_disable()
    }
    {
        let _first = recognition_guard();
        let second = recognition_guard();
        drop(second);
        if can_disable() {
            return 10;
        }
    }
    unsafe { rustshot_pin_disable_smoke(idle) }
}

/// Checks the current grant without prompting.
pub fn has_permission() -> bool {
    unsafe { rustshot_macos_permission(false) }
}

/// Only call in direct response to the user's request to grant screen access.
pub fn request_permission() -> bool {
    unsafe { rustshot_macos_permission(true) }
}

/// Call on the main thread before dispatching the screenshot. Reads only the
/// change count of the general pasteboard, without inspecting its contents.
pub fn clipboard_version() -> Result<i64, CaptureError> {
    let mut version = 0;
    check(unsafe { rustshot_macos_clipboard_version(&mut version) })?;
    Ok(version)
}

/// On the main thread, publish one public PNG if the pasteboard still has the
/// expected version. AppKit's ownership check and clear are separate calls.
pub fn copy_png_if_unchanged(png: &[u8], expected: i64) -> Result<(), CaptureError> {
    // NSData copies the bytes synchronously. No borrowed buffer escapes.
    check(unsafe { rustshot_macos_copy_png(png.as_ptr(), png.len(), expected) })
}

/// Enumerate the screens currently available for capture without taking a frame.
pub fn displays() -> Result<Vec<Display>, CaptureError> {
    unsafe extern "C" fn append(output: *mut c_void, display: Display) {
        unsafe { (*output.cast::<Vec<Display>>()).push(display) };
    }
    let mut result = Vec::new();
    // The native side calls append synchronously and never retains the pointer.
    let output = std::ptr::from_mut(&mut result).cast();
    check(unsafe { rustshot_macos_read(0, output, Some(append), None) })?;
    Ok(result)
}

/// Capture one display without the cursor. ID zero selects the main display.
/// A disconnected display is an error, never a fallback to another screen.
pub fn capture_png(display_id: u32) -> Result<Vec<u8>, CaptureError> {
    unsafe extern "C" fn copy(output: *mut c_void, bytes: *const u8, len: usize) {
        // ImageIO's data remains live until this synchronous callback returns.
        unsafe {
            (*output.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(bytes, len))
        };
    }
    let mut result = Vec::new();
    let output = std::ptr::from_mut(&mut result).cast();
    check(unsafe { rustshot_macos_read(display_id, output, None, Some(copy)) })?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_capture_disable_refuses_background_thread() {
        assert!(!std::thread::spawn(can_disable).join().unwrap());
    }

    #[test]
    fn pixel_dimensions_follow_each_displays_scale() {
        // Exercise the native size calculation without querying a real display.
        let pixels = |points, scale| unsafe { rustshot_macos_pixels(points, scale) };
        assert_eq!(pixels(1440., 1.), 1440);
        assert_eq!(pixels(1440., 2.), 2880);
        assert_eq!(pixels(801., 1.5), 1202);
        assert_eq!(pixels(0., 2.), 0);
        assert_eq!(pixels(900., f64::NAN), 0);
        assert_eq!(pixels(u32::MAX as f64, 2.), 0);
    }

    #[test]
    fn distinguishes_denial_missing_screens_and_timeouts() {
        assert_eq!(check(0), Ok(()));
        assert_eq!(check(1), Err(CaptureError::Unsupported));
        assert_eq!(check(3), Err(CaptureError::PermissionDenied));
        assert_eq!(check(4), Err(CaptureError::NoDisplays));
        assert_eq!(check(5), Err(CaptureError::DisplayNotFound));
        assert_eq!(check(6), Err(CaptureError::Timeout));
    }

    #[test]
    fn private_pasteboard_round_trips_synthetic_png_and_rejects_stale_writes() {
        check(unsafe { rustshot_macos_private_roundtrip() })
            .expect("需要 macOS 剪贴板服务才能完成独立剪贴板往返测试");
    }
}
