//! Exercise the vendored font policy without a GPUI window or changing Windows settings.
#![cfg(windows)]

#[path = "../../../vendor/gpui/src/platform/windows/direct_write_fallback.rs"]
mod fallback;

use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory5, DWRITE_FACTORY_TYPE_SHARED,
};

#[test]
fn available_requested_face_wins_without_loading_fallbacks() {
    let mut tried = Vec::new();
    let id = fallback::select("Custom", "System", |name| {
        tried.push(name.to_owned());
        Some(7)
    });
    assert_eq!(id, Some(7));
    assert_eq!(tried, ["Custom"]);
}

#[test]
fn empty_or_unresolvable_icon_font_uses_a_real_alternative() {
    // .SystemUIFont is expanded to the Windows icon font before selection.
    for system in ["", "  ", "Missing"] {
        let mut tried = Vec::new();
        let id = fallback::select(system, system, |name| {
            tried.push(name.to_owned());
            (name == "Segoe UI").then_some(4)
        });
        assert_eq!(id, Some(4));
        if system.trim().is_empty() {
            assert_eq!(tried, ["Segoe UI"]);
        } else {
            assert_eq!(tried, ["Missing", "Segoe UI"]);
        }
    }
}

#[test]
fn missing_explicit_face_prefers_the_windows_icon_font() {
    let id = fallback::select("Missing", "System", |name| match name {
        "System" => Some(2),
        "Segoe UI" => Some(3),
        _ => None,
    });
    assert_eq!(id, Some(2));
}

#[test]
fn missing_explicit_and_system_faces_try_each_family_only_once() {
    let mut tried = Vec::new();
    let id = fallback::select("Missing", "SEGOE UI", |name| {
        tried.push(name.to_owned());
        (name == "Arial").then_some(8)
    });
    assert_eq!(id, Some(8));
    assert_eq!(
        tried,
        ["Missing", "SEGOE UI", "Microsoft YaHei UI", "Arial"]
    );
}

#[test]
fn exhausted_names_allow_installed_font_search() -> windows::core::Result<()> {
    assert_eq!(fallback::select("Missing", "", |_| None::<usize>), None);
    // Use DirectWrite's actual locally installed collection, with no dependency
    // on any particular Windows language pack or font name.
    let factory: IDWriteFactory5 = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let mut collection = None;
    unsafe { factory.GetSystemFontCollection(false, &mut collection, false)? };
    let mut names = fallback::installed_text_families(collection.unwrap());
    assert!(names.any(|name| unsafe { name.GetCount() } > 0));

    let empty = unsafe { factory.CreateFontSetBuilder()?.CreateFontSet()? };
    let collection = unsafe { factory.CreateFontCollectionFromFontSet(&empty)? };
    assert!(fallback::installed_text_families(collection)
        .next()
        .is_none());
    Ok(())
}
