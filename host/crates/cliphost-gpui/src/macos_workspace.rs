//! The Mac workspace dispatches the same typed actions as the application menu.
//! Only interactive sessions install those handlers in macos_capture_menu.
use cliphost_core::i18n::tr;
use gpui::{Action, App};

macro_rules! workspace_actions {
    ($($id:literal => $action:ident),+ $(,)?) => {
        gpui::actions!(eaclip, [$($action),+]);

        fn resolve(id: &str) -> Option<&'static dyn Action> {
            match id {
                $($id => Some(&$action),)+
                _ => None,
            }
        }
    };
}

// ecPanel in macos_status.m follows the capture-flow slots and Quick Copy.
pub const PANEL_STATUS_COMMAND: u32 = 92;

workspace_actions! {
    "capture" => CaptureRegion,
    "fullscreen" => CopyMainDisplay,
    "all-screens" => CaptureDesktop,
    "ocr" => CopyRegionText,
    "record" => StartRecording,
    "pin" => PinClipboard,
    "shot-gallery" => ShowGallery,
    "shot-pins" => ManagePins,
    "shot-tools" => ComposeImages,
    "shot-capture" => SavePreferences,
    "panel" => ShowFavoritesPanel,
    "quick-copy" => QuickCopy,
    "search" => SearchHistoryAndFavorites,
    "copy-region" => CopyRegion,
    "pin-region" => PinRegion,
    "quick-save" => QuickSaveRegion,
    "copy-save" => CopyAndSaveRegion,
    "edit-clipboard" => AnnotateClipboard,
    "edit-file" => AnnotateFile,
    "image-adjust" => AdjustImage,
    "images-pdf" => ImagesToPdf,
}

fn needs_capture(action: &dyn Action) -> bool {
    !action.partial_eq(&QuickCopy)
        && !action.partial_eq(&SearchHistoryAndFavorites)
        && !action.partial_eq(&ShowFavoritesPanel)
}

/// Called on the GPUI thread. The menu owns permission prompts, capture busy
/// state, clipboard guards and error reporting. ScreenCaptureKit excludes this
/// process, so the workspace can stay in place even if the user cancels.
pub fn invoke(id: &str, cx: &mut App) -> Result<(), &'static str> {
    let action = resolve(id).ok_or_else(|| tr("不支持此操作。", "Unsupported action."))?;
    let generation = crate::macos_capture_feature::epoch();
    let needs_capture = needs_capture(action);
    if !cx.is_action_available(action)
        || (needs_capture && !crate::macos_capture_feature::current(generation))
    {
        return Err(tr(
            "当前会话无法使用此操作。",
            "This action is unavailable in this session.",
        ));
    }
    // dispatch_action borrows the active window. Return the current click's
    // window to GPUI before dispatching or the action would be dropped.
    cx.defer(move |cx| {
        if !needs_capture || crate::macos_capture_feature::current(generation) {
            cx.dispatch_action(action);
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_workspace_resolves_only_explicit_menu_actions() {
        let expected: &[(&str, &dyn Action)] = &[
            ("capture", &CaptureRegion),
            ("fullscreen", &CopyMainDisplay),
            ("all-screens", &CaptureDesktop),
            ("ocr", &CopyRegionText),
            ("record", &StartRecording),
            ("pin", &PinClipboard),
            ("shot-gallery", &ShowGallery),
            ("shot-pins", &ManagePins),
            ("shot-tools", &ComposeImages),
            ("shot-capture", &SavePreferences),
            ("panel", &ShowFavoritesPanel),
            ("quick-copy", &QuickCopy),
            ("search", &SearchHistoryAndFavorites),
            ("copy-region", &CopyRegion),
            ("pin-region", &PinRegion),
            ("quick-save", &QuickSaveRegion),
            ("copy-save", &CopyAndSaveRegion),
            ("edit-clipboard", &AnnotateClipboard),
            ("edit-file", &AnnotateFile),
            ("image-adjust", &AdjustImage),
            ("images-pdf", &ImagesToPdf),
        ];
        for &(id, action) in expected {
            assert!(resolve(id).unwrap().partial_eq(action), "{id}");
        }
        assert!(!needs_capture(resolve("panel").unwrap()));
        assert!(needs_capture(resolve("pin").unwrap()));
        // Paste needs a physical Option gesture and a captured external target.
        for id in ["quick-paste", "paste", "quit", "capture ", ""] {
            assert!(resolve(id).is_none(), "{id}");
        }
    }
}
