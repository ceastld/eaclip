//! List previews use the pointer to choose a monitor and a vertical center.
//! Only the owner's outside edges determine horizontal placement.
use cliphost_core::window_place::{cursor_pos, overlay_work_area_from_point};
use std::time::{Duration, Instant};

/// All lengths are in the caller's coordinate space. AppKit uses points
/// (scale 1), Windows physical pixels. Room is always ordered right, left.
pub(crate) fn side_rooms(owner: (i32, i32), work: (i32, i32), gap: i32) -> (i32, i32) {
    (
        work.1.saturating_sub(owner.1).saturating_sub(gap).max(0),
        owner.0.saturating_sub(work.0).saturating_sub(gap).max(0),
    )
}

const COMFORT_DIP: f64 = 480.0;
const USABLE_DIP: f64 = 240.0;
const SWITCH_GAIN: f64 = 1.6;

pub(crate) fn default_right(rooms: (i32, i32), scale: f64) -> bool {
    f64::from(rooms.0) >= COMFORT_DIP * scale || rooms.0 >= rooms.1
}

/// In split view prefer the outside of the hovered column. A narrow
/// side can wrap text or shrink media, but may never overlap the list.
pub(crate) fn column_right(rooms: (i32, i32), scale: f64, prefer_right: bool) -> bool {
    let (near, far) = if prefer_right {
        rooms
    } else {
        (rooms.1, rooms.0)
    };
    if f64::from(near) < USABLE_DIP * scale && near < far {
        !prefer_right
    } else {
        prefer_right
    }
}

pub(crate) struct ImageFit {
    pub size: (u32, u32),
    pub pad: i32,
    pub meta: i32,
    pub max: (i32, i32),
}

/// Preserve the source aspect ratio, with a maximum zoom of 100%. Callers
/// apply platform-specific pixel alignment after choosing the layout.
pub(crate) fn fit_image(size: (u32, u32), available: (i32, i32)) -> (f64, f64) {
    let ratio = (f64::from(available.0.max(1)) / f64::from(size.0.max(1)))
        .min(f64::from(available.1) / f64::from(size.1.max(1)))
        .min(1.0);
    (f64::from(size.0) * ratio, f64::from(size.1) * ratio)
}

impl ImageFit {
    pub(crate) fn size_in(&self, room: i32) -> (f64, f64) {
        let width = (room.min(self.max.0) - 2 * self.pad).max(1);
        let height = (self.max.1 - 2 * self.pad - self.meta).max(1);
        fit_image(self.size, (width, height))
    }

    /// Outside a split view, keep the previous side unless this image would
    /// be both too narrow there and substantially larger across the window.
    pub fn right(
        &self,
        rooms: (i32, i32),
        scale: f64,
        preferred: Option<bool>,
        locked: Option<bool>,
    ) -> bool {
        if let Some(prefer) = preferred {
            return column_right(rooms, scale, prefer);
        }
        let right = locked.unwrap_or_else(|| default_right(rooms, scale));
        let (here, there) = if right {
            (self.size_in(rooms.0), self.size_in(rooms.1))
        } else {
            (self.size_in(rooms.1), self.size_in(rooms.0))
        };
        if here.0 < USABLE_DIP * scale
            && there.0 * there.1 >= here.0 * here.1 * SWITCH_GAIN * SWITCH_GAIN
        {
            !right
        } else {
            right
        }
    }
}

/// Only a change of row needs a transition. The destination is sampled on
/// every frame so moving inside the new row never queues another animation.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CenterMotion {
    from: i32,
    start: Instant,
}

impl CenterMotion {
    const DURATION: Duration = Duration::from_millis(100);

    pub fn new(from: i32, target: i32, start: Instant) -> Option<Self> {
        (from.abs_diff(target) > 1).then_some(Self { from, start })
    }

