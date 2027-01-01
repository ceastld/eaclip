//! Place clipboard, workspace and tool windows before the first GPUI paint.
//! GPUI's Mac backend takes coordinates relative to the selected screen, in
//! points. The visible area has already excluded the menu bar and Dock.
use cliphost_core::window_place::ShowWindowLocation;
use uuid::Uuid;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Area {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    uuid: [u8; 16],
}

// GPUI window bounds on macOS are measured in points regardless of the
// backing scale. Round edges inward so integral popup bounds stay visible.
fn tool_area(area: Area) -> Option<cliphost_core::window_place::OverlayWorkArea> {
    let left = area.x.ceil();
    let top = area.y.ceil();
    let right = (area.x + area.width).floor();
    let bottom = (area.y + area.height).floor();
    if ![left, top, right, bottom].iter().all(|v| v.is_finite() && *v >= 0. && *v <= i32::MAX as f64)
        || right <= left || bottom <= top
    {
        return None;
    }
    Some(cliphost_core::window_place::OverlayWorkArea {
        work: cliphost_core::edge_hide::Rect { left, top, width: right - left, height: bottom - top },
        dpi_scale_x: 1.,
        dpi_scale_y: 1.,
    })
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Frame {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    screen: u32,
}

type Position = (Option<Uuid>, f64, f64);

fn restore(
    screens: &[(u32, Area)],
    primary: u32,
    saved: Option<Position>,
    width: f64,
    height: f64,
) -> Option<Frame> {
    let usable = |(_, area): &&(u32, Area)| {
        [area.x, area.y, area.width, area.height]
            .iter()
            .all(|v| v.is_finite())
            && area.width >= 300.
            && area.height >= 250.
    };
    let mut available = screens.iter().filter(usable);
    let preferred = saved.and_then(|s| s.0);
    let matching = preferred.and_then(|id| {
        available
            .clone()
            .find(|(_, area)| !id.is_nil() && area.uuid == *id.as_bytes())
    });
    let &(screen, work) = matching
        .or_else(|| available.clone().find(|(n, _)| *n == primary))
        .or_else(|| available.next())?;
    let fit = |length: f64, min: f64, max: f64, default: f64| {
        if length.is_finite() && length > 0. {
            length
        } else {
            default
        }
        .clamp(min, max)
    };
    let width = fit(width, 300., work.width, 420.);
    let height = fit(height, 250., work.height, 760.);
    let located = saved.filter(|(id, x, y)| {
        (id.is_none() || matching.is_some()) && x.is_finite() && y.is_finite()
    });
    let (x, y) = if let Some((_, x, y)) = located {
        (
            x.clamp(work.x, work.x + work.width - width),
            y.clamp(work.y, work.y + work.height - height),
        )
    } else {
        (
            work.x + (work.width - width) / 2.,
            work.y + (work.height - height) / 2.,
        )
    };
    Some(Frame {
        screen,
        x,
        y,
        width,
        height,
    })
}

// All coordinates, including the pointer, are local to their display in
// screen points. Both retained list windows use the same work-area bounds.
fn positioned_frame(
    screens: &[(u32, Area)],
    primary: u32,
    pointer: Option<(u32, (i32, i32))>,
    saved: Option<Position>,
    location: ShowWindowLocation,
    size: (f64, f64),
) -> Option<Frame> {
    use cliphost_core::window_place::compute;
    if matches!(location, ShowWindowLocation::Na | ShowWindowLocation::InScreen) && saved.is_some() {
        return restore(screens, primary, saved, size.0, size.1);
    }
    let screen = pointer.map_or(primary, |(display, _)| display);
    let mut frame = restore(screens, screen, None, size.0, size.1)?;
    let work = tool_area(screens.iter().find(|s| s.0 == frame.screen)?.1)?.work;
    let point = pointer.filter(|p| p.0 == frame.screen).map(|p| p.1).unwrap_or((
        (work.left + work.width / 2.) as i32, (work.top + work.height / 2.) as i32,
    ));
    if let Some((x, y)) = compute(location, point, work, frame.width as i32, frame.height as i32) {
        frame.x = x.into();
        frame.y = y.into();
    }
    Some(frame)
}

fn clipboard_frame(
    location: ShowWindowLocation,
    screen: u32,
    work: Area,
    point: (i32, i32),
    expanded: (f64, f64),
) -> Option<Frame> {
    // Auto leaves a retained window exactly where the user put it. A folded
    // title bar is never an expanded size, even during an asynchronous show.
    if matches!(location, ShowWindowLocation::Na | ShowWindowLocation::InScreen)
        || expanded.1 < 80. || screen == 0
    {
        return None;
    }
    positioned_frame(&[(screen, work)], screen, Some((screen, point)), None, location, expanded)
}

// Opening the list by keyboard with the pointer parked in another app
// must not start a leave gesture. Re-arm on every presentation, even if
// the same native window is reused between ticks.
#[derive(Default)]
struct FoldTracker {
    entered: Option<(isize, u64)>,
}

impl FoldTracker {
    fn sample(
        &mut self,
        stamp: (isize, u64),
        collapsed: bool,
        active: bool,
        hit: Option<bool>,
    ) -> Option<bool> {
        let inside = hit?;
        if inside {
            self.entered = Some(stamp);
        } else if !collapsed && active && self.entered != Some(stamp) {
            return None;
        }
        Some(inside)
    }
}

#[cfg(target_os = "macos")]
pub(crate) use native::{dock_item_editor, prepare_tool_window, tool_work_area, PanelPlacement};
#[cfg(all(target_os = "macos", debug_assertions))]
pub use native::tool_window_resizable;
#[cfg(target_os = "macos")]
pub use native::{initial_bounds, ClipboardWindow};

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use cliphost_core::HostState;
    use gpui::{point, px, size, App, Bounds, DisplayId, Pixels, Window};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    unsafe extern "C" {
        fn eaclip_pointer_display() -> u32;
        fn eaclip_tool_pointer(local: *mut f64) -> u32;
        fn eaclip_place_tool_window(view: *mut std::ffi::c_void, requested: *const Frame) -> bool;
        fn eaclip_list_area(display: u32, area: *mut Area) -> bool;
        fn eaclip_list_pointer(view: *mut std::ffi::c_void, fold: bool, point: *const f64) -> u8;
        fn eaclip_prepare_tool_window(view: *mut std::ffi::c_void);
        fn eaclip_editor_owner(view: *mut std::ffi::c_void, id: u64, presented: bool);
        fn eaclip_editor_dock(view: *mut std::ffi::c_void, owner: u64);
        #[cfg(debug_assertions)]
        fn eaclip_tool_window_resizable(view: *mut std::ffi::c_void) -> bool;
        fn eaclip_list_frame(
            view: *mut std::ffi::c_void,
            fold: bool,
            pin: bool,
            frame: *mut Frame,
        ) -> bool;
    }

    pub(crate) fn prepare_tool_window(window: &Window) {
        if let Ok(handle) = HasWindowHandle::window_handle(window) {
            if let RawWindowHandle::AppKit(app) = handle.as_raw() {
                unsafe { eaclip_prepare_tool_window(app.ns_view.as_ptr()) };
            }
        }
    }

    /// Nonzero owner IDs are opaque GPUI window generations, never NSView
    /// addresses. The copy-card editor explicitly detaches from the list.
    pub(crate) fn dock_item_editor(window: &Window, owner: isize) {
        if cliphost_core::is_headless() {
            return;
        }
        if let Ok(handle) = HasWindowHandle::window_handle(window) {
            if let RawWindowHandle::AppKit(app) = handle.as_raw() {
                unsafe { eaclip_editor_dock(app.ns_view.as_ptr(), owner as u64) };
            }
        }
    }

    #[cfg(debug_assertions)]
    pub fn tool_window_resizable(window: &Window) -> bool {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return false;
        };
        let RawWindowHandle::AppKit(app) = handle.as_raw() else {
            return false;
        };
        unsafe { eaclip_tool_window_resizable(app.ns_view.as_ptr()) }
    }

    fn area(id: u32) -> Option<Area> {
        let mut value = Area::default();
        unsafe { eaclip_list_area(id, &mut value) }.then_some(value)
    }

    fn pointer_position() -> Option<(u32, (i32, i32))> {
        if cliphost_core::is_headless() {
            return None;
        }
        let mut local = [0.; 2];
        let screen = unsafe { eaclip_tool_pointer(local.as_mut_ptr()) };
        (screen != 0 && local.iter().all(|p| p.is_finite()))
            .then_some((screen, (local[0].round() as i32, local[1].round() as i32)))
    }

    fn apply_position(window: &Window, frame: Option<&Frame>) -> bool {
        // Passing no frame retires a queued move without changing geometry.
        crate::platform::popup::with_view(window, |view| unsafe {
            eaclip_place_tool_window(view, frame.map_or(std::ptr::null(), std::ptr::from_ref))
        }) == Some(true)
    }

    pub(crate) fn tool_work_area(
        cx: &App,
    ) -> Option<(cliphost_core::window_place::OverlayWorkArea, DisplayId)> {
        // Isolated renderers never sample the live pointer. A disconnected
        // screen or a missing GPUI display mapping falls back to primary.
        if !cliphost_core::is_headless() {
            let pointer = unsafe { eaclip_pointer_display() };
            if let Some(display) = cx.displays().into_iter().find(|d| u32::from(d.id()) == pointer) {
                if let Some(work) = area(pointer).and_then(tool_area) {
                    return Some((work, display.id()));
                }
            }
        }
        let primary = cx.primary_display()?.id();
        Some((tool_area(area(u32::from(primary))?)?, primary))
    }

    pub fn initial_bounds(
        host: &HostState,
        width: f32,
        height: f32,
        cx: &App,
    ) -> Option<(Bounds<Pixels>, DisplayId)> {
        let primary = u32::from(cx.primary_display()?.id());
        let displays = cx.displays();
        let areas: Vec<_> = displays
            .iter()
            .filter_map(|d| {
                let id = u32::from(d.id());
                Some((id, area(id)?))
            })
            .collect();
        let expanded = (width.into(), height.into());
        let location = host.macos_clipboard_location();
        let frame = if matches!(location, ShowWindowLocation::Na | ShowWindowLocation::InScreen) {
            None
        } else {
            pointer_position().and_then(|(id, point)| {
                let (_, work) = areas.iter().find(|(screen, _)| *screen == id)?;
                clipboard_frame(location, id, *work, point, expanded)
            })
        }.or_else(|| restore(&areas, primary, host.macos_clipboard_position(), expanded.0, expanded.1))?;
        let display = displays
            .iter()
            .find(|d| u32::from(d.id()) == frame.screen)?
            .id();
        Some((
            Bounds::new(
                point(px(frame.x as f32), px(frame.y as f32)),
                size(px(frame.width as f32), px(frame.height as f32)),
            ),
            display,
        ))
    }

    #[derive(Default)]
    pub(crate) struct PanelPlacement {
        last: Option<Frame>,
    }

    impl PanelPlacement {
        pub(crate) fn place(
            &mut self,
            window: &Window,
            host: &HostState,
            preferred: (f64, f64),
            cx: &App,
        ) -> Result<(), String> {
            let unavailable = || cliphost_core::i18n::tr(
                "无法定位收藏面板。", "Could not position the favorites panel.",
            ).to_owned();
            let primary = u32::from(cx.primary_display().ok_or_else(unavailable)?.id());
            let screens: Vec<_> = cx.displays().into_iter().filter_map(|d| {
                let id = u32::from(d.id());
                Some((id, area(id)?))
            }).collect();
            let _ = host.restored_host_window_rect("panel");
            let frame = positioned_frame(&screens, primary, pointer_position(), host.macos_panel_position(),
                host.take_panel_show_location(), preferred).ok_or_else(unavailable)?;
            if !apply_position(window, Some(&frame)) { return Err(unavailable()); }
            self.last = None;
            Ok(())
        }

        pub(crate) fn observe(&mut self, window: &Window, host: &HostState) -> Option<crate::platform::Geometry> {
            let pinned = host.panel_window_state_dto()["isPinned"].as_bool().unwrap_or(false);
            let mut frame = Frame::default();
            let live = crate::platform::popup::with_view(window, |view| unsafe {
                eaclip_list_frame(view, false, pinned, &mut frame)
            })?;
            if !live { return None; }
            if self.last != Some(frame) {
                host.remember_macos_panel_frame(Uuid::from_bytes(area(frame.screen)?.uuid),
                    (frame.x, frame.y, frame.width, frame.height));
                self.last = Some(frame);
            }
            Some(crate::platform::Geometry {
                left: frame.x.round() as i32, top: frame.y.round() as i32,
                width: frame.width.round() as u32, height: frame.height.round() as u32, scale: 1.,
            })
        }
    }

    #[derive(Default)]
    pub struct ClipboardWindow {
        last: Option<Frame>,
        tracker: FoldTracker,
    }

    impl ClipboardWindow {
        pub(crate) fn cancel_position(window: &Window) {
            apply_position(window, None);
        }

        // Sample once per explicit Show, never on ordinary focus changes,
        // hover expansion, automatic recovery, or a background frame tick.
        pub(crate) fn present(window: &Window, host: &HostState, explicit: bool) {
            let _ = Self::present_at(window, host, explicit, pointer_position);
        }

        fn present_at(
            window: &Window,
            host: &HostState,
            explicit: bool,
            pointer: impl FnOnce() -> Option<(u32, (i32, i32))>,
        ) -> Option<Frame> {
            let location = host.take_main_show_location();
            let frame = location.and_then(|location| {
                let state = host.hide_snapshot();
                if !explicit || !state.visible || state.is_collapsed
                    || matches!(location, ShowWindowLocation::Na | ShowWindowLocation::InScreen)
                {
                    return None;
                }
                let (id, point) = pointer()?;
                clipboard_frame(location, id, area(id)?, point, host.clipboard_window_size(false))
            });
            if apply_position(window, frame.as_ref()) { frame } else { None }
        }

        #[cfg(debug_assertions)]
        pub fn check_position_at(
            window: &Window,
            host: &HostState,
            display: DisplayId,
            point: (i32, i32),
        ) -> Option<(f64, f64)> {
            assert!(cliphost_core::is_headless());
            Self::present_at(window, host, true, || Some((display.into(), point)))
                .map(|f| (f.x, f.y))
        }

        fn pointer(window: &Window, collapsed: bool, point: Option<[f64; 2]>) -> Option<bool> {
            let handle = HasWindowHandle::window_handle(window).ok()?;
            let RawWindowHandle::AppKit(app) = handle.as_raw() else {
                return None;
            };
            let position = point.as_ref().map_or(std::ptr::null(), |p| p.as_ptr());
            match unsafe { eaclip_list_pointer(app.ns_view.as_ptr(), collapsed, position) } {
                1 => Some(false),
                2 => Some(true),
                _ => None,
            }
        }

        pub(crate) fn poll(&mut self, window: &Window, host: &HostState, busy: bool) {
            self.poll_at(window, host, busy, None);
        }

        fn poll_at(
            &mut self,
            window: &Window,
            host: &HostState,
            busy: bool,
            point: Option<[f64; 2]>,
        ) -> bool {
            let stamp = host.native_clipboard_activation_stamp();
            let state = host.hide_snapshot();
            if !state.visible || state.behavior != cliphost_core::DismissBehavior::Fold {
                self.tracker = FoldTracker::default();
                if !busy {
                    host.poll_hide();
                }
                return false;
            }
            let hit = if busy
                || state.spa_modal_open
                || state.move_interaction_active
                || state.has_open_host_overlay
                || state.is_layout_busy
            {
                None
            } else {
                Self::pointer(window, state.is_collapsed, point)
            };
            let sample =
                self.tracker
                    .sample(stamp, state.is_collapsed, window.is_window_active(), hit);
            host.poll_macos_fold(stamp, state.is_collapsed, sample);
            sample.is_some()
        }

        #[cfg(debug_assertions)]
        pub fn check_fold_at(
            &mut self,
            window: &Window,
            host: &HostState,
            point: [f64; 2],
        ) -> bool {
            assert!(cliphost_core::is_headless());
            self.poll_at(window, host, false, Some(point))
        }

        /// Only the live window's NSView may be borrowed for this call.
        /// The store debounces writes and flushes the last frame on exit.
        pub fn observe(&mut self, window: &Window, host: &HostState) -> bool {
            let state = host.hide_snapshot();
            let Ok(handle) = HasWindowHandle::window_handle(window) else {
                return false;
            };
            let RawWindowHandle::AppKit(app) = handle.as_raw() else {
                return false;
            };
            let owner = window.window_handle().window_id().as_u64();
            if owner != 0 && host.host_hwnd() == owner as isize && !cliphost_core::is_headless() {
                unsafe {
                    eaclip_editor_owner(
                        app.ns_view.as_ptr(),
                        owner,
                        host.native_clipboard_list_presented(),
                    );
                }
            }
            if !state.visible {
                return false;
            }
            let mut frame = Frame::default();
            if !unsafe {
                eaclip_list_frame(
                    app.ns_view.as_ptr(),
                    state.is_collapsed,
                    state.is_pinned,
                    &mut frame,
                )
            } || state.is_collapsed != (frame.height < 80.)
            {
                return false;
            }
            if self.last != Some(frame) {
                let Some(area) = area(frame.screen) else {
                    return false;
                };
                let display = Uuid::from_bytes(area.uuid);
                if display.is_nil() {
                    // Some virtual displays have no stable identifier. Retain
                    // their points and normal size just like an older profile.
                    host.remember_host_window_rect(
                        "clipboard",
                        frame.x,
                        frame.y,
                        frame.width,
                        frame.height,
                    );
                } else {
                    host.remember_macos_clipboard_frame(
                        display,
                        (frame.x, frame.y, frame.width, frame.height),
                    );
                }
                self.last = Some(frame);
            }
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_placement_clipboard_uses_pointer_display_insets_and_expanded_dimensions() {
        use cliphost_core::window_place::ShowWindowLocation as At;
        let [(id, area), (other, second)] = screens();
        let frame = |location, point| clipboard_frame(location, id, area, point, (420., 560.)).unwrap();
        let center = frame(At::CenterScreen, (24, 5));
        assert_eq!((center.screen, center.x, center.y), (id, 570., 208.));
        let near = frame(At::MouseAround, (830, 500));
        assert_eq!((near.x, near.y), (620., 220.));
        let edge = frame(At::MouseRightBottom, (1496, 936));
        assert_eq!((edge.x, edge.y), (1080., 378.));
        let menu = frame(At::MouseRightBottom, (0, 0));
        assert_eq!((menu.x, menu.y), (60., 38.));
        let large = clipboard_frame(At::MouseAround, other, second, (980, 480), (2048., 1500.)).unwrap();
        assert_eq!((large.screen, large.x, large.y, large.width, large.height),
            (other, 0., 24., 1920., 1040.));
    }

    #[test]
    fn macos_placement_clipboard_auto_fold_and_missing_screen_leave_the_window_alone() {
        use cliphost_core::window_place::ShowWindowLocation as At;
        let (id, area) = screens()[0];
        for location in [At::Na, At::InScreen] {
            assert!(clipboard_frame(location, id, area, (640, 430), (420., 520.)).is_none());
        }
        assert!(clipboard_frame(At::MouseAround, id, area, (640, 430), (420., 36.)).is_none());
        assert!(clipboard_frame(At::MouseAround, 0, area, (640, 430), (420., 520.)).is_none());
        assert!(clipboard_frame(At::MouseAround, id, Area::default(), (640, 430), (420., 520.)).is_none());
    }

    #[test]
    fn macos_placement_panel_honors_pointer_insets_and_separate_saved_display() {
        use cliphost_core::window_place::ShowWindowLocation as At;
        let screen = Uuid::new_v4();
        let screens = [
            (1, Area { x: 0., y: 25., width: 900., height: 690., uuid: *screen.as_bytes() }),
            (2, Area { x: 56., y: 32., width: 1050., height: 760., ..Area::default() }),
        ];
        let place = |screens: &[(u32, Area)], location| positioned_frame(
            screens, 1, Some((2, (1090, 785))), Some((Some(screen), 20.5, 42.75)),
            location, (420., 520.),
        ).unwrap();
        let anchored = place(&screens, At::MouseRightBottom);
        assert_eq!((anchored.screen, anchored.x, anchored.y), (2, 686., 272.));
        let saved = place(&screens, At::Na);
        assert_eq!((saved.screen, saved.x, saved.y), (1, 20.5, 42.75));
        let fallback = place(&screens[..1], At::MouseAround);
        assert_eq!((fallback.screen, fallback.x, fallback.y), (1, 240., 110.));
    }

    #[test]
    fn macos_tool_area_uses_visible_points_without_retina_scaling() {
        let area = Area { x: 54.5, y: 25.25, width: 1100., height: 700., ..Area::default() };
        let work = tool_area(area).unwrap();
        assert_eq!((work.work.left, work.work.top), (55., 26.));
        assert_eq!((work.work.right(), work.work.bottom()), (1154., 725.));
        assert_eq!((work.dpi_scale_x, work.dpi_scale_y), (1., 1.));
        assert!(tool_area(Area { x: f64::NAN, ..area }).is_none());
        assert!(tool_area(Area { width: 0., ..area }).is_none());
        assert!(tool_area(Area { height: -2., ..area }).is_none());
    }

    #[test]
    fn macos_fold_keyboard_show_waits_for_entry_or_deactivation() {
        let mut tracker = FoldTracker::default();
        let stamp = (11, 4);
        assert_eq!(tracker.sample(stamp, false, true, Some(false)), None);
        assert_eq!(tracker.sample(stamp, false, true, Some(true)), Some(true));
        assert_eq!(tracker.sample(stamp, false, true, None), None);
        assert_eq!(tracker.sample(stamp, false, true, Some(false)), Some(false));
        assert_eq!(tracker.sample((11, 5), false, true, Some(false)), None);
        assert_eq!(
            tracker.sample((11, 5), false, false, Some(false)),
            Some(false)
        );
        assert_eq!(tracker.sample((12, 5), true, false, Some(true)), Some(true));
    }

    fn screens() -> [(u32, Area); 2] {
        [
            (
                10,
                Area {
                    x: 60.,
                    y: 38.,
                    width: 1440.,
                    height: 900.,
                    uuid: [12; 16],
                },
            ),
            (
                6,
                Area {
                    x: 0.,
                    y: 24.,
                    width: 1920.,
                    height: 1040.,
                    uuid: [15; 16],
                },
            ),
        ]
    }

    #[test]
    fn macos_placement_selects_the_same_display_in_points_despite_new_display_ids() {
        let saved = Some((Some(Uuid::from_bytes([15; 16])), 38.5, 77.));
        let mut screens = screens();
        screens[1].0 = 42;
        let frame = restore(&screens, 10, saved, 410., 623.).unwrap();
        assert_eq!(
            frame,
            Frame {
                screen: 42,
                x: 38.5,
                y: 77.,
                width: 410.,
                height: 623.
            }
        );
        let legacy = restore(&screens, 10, Some((None, 67., 88.)), 410., 623.).unwrap();
        assert_eq!((legacy.screen, legacy.x, legacy.y), (10, 67., 88.));
    }

    #[test]
    fn macos_placement_centers_missing_displays_and_avoids_the_dock_and_menu_bar() {
        let gone = Some((Some(Uuid::from_bytes([3; 16])), 1190., 820.));
        let frame = restore(&screens(), 10, gone, 500., 600.).unwrap();
        assert_eq!((frame.screen, frame.x, frame.y), (10, 530., 188.));
        let corner = restore(&screens(), 10, Some((None, -400., 1200.)), 400., 600.).unwrap();
        assert_eq!((corner.x, corner.y), (60., 338.));
        let small = restore(&screens(), 10, Some((None, 8000., 0.)), 90., 36.).unwrap();
        assert_eq!(
            (small.x, small.y, small.width, small.height),
            (1200., 38., 300., 250.)
        );
        let huge = restore(&screens(), 10, None, 5010., 4010.).unwrap();
        assert_eq!(
            (huge.x, huge.y, huge.width, huge.height),
            (60., 38., 1440., 900.)
        );
        assert!(restore(&[], 0, None, 400., 600.).is_none());
    }
}
