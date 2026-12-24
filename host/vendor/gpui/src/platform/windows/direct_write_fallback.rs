//! DirectWrite may not recognize the LOGFONT family supplied by Windows.
//! A candidate is usable only after the caller has loaded a real face.

use windows::Win32::Graphics::DirectWrite::*;

pub(super) fn select<T>(
    requested: &str,
    system: &str,
    mut load: impl FnMut(&str) -> Option<T>,
) -> Option<T> {
    let names = [requested, system, "Segoe UI", "Microsoft YaHei UI", "Arial"];
    for (index, name) in names.iter().copied().enumerate() {
        if name.trim().is_empty() || names[..index].iter().any(|s| s.eq_ignore_ascii_case(name)) {
            continue;
        }
        if let Some(loaded) = load(name) {
            return Some(loaded);
        }
    }
    None
}

// Only enumerate installed families if all preferred names failed. Exclude
// symbol faces so the last resort can display ordinary interface text.
pub(super) fn installed_text_families(
    collection: IDWriteFontCollection1,
) -> impl Iterator<Item = IDWriteLocalizedStrings> {
    (0..unsafe { collection.GetFontFamilyCount() }).filter_map(move |index| unsafe {
        let family = collection.GetFontFamily(index).ok()?;
        let face = family
            .GetFirstMatchingFont(
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
            )
            .ok()?;
        if face.IsSymbolFont().as_bool() {
            return None;
        }
        for ch in ['A', 'a', '0'] {
            if !face.HasCharacter(ch as u32).ok()?.as_bool() {
                return None;
            }
        }
        family.GetFamilyNames().ok()
    })
}
