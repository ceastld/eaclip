//! The AppKit player consumes only bare transport keys. Space, subtitles and
//! document commands keep their native button key equivalents.
use crate::video_shortcuts::{playback_key, seek_target, VideoShortcut};
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
struct Command {
    kind: u32,
    value: i32,
}

fn command(key: &str, repeated: bool) -> Command {
    use VideoShortcut::*;
    let Some(action) = playback_key(key) else {
        return Command::default();
    };
    if repeated && !action.accepts_repeat() {
        return Command::default();
    }
    let (kind, value) = match action {
        SeekSeconds(seconds) => (1, seconds),
        ToStart => (2, 0),
        ToEnd => (3, 0),
        StepForward => (4, 0),
        AdjustVolume(percent) => (5, percent),
        ToggleMuted => (6, 0),
        ToggleFullscreen => (7, 0),
        ExitFullscreen => (8, 0),
        _ => return Command::default(),
    };
    Command { kind, value }
}

#[no_mangle]
unsafe extern "C" fn rustshot_movie_key(key: *const u8, len: usize, repeated: bool) -> Command {
    if key.is_null() || !(1..=6).contains(&len) {
        return Command::default();
    }
    // The caller supplies a borrowed, normalized ASCII key for this call.
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(key, len) })
        .map(|key| command(key, repeated))
        .unwrap_or_default()
}

// Keep the player's 60 kHz timebase even on long recordings. A normalized
// f32 ratio would lose the sub-frame part of a five-second jump.
#[no_mangle]
extern "C" fn rustshot_movie_seek(position: i64, end: i64, scale: i32, seconds: i32) -> i64 {
    if position < 0 || end <= 0 || scale <= 0 || scale > 1_000_000_000 {
        return -1;
    }
    let scale = i64::from(scale);
    let duration = |tick: i64| {
        Duration::new(
            (tick / scale) as u64,
            ((tick % scale) * 1_000_000_000 / scale) as u32,
        )
    };
    let Some(target) = seek_target(duration(position), duration(end), seconds) else {
        return -1;
    };
    let ticks = (target.as_nanos() * scale as u128).div_ceil(1_000_000_000);
    ticks.min(end as u128) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_movie_controls_share_transport_keys_without_claiming_other_actions() {
        for (key, kind, value) in [
            ("left", 1, -5),
            ("right", 1, 5),
            ("home", 2, 0),
            ("end", 3, 0),
            ("n", 4, 0),
            ("up", 5, 5),
            ("down", 5, -5),
            ("m", 6, 0),
            ("f", 7, 0),
            ("f11", 7, 0),
            ("escape", 8, 0),
        ] {
            let expected = Command { kind, value };
            assert_eq!(
                unsafe { rustshot_movie_key(key.as_ptr(), key.len(), false) },
                expected
            );
            assert_eq!(
                command(key, true),
                if value != 0 {
                    expected
                } else {
                    Command::default()
                }
            );
        }
        for key in [
            "", "space", "o", "w", "c", "s", "l", "g", "h", "p", "e", "N", "pageup",
        ] {
            assert_eq!(command(key, false), Command::default());
        }
        assert_eq!(
            unsafe { rustshot_movie_key(std::ptr::null(), 5, false) },
            Command::default()
        );
    }

    #[test]
    fn macos_movie_controls_preserve_subseconds_and_bound_long_recording_seeks() {
        let hz = 60_000;
        let end = 6 * 3600 * hz + 29;
        let pos = end - 9 * hz;
        let seek = |pos, delta| rustshot_movie_seek(pos, end, hz as i32, delta);
        assert_eq!(seek(pos, 5), end - 4 * hz);
        assert_eq!(seek(seek(pos, 5), -5), pos);
        assert_eq!(seek(end - 1, 5), end);
        assert_eq!(seek(3, -5), 0);
        assert_eq!(seek(-1, 5), -1);
        assert_eq!(seek(0, i32::MIN), 0);
        assert_eq!(seek(i64::MAX, i32::MAX), end);
        assert_eq!(rustshot_movie_seek(30, 0, 1, -5), -1);
        assert_eq!(rustshot_movie_seek(30, 90, 0, 5), -1);
        assert_eq!(rustshot_movie_seek(13, 100, 3, 5), 28);
    }
}
