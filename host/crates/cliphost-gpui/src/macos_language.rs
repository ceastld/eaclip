//! Keep native tools aligned with the language resolved by the clipboard host.
//! Only interactive instances install a menu refresh callback. A settings save
//! and the live configuration poll can both deliver the same preference.
#[cfg(feature = "fusion")]
use cliphost_core::i18n;
use gpui::App;

struct MenuRefresh(fn(&mut App));
impl gpui::Global for MenuRefresh {}

pub fn register_menus(refresh: fn(&mut App), cx: &mut App) {
    cx.set_global(MenuRefresh(refresh));
}

/// Also called at startup, before creating any native windows. Keep System
/// in the saved preferences, but pass the actual display language to RustShot.
pub fn sync_capture() {
    #[cfg(feature = "fusion")]
    {
        let language = if i18n::displayed_language() == i18n::LanguageMode::Chinese {
            rustshot::i18n::LanguageMode::Chinese
        } else {
            rustshot::i18n::LanguageMode::English
        };
        rustshot::i18n::apply(language);
    }
}

pub fn refresh_native(cx: &mut App) {
    sync_capture();
    if let Some(refresh) = cx.try_global::<MenuRefresh>().map(|hook| hook.0) {
        refresh(cx);
    }
}
