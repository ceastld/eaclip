//! ScreenCaptureKit video recording on macOS 15 and later.
//!
//! Interactive entry points run on the AppKit thread. The programmatic API
//! waits for delegate callbacks and must be used on worker threads.
pub use crate::macos_record_defaults::{
    recording_defaults, save_recording_defaults, RecordingDefaults, DELAY_CHOICES, FPS_CHOICES,
    GIF_COLOR_CHOICES, SHORT_SIDE_CHOICES,
};
use std::{
    ffi::{c_char, c_void, CStr, CString},
    fmt,
    path::{Path, PathBuf},
    ptr::NonNull,
};

unsafe extern "C" {
    fn rustshot_movie_message(status: i32) -> *const c_char;
    fn rustshot_movie_start(
        display: u32,
        path: *const c_char,
        audio: bool,
        out: *mut *mut c_void,
    ) -> i32;
    fn rustshot_movie_running(handle: *mut c_void) -> bool;
    fn rustshot_movie_finish(handle: *mut c_void, cancel: bool, detached: bool) -> i32;
    fn rustshot_movie_interactive(start: bool, display: u32) -> i32;
    fn rustshot_movie_toggle_pause() -> i32;
    fn rustshot_movie_busy() -> bool;
    #[cfg(test)]
    fn rustshot_movie_isolated_test() -> i32;
    #[cfg(test)]
    fn rustshot_movie_pause_test() -> i32;
    #[cfg(test)]
    fn rustshot_movie_sync_test() -> i32;
    #[cfg(test)]
    fn rustshot_movie_missing_audio_test() -> i32;
    #[cfg(test)]
    fn rustshot_movie_gif_test() -> i32;
    #[cfg(test)]
    fn rustshot_movie_config_test() -> i32;
    #[cfg(test)]
    fn rustshot_movie_cancel_test() -> i32;
    #[cfg(test)]
    fn rustshot_movie_countdown_test() -> i32;
    #[cfg(test)]
    fn rustshot_movie_overlay_test() -> i32;
    #[cfg(test)]
    fn rustshot_movie_ink_styles_test() -> i32;
    #[cfg(test)]
    fn rustshot_movie_ink_interaction_test() -> i32;
    #[cfg(test)]
    fn rustshot_movie_size(width: f64, height: f64, scale: f64, w: *mut u32, h: *mut u32) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordError(i32);

impl fmt::Display for RecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // These are static UTF-8 strings owned by the native module.
        let message = unsafe { CStr::from_ptr(rustshot_movie_message(self.0)) };
        f.write_str(&message.to_string_lossy())
    }
}

impl std::error::Error for RecordError {}

fn check(code: i32) -> Result<(), RecordError> {
    if code == 0 {
        Ok(())
    } else {
        Err(RecordError(code))
    }
}

/// Show the MP4 or silent GIF save panel. Zero means the main screen. MP4
/// audio inputs and real-time annotations are opt-ins. Recording controls
/// live in the macOS status bar.
pub fn start_interactive(display_id: u32) -> Result<(), RecordError> {
    check(unsafe { rustshot_movie_interactive(true, display_id) })
}

/// Asynchronously stop and save, or dismiss a pending recording setup.
pub fn stop_interactive() -> Result<(), RecordError> {
    check(unsafe { rustshot_movie_interactive(false, 0) })
}

/// Pause by closing the live stream, or resume with the same display and options.
pub fn toggle_pause_interactive() -> Result<(), RecordError> {
    check(unsafe { rustshot_movie_toggle_pause() })
}

/// Includes the save panel, startup and finalization. Keep the application
/// event loop running until this returns false after stop_interactive.
pub fn is_busy() -> bool {
    unsafe { rustshot_movie_busy() }
}

/// Start a programmatic capture of one screen. The caller supplies an absolute
/// MP4 path and must have obtained screen access through an explicit user action.
pub fn start(
    display_id: u32,
    destination: &Path,
    system_audio: bool,
) -> Result<Recording, RecordError> {
    let path = destination
        .to_str()
        .filter(|_| destination.is_absolute())
        .ok_or(RecordError(5))?;
    let name = CString::new(path).map_err(|_| RecordError(5))?;
    let mut handle = std::ptr::null_mut();
    check(unsafe { rustshot_movie_start(display_id, name.as_ptr(), system_audio, &mut handle) })?;
    Ok(Recording {
        handle: Some(NonNull::new(handle).ok_or(RecordError(8))?),
        destination: destination.to_owned(),
    })
}

