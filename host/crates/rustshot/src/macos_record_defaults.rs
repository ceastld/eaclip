//! Only explicit, non-sensitive recording preferences. Per-run audio consent,
//! destinations, display identity and selected regions never enter this file.
pub use crate::recording_choices::DELAY_CHOICES;
use crate::recording_choices::{nearest_fps, DEFAULT_FPS};
use serde_json::{json, Value};
use std::sync::Mutex;

// Keep the original Mac 15 fps option alongside the shared Windows choices.
pub const FPS_CHOICES: [u32; 6] = {
    let [low, compact, film, normal, high] = crate::recording_choices::FPS_CHOICES;
    [low, 15, compact, film, normal, high]
};
pub const SHORT_SIDE_CHOICES: [u32; 3] = [720, 1080, 2160];
pub const GIF_COLOR_CHOICES: [u32; 3] = [64, 128, 256];
const LIMIT: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct RecordingDefaults {
    pub fps: u32,
    pub short_side: u32,
    pub delay: u32,
    pub gif_colors: u32,
    pub show_cursor: bool,
    pub gif: bool,
    pub annotate: bool,
}

impl Default for RecordingDefaults {
    fn default() -> Self {
        Self {
            fps: DEFAULT_FPS,
            short_side: 2160,
            delay: 0,
            gif_colors: 256,
            show_cursor: true,
            gif: false,
            annotate: false,
        }
    }
}

impl RecordingDefaults {
    fn valid(self) -> bool {
        nearest_fps(self.fps, &FPS_CHOICES) == self.fps
            && SHORT_SIDE_CHOICES.contains(&self.short_side)
            && DELAY_CHOICES.contains(&self.delay)
            && GIF_COLOR_CHOICES.contains(&self.gif_colors)
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > LIMIT {
            return None;
        }
        let v: Value = serde_json::from_slice(bytes).ok()?;
        // Do not overwrite a future schema or accept a profile extended with
        // audio/permission flags. The schema has exactly these eight fields.
        if v.as_object()?.len() != 8 || v.get("version")?.as_u64()? != 1 {
            return None;
        }
        let number = |key: &str| u32::try_from(v.get(key)?.as_u64()?).ok();
        let settings = Self {
            fps: number("fps")?,
            short_side: number("shortSide")?,
            delay: number("delay")?,
            gif_colors: number("gifColors")?,
            show_cursor: v.get("showCursor")?.as_bool()?,
            gif: match v.get("format")?.as_str()? {
                "mp4" => false,
                "gif" => true,
                _ => return None,
            },
            annotate: v.get("annotate")?.as_bool()?,
        };
        settings.valid().then_some(settings)
    }

    fn encode(self) -> Option<Vec<u8>> {
        self.valid().then(|| {
            json!({
                "version": 1,
                "format": if self.gif { "gif" } else { "mp4" },
                "fps": self.fps,
                "shortSide": self.short_side,
                "delay": self.delay,
                "gifColors": self.gif_colors,
                "showCursor": self.show_cursor,
                "annotate": self.annotate,
            })
            .to_string()
            .into_bytes()
        })
    }
}

struct Profile {
    saved: Mutex<RecordingDefaults>,
    writer: Mutex<()>,
    writable: bool,
}

impl Profile {
    fn load(bytes: &[u8], writable: bool) -> Option<Self> {
        // The native reader returns empty data only for an absent file.
        let defaults = if bytes.is_empty() {
            RecordingDefaults::default()
        } else {
            RecordingDefaults::decode(bytes)?
        };
        Some(Self {
            saved: Mutex::new(defaults),
            writer: Mutex::new(()),
            writable,
        })
    }

