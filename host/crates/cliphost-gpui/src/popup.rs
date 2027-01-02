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

/// A menu owns its attachment for one presentation. Windows uses an owner
/// handle and physical screen bounds. AppKit uses a live anchor on a display.
pub(crate) enum Target {
    Desktop(isize),
    #[cfg(all(target_os = "macos", feature = "fusion"))]
    Context(DisplayId, ContextAnchor),
    #[cfg(all(target_os = "macos", feature = "fusion"))]
    Destination(DisplayId, u64),
}

fn initial_geometry(
    (_, _, width, height): (i32, i32, i32, i32),
    regions: &[(f32, f32, f32, f32)],
) -> bool {
    width > 0 && height > 0 && !regions.is_empty() &&
        regions.iter().all(|&(x, y, w, h)| {
            w > 0. && h > 0. && [x, y, w, h, x + w, y + h].into_iter().all(f32::is_finite)
        })
}

impl Target {
    pub(crate) fn present(
        self,
        window: &mut Window,
        rect: (i32, i32, i32, i32),
        regions: Vec<(f32, f32, f32, f32)>,
    ) -> Result<(), String> {
        // Reject an empty first frame before borrowing a native owner. Later
        // overlay updates can still clear an existing hit region on Windows.
        if !initial_geometry(rect, &regions) {
            return Err(cliphost_core::i18n::tr(
                "无法设置菜单位置或可点击区域。", "Invalid menu bounds or input regions.",
            ).into());
        }
        // Move to the target monitor before converting DIP regions on Windows.
        // AppKit queues orderFront for after GPUI releases the window borrow.
        let desktop = match self {
            Self::Desktop(owner) => {
                super::set_geometry(window, Some((rect.0, rect.1)), None)?;
                Some(owner)
            }
            #[cfg(all(target_os = "macos", feature = "fusion"))]
            attached => {
                native::attach(window, attached, rect)?;
                None
            }
        };
        refresh_regions(window, regions)?;
        if let Some(owner) = desktop {
            super::overlay_show(window, owner, rect)?;
        }
        Ok(())
    }
}

/// Keep native hit testing in sync with the visible submenu. A failed
/// update retires the AppKit attachment so its previous targets cannot fire.
pub(crate) fn refresh_regions(
    window: &Window,
    regions: Vec<(f32, f32, f32, f32)>,
) -> Result<(), String> {
    let result = super::overlay_set_regions(window, regions);
    #[cfg(all(target_os = "macos", feature = "fusion"))]
    if result.is_err() {
        dismiss(window);
    }
    result
}

/// Retire callbacks and pending selections in the owner before calling this.
pub(crate) fn close_menu(window: &mut Window) {
    #[cfg(all(target_os = "macos", feature = "fusion"))]
    {
        dismiss(window);
        window.remove_window();
    }
    #[cfg(not(all(target_os = "macos", feature = "fusion")))]
    let _ = super::hide(window);
}

#[test]
fn macos_tool_popup_validates_initial_geometry_before_binding_the_owner() {
    let frame = (-1230, -260, 420, 540);
    let targets = [(-0.5, 1.25, 280., 441.5), (297., 30., 101., 250.)];
    assert!(initial_geometry(frame, &targets));
    assert!(!initial_geometry((0, 0, 0, 80), &targets));
    assert!(!initial_geometry((1, 2, 1, -1), &targets));
    assert!(!initial_geometry(frame, &[]));
    for bad in [f32::NAN, f32::INFINITY, -1., 0.] {
        assert!(!initial_geometry(frame, &[targets[0], (0., 0., 2., bad)]));
    }
    assert!(!initial_geometry(frame, &[(f32::MAX, 0., f32::MAX, 1.)]));
}

/// A detached AppKit child is removed when it closes. A desktop popup
/// keeps its window for the next presentation. Retire the owner's slot
/// before touching native UI so a callback cannot clear a replacement.
pub(crate) fn handle_for_dismissal<T: Copy>(slot: &mut Option<T>) -> Option<T> {
    #[cfg(all(target_os = "macos", feature = "fusion"))]
    { slot.take() }
    #[cfg(not(all(target_os = "macos", feature = "fusion")))]
    { *slot }
}

