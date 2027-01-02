//! One host writer, multiple independent sessions. This is a replaceable cache,
//! never a settings source. Keep old standalone preferences intact.
use crate::{i18n::LanguageMode, theme::ThemeMode, ui_palette::Palette};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Appearance {
    dark: Option<bool>,
    english: bool,
    light_palette: Palette,
    dark_palette: Palette,
}

static CURRENT: RwLock<Option<Appearance>> = RwLock::new(None);

fn path() -> PathBuf {
    crate::preferences::data_dir().join("host-appearance-v1.json")
}

impl Appearance {
    /// None follows the OS, so an open pin can react even while EaClip is hidden.
    pub fn from_themes(themes: &impl Serialize, dark: Option<bool>, english: bool) -> Option<Self> {
        let themes = serde_json::to_value(themes).ok()?;
        Some(Self {
            dark,
            english,
            light_palette: Palette::from_tokens(&themes["light"])?,
            dark_palette: Palette::from_tokens(&themes["dark"])?,
        })
    }

    pub fn with_language(self, english: bool) -> Self {
        Self { english, ..self }
    }

    pub fn save(&self) -> io::Result<()> {
        self.save_at(&path())
    }

    fn save_at(&self, file: &Path) -> io::Result<()> {
        crate::config_json::write_atomic(file, &serde_json::to_vec(self)?)
    }

    fn read_at(file: &Path) -> Option<Self> {
        let mut bytes = Vec::new();
        std::fs::File::open(file)
            .ok()?
            .take(8193)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > 8192 {
            return None;
        }
        serde_json::from_slice(&bytes).ok()
    }

    pub(crate) fn load() -> Option<Self> {
        Self::read_at(&path())
    }

    pub(crate) fn theme(self) -> ThemeMode {
        match self.dark {
            Some(true) => ThemeMode::Dark,
            Some(false) => ThemeMode::Light,
            None => ThemeMode::System,
        }
    }

    pub(crate) fn language(self) -> LanguageMode {
        if self.english {
            LanguageMode::English
        } else {
            LanguageMode::Chinese
        }
    }

    /// Called on the UI thread only. A scheme change can preserve brightness.
    pub fn activate(self) -> bool {
        let previous = CURRENT.write().replace(self);
        let language_changed = crate::i18n::apply(self.language());
        previous != Some(self) || language_changed
    }
}

pub(crate) fn palette(light: bool) -> Option<Palette> {
    CURRENT.read().as_ref().map(|a| {
        if light {
            a.light_palette
        } else {
            a.dark_palette
        }
    })
}