    fn snapshot(&self) -> RecordingDefaults {
        *self.saved.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(
        &self,
        expected: RecordingDefaults,
        draft: RecordingDefaults,
        publish: impl FnOnce(&[u8]) -> bool,
    ) -> Result<(), String> {
        let _writer = self.writer.try_lock().map_err(|_| {
            tr!(
                "正在保存录屏设置，请稍后再试。",
                "Recording settings are being saved. Try again shortly."
            )
        })?;
        if !self.writable {
            return Err(unavailable());
        }
        if self.snapshot() != expected {
            return Err(tr!(
                "录屏设置已更改，请重新加载后再保存。",
                "Recording settings changed. Reload before saving."
            )
            .into());
        }
        let bytes = draft.encode().ok_or_else(|| {
            tr!(
                "请检查录屏参数后再保存。",
                "Check the recording options before saving."
            )
        })?;
        // The main thread can continue taking the previous snapshot during I/O.
        if !publish(&bytes) {
            return Err(tr!(
                "未保存。请检查本地目录权限或配置文件是否已变化，重启后重试。",
                "Not saved. Check local folder permissions or external changes, then restart and retry."
            )
            .into());
        }
        *self.saved.lock().unwrap_or_else(|e| e.into_inner()) = draft;
        Ok(())
    }
}

fn unavailable() -> String {
    tr!(
        "录屏设置不可用。请检查本地配置文件和目录权限。",
        "Recording settings unavailable. Check the local profile and folder permissions."
    )
    .into()
}

#[cfg(target_os = "macos")]
static PROFILE: std::sync::OnceLock<Profile> = std::sync::OnceLock::new();

/// An in-memory snapshot. The recording panel also works without an installed
/// profile, but a workspace must not imply that edits can be persisted then.
#[cfg(target_os = "macos")]
pub fn recording_defaults() -> Result<RecordingDefaults, String> {
    PROFILE
        .get()
        .filter(|profile| profile.writable)
        .map(Profile::snapshot)
        .ok_or_else(unavailable)
}

/// Run on a worker. The caller must pass the original, unmodified snapshot.
#[cfg(target_os = "macos")]
pub fn save_recording_defaults(
    expected: RecordingDefaults,
    draft: RecordingDefaults,
) -> Result<(), String> {
    unsafe extern "C" {
        fn rustshot_record_defaults_write(bytes: *const u8, len: usize) -> bool;
    }
    PROFILE
        .get()
        .ok_or_else(unavailable)?
        .save(expected, draft, |bytes| unsafe {
            rustshot_record_defaults_write(bytes.as_ptr(), bytes.len())
        })
}

#[cfg(target_os = "macos")]
#[no_mangle]
unsafe extern "C" fn rustshot_record_defaults_install(
    bytes: *const u8,
    len: usize,
    writable: bool,
) -> bool {
    if len > LIMIT || (len != 0 && bytes.is_null()) {
        return false;
    }
    let data = if len == 0 {
        &[][..]
    } else {
        // The profile owner retains its immutable buffer through this call.
        unsafe { std::slice::from_raw_parts(bytes, len) }
    };
    Profile::load(data, writable).is_some_and(|profile| PROFILE.set(profile).is_ok())
}

#[cfg(target_os = "macos")]
#[no_mangle]
extern "C" fn rustshot_record_defaults(interactive: bool) -> RecordingDefaults {
    if interactive {
        if let Some(profile) = PROFILE.get() {
            return profile.snapshot();
        }
    }
    RecordingDefaults::default()
}

// Negative means end of list. The save panel and GPUI consume the exact same
// choices and never recover settings from localized menu item titles.
#[no_mangle]
extern "C" fn rustshot_record_choice(kind: i32, index: usize) -> i32 {
    let choices: &[u32] = match kind {
        0 => &FPS_CHOICES,
        1 => &SHORT_SIDE_CHOICES,
        2 => &DELAY_CHOICES,
        3 => &GIF_COLOR_CHOICES,
        _ => return -1,
    };
    choices.get(index).map_or(-1, |&n| n as i32)
}

#[cfg(all(target_os = "macos", feature = "smoke-tests"))]
#[no_mangle]
unsafe extern "C" fn rustshot_record_defaults_fixture(
    bytes: *const u8,
    len: usize,
    out: *mut RecordingDefaults,
) -> bool {
    if bytes.is_null() || !(1..=LIMIT).contains(&len) || out.is_null() {
        return false;
    }
    let data = unsafe { std::slice::from_raw_parts(bytes, len) };
    // This isolated profile must not replace the process-wide installation.
    let Some(profile) = Profile::load(data, true) else {
        return false;
    };
    unsafe { out.write(profile.snapshot()) };
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> RecordingDefaults {
        RecordingDefaults {
            fps: 16,
            short_side: 1080,
            delay: 3,
            gif_colors: 128,
            show_cursor: false,
            gif: true,
            annotate: true,
        }
    }

    #[test]
    fn macos_record_defaults_round_trip_shared_choices_without_audio_or_sources() {
        let original = RecordingDefaults::default();
        assert_eq!(
            original,
            RecordingDefaults {
                fps: 30,
                short_side: 2160,
                delay: 0,
                gif_colors: 256,
                show_cursor: true,
                gif: false,
                annotate: false,
            }
        );
        assert_eq!(Profile::load(&[], true).unwrap().snapshot(), original);
        for (kind, values) in [
            FPS_CHOICES.as_slice(),
            SHORT_SIDE_CHOICES.as_slice(),
            DELAY_CHOICES.as_slice(),
            GIF_COLOR_CHOICES.as_slice(),
        ]
        .into_iter()
        .enumerate()
        {
            for (index, value) in values.iter().enumerate() {
                assert_eq!(rustshot_record_choice(kind as i32, index), *value as i32);
            }
            assert_eq!(rustshot_record_choice(kind as i32, values.len()), -1);
            assert_eq!(rustshot_record_choice(kind as i32, usize::MAX), -1);
        }
        assert_eq!(rustshot_record_choice(-1, 0), -1);
        assert_eq!(FPS_CHOICES, [5, 15, 16, 24, 30, 60]);
        for fps in FPS_CHOICES {
            for short_side in SHORT_SIDE_CHOICES {
                for delay in DELAY_CHOICES {
                    for gif_colors in GIF_COLOR_CHOICES {
                        let expected = RecordingDefaults {
                            fps,
                            short_side,
                            delay,
                            gif_colors,
                            ..example()
                        };
                        let data = expected.encode().unwrap();
                        assert_eq!(RecordingDefaults::decode(&data), Some(expected));
                    }
                }
            }
        }
        let data = example().encode().unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&data).unwrap(),
            json!({"version": 1, "format": "gif", "fps": 16, "shortSide": 1080,
                "delay": 3, "gifColors": 128, "showCursor": false, "annotate": true})
        );
    }

    #[test]
    fn macos_record_defaults_reject_invalid_and_future_profiles() {
        assert!(Profile::load(b"{}", true).is_none());
        assert!(Profile::load(b"{", true).is_none());
        let bytes = example().encode().unwrap();
        let mut large = bytes.clone();
        large.resize(LIMIT + 1, b' ');
        assert!(Profile::load(&large, true).is_none());
        for (field, value) in [
            ("fps", json!(0)),
            ("fps", json!(4_294_967_312u64)),
            ("shortSide", json!(4096)),
            ("format", json!("mov")),
            ("gifColors", json!(32)),
            ("version", json!(2)),
            ("delay", json!(-1)),
            ("delay", json!(4)),
            ("showCursor", json!(1)),
            ("annotate", json!("yes")),
            ("microphone", json!(true)),
            ("systemAudio", json!(true)),
            ("directory", json!("unexpected")),
        ] {
            let mut body: Value = serde_json::from_slice(&bytes).unwrap();
            body[field] = value;
            assert!(Profile::load(body.to_string().as_bytes(), true).is_none());
        }
        let read_only = Profile::load(&bytes, false).unwrap();
        assert_eq!(read_only.snapshot(), example());
        assert!(read_only
            .save(example(), RecordingDefaults::default(), |_| unreachable!())
            .is_err());
    }

    #[test]
    fn macos_record_defaults_publish_after_success_and_reject_busy_or_stale_drafts() {
        let state = Profile::load(&[], true).unwrap();
        let old = state.snapshot();
        let draft = example();
        let invalid = RecordingDefaults { fps: 0, ..draft };
        assert!(state.save(old, invalid, |_| unreachable!()).is_err());
        assert!(state.save(old, draft, |_| false).is_err());
        assert_eq!(state.snapshot(), old);
        state
            .save(old, draft, |bytes| {
                assert_eq!(state.snapshot(), old);
                assert!(state.save(old, draft, |_| unreachable!()).is_err());
                assert_eq!(Profile::load(bytes, true).unwrap().snapshot(), draft);
                true
            })
            .unwrap();
        assert_eq!(state.snapshot(), draft);
        assert!(state.save(old, old, |_| unreachable!()).is_err());
        assert_eq!(state.snapshot(), draft);
        state.save(draft, old, |_| true).unwrap();
        assert_eq!(state.snapshot(), old);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_record_defaults_file_is_independent_of_editor_presets_and_rejects_replacement() {
        unsafe extern "C" {
            fn rustshot_record_defaults_storage_test(bytes: *const u8, len: usize) -> i32;
        }
        let bytes = example().encode().unwrap();
        assert_eq!(
            unsafe { rustshot_record_defaults_storage_test(bytes.as_ptr(), bytes.len()) },
            0
        );
    }
}
