//! The optional local gallery indexes only explicit imports and completed saves.
//! Window commands run on the application main thread. Embedded list and
//! thumbnail queries run on workers, sharing the native catalog queue.

use std::{os::unix::ffi::OsStrExt, path::Path};

#[path = "macos_gallery_embedded.rs"]
pub mod embedded;

/// Main thread. Mirror the clipboard's text mask before allowing local
/// subtitle loading. Enabling it retires both parsed and pending tracks.
pub fn set_subtitle_masked(masked: bool) {
    unsafe extern "C" {
        fn rustshot_movie_subtitle_mask(masked: bool);
    }
    unsafe { rustshot_movie_subtitle_mask(masked) };
}

#[path = "video_gif_options.rs"]
mod gif_options;

// The AppKit timeline uses 60,000 ticks per second. This exactly represents
// the offered sample rates and common 24/25/30/60 and NTSC frame timings.
const CLOCK: u64 = 60_000;

#[derive(Default, Debug, PartialEq)]
#[repr(C)]
struct GifPlan {
    frames: u32,
    step: u32,
    side: u32,
}

#[no_mangle]
extern "C" fn rustshot_gallery_gif_plan(
    duration: u64,
    start: u64,
    end: u64,
    fps: u32,
    max_side: u32,
    width: u32,
    height: u32,
) -> GifPlan {
    use std::time::Duration;
    let invalid = GifPlan::default;
    if duration > 6 * 3600 * CLOCK
        || end > duration
        || start >= end
        || end - start > 30 * CLOCK
        || !matches!(fps, 5 | 10 | 15)
        || width.min(height) == 0
        || width.max(height) > 8192
        || u64::from(width) * u64::from(height) > 32_000_000
    {
        return invalid();
    }
    let time = |ticks: u64| Duration::from_nanos(ticks * 1_000_000_000 / CLOCK);
    let options = gif_options::GifOptions {
        start: time(start),
        end: Some(time(end)),
        fps,
        max_side,
        ..Default::default()
    };
    if options.range(time(duration)).is_err() {
        return invalid();
    }
    let step = CLOCK / u64::from(fps);
    let frames = (end - start).div_ceil(step);
    let longest = width.max(height);
    let side = max_side.min(longest);
    let short = (u64::from(width.min(height)) * u64::from(side)).div_ceil(u64::from(longest));
    if frames > 300 || frames * u64::from(side) * short > 64_000_000 {
        return invalid();
    }
    GifPlan {
        frames: frames as u32,
        step: step as u32,
        side,
    }
}

#[repr(C)]
struct GalleryImage {
    bytes: *const u8,
    len: usize,
}

// The same action numbers are used by GalleryAction in macos_gallery.m.
const PIN: u32 = 4;
const STITCH: u32 = 10;
const PDF: u32 = 11;
const EXPORT: u32 = 12;
const INSPECT: u32 = 13;
const ADJUST: u32 = 14;
const GIF: u32 = 15;

fn accepts_images(action: u32, lengths: impl ExactSizeIterator<Item = usize>) -> bool {
    let count = lengths.len();
    let allowed = match action {
        PIN => 1..=24,
        STITCH | GIF => 2..=128,
        PDF | EXPORT => 1..=128,
        INSPECT => 1..=2,
        ADJUST => 1..=1,
        _ => return false,
    };
    if !allowed.contains(&count) {
        return false;
    }
    let mut remaining = 64 * 1024 * 1024;
    for len in lengths {
        if len == 0 || len > remaining || (action == EXPORT && len > 32 * 1024 * 1024) {
            return false;
        }
        remaining -= len;
    }
    true
}

