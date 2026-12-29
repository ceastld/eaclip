//! The optional local gallery indexes only explicit imports and completed saves.
//! All public operations run on the application main thread. Media decoding
//! and index transactions are handled on separate native queues.

use std::{os::unix::ffi::OsStrExt, path::Path};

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

unsafe extern "C" {
    fn rustshot_gallery_install(root: *const u8, len: usize) -> i32;
    fn rustshot_gallery_show() -> i32;
    fn rustshot_gallery_busy() -> bool;
    #[cfg(test)]
    fn rustshot_gallery_test_catalog() -> bool;
    #[cfg(test)]
    fn rustshot_gallery_test_media() -> bool;
    #[cfg(test)]
    fn rustshot_gallery_test_copy() -> bool;
    #[cfg(test)]
    fn rustshot_gallery_test_movie_gif() -> i32;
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

/// Includes the GIF save panel, an export and pending catalog writes.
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
    fn gallery_synthetic_mp4_exports_multiple_gif_frames_without_screen_or_ui() {
        assert_eq!(unsafe { rustshot_gallery_test_movie_gif() }, 0);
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