#[test]
fn macos_tool_popup_retains_only_reusable_handles_after_dismissal() {
    let mut slot = None;
    assert_eq!(handle_for_dismissal(&mut slot), None);
    slot = Some(31);
    assert_eq!(handle_for_dismissal(&mut slot), Some(31));
    assert_eq!(slot, (!cfg!(all(target_os = "macos", feature = "fusion"))).then_some(31));
    slot = Some(32);
    assert_eq!(handle_for_dismissal(&mut slot), Some(32));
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

/// Borrow the current AppKit view only for this call on the UI thread.
#[cfg(target_os = "macos")]
pub(crate) fn with_view<T>(window: &Window, call: impl FnOnce(*mut std::ffi::c_void) -> T) -> Option<T> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(app) = handle.as_raw() else {
        return None;
    };
    Some(call(app.ns_view.as_ptr()))
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub(crate) use native::*;

#[cfg(all(target_os = "macos", feature = "fusion"))]
mod native {
    use super::*;
    use std::ffi::c_void;

    #[derive(Default, Debug, Clone, Copy)]
    #[repr(C)]
    pub(crate) struct Rect(pub i32, pub i32, pub i32, pub i32);

    impl Rect {
        pub fn tuple(self) -> (i32, i32, i32, i32) {
            (self.0, self.1, self.2, self.3)
        }
    }
    #[derive(Clone, Copy, Debug, Default)]
    #[repr(C)]
    pub(crate) struct Anchor {
        pub work: Rect,
        pub trigger: Rect,
        pub display: u32,
    }

    unsafe extern "C" {
        fn eaclip_context_capture(view: *mut c_void, anchor: *mut Anchor) -> *mut c_void;
        fn eaclip_context_capture_button(view: *mut c_void, anchor: *mut Anchor, x: f32, y: f32) -> *mut c_void;
        fn eaclip_context_inline(context: *mut c_void, rendering: bool) -> bool;
        fn eaclip_inline_menu_key(context: *mut c_void, clear: bool) -> u8;
        fn eaclip_context_release(context: *mut c_void);
        fn eaclip_context_attach(
            context: *mut c_void,
            view: *mut c_void,
            display: u32,
            frame: Rect,
        ) -> bool;
        fn eaclip_destination_attach(lease: u64, view: *mut c_void, display: u32, frame: Rect) -> bool;
        fn eaclip_popup_local_pointer(view: *mut c_void, x: *mut i32, y: *mut i32) -> bool;
        #[cfg(debug_assertions)]
        fn eaclip_popup_fixture_panel_id(view: *mut c_void) -> u32;
        fn eaclip_popup_dismiss(view: *mut c_void);
        fn eaclip_popup_take_key(view: *mut c_void) -> u8;
        fn eaclip_popup_clear_keys(view: *mut c_void);
        fn eaclip_popup_pointer(view: *mut c_void) -> i32;
        fn eaclip_popup_regions(view: *mut c_void, rects: *const f32, count: usize) -> bool;
        fn eaclip_popup_focus(view: *mut c_void) -> bool;
    }

    fn unavailable() -> String {
        cliphost_core::i18n::tr("弹窗已关闭，请重试。", "Popup closed. Please try again.").into()
    }

    /// Main-thread-only click snapshot. Native state observes the owner weakly
    /// while the model loads. On attachment the hidden panel owns its binding.
    pub(crate) struct ContextAnchor {
        native: std::ptr::NonNull<c_void>,
        position: Anchor,
    }

    impl ContextAnchor {
        pub(crate) fn capture(owner: &Window) -> Option<Self> {
            let mut position = Anchor::default();
            let raw = with_view(owner, |v| unsafe { eaclip_context_capture(v, &mut position) })?;
            Some(Self {
                native: std::ptr::NonNull::new(raw)?,
                position,
            })
        }

        pub(crate) fn button(owner: &Window, x: f32, y: f32) -> Option<Self> {
            let mut position = Anchor::default();
            let raw = with_view(owner, |view| unsafe {
                eaclip_context_capture_button(view, &mut position, x, y)
            })?;
            Some(Self { native: std::ptr::NonNull::new(raw)?, position })
        }

        pub(crate) fn inline_current(&self, rendering: bool) -> bool {
            unsafe { eaclip_context_inline(self.native.as_ptr(), rendering) }
        }

        pub(crate) fn inline_key(&self) -> Option<&'static str> {
            key_name(unsafe { eaclip_inline_menu_key(self.native.as_ptr(), false) })
        }

        pub(crate) fn clear_inline_keys(&self) {
            unsafe { eaclip_inline_menu_key(self.native.as_ptr(), true); }
        }

        pub(crate) fn anchor(&self) -> Anchor {
            self.position
        }
    }

    pub(super) fn attach(
        window: &Window,
        target: Target,
        (x, y, w, h): (i32, i32, i32, i32),
    ) -> Result<(), String> {
        with_view(window, |v| {
            let frame = Rect(x, y, w, h);
            match target {
                Target::Context(display, anchor) => unsafe {
                    eaclip_context_attach(anchor.native.as_ptr(), v, u32::from(display), frame)
                },
                Target::Destination(display, lease) => unsafe {
                    eaclip_destination_attach(lease, v, u32::from(display), frame)
                },
                Target::Desktop(_) => false,
            }
        })
        .unwrap_or(false)
        .then_some(())
        .ok_or_else(unavailable)
    }

    impl Drop for ContextAnchor {
        fn drop(&mut self) {
            unsafe { eaclip_context_release(self.native.as_ptr()) }
        }
    }

    /// Coordinates outside the painted cards are meaningful for submenu leave.
    pub(crate) fn local_pointer(window: &Window) -> Option<(i32, i32)> {
        let (mut x, mut y) = (0, 0);
        with_view(window, |v| unsafe { eaclip_popup_local_pointer(v, &mut x, &mut y) })?
            .then_some((x, y))
    }

    pub(crate) fn dismiss(window: &Window) {
        let _ = with_view(window, |v| unsafe { eaclip_popup_dismiss(v) });
    }

    #[cfg(debug_assertions)]
    pub(crate) fn fixture_panel_id(window: &Window) -> Option<u32> {
        if !cliphost_core::is_headless()
            || std::env::var("EACLIP_MAC_WORKSPACE_VISUAL").as_deref() != Ok("1")
        {
            return None;
        }
        with_view(window, |v| unsafe { eaclip_popup_fixture_panel_id(v) }).filter(|id| *id > 0)
    }

    #[cfg(debug_assertions)]
    pub(crate) fn fixture_snapshot(
        window: &Window,
        filename: &'static str,
    ) -> Option<std::path::PathBuf> {
        assert!(cliphost_core::is_headless());
        assert_eq!(std::env::var("EACLIP_MAC_WORKSPACE_VISUAL").as_deref(), Ok("1"));
        if std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true") {
            let id =
                fixture_panel_id(window).expect("isolated GPUI menu surface");
            let root =
                std::path::PathBuf::from(std::env::var_os("RUNNER_TEMP").unwrap());
            assert!(root.is_absolute() && id > 0);
            let folder = root.join("mac-history");
            std::fs::create_dir_all(&folder).unwrap();
            let file = folder.join(filename);
            assert!(!file.exists());
            let status = std::process::Command::new("/usr/sbin/screencapture")
                .args(["-x", "-o", &format!("-l{id}")])
                .arg(&file)
                .status()
                .unwrap();
            assert!(
                status.success() && std::fs::metadata(&file).unwrap().len() > 1500
            );
            Some(file)
        } else {
            None
        }
    }

    #[cfg(debug_assertions)]
    pub(crate) fn fixture_click(
        handle: gpui::AnyWindowHandle,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut gpui::AsyncApp,
    ) {
        use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
        assert!(cliphost_core::is_headless());
        assert_eq!(std::env::var("EACLIP_MAC_WORKSPACE_VISUAL").as_deref(), Ok("1"));
        handle
            .update(cx, |_, window, cx| {
                for event in [
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        ..Default::default()
                    }),
                    PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                ] {
                    window.dispatch_input(event, cx);
                    window.refresh();
                    window.draw(cx).clear();
                }
            })
            .unwrap();
    }

    pub(crate) fn clear_keys(window: &Window) {
        let _ = with_view(window, |v| unsafe { eaclip_popup_clear_keys(v) });
    }

    /// Match the shared history menu's logical key names. The panel never
    /// takes keyboard focus from the list or its original paste receiver.
    pub(crate) fn take_key(window: &Window) -> Option<&'static str> {
        key_name(with_view(window, |v| unsafe { eaclip_popup_take_key(v) })?)
    }

    fn key_name(key: u8) -> Option<&'static str> {
        match key {
            1 => Some("left"),
            2 => Some("right"),
            3 => Some("down"),
            4 => Some("up"),
            5 => Some("enter"),
            6 => Some("space"),
            7 => Some("escape"),
            8 => Some("tab"),
            9 => Some("delete"),
            10 => Some("ctrl-c"),
            11 => Some("ctrl-p"),
            _ => None,
        }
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