// Called on AppKit's main thread only after the worker has verified the whole
// selection. Only batch export can receive verified base names. No tool
// receives paths, a partially loaded batch or the pasteboard.
#[no_mangle]
unsafe extern "C" fn rustshot_gallery_image_action(
    action: u32,
    parts: *const GalleryImage,
    count: usize,
    leaves: *const std::ffi::c_void,
) -> i32 {
    if parts.is_null() || !(1..=128).contains(&count) {
        return 1;
    }
    // The native block retains every NSData and the contiguous C array until return.
    let parts = unsafe { std::slice::from_raw_parts(parts, count) };
    if !accepts_images(action, parts.iter().map(|part| part.len))
        || parts.iter().any(|part| part.bytes.is_null())
    {
        return 1;
    }
    let mut images = Vec::with_capacity(count);
    for part in parts {
        let bytes = unsafe { std::slice::from_raw_parts(part.bytes, part.len) };
        if action == ADJUST {
            return crate::macos_image_tools::adjust_image(bytes).is_err() as i32;
        }
        images.push(bytes.to_vec());
    }
    let failed = match action {
        PIN => crate::macos_pin::pin_images(&images).is_err(),
        STITCH => crate::macos_image_tools::open_images(&images).is_err(),
        GIF => crate::macos_image_tools::make_gif(&images).is_err(),
        PDF => crate::macos_image_tools::images_to_pdf(&images).is_err(),
        EXPORT => unsafe { crate::macos_image_batch::open_with_names(&images, leaves) }.is_err(),
        INSPECT => crate::macos_image_inspect::open(&images).is_err(),
        _ => true,
    };
    failed as i32
}

unsafe extern "C" {
    fn rustshot_gallery_install(root: *const u8, len: usize) -> i32;
    fn rustshot_gallery_show() -> i32;
    fn rustshot_gallery_open_video(path: *const u8, len: usize, pinned: i32) -> bool;
    fn rustshot_gallery_preview_only(path: *const u8, len: usize, pinned: i32) -> bool;
    fn rustshot_gallery_busy() -> bool;
    #[cfg(test)]
    fn rustshot_gallery_test_catalog() -> bool;
    #[cfg(test)]
    fn rustshot_gallery_test_selection() -> i32;
    #[cfg(test)]
    fn rustshot_gallery_test_media() -> bool;
    #[cfg(test)]
    fn rustshot_gallery_test_copy() -> bool;
    #[cfg(test)]
    fn rustshot_gallery_test_movie_gif() -> i32;
    #[cfg(test)]
    fn rustshot_gallery_test_video_frame() -> i32;
    #[cfg(test)]
    fn rustshot_gallery_test_video_file_actions() -> i32;
}

fn checked(code: i32) -> Result<(), String> {
    match code {
        0 => Ok(()),
        1 => Err("请在应用主线程打开图库。".into()),
        2 => Err("图库需要可写的本地数据目录。".into()),
        3 => Err("图库已绑定到其他数据目录。".into()),
        _ => Err("当前运行环境未启用图库。".into()),
    }
}

/// Bind the gallery once to this live profile. Do not install in fixtures,
/// isolated hosts or headless processes. No existing media are scanned.
pub fn install(root: &Path) -> Result<(), String> {
    let bytes = root.as_os_str().as_bytes();
    if !root.is_absolute() || root.parent().is_none() || bytes.contains(&0) {
        return checked(2);
    }
    // Objective-C copies the absolute path during this call.
    checked(unsafe { rustshot_gallery_install(bytes.as_ptr(), bytes.len()) })
}

pub fn show() -> Result<(), String> {
    checked(unsafe { rustshot_gallery_show() })
}

/// Explicit preview of a single file from the clipboard UI. The path is the
/// spelling revalidated against the record. The descriptor is metadata-only
/// and stays owned by the caller. No gallery entry is persisted.
pub fn preview_video(path: &str, pinned: &std::fs::File) -> bool {
    use std::os::fd::AsRawFd;
    unsafe { rustshot_gallery_open_video(path.as_ptr(), path.len(), pinned.as_raw_fd()) }
}

/// Keep the same pinned-file validation and navigation as a full preview.
/// This window cannot become an export or annotation session after opening.
pub fn preview_video_read_only(path: &str, pinned: &std::fs::File) -> bool {
    use std::os::fd::AsRawFd;
    unsafe { rustshot_gallery_preview_only(path.as_ptr(), path.len(), pinned.as_raw_fd()) }
}

