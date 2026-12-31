//! Placement uses AppKit screen points (bottom-left origin), even across
//! displays with different scales. Only the row hit test uses GPUI coordinates.
use super::{Action, Bounds, Pixels};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Rect {
    fn valid(self) -> bool {
        [self.x, self.y, self.w, self.h]
            .into_iter()
            .all(f64::is_finite)
            && self.w > 0.
            && self.h > 0.
    }

    fn contains(self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
struct Sample {
    owner: Rect,
    screen: Rect,
    image: Rect,
    cursor_x: f64,
    cursor_y: f64,
    local_x: f64,
    local_y: f64,
    hit: u32,
    clicked: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
struct Placement {
    frame: Rect,
    image: Rect,
}

const EDGE: f64 = 6.;
const GAP: f64 = 1.;
const MIN_WIDTH: f64 = 224.;

fn place(p: Sample, right: bool, aspect: f64) -> Option<Placement> {
    let screen = p.screen;
    let win = p.owner;
    if !screen.valid()
        || !win.valid()
        || !p.cursor_y.is_finite()
        || !aspect.is_finite()
        || aspect <= 0.
    {
        return None;
    }
    let left_space = win.x - screen.x - EDGE - GAP;
    let right_space = screen.x + screen.w - EDGE - win.x - win.w - GAP;
    let (on_right, room) = if right && right_space >= MIN_WIDTH || left_space < MIN_WIDTH {
        (true, right_space)
    } else {
        (false, left_space)
    };
    let max_h = (screen.h - EDGE * 2. - 42.).min(500.).floor();
    if room < MIN_WIDTH || max_h < 100. {
        return None;
    }
    let w = room
        .floor()
        .min(480.)
        .min((max_h * aspect + 16.).ceil().max(MIN_WIDTH));
    let iw = (w - 16.).min(max_h * aspect);
    let ih = (iw / aspect).min(max_h);
    if iw < 1. || ih < 1. {
        return None;
    }
    let h = ih.ceil().max(32.) + 42.;
    let x = if on_right {
        win.x + win.w + GAP
    } else {
        win.x - GAP - w
    };
    let y = (p.cursor_y - h / 2.)
        .round()
        .clamp(screen.y + EDGE, screen.y + screen.h - h - EDGE);
    if x < screen.x || x + w > screen.x + screen.w {
        return None;
    }
    let frame = Rect { x, y, w, h };
    let image = Rect {
        x: x + (w - iw) / 2.,
        y: y + 8. + (h - 42. - ih) / 2.,
        w: iw,
        h: ih,
    };
    Some(Placement { frame, image })
}

#[derive(Debug, PartialEq)]
enum Location {
    Row,
    Bridge,
    Crossing,
    Card,
}

fn location(input: Sample, row: Bounds<Pixels>, frame: Rect) -> Option<Location> {
    let x = input.cursor_x;
    let y = input.cursor_y;
    if frame.contains(x, y) {
        return (input.hit == 2).then_some(Location::Card);
    }
    if !(input.local_y >= f64::from(f32::from(row.top()))
        && input.local_y < f64::from(f32::from(row.bottom())))
    {
        return None;
    }
    let left = f64::from(f32::from(row.left()));
    let right = f64::from(f32::from(row.right()));
    let toward_left = frame.x < input.owner.x;
    if input.hit == 1 && (left..right).contains(&input.local_x) {
        return Some(Location::Row);
    }
    if !(frame.y..frame.y + frame.h).contains(&y) {
        return None;
    }
    // Never bridge an intervening window. If the outside edge is blocked
    // by a screen boundary, allow a brief trip across the other column.
    if input.owner.contains(x, y) && input.hit != 1 {
        return None;
    }
    let edge = if toward_left {
        x >= frame.x + frame.w && x <= input.owner.x + 18. && input.local_x <= left
    } else {
        x >= input.owner.x + input.owner.w - 18. && x < frame.x && input.local_x >= right
    };
    if edge {
        Some(Location::Bridge)
    } else if input.hit == 1
        && input.owner.contains(x, y)
        && ((toward_left && input.local_x < left) || (!toward_left && input.local_x >= right))
    {
        Some(Location::Crossing)
    } else {
        None
    }
}

fn action_mask(actions: &[Action]) -> u32 {
    actions.iter().fold(0, |flags, action| {
        flags
            | match action {
                Action::Copy => 1,
                Action::Pin => 2,
                Action::Annotate => 4,
                Action::OpenLink => 0,
            }
    })
}

fn confirmed_click(location: Location, flags: u32, clicked: u32, busy: bool) -> Option<Action> {
    if busy || location != Location::Card || flags & clicked != clicked {
        return None;
    }
    match clicked {
        1 => Some(Action::Copy),
        2 => Some(Action::Pin),
        4 => Some(Action::Annotate),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
pub(super) use native::Panel;

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use gpui::{RenderImage, Window};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::{
        ffi::c_void,
        sync::atomic::{AtomicU64, Ordering},
        time::{Duration, Instant},
    };

    unsafe extern "C" {
        fn eaclip_hover_sample(
            view: *mut c_void,
            token: u64,
            consume: bool,
            out: *mut Sample,
        ) -> bool;
        fn eaclip_hover_open(
            view: *mut c_void,
            token: u64,
            placement: *const Placement,
            actions: u32,
            english: bool,
            dark: bool,
        ) -> bool;
        fn eaclip_hover_update(
            token: u64,
            placement: *const Placement,
            caption: *const u8,
            len: usize,
            busy: bool,
            pixels: *const u8,
            width: u32,
            height: u32,
        ) -> bool;
        fn eaclip_hover_close(token: u64);
        #[cfg(debug_assertions)]
        fn eaclip_hover_smoke() -> i32;
    }

    fn view(window: &Window) -> Option<*mut c_void> {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::AppKit(handle) => Some(handle.ns_view.as_ptr()),
            _ => None,
        }
    }

    fn sample(window: &Window, token: u64, consume: bool) -> Option<Sample> {
        let mut point = Sample::default();
        unsafe { eaclip_hover_sample(view(window)?, token, consume, &mut point) }.then_some(point)
    }

    pub(crate) struct Panel {
        token: u64,
        initial: Sample,
        placement: Placement,
        row: Bounds<Pixels>,
        right: bool,
        aspect: f64,
        flags: u32,
        crossing: Option<Instant>,
        next_frame: Instant,
        index: usize,
        status: String,
        busy: bool,
    }

    impl Drop for Panel {
        fn drop(&mut self) {
            unsafe { eaclip_hover_close(self.token) }
        }
    }

    impl Panel {
        pub(crate) fn open(
            window: &Window,
            row: Bounds<Pixels>,
            right: bool,
            aspect: f32,
            image: &RenderImage,
            caption: &str,
            actions: &[Action],
            dark: bool,
        ) -> Result<Option<Self>, ()> {
            static NEXT: AtomicU64 = AtomicU64::new(1);
            let token = NEXT.fetch_add(1, Ordering::Relaxed);
            let initial = sample(window, 0, false).ok_or(())?;
            // No room is a normal inline fallback. A stale hit or another
            // window covering the original row must not show either surface.
            if location(initial, row, Rect::default()) != Some(Location::Row) {
                return Err(());
            }
            let Some(placement) = place(initial, right, aspect.into()) else {
                return Ok(None);
            };
            let flags = action_mask(actions);
            if !unsafe {
                eaclip_hover_open(
                    view(window).ok_or(())?,
                    token,
                    &placement,
                    flags,
                    cliphost_core::i18n::is_english(),
                    dark,
                )
            } {
                return Err(());
            }
            let mut panel = Self {
                token,
                initial,
                placement,
                row,
                right,
                flags,
                crossing: None,
                aspect: aspect.into(),
                next_frame: Instant::now(),
                index: 0,
                status: String::new(),
                busy: false,
            };
            panel.paint(image, caption, false, false).ok_or(())?;
            Ok(Some(panel))
        }

        fn paint(
            &mut self,
            image: &RenderImage,
            caption: &str,
            busy: bool,
            moved: bool,
        ) -> Option<()> {
            let now = Instant::now();
            let first = self.status.is_empty();
            let next = first || (image.frame_count() > 1 && now >= self.next_frame);
            if !next && !moved && busy == self.busy && self.status == caption {
                return Some(());
            }
            let (pixels, w, h) = if next {
                let index = self.index;
                let size = image.size(index);
                let (w, h) = (u32::from(size.width), u32::from(size.height));
                let bytes = image.as_bytes(index)?;
                if w > 960 || h > 960 || bytes.len() != w as usize * h as usize * 4 {
                    return None;
                }
                let (n, d) = image.delay(index).numer_denom_ms();
                let ms = n.checked_div(d).unwrap_or(100).clamp(20, 60_000);
                self.next_frame = now + Duration::from_millis(ms.into());
                self.index = (index + 1) % image.frame_count();
                (bytes.as_ptr(), w, h)
            } else {
                (std::ptr::null(), 0, 0)
            };
            self.status = caption.to_owned();
            self.busy = busy;
            unsafe {
                eaclip_hover_update(
                    self.token,
                    &self.placement,
                    caption.as_ptr(),
                    caption.len(),
                    busy,
                    pixels,
                    w,
                    h,
                )
            }
            .then_some(())
        }

        fn locate(&self, window: &Window, consume: bool) -> Option<(Sample, Location)> {
            let point = sample(window, self.token, consume)?;
            if point.owner != self.initial.owner || point.screen != self.initial.screen {
                return None;
            }
            Some((point, location(point, self.row, self.placement.frame)?))
        }

        pub(crate) fn crossing(&self, window: &Window) -> bool {
            matches!(self.locate(window, false), Some((_, Location::Crossing)))
        }

        pub(crate) fn holds_pointer(&self, window: &Window) -> bool {
            matches!(
                self.locate(window, false),
                Some((_, Location::Card | Location::Bridge))
            )
        }

        pub(crate) fn image_frame(&self, window: &Window) -> Option<[f64; 4]> {
            let (sample, Location::Card) = self.locate(window, false)? else {
                return None;
            };
            // Use the actual AppKit image view after pixel alignment. The
            // title and controls are deliberately excluded from the new pin.
            let f = sample.image;
            f.valid().then_some([f.x, f.y, f.w, f.h])
        }

        pub(crate) fn tick(
            &mut self,
            window: &Window,
            image: &RenderImage,
            caption: &str,
            busy: bool,
            actions: &[Action],
        ) -> Option<Option<Action>> {
            let (sample, region) = self.locate(window, true)?;
            if self.flags != action_mask(actions) {
                return None;
            }
            if region == Location::Crossing {
                if self.crossing.get_or_insert_with(Instant::now).elapsed()
                    > Duration::from_millis(330)
                {
                    return None;
                }
            } else {
                self.crossing = None;
            }
            let before = self.placement;
            if region == Location::Row {
                self.placement = place(sample, self.right, self.aspect)?;
            }
            self.paint(image, caption, busy, before != self.placement)?;
            Some(confirmed_click(region, self.flags, sample.clicked, busy))
        }

        #[cfg(debug_assertions)]
        pub(crate) fn smoke() {
            assert!(cliphost_core::is_headless());
            assert_eq!(unsafe { eaclip_hover_smoke() }, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    fn sample() -> Sample {
        Sample {
            owner: Rect {
                x: -880.,
                y: 180.,
                w: 320.,
                h: 560.,
            },
            screen: Rect {
                x: -1440.,
                y: 40.,
                w: 1440.,
                h: 820.,
            },
            cursor_x: -800.,
            cursor_y: 480.,
            local_x: 80.,
            local_y: 260.,
            hit: 1,
            ..Default::default()
        }
    }

    #[test]
    fn macos_hover_side_controls_reject_disabled_actions_and_stale_hits() {
        assert_eq!(
            confirmed_click(Location::Card, 1, 1, false),
            Some(Action::Copy)
        );
        for invalid in [0, 2, 3, 4, 5, 8, u32::MAX] {
            assert_eq!(confirmed_click(Location::Card, 1, invalid, false), None);
        }
        for stale in [Location::Row, Location::Bridge, Location::Crossing] {
            assert_eq!(confirmed_click(stale, 7, 1, false), None);
        }
        assert_eq!(confirmed_click(Location::Card, 7, 1, true), None);
        assert_eq!(
            confirmed_click(Location::Card, 7, 2, false),
            Some(Action::Pin)
        );
        assert_eq!(
            confirmed_click(Location::Card, 7, 4, false),
            Some(Action::Annotate)
        );
    }

    #[test]
    fn macos_hover_side_prefers_outer_column_and_fits_visible_screen() {
        let mut p = sample();
        let left = place(p, false, 1.6).unwrap();
        let right = place(p, true, 1.6).unwrap();
        assert_eq!(left.frame.x + left.frame.w + GAP, p.owner.x);
        assert_eq!(right.frame.x, p.owner.x + p.owner.w + GAP);
        assert!((left.image.w / left.image.h - 1.6).abs() < 0.001);
        assert!(left.image.y > left.frame.y);
        assert!(left.image.y + left.image.h <= left.frame.y + left.frame.h - 34.);
        p.cursor_y += 22.;
        assert_eq!(place(p, false, 1.6).unwrap().frame.y, left.frame.y + 22.);
        p.cursor_y = p.screen.y;
        assert_eq!(place(p, false, 0.1).unwrap().frame.y, p.screen.y + EDGE);
        p.cursor_y = p.screen.y + p.screen.h;
        let tall = place(p, true, 0.1).unwrap();
        assert_eq!(tall.frame.y + tall.frame.h, p.cursor_y - EDGE);
        assert!(tall.image.w < tall.frame.w - 16.);
        assert_eq!(tall.image.w / tall.image.h, 0.1);
        p.owner.x = -1400.;
        assert!(place(p, false, 1.).unwrap().frame.x > p.owner.x);
        p.owner.x = -350.;
        assert!(place(p, true, 1.).unwrap().frame.x < p.owner.x);
        p.owner = Rect {
            x: -1370.,
            w: 1300.,
            ..p.owner
        };
        assert!(place(p, false, 1.).is_none());
        assert!(place(sample(), true, f64::NAN).is_none());
        p.screen.h = 150.;
        p.owner = sample().owner;
        assert!(place(p, false, 1.).is_none());
    }

    #[test]
    fn macos_hover_side_hit_test_freezes_only_over_card_and_retires_occlusion() {
        let mut p = sample();
        let bounds = Bounds::new(point(px(6.), px(236.)), size(px(308.), px(48.)));
        let frame = place(p, false, 1.).unwrap().frame;
        assert_eq!(location(p, bounds, frame), Some(Location::Row));
        p.local_x = 2.;
        p.cursor_x = p.owner.x + 2.;
        assert_eq!(location(p, bounds, frame), Some(Location::Bridge));
        p.hit = 0;
        assert_eq!(location(p, bounds, frame), None);
        p.local_x = -0.5;
        p.cursor_x = p.owner.x - 0.5;
        assert_eq!(location(p, bounds, frame), Some(Location::Bridge));
        p.local_y += 40.;
        assert_eq!(location(p, bounds, frame), None);
        p.cursor_x = frame.x + 18.;
        p.cursor_y = frame.y + 18.;
        assert_eq!(location(p, bounds, frame), None);
        p.hit = 2;
        assert_eq!(location(p, bounds, frame), Some(Location::Card));
        p.cursor_x = frame.x - 1.;
        assert_eq!(location(p, bounds, frame), None);
        p = sample();
        p.local_y += 64.;
        assert_eq!(location(p, bounds, frame), None);
        p = sample();
        let opposite = Bounds::new(point(px(180.), px(236.)), size(px(134.), px(48.)));
        assert_eq!(location(p, opposite, frame), Some(Location::Crossing));
        p.hit = 0;
        assert_eq!(location(p, opposite, frame), None);
        assert_eq!(action_mask(&[Action::Copy, Action::OpenLink]), 1);
        assert_eq!(
            action_mask(&[Action::Copy, Action::Pin, Action::Annotate]),
            7
        );
    }
}
