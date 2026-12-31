//! Placement uses AppKit screen points (bottom-left origin), even across
//! displays with different scales. Only the row hit test uses GPUI coordinates.
use super::{Action, Bounds, Pixels};
use crate::hover::placement::{side_rooms, CenterMotion, CursorAnchor, ImageFit};
use std::time::Instant;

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

const EDGE: i32 = 6;
const MIN_WIDTH: f64 = 224.;
const MAX_WIDTH: i32 = 480;

/// No media, source identity or command survives a row switch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Previous {
    owner: Rect,
    screen: Rect,
    right: bool,
    center: i32,
}

struct Layout {
    placement: Placement,
    anchor: CursorAnchor,
    right: bool,
    motion: Option<CenterMotion>,
}

impl Layout {
    fn previous(&self, p: Sample) -> Previous {
        let image = self.placement.image;
        Previous {
            owner: p.owner,
            screen: p.screen,
            right: self.right,
            center: (p.screen.y + p.screen.h - image.y - image.h / 2.).floor() as i32,
        }
    }

    // Convert the vertical axis at the AppKit boundary. Center the image
    // under the pointer, accounting for the 26pt controls above the image.
    fn follow(&mut self, p: Sample, now: Instant) -> Option<()> {
        let top = p.screen.y + p.screen.h;
        if !p.cursor_y.is_finite() {
            return None;
        }
        let target =
            ((top - p.cursor_y).round() as i32).clamp(self.anchor.work.1, self.anchor.work.3);
        self.anchor.y = CenterMotion::step(&mut self.motion, target, now);
        let frame = &mut self.placement.frame;
        let height = frame.h as i32;
        let y = self.anchor.top_for_center(height, height / 2 + 13);
        frame.y = top - f64::from(y + height);
        let image = &mut self.placement.image;
        image.y = frame.y + 8. + (frame.h - 42. - image.h) / 2.;
        Some(())
    }
}