/// Includes media reads, save panels, GIF and still-frame exports, and catalog writes.
pub fn is_busy() -> bool {
    unsafe { rustshot_gallery_busy() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_gif_plan_keeps_the_start_and_excludes_the_end_within_budget() {
        let plan = rustshot_gallery_gif_plan(60_000, 12_000, 48_000, 5, 128, 160, 96);
        assert_eq!(
            plan,
            GifPlan {
                frames: 3,
                step: 12_000,
                side: 128
            }
        );
        for i in 0..plan.frames {
            assert!(12_000 + i * plan.step < 48_000);
        }
        assert_eq!(
            rustshot_gallery_gif_plan(CLOCK, 0, CLOCK, 15, 1280, 320, 180).side,
            320
        );
        assert_eq!(
            rustshot_gallery_gif_plan(CLOCK, 60, 60, 10, 640, 320, 180).frames,
            0
        );
        assert_eq!(
            rustshot_gallery_gif_plan(CLOCK, 0, CLOCK + 1, 10, 640, 320, 180).frames,
            0
        );
        assert_eq!(
            rustshot_gallery_gif_plan(CLOCK, 0, CLOCK, 16, 640, 320, 180).frames,
            0
        );
        assert_eq!(
            rustshot_gallery_gif_plan(CLOCK * 30, 0, CLOCK * 30, 15, 320, 320, 180).frames,
            0
        );
        assert_eq!(
            rustshot_gallery_gif_plan(CLOCK * 20, 0, CLOCK * 20, 10, 1280, 1920, 1080).frames,
            0
        );
        assert_eq!(
            rustshot_gallery_gif_plan(u64::MAX, 0, u64::MAX, 5, 320, 320, 180).frames,
            0
        );
    }

    #[test]
    fn gallery_video_file_actions_preserve_original_and_reject_stale_files_and_boards() {
        assert_eq!(unsafe { rustshot_gallery_test_video_file_actions() }, 0);
    }

    #[test]
    fn gallery_synthetic_mp4_exports_multiple_gif_frames_without_screen_or_ui() {
        assert_eq!(unsafe { rustshot_gallery_test_movie_gif() }, 0);
    }

    #[test]
    fn gallery_video_frame_keeps_native_pixels_timestamp_and_file_identity() {
        // A synthetic rotated MP4 and a private pasteboard. No UI or live catalog.
        assert_eq!(unsafe { rustshot_gallery_test_video_frame() }, 0);
    }

    #[test]
    fn gallery_rejects_invalid_roots_before_touching_the_disk() {
        for root in ["", ".", "relative", "/", "/a\0b"] {
            assert!(install(Path::new(root)).is_err());
        }
    }

    #[test]
    fn gallery_catalog_roundtrips_and_never_follows_links_or_deletes_media() {
        // Creates only a unique, synthetic scratch folder. No live installation.
        assert!(unsafe { rustshot_gallery_test_catalog() });
    }

    #[test]
    fn gallery_selection_preserves_order_and_rejects_stale_groups_atomically() {
        assert_eq!(unsafe { rustshot_gallery_test_selection() }, 0);
    }

    #[test]
    fn gallery_image_actions_enforce_tool_and_encoded_size_limits() {
        const MIB: usize = 1024 * 1024;
        let valid = |action, count| accepts_images(action, std::iter::repeat_n(1, count));
        assert!(valid(PIN, 24) && !valid(PIN, 25));
        assert!(valid(STITCH, 2) && !valid(STITCH, 1));
        assert!(valid(GIF, 2) && valid(GIF, 128) && !valid(GIF, 1) && !valid(GIF, 129));
        assert!(valid(PDF, 128) && !valid(PDF, 129));
        assert!(valid(INSPECT, 2) && !valid(INSPECT, 3));
        assert!(valid(ADJUST, 1) && !valid(ADJUST, 2));
        assert!(accepts_images(EXPORT, [32 * MIB, 32 * MIB].into_iter()));
        assert!(!accepts_images(EXPORT, [32 * MIB + 1].into_iter()));
        assert!(!accepts_images(PIN, [64 * MIB, 1].into_iter()));
        assert!(!accepts_images(PDF, [usize::MAX].into_iter()));
        assert!(!valid(0, 1));
    }

    #[test]
    fn gallery_previews_synthetic_pixels_and_filters_synthetic_metadata() {
        assert!(unsafe { rustshot_gallery_test_media() });
    }

    #[test]
    fn gallery_copy_preserves_newer_text_on_a_private_pasteboard() {
        assert!(
            unsafe { rustshot_gallery_test_copy() },
            "需要 macOS 剪贴板服务才能验证图库延迟复制"
        );
    }
}