pub(crate) fn current_theme() -> Option<ThemeMode> {
    CURRENT.read().as_ref().map(|a| a.theme())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config_json::TestDir;

    fn sample(dark: Option<bool>, english: bool) -> Appearance {
        let tokens: serde_json::Value =
            serde_json::from_str(include_str!("../../../../ui-design/clip-main.tokens.json"))
                .unwrap();
        Appearance::from_themes(&tokens["themes"], dark, english).unwrap()
    }

    #[test]
    fn cache_is_bounded_and_leaves_standalone_settings_alone() {
        let dir = TestDir::new("host-appearance");
        let cache = dir.join("host-appearance-v1.json");
        let legacy = dir.join("settings.json");
        let original = br#"{"theme":"dark","language":"en","future":42}"#;
        std::fs::write(&legacy, original).unwrap();
        assert!(Appearance::read_at(&cache).is_none());
        for (dark, mode) in [
            (Some(false), ThemeMode::Light),
            (Some(true), ThemeMode::Dark),
            (None, ThemeMode::System),
        ] {
            for english in [false, true] {
                let value = sample(dark, english);
                value.save_at(&cache).unwrap();
                let loaded = Appearance::read_at(&cache).unwrap();
                assert_eq!(loaded, value);
                assert_eq!(loaded.theme(), mode);
                assert_eq!(
                    loaded.language(),
                    if english {
                        LanguageMode::English
                    } else {
                        LanguageMode::Chinese
                    }
                );
            }
        }
        std::fs::write(&cache, b"{").unwrap();
        assert!(Appearance::read_at(&cache).is_none());
        std::fs::write(&cache, vec![b' '; 8193]).unwrap();
        assert!(Appearance::read_at(&cache).is_none());
        assert_eq!(std::fs::read(&legacy).unwrap(), original);
    }

    /// Launch a real GPUI reader in its own process. No desktop capture, clipboard,
    /// shared hotkeys or production preferences are involved.
    #[test]
    #[ignore = "requires Windows GPUI"]
    fn worker_tracks_host_while_window_is_open() {
        use std::{process::Command, time::Duration};
        if std::env::var_os("RUSTSHOT_TEST_LIVE_LANGUAGE").is_some() {
            return worker_window();
        }
        let dir = TestDir::new("appearance-worker");
        let cache = dir.join("host-appearance-v1.json");
        std::fs::write(
            dir.join("settings.json"),
            br#"{"theme":"light","language":"zh-CN"}"#,
        )
        .unwrap();
        sample(Some(true), true).save_at(&cache).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "embedded_appearance::tests::worker_tracks_host_while_window_is_open",
                "--nocapture",
            ])
            .env("RUSTSHOT_TEST_LIVE_LANGUAGE", "1")
            .env_remove("RUSTSHOT_LANGUAGE")
            .env("RUSTSHOT_DATA_DIR", &dir.0)
            .spawn()
            .unwrap();
        let mut stage = 0;
        for _ in 0..400 {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(status.success());
                assert_eq!(stage, 2);
                assert!(dir.join("done").exists());
                return;
            }
            if stage == 0 && dir.join("ready").exists() {
                let mut changed = sample(Some(true), true);
                changed.dark_palette.accent = 0x2174cf;
                changed.save_at(&cache).unwrap();
                stage = 1;
            } else if stage == 1 && dir.join("scheme").exists() {
                sample(Some(false), false).save_at(&cache).unwrap();
                stage = 2;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("appearance worker timed out at stage {stage}");
    }

    fn worker_window() {
        use crate::{i18n, theme};
        use gpui::{prelude::*, Application, WindowOptions};
        use std::time::Duration;
        struct Probe;
        impl Render for Probe {
            fn render(
                &mut self,
                _: &mut gpui::Window,
                cx: &mut gpui::Context<Self>,
            ) -> impl IntoElement {
                let p = theme::palette(cx);
                crate::settings_widgets::switch(true, p, crate::settings_widgets::surface(cx))
            }
        }
        let root = crate::preferences::data_dir();
        assert!(root.starts_with(std::env::temp_dir()));
        assert!(i18n::is_english());
        Application::new().run(move |cx| {
            theme::install(cx);
            let handle = cx
                .open_window(
                    WindowOptions {
                        show: false,
                        focus: false,
                        ..Default::default()
                    },
                    |_, cx| cx.new(|_| Probe),
                )
                .unwrap();
            assert!(!theme::is_light(cx) && i18n::is_english());
            assert_eq!(theme::palette(cx), sample(Some(true), true).dark_palette);
            let initial = theme::change_identity(cx).unwrap();
            std::fs::write(root.join("ready"), []).unwrap();
            cx.spawn(async move |cx| loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let done = handle
                    .update(cx, |_, _, cx| {
                        let p = theme::palette(cx);
                        assert_eq!(p, Palette::new(theme::is_light(cx)));
                        if !theme::is_light(cx)
                            && p.accent == 0x2174cf
                            && !root.join("scheme").exists()
                        {
                            assert!(i18n::is_english());
                            assert!(!std::sync::Arc::ptr_eq(
                                &initial,
                                &theme::change_identity(cx).unwrap()
                            ));
                            std::fs::write(root.join("scheme"), []).unwrap();
                        }
                        theme::is_light(cx)
                            && !i18n::is_english()
                            && p == sample(Some(false), false).light_palette
                    })
                    .unwrap();
                if done {
                    std::fs::write(root.join("done"), []).unwrap();
                    cx.update(|cx| cx.quit()).unwrap();
                    break;
                }
            })
            .detach();
        });
    }
}