/// One retained native session. Explicitly stop before quitting to guarantee
/// the MP4 writer has finished. Dropping requests asynchronous finalization.
#[must_use]
pub struct Recording {
    handle: Option<NonNull<c_void>>,
    destination: PathBuf,
}

// SAFETY: The handle is uniquely owned. Only the native delegate runs
// concurrently, with its state protected by the session lock.
unsafe impl Send for Recording {}

impl Recording {
    pub fn is_recording(&self) -> bool {
        self.handle
            .is_some_and(|handle| unsafe { rustshot_movie_running(handle.as_ptr()) })
    }

    pub fn stop(mut self) -> Result<PathBuf, RecordError> {
        self.finish(false, false)?;
        Ok(std::mem::take(&mut self.destination))
    }

    pub fn cancel(mut self) -> Result<(), RecordError> {
        self.finish(true, false)
    }

    fn finish(&mut self, cancel: bool, detached: bool) -> Result<(), RecordError> {
        if let Some(handle) = self.handle.take() {
            // The native call consumes the retained object even on failure.
            check(unsafe { rustshot_movie_finish(handle.as_ptr(), cancel, detached) })?;
        }
        Ok(())
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        let _ = self.finish(false, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_is_display_local_and_audio_defaults_to_off() {
        assert_eq!(unsafe { rustshot_movie_config_test() }, 0);
    }

    #[test]
    fn recording_countdown_uses_elapsed_time_and_keeps_the_same_choices_for_gif() {
        assert_eq!(unsafe { rustshot_movie_countdown_test() }, 0);
    }

    #[test]
    fn cancel_wakes_both_startup_waits_and_rejects_late_permission_replies() {
        assert_eq!(unsafe { rustshot_movie_cancel_test() }, 0);
    }

    #[test]
    fn overlay_filters_only_our_canvas_and_draws_on_transparent_pixels() {
        assert_eq!(unsafe { rustshot_movie_overlay_test() }, 0);
    }

    #[test]
    fn overlay_ink_renders_translucent_highlighter_lines_ellipses_and_undoable_clear() {
        assert_eq!(unsafe { rustshot_movie_ink_styles_test() }, 0);
    }

    #[test]
    fn overlay_ink_limits_history_input_and_toolbar_to_the_recording() {
        assert_eq!(unsafe { rustshot_movie_ink_interaction_test() }, 0);
    }

    #[test]
    fn synthetic_video_survives_exclusive_publication_without_overwrite() {
        if let Err(error) = check(unsafe { rustshot_movie_isolated_test() }) {
            panic!("isolated AVFoundation recording test failed: {error} ({error:?})");
        }
    }

    #[test]
    fn paused_segments_join_without_a_gap_and_keep_the_audio_track() {
        assert_eq!(unsafe { rustshot_movie_pause_test() }, 0);
    }

    #[test]
    fn macos_recording_joins_three_segments_with_frame_aligned_video_and_audio_pulses() {
        assert_eq!(unsafe { rustshot_movie_sync_test() }, 0);
    }

    #[test]
    fn macos_recording_keeps_video_and_flags_missing_requested_audio() {
        assert_eq!(unsafe { rustshot_movie_missing_audio_test() }, 0);
    }

    #[test]
    fn direct_gif_export_checks_frames_cancellation_collisions_and_private_cleanup() {
        assert_eq!(unsafe { rustshot_movie_gif_test() }, 0);
    }

    #[test]
    fn encoder_sizes_are_even_and_native_when_supported() {
        let size = |width, height, scale| {
            let (mut w, mut h) = (0, 0);
            unsafe { rustshot_movie_size(width, height, scale, &mut w, &mut h) }.then_some((w, h))
        };
        assert_eq!(size(1440., 900., 2.), Some((2880, 1800)));
        assert_eq!(size(1921., 1081., 1.), Some((1920, 1080)));
        assert_eq!(size(5120., 2880., 1.), Some((3840, 2160)));
        assert_eq!(size(2880., 5120., 1.), Some((2160, 3840)));
        assert_eq!(size(0., 100., 1.), None);
        assert_eq!(size(100., 100., f64::NAN), None);
    }
}
