//! Shared window options, click regions and pointer policy for GPUI popups.
//! Windows attaches the hidden HWND after creation. On Mac the initial
//! bounds are already local to the target display and use logical points.
use cliphost_core::HostState;
use gpui::{DisplayId, Window, WindowOptions};

/// Fixed-size GPUI menus and previews are prepared offscreen. The owner
/// attaches the native window and decides when to show or focus it.
pub(crate) fn passive_options() -> WindowOptions {
    WindowOptions {
        titlebar: None,
        focus: false,
        show: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: gpui::WindowBackgroundAppearance::Transparent,
        ..Default::default()
    }
}

pub(crate) fn options(display: Option<DisplayId>, rect: (i32, i32, i32, i32)) -> WindowOptions {
    use gpui::{point, px, size, Bounds, WindowBounds};
    WindowOptions {
        display_id: display,
        window_bounds: display.map(|_| {
            WindowBounds::Windowed(Bounds::new(
                point(px(rect.0 as f32), px(rect.1 as f32)),
                size(px(rect.2 as f32), px(rect.3 as f32)),
            ))
        }),
        #[cfg(target_os = "macos")]
        kind: gpui::WindowKind::PopUp,
        ..passive_options()
    }
}

#[test]
fn macos_tool_popup_menus_and_previews_start_hidden_without_focus() {
    for popup in [passive_options(), options(None, (12, 34, 240, 480))] {
        assert!(popup.titlebar.is_none());
        assert!(!popup.show && !popup.focus && !popup.is_minimizable && !popup.is_resizable);
        assert!(matches!(popup.window_background, gpui::WindowBackgroundAppearance::Transparent));
        assert!(popup.display_id.is_none() && popup.window_bounds.is_none());
    }
}

#[cfg(not(all(target_os = "macos", feature = "fusion")))]
pub(crate) fn pointer(_: &Window, host: &HostState, lease: u64) -> Option<bool> {
    Some(
        super::cursor_position()
            .is_some_and(|(x, y)| host.native_context_menu_pointer_inside(lease, x, y)),
    )
}

#[cfg(not(all(target_os = "macos", feature = "fusion")))]
pub(crate) fn focus(window: &Window) -> Result<(), String> {
    super::set_no_activate(window, false).and_then(|_| super::activate(window))
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub(crate) use native::*;

#[cfg(all(target_os = "macos", feature = "fusion"))]
mod native {
    use super::*;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::ffi::c_void;

    #[derive(Default, Debug, Clone, Copy)]
    #[repr(C)]
    pub(crate) struct Rect(pub i32, pub i32, pub i32, pub i32);

    impl Rect {
        pub fn tuple(self) -> (i32, i32, i32, i32) {
            (self.0, self.1, self.2, self.3)
        }
    }
    #[derive(Default)]
    #[repr(C)]
    pub(crate) struct Anchor {
        pub work: Rect,
        pub trigger: Rect,
        pub display: u32,
    }

    unsafe extern "C" {
        fn eaclip_popup_pointer(view: *mut c_void) -> i32;
        fn eaclip_popup_regions(view: *mut c_void, rects: *const f32, count: usize) -> bool;
        fn eaclip_popup_focus(view: *mut c_void) -> bool;
    }

    pub(crate) fn with_view<T>(window: &Window, call: impl FnOnce(*mut c_void) -> T) -> Option<T> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::AppKit(app) = handle.as_raw() else {
            return None;
        };
        Some(call(app.ns_view.as_ptr()))
    }

    fn unavailable() -> String {
        cliphost_core::i18n::tr("弹窗已关闭，请重试。", "Popup closed. Please try again.").into()
    }

    pub(crate) fn pointer(window: &Window, _: &HostState, _: u64) -> Option<bool> {
        match with_view(window, |v| unsafe { eaclip_popup_pointer(v) })? {
            1 => Some(true),
            0 => Some(false),
            _ => None,
        }
    }

    pub(crate) fn focus(window: &Window) -> Result<(), String> {
        with_view(window, |v| unsafe { eaclip_popup_focus(v) })
            .unwrap_or(false)
            .then_some(())
            .ok_or_else(unavailable)
    }

    pub(crate) fn regions(window: &Window, rects: Vec<(f32, f32, f32, f32)>) -> Result<(), String> {
        let rects: Vec<[f32; 4]> = rects.into_iter().map(|(x, y, w, h)| [x, y, w, h]).collect();
        with_view(window, |v| unsafe {
            eaclip_popup_regions(v, rects.as_ptr().cast(), rects.len())
        })
        .unwrap_or(false)
        .then_some(())
        .ok_or_else(unavailable)
    }
}