fn layout(
    p: Sample,
    preferred: Option<bool>,
    previous: Option<Previous>,
    size: (u32, u32),
    now: Instant,
) -> Option<Layout> {
    let screen = p.screen;
    let win = p.owner;
    if !screen.valid() || !win.valid() || !p.cursor_y.is_finite() {
        return None;
    }
    let max_h = (screen.h - f64::from(EDGE * 2) - 42.).min(500.).floor();
    if max_h < 100. || screen.w < MIN_WIDTH || size.0 == 0 || size.1 == 0 {
        return None;
    }
    // Screen-local whole points, rounded inward at both owner edges.
    let work = (
        EDGE,
        EDGE,
        screen.w.floor() as i32 - EDGE,
        screen.h.floor() as i32 - EDGE,
    );
    let target = (screen.y + screen.h - p.cursor_y).round() as i32;
    let anchor = CursorAnchor::new((0, target), work, 1.);
    let left = win.x - screen.x;
    let rooms = side_rooms(
        (left.floor() as i32, (left + win.w).ceil() as i32),
        (work.0, work.2),
        anchor.gap,
    );
    let previous = previous.filter(|old| old.owner == win && old.screen == screen);
    let fit = ImageFit {
        size,
        pad: 8,
        meta: 26,
        max: (MAX_WIDTH, max_h as i32 + 42),
    };
    let right = fit.right(
        rooms,
        anchor.scale,
        preferred,
        previous.map(|old| old.right),
    );
    let room = if right { rooms.0 } else { rooms.1 };
    // AppKit's caption and buttons require a 224pt panel. Fall back to
    // the inline card if neither outside edge can accommodate the panel.
    if f64::from(room) < MIN_WIDTH {
        return None;
    }
    let (iw, ih) = fit.size_in(room);
    let w = (iw + 16.)
        .ceil()
        .clamp(MIN_WIDTH, f64::from(room.min(MAX_WIDTH)));
    let ih = ih.min(max_h);
    if iw < 1. || ih < 1. {
        return None;
    }
    let h = ih.ceil().max(32.) + 42.;
    let gap = f64::from(anchor.gap);
    let x = if right {
        win.x + win.w + gap
    } else {
        win.x - gap - w
    };
    if x < screen.x || x + w > screen.x + screen.w {
        return None;
    }
    let frame = Rect { x, y: 0., w, h };
    let image = Rect {
        x: x + (w - iw) / 2.,
        y: 0.,
        w: iw,
        h: ih,
    };
    let motion = previous
        .filter(|old| old.right == right)
        .and_then(|old| CenterMotion::new(old.center, anchor.y, now));
    let mut layout = Layout {
        placement: Placement { frame, image },
        anchor,
        right,
        motion,
    };
    layout.follow(p, now)?;
    Some(layout)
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
        time::Duration,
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
        layout: Layout,
        row: Bounds<Pixels>,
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
            preferred: Option<bool>,
            previous: Option<Previous>,
            size: (u32, u32),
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
            let Some(layout) = layout(initial, preferred, previous, size, Instant::now()) else {
                return Ok(None);
            };
            let flags = action_mask(actions);
            if !unsafe {
                eaclip_hover_open(
                    view(window).ok_or(())?,
                    token,
                    &layout.placement,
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
                layout,
                row,
                flags,
                crossing: None,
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
                    &self.layout.placement,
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
            Some((
                point,
                location(point, self.row, self.layout.placement.frame)?,
            ))
        }

        pub(crate) fn previous(&self) -> Previous {
            self.layout.previous(self.initial)
        }

        pub(crate) fn returned_to_list(&self, window: &Window) -> bool {
            sample(window, self.token, false).is_some_and(|p| {
                p.owner == self.initial.owner
                    && p.screen == self.initial.screen
                    && p.hit == 1
                    && location(p, self.row, self.layout.placement.frame).is_none()
            })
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
            let before = self.layout.placement;
            if region == Location::Row {
                self.layout.follow(sample, Instant::now())?;
            } else {
                self.layout.motion = None;
            }
            self.paint(image, caption, busy, before != self.layout.placement)?;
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

    fn place(p: Sample, right: bool, aspect: f64) -> Option<Placement> {
        layout(
            p,
            Some(right),
            None,
            ((aspect * 600.) as u32, 600),
            Instant::now(),
        )
        .map(|layout| layout.placement)
    }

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
    fn macos_hover_side_single_and_split_share_the_windows_room_and_lock_rules() {
        let t = Instant::now();
        let mut p = sample();
        p.owner.x = -820.; // 482pt on the right, 602pt on the left.
        let image = (960, 600);
        let single = layout(p, None, None, image, t).unwrap();
        assert!(single.right);
        let history = layout(p, Some(false), None, image, t).unwrap();
        assert!(!history.right);
        assert!(layout(p, Some(true), None, image, t).unwrap().right);
        p.owner.x = -570.; // Right panel fits, but its 232pt are below the usable width.
        assert!(!layout(p, Some(true), None, image, t).unwrap().right);
        assert!(!layout(p, None, None, image, t).unwrap().right);
        let locked = single.previous(p);
        let small = layout(p, None, Some(locked), (60, 60), t).unwrap();
        assert!(small.right);
        assert_eq!(small.placement.image.w, 60.);
        assert_eq!(small.placement.frame.w, MIN_WIDTH);
        let large = layout(p, None, Some(locked), image, t).unwrap();
        assert!(!large.right);
        assert!(large.motion.is_none());
        let previous = small.previous(p);
        p.owner.x -= 1.;
        assert!(!layout(p, None, Some(previous), (60, 60), t).unwrap().right);
        p.owner = previous.owner;
        p.screen.y -= 5.;
        assert!(!layout(p, None, Some(previous), (60, 60), t).unwrap().right);
    }

    #[test]
    fn macos_hover_side_warm_motion_centers_the_image_and_follows_live_pointer() {
        use std::time::Duration;
        let t = Instant::now();
        let mut p = sample();
        let start = layout(p, None, None, (960, 600), t).unwrap();
        let old = start.previous(p);
        let center = |layout: &Layout| {
            let image = layout.placement.image;
            image.y + image.h / 2.
        };
        assert_eq!(center(&start), p.cursor_y);
        p.cursor_y -= 80.;
        let mut next = layout(p, None, Some(old), (960, 600), t).unwrap();
        assert_eq!(center(&next), center(&start));
        next.follow(p, t + Duration::from_millis(50)).unwrap();
        assert_eq!(center(&next), p.cursor_y + 20.);
        p.cursor_y -= 25.;
        next.follow(p, t + Duration::from_millis(100)).unwrap();
        assert_eq!(center(&next), p.cursor_y);
        assert_eq!(next.placement.frame.x, start.placement.frame.x);
        assert!(next.motion.is_none());
        let flipped = layout(p, Some(false), Some(old), (960, 600), t).unwrap();
        assert_eq!(center(&flipped), p.cursor_y);
        assert!(flipped.motion.is_none());
    }

    #[test]
    fn macos_hover_side_prefers_outer_column_and_fits_visible_screen() {
        let mut p = sample();
        let left = place(p, false, 1.6).unwrap();
        let right = place(p, true, 1.6).unwrap();
        assert_eq!(left.frame.x + left.frame.w + 12., p.owner.x);
        assert_eq!(right.frame.x, p.owner.x + p.owner.w + 12.);
        assert!((left.image.w / left.image.h - 1.6).abs() < 0.001);
        assert!(left.image.y > left.frame.y);
        assert!(left.image.y + left.image.h <= left.frame.y + left.frame.h - 34.);
        p.cursor_y += 22.;
        assert_eq!(place(p, false, 1.6).unwrap().frame.y, left.frame.y + 22.);
        p.cursor_y = p.screen.y;
        assert_eq!(
            place(p, false, 0.1).unwrap().frame.y,
            p.screen.y + f64::from(EDGE)
        );
        p.cursor_y = p.screen.y + p.screen.h;
        let tall = place(p, true, 0.1).unwrap();
        assert_eq!(tall.frame.y + tall.frame.h, p.cursor_y - f64::from(EDGE));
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
