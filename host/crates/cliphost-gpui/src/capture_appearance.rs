//! Share the resolved application colors with RustShot without letting workers
//! open the host database or load any other clipboard settings.
use crate::{custom_theme, preview::DesignTokens};
use gpui::{App, Global};
use rustshot::embedded_appearance::Appearance;
use serde_json::Value;
use tokio::sync::watch;

fn appearance(tokens: &DesignTokens, config: &Value, english: bool) -> Option<Appearance> {
    let mode = config["uiThemeMode"].as_str().unwrap_or_default();
    let dark = if custom_theme::is_custom_mode(mode) {
        Some(custom_theme::persisted_background_is_dark(
            config["windowBackground"].as_str(),
        ))
    } else if mode.eq_ignore_ascii_case("light") {
        Some(false)
    } else if mode.eq_ignore_ascii_case("dark") {
        Some(true)
    } else {
        None
    };
    Appearance::from_themes(&tokens.themes, dark, english)
}

struct Publisher(watch::Sender<Appearance>);
impl Global for Publisher {}

fn save(value: Appearance) {
    if let Err(error) = value.save() {
        log::warn!("Failed to share capture appearance: {error}");
    }
}

/// Run before attaching hooks or starting a standby process, even on a hidden launch.
pub fn prepare(base: &DesignTokens, config: &Value) -> Option<Appearance> {
    let tokens = custom_theme::resolved_tokens(base, config);
    let initial = appearance(&tokens, config, cliphost_core::i18n::is_english())?;
    initial.activate();
    save(initial);
    Some(initial)
}

pub fn install(initial: Appearance, cx: &mut App) {
    let (tx, mut rx) = watch::channel(initial);
    cx.set_global(Publisher(tx));
    // A single writer coalesces rapid edits and cannot commit out of order.
    cx.background_executor()
        .spawn(async move {
            while rx.changed().await.is_ok() {
                let next = *rx.borrow_and_update();
                save(next);
            }
        })
        .detach();
}

impl Publisher {
    fn update(&self, next: Appearance) {
        if *self.0.borrow() != next {
            next.activate();
            self.0.send_replace(next);
        }
    }
}

/// Called only when the root's resolved theme inputs change.
pub(crate) fn sync_theme(tokens: &DesignTokens, config: &Value, cx: &App) {
    // Fixtures and isolated hosts never install a publisher.
    let Some(publisher) = cx.try_global::<Publisher>() else {
        return;
    };
    if let Some(next) = appearance(tokens, config, cliphost_core::i18n::is_english()) {
        publisher.update(next);
    }
}

/// A hidden root window need not render for a language change to reach open pins.
pub fn sync_language(cx: &App) {
    if let Some(publisher) = cx.try_global::<Publisher>() {
        let next = publisher
            .0
            .borrow()
            .with_language(cliphost_core::i18n::is_english());
        publisher.update(next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::TOKENS_JSON;
    use serde_json::json;

    #[test]
    fn capture_uses_clipboard_presets_and_custom_brightness() {
        let base = DesignTokens::from_json(TOKENS_JSON).unwrap();
        for (config, dark) in [
            (json!({"uiThemeMode":"auto", "uiColorScheme":"jade"}), None),
            (
                json!({"uiThemeMode":"Dark", "uiColorScheme":"jade"}),
                Some(true),
            ),
            (json!({"uiThemeMode":"light"}), Some(false)),
            (
                json!({"uiThemeMode":"custom", "windowBackground":"#FF102030", "fontForeground":"#FFEEEEEE"}),
                Some(true),
            ),
            (
                json!({"uiThemeMode":"Custom", "windowBackground":"#FFF9F0EA", "fontForeground":"#FF121212"}),
                Some(false),
            ),
        ] {
            let tokens = custom_theme::resolved_tokens(&base, &config);
            for english in [false, true] {
                let actual = appearance(&tokens, &config, english).unwrap();
                assert_eq!(
                    actual,
                    Appearance::from_themes(&tokens.themes, dark, english).unwrap()
                );
                assert_ne!(actual, actual.with_language(!english));
                for (key, theme) in [
                    ("light_palette", &tokens.themes.light),
                    ("dark_palette", &tokens.themes.dark),
                ] {
                    let palette = &serde_json::to_value(actual).unwrap()[key];
                    for (name, hex) in [
                        ("accent", &theme.accent),
                        ("foreground", &theme.text),
                        ("background", &theme.surface),
                    ] {
                        assert_eq!(palette[name], u32::from_str_radix(&hex[1..7], 16).unwrap());
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "run alone in a Windows GPUI process"]
    fn hidden_host_publishes_latest_palette_and_language() {
        use cliphost_core::i18n::{set_language, LanguageMode};
        let root = tempfile::tempdir().unwrap();
        std::env::set_var("RUSTSHOT_DATA_DIR", root.path());
        std::env::remove_var("RUSTSHOT_LANGUAGE");
        let file = root.path().join("host-appearance-v1.json");
        let base = DesignTokens::from_json(TOKENS_JSON).unwrap();
        set_language(LanguageMode::Chinese);
        let initial = prepare(&base, &json!({"uiThemeMode":"light"})).unwrap();
        let read =
            move || serde_json::from_slice::<Appearance>(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(read(), initial);
        let complete = std::rc::Rc::new(std::cell::Cell::new(false));
        let done = complete.clone();
        gpui::Application::new().run(move |cx| {
            install(initial, cx);
            let config = json!({"uiThemeMode":"dark", "uiColorScheme":"jade"});
            let tokens = custom_theme::resolved_tokens(&base, &config);
            sync_theme(&tokens, &config, cx);
            set_language(LanguageMode::English);
            sync_language(cx);
            let expected = appearance(&tokens, &config, true).unwrap();
            for _ in 0..100 {
                if read() == expected && rustshot::i18n::is_english() {
                    done.set(true);
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            cx.quit();
        });
        assert!(complete.get());
    }
}
