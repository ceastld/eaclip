//! The stored source is a display name or a bundle identifier. It is never a
//! filesystem path. Keep it separate from the cross-platform process filter key.
use super::strip_exe_suffix;
use std::collections::HashMap;
use unicode_segmentation::UnicodeSegmentation;

pub(super) fn aliases(names: Vec<String>) -> HashMap<String, String> {
    let mut result = HashMap::new();
    for name in names {
        // The source catalog groups case-insensitively and supplies .exe
        // keys, including for apps named "Writer". Use the most recent real
        // spelling. Preserve any genuine suffix on an imported Windows source.
        let key = strip_exe_suffix(&name).to_ascii_lowercase();
        result.entry(key).or_insert(name);
    }
    result
}

pub(super) fn same_member(left: &str, right: &str) -> bool {
    super::is_foreground(left) == super::is_foreground(right)
        && strip_exe_suffix(left).eq_ignore_ascii_case(strip_exe_suffix(right))
}

fn invisible(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

pub(crate) fn label(raw: &str) -> String {
    let name = raw.trim();
    if name.len() > 1024 {
        return cliphost_core::i18n::tr("未知来源", "Unknown source").into();
    }
    name.replace(invisible, "�")
}

fn initial(source: &str) -> String {
    source
        .trim()
        .graphemes(true)
        .next()
        .filter(|g| g.len() <= 40 && g.chars().all(|c| !invisible(c)))
        .map(str::to_ascii_uppercase)
        .unwrap_or_else(|| "?".into())
}

#[cfg(target_os = "macos")]
pub(crate) fn badge(source: &str, theme: &super::ThemeTokens) -> gpui::AnyElement {
    use super::color;
    use gpui::{div, prelude::*, px, FontWeight};
    div()
        .size(px(super::SOURCE_ICON_SIZE))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded(px(4.))
        .bg(color(&theme.accent).opacity(0.14))
        .text_color(color(&theme.text))
        .text_size(px(10.))
        .line_height(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .child(initial(source))
        .into_any_element()
}

// Names select an already running local app only. Strict identifiers may
// additionally be handed to Launch Services for a local installed application.
fn lookup_kind(source: &str) -> Option<bool> {
    if source.trim() != source
        || source.is_empty()
        || source.len() > 1024
        || source.contains(['/', '\\', ':'])
        || source.chars().any(invisible)
        || source.starts_with(['.', '~'])
        || strip_exe_suffix(source) != source
        || crate::history_sync_source::icon_name(source).is_some()
    {
        return None;
    }
    Some(
        source.len() <= 255
            && source.contains('.')
            && source.as_bytes()[0].is_ascii_alphabetic()
            && source.split('.').all(|part| {
                !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            }),
    )
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn eaclip_macos_source_icon(
        source: *const u8,
        length: usize,
        bundle: bool,
        edge: u32,
        bytes: *mut u8,
        capacity: usize,
    ) -> usize;
    #[cfg(debug_assertions)]
    fn eaclip_macos_fixture_source_icon(edge: u32, bytes: *mut u8, capacity: usize) -> usize;
}

#[cfg(target_os = "macos")]
fn raster(call: impl FnOnce(*mut u8, usize) -> usize) -> Option<Vec<u8>> {
    let mut bytes = vec![0; 64 * 1024];
    let length = call(bytes.as_mut_ptr(), bytes.len());
    if length == 0 || length > bytes.len() {
        return None;
    }
    bytes.truncate(length);
    bytes.starts_with(b"\x89PNG\r\n\x1a\n").then_some(bytes)
}

#[cfg(target_os = "macos")]
pub(super) fn load(source: &str, pixels: u32) -> Option<Vec<u8>> {
    if cfg!(test)
        || cliphost_core::is_headless()
        || cliphost_core::NATIVE_ACCEPTANCE_BUILD
        || std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() == Ok("1")
    {
        return None;
    }
    let bundle = lookup_kind(source)?;
    raster(|bytes, capacity| unsafe {
        eaclip_macos_source_icon(
            source.as_ptr(),
            source.len(),
            bundle,
            pixels.clamp(16, 64),
            bytes,
            capacity,
        )
    })
}

#[cfg(all(target_os = "macos", debug_assertions))]
pub(crate) fn fixture(pixels: u32) -> Vec<u8> {
    assert!(cliphost_core::is_headless());
    raster(|bytes, capacity| unsafe { eaclip_macos_fixture_source_icon(pixels, bytes, capacity) })
        .expect("Synthetic AppKit source icon")
}

#[cfg(all(target_os = "macos", debug_assertions))]
thread_local! {
    static PAINTED: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

#[cfg(all(target_os = "macos", debug_assertions))]
pub(crate) fn visual_probe(name: &str, has_icon: bool) -> Option<u8> {
    if !cliphost_core::is_headless() {
        return None;
    }
    match (name, has_icon) {
        ("org.example.EaClipFixture", true) => Some(1),
        ("青屿设计 试用", false) => Some(2),
        _ => None,
    }
}

#[cfg(all(target_os = "macos", debug_assertions))]
pub(crate) fn record_visual(bit: u8, size: gpui::Size<gpui::Pixels>) {
    if size.width == gpui::px(16.) && size.height == gpui::px(16.) {
        PAINTED.with(|state| state.set(state.get() | bit));
    }
}

#[cfg(all(target_os = "macos", debug_assertions))]
pub(crate) fn both_painted() -> bool {
    PAINTED.with(|state| state.get() == 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_source_icon_rejects_paths_and_preserves_real_names() {
        for raw in [
            "",
            "../Foo",
            "~alice",
            "Foo\\App",
            "file:foo",
            "https://example.org",
            "Editor.EXE",
            "x\nY",
            "Editor\u{202e}Pro",
            " .app",
            "ClipHost Sync",
        ] {
            assert_eq!(lookup_kind(raw), None, "{raw:?}");
        }
        assert_eq!(lookup_kind(&"x".repeat(1025)), None);
        assert_eq!(lookup_kind("com.example.Test-App"), Some(true));
        for app in ["青屿设计", "Visual Studio Code", "a..b", "App_1.0"] {
            assert_eq!(lookup_kind(app), Some(false));
            assert_eq!(label(app), app);
        }
        assert_eq!(label(" Explorer.EXE "), "Explorer.EXE");
        assert_eq!(initial("青屿设计"), "青");
        assert_eq!(initial("e\u{301}diteur"), "E\u{301}");
        assert_eq!(initial("👩🏽‍💻 Studio"), "👩🏽‍💻");
        assert_eq!(label("app\nname"), "app�name");
    }

    #[test]
    fn macos_source_icon_separates_filter_keys_from_display_names() {
        let names = aliases(vec![
            "My App".into(),
            "MY APP.exe".into(),
            "com.example.Foo".into(),
            "Real.EXE".into(),
        ]);
        assert_eq!(names["my app"], "My App");
        assert_eq!(names["com.example.foo"], "com.example.Foo");
        assert_eq!(names["real"], "Real.EXE");
        assert!(same_member("MY app.ExE", "My App"));
        assert!(same_member("com.example.App", "COM.EXAMPLE.APP.exe"));
        assert!(!same_member("My App Beta", "My App"));
        assert!(!same_member("foreground", "foreground.exe"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_source_icon_preset_keeps_wire_keys_and_can_remove_legacy_aliases() {
        use crate::process_filters::ProcessDraft;
        let mut draft = ProcessDraft {
            display_name: String::new(),
            selected_exes: vec!["My App".into(), "MY APP.exe".into(), "青屿设计.exe".into()],
            include_foreground: true,
        };
        draft.toggle_exe("my app.EXE");
        draft.toggle_exe("org.example.Writer.exe");
        let preset = draft.preset("source".into()).unwrap();
        assert_eq!(
            preset.include_exe_names,
            ["青屿设计.exe", "org.example.Writer.exe", "foreground"]
        );
        assert!(preset.uses_foreground());
        assert!(!preset.label().contains(".exe"));
        assert_eq!(preset.spec()["includeExeNames"][0], "青屿设计.exe");
        draft.toggle_exe("foreground.exe");
        assert!(draft.include_foreground);
        assert_eq!(draft.selected_exes.last().unwrap(), "foreground.exe");
    }
}
