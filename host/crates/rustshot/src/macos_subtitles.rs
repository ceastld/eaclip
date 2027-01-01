//! A single explicitly selected sidecar. AppKit retains the session through
//! worker completion and publishes it to the movie view only after validation.
use std::{
    io::Read,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, OnceLock,
    },
    time::Duration,
};

#[cfg(windows)]
use crate::video_view::{video_view_subtitle_timing, video_view_subtitles};
#[cfg(target_os = "macos")]
#[path = "video_view_subtitle_timing.rs"]
mod video_view_subtitle_timing;
#[cfg(target_os = "macos")]
#[path = "video_view_subtitles.rs"]
mod video_view_subtitles;
use video_view_subtitle_timing::SubtitleOffset;
use video_view_subtitles::{read_bounded, subtitle_text, SubtitleTrack, MAX_SUBTITLE_BYTES};

#[derive(Default)]
struct Session {
    cancelled: AtomicBool,
    track: OnceLock<SubtitleTrack>,
    offset: Mutex<SubtitleOffset>,
}

impl Session {
    fn load(&self, reader: impl Read, expected: usize) -> bool {
        if !(1..=MAX_SUBTITLE_BYTES).contains(&expected) || self.track.get().is_some() {
            return false;
        }
        let Ok(bytes) = read_bounded(reader, &self.cancelled) else {
            return false;
        };
        if bytes.len() != expected {
            return false;
        }
        let Ok(track) = SubtitleTrack::parse(&bytes, &self.cancelled) else {
            return false;
        };
        !self.cancelled.load(Ordering::Acquire) && self.track.set(track).is_ok()
    }

    fn text(&self, value: i64, scale: i32) -> Option<String> {
        if value < 0 || scale <= 0 || self.cancelled.load(Ordering::Acquire) {
            return None;
        }
        // Preserve AVPlayer's actual timebase at cue boundaries, even for
        // 90 kHz media. Do not quantize the playhead to GIF frame intervals.
        let (value, scale) = (value as u64, scale as u64);
        let pts = Duration::new(
            value / scale,
            ((value % scale) * 1_000_000_000 / scale) as u32,
        );
        let pts = self.offset.lock().ok()?.query_position(pts)?;
        subtitle_text(self.track.get()?, pts)
    }
}

#[no_mangle]
extern "C" fn rustshot_movie_subtitle_new() -> *mut Session {
    Box::into_raw(Box::default())
}

// The Objective-C owner is retained by the reading block and any main-thread
// consumer. Only the owner's dealloc releases this allocation.
#[no_mangle]
unsafe extern "C" fn rustshot_movie_subtitle_free(raw: *mut Session) {
    if !raw.is_null() {
        drop(unsafe { Box::from_raw(raw) });
    }
}

#[no_mangle]
unsafe extern "C" fn rustshot_movie_subtitle_cancel(raw: *const Session) {
    if let Some(session) = unsafe { raw.as_ref() } {
        session.cancelled.store(true, Ordering::Release);
    }
}

#[cfg(target_os = "macos")]
#[no_mangle]
unsafe extern "C" fn rustshot_movie_subtitle_read(
    raw: *const Session,
    fd: i32,
    expected: usize,
) -> bool {
    use std::os::fd::BorrowedFd;
    let Some(session) = (unsafe { raw.as_ref() }) else {
        return false;
    };
    if fd < 0 || session.cancelled.load(Ordering::Acquire) {
        return false;
    }
    // Borrow a dedicated descriptor opened by gLocal at explicit selection.
    // No path reaches the decoder and no directory is searched for sidecars.
    let file = unsafe { BorrowedFd::borrow_raw(fd) };
    let Ok(dup) = file.try_clone_to_owned() else {
        return false;
    };
    session.load(std::fs::File::from(dup), expected)
}

#[no_mangle]
unsafe extern "C" fn rustshot_movie_subtitle_adjust(raw: *const Session, delta: i32) -> i32 {
    let Some(session) = (unsafe { raw.as_ref() }) else {
        return 0;
    };
    let Ok(mut offset) = session.offset.lock() else {
        return 0;
    };
    if delta == 0 {
        offset.reset();
    } else {
        offset.adjust(delta);
    }
    offset.millis()
}

#[no_mangle]
unsafe extern "C" fn rustshot_movie_subtitle_text(
    raw: *const Session,
    value: i64,
    scale: i32,
    out: *mut u8,
    capacity: usize,
) -> usize {
    let Some(text) = (unsafe { raw.as_ref() }).and_then(|s| s.text(value, scale)) else {
        return 0;
    };
    if out.is_null() || text.len() > capacity {
        return 0;
    }
    unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), out, text.len()) };
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_subtitles_follow_media_time_overlap_seek_and_offset() {
        let vtt = "WEBVTT\n\n00:00.500 --> 00:01.500\n<i>青屿</i>\n\n00:01.000 --> 00:02.000\nA &amp; B";
        let session = Session::default();
        assert!(session.load(vtt.as_bytes(), vtt.len()));
        let text = |ticks| session.text(ticks, 90_000).unwrap_or_default();
        assert_eq!(text(44_999), "");
        assert_eq!(text(45_000), "青屿");
        assert_eq!(text(90_000), "青屿\nA & B");
        assert_eq!(text(135_000), "A & B");
        assert_eq!(text(180_000), "");
        assert_eq!(text(90_000), "青屿\nA & B");
        let adjust = |delta| unsafe { rustshot_movie_subtitle_adjust(&session, delta) };
        assert_eq!(adjust(500), 500);
        assert_eq!(text(90_000), "青屿");
        assert_eq!(adjust(-1000), -500);
        assert_eq!(text(0), "青屿");
        assert_eq!(adjust(i32::MAX), 600_000);
        assert_eq!(adjust(i32::MIN), -600_000);
        assert_eq!(adjust(0), 0);
        assert_eq!(text(0), "");
        assert!(session.text(90_000, 0).is_none());
        assert!(session.text(-1, 1).is_none());
    }

    #[test]
    fn macos_subtitles_bound_unicode_reject_size_changes_and_revoke_text() {
        let srt = format!("1\n00:00:00,000 --> 00:00:01,000\n{}", "🎬".repeat(1250));
        let session = Session::default();
        assert!(!session.load(srt.as_bytes(), MAX_SUBTITLE_BYTES + 1));
        assert!(!session.load(srt.as_bytes(), srt.len() - 1));
        assert!(!session.load(srt.as_bytes(), srt.len() + 1));
        assert!(session.load(srt.as_bytes(), srt.len()));
        assert!(!session.load(srt.as_bytes(), srt.len()));
        let mut out = [0; 4096];
        unsafe {
            assert_eq!(
                rustshot_movie_subtitle_text(&session, 0, 1, out.as_mut_ptr(), 64),
                0
            );
            assert_eq!(out, [0; 4096]);
            let length = rustshot_movie_subtitle_text(&session, 0, 1, out.as_mut_ptr(), out.len());
            assert_eq!(
                std::str::from_utf8(&out[..length]).unwrap(),
                format!("{}…", "🎬".repeat(1000))
            );
            rustshot_movie_subtitle_cancel(&session);
            assert!(session.text(0, 1).is_none());
            let pending = rustshot_movie_subtitle_new();
            rustshot_movie_subtitle_cancel(pending);
            assert!(!(&*pending).load(srt.as_bytes(), srt.len()));
            rustshot_movie_subtitle_free(pending);
        }
    }
}