    pub fn step(motion: &mut Option<Self>, target: i32, now: Instant) -> i32 {
        let Some(Self { from, start }) = *motion else {
            return target;
        };
        let elapsed = now.saturating_duration_since(start);
        if elapsed >= Self::DURATION {
            *motion = None;
            return target;
        }
        let remaining = 1.0 - elapsed.as_secs_f64() / Self::DURATION.as_secs_f64();
        let distance = f64::from(from) - f64::from(target);
        (f64::from(target) + distance * remaining * remaining).round() as i32
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CursorAnchor {
    pub y: i32,
    pub gap: i32,
    pub work: (i32, i32, i32, i32),
    pub scale: f64,
}

impl CursorAnchor {
    pub fn sample([left, top, right, bottom]: [i32; 4]) -> Option<Self> {
        let (x, y) = cursor_pos()?;
        // A leave can still be queued while an image finishes decoding.
        if !(left..right).contains(&x) || !(top..bottom).contains(&y) {
            return None;
        }
        let area = overlay_work_area_from_point(x, y)?;
        let work = area.work;
        Some(Self::new(
            (x, y),
            (
                work.left as i32,
                work.top as i32,
                work.right() as i32,
                work.bottom() as i32,
            ),
            area.dpi_scale_y,
        ))
    }

    pub fn new((_, y): (i32, i32), work: (i32, i32, i32, i32), scale: f64) -> Self {
        Self {
            y: y.clamp(work.1, work.3),
            gap: (12.0 * scale).round() as i32,
            work,
            scale,
        }
    }

    pub fn center_top(self, height: i32) -> i32 {
        self.top_for_center(height, height / 2)
    }

    pub fn top_for_center(self, height: i32, center: i32) -> i32 {
        let (_, top, _, bottom) = self.work;
        (self.y - center).clamp(top, (bottom - height).max(top))
    }

    /// Stop following as soon as the pointer leaves the source for the preview.
    pub fn tracking(
        self,
        [left, top, right, bottom]: [i32; 4],
        (x, y): (i32, i32),
    ) -> Option<Self> {
        let (l, t, r, b) = self.work;
        (y != self.y
            && (left..right).contains(&x)
            && (top..bottom).contains(&y)
            && (l..r).contains(&x)
            && (t..b).contains(&y))
        .then_some(Self { y, ..self })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_image_fit_preserves_small_sources_and_scales_by_the_tighter_edge() {
        assert_eq!(fit_image((60, 40), (480, 320)), (60., 40.));
        assert_eq!(fit_image((1600, 1000), (400, 500)), (400., 250.));
        assert_eq!(fit_image((1000, 1600), (480, 400)), (250., 400.));
    }

    #[test]
    fn hover_image_side_scales_the_thresholds_and_respects_split_columns() {
        for scale in [1, 2] {
            let rooms = side_rooms(
                (-500 * scale, -200 * scale),
                (-1200 * scale, 292 * scale),
                12 * scale,
            );
            assert_eq!(rooms, (480 * scale, 688 * scale));
            let fit = ImageFit {
                size: (3840, 2160),
                pad: 8 * scale,
                meta: 26 * scale,
                max: (960 * scale, 640 * scale),
            };
            let right = |width, preferred, locked| {
                fit.right((width * scale, rooms.1), scale.into(), preferred, locked)
            };
            assert!(right(480, None, None));
            assert!(!right(479, None, None));
            assert!(!right(480, Some(false), Some(true)));
            assert!(right(240, Some(true), Some(false)));
            assert!(!right(239, Some(true), Some(true)));
            assert!(right(300, None, Some(true)));
            assert!(!right(235, None, Some(true)));
            let small = ImageFit {
                size: (60, 60),
                ..fit
            };
            assert!(small.right((235 * scale, rooms.1), scale.into(), None, Some(true)));
        }
    }

    #[test]
    fn warm_switch_uses_elapsed_time_and_finishes_at_the_live_pointer() {
        let t = Instant::now();
        let mut motion = CenterMotion::new(-80, 20, t);
        assert_eq!(CenterMotion::step(&mut motion, 20, t), -80);
        assert_eq!(
            CenterMotion::step(&mut motion, 20, t + Duration::from_millis(50)),
            -5
        );
        assert_eq!(
            CenterMotion::step(&mut motion, 39, t + CenterMotion::DURATION),
            39
        );
        assert!(motion.is_none());
        assert_eq!(
            CenterMotion::step(&mut motion, 43, t + CenterMotion::DURATION),
            43
        );
        assert!(CenterMotion::new(43, 44, t).is_none());
    }

    #[test]
    fn reversing_starts_at_the_displayed_center_without_overshoot() {
        let t = Instant::now();
        let mut motion = CenterMotion::new(20, 160, t);
        let turn = t + Duration::from_millis(28);
        let visible = CenterMotion::step(&mut motion, 160, turn);
        let mut reverse = CenterMotion::new(visible, -56, turn);
        assert_eq!(CenterMotion::step(&mut reverse, -56, turn), visible);
        let mut last = visible;
        for ms in [7, 15, 29, 49, 88, 120] {
            let next = CenterMotion::step(&mut reverse, -56, turn + Duration::from_millis(ms));
            assert!((-56..=last).contains(&next));
            last = next;
        }
        assert_eq!(last, -56);
    }

    #[test]
    fn item_centers_on_pointer_and_clamps_only_at_work_edges() {
        let top = |y| CursorAnchor::new((-900, y), (-1920, -200, 0, 840), 1.5).center_top(200);
        assert_eq!(top(-199), -200);
        assert_eq!(top(-99), -199);
        assert_eq!(top(411), 311);
        assert_eq!(top(739), 639);
        assert_eq!(top(839), 640);
    }

    #[test]
    fn tracking_is_vertical_and_only_within_the_source_row_and_work_area() {
        let a = CursorAnchor::new((-200, 120), (-1920, -200, 0, 840), 1.5);
        let row = [-240, 90, 20, 150];
        assert_eq!(a.gap, 18);
        assert!(a.tracking(row, (-20, 120)).is_none());
        assert_eq!(a.tracking(row, (-20, 138)).unwrap().center_top(140), 68);
        assert!(a.tracking(row, (-250, 100)).is_none());
        assert!(a.tracking(row, (-20, 150)).is_none());
        assert!(a.tracking(row, (5, 100)).is_none());
    }
}
