//! Standalone image editing shares a movable drawing strip and fit area.
//! All bar rectangles are in logical points measured from the top left.
use super::{primary_rows, primary_width, Item, Kind, GAP};
use crate::{geometry::Rect, toolbar_popup::PanelRect};

pub(crate) const IMAGE_HEADER: f32 = 52.;
pub(crate) const IMAGE_FOOTER: f32 = 32.;
pub(crate) const STRIP_PADDING_Y: f32 = 6.;
const INSET: f32 = STRIP_PADDING_Y + 1.;
const MARGIN: f32 = 12.;
const PROPERTY_GAP: f32 = 8.;
const TWO_PROPERTY_ROWS: f32 = 78.;

pub(crate) fn available(width: f32) -> f32 {
    (width - 2. * MARGIN).max(64.)
}

pub(crate) fn items(slots: usize) -> impl Iterator<Item = Item> {
    let button = |kind| Item { kind, index: 0 };
    [
        button(Kind::Grip),
        button(Kind::Edit),
        button(Kind::Crop),
        button(Kind::Separator),
    ]
    .into_iter()
    .chain((0..slots).map(|index| Item {
        kind: Kind::Slot,
        index,
    }))
    .chain([
        Item {
            kind: Kind::Separator,
            index: 1,
        },
        button(Kind::Recognize),
        button(Kind::More),
    ])
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ImageStrip {
    pub button: f32,
    pub row: f32,
    pub width: f32,
    pub height: f32,
}

pub(crate) struct Placement {
    pub monitor: PanelRect,
    pub primary: PanelRect,
    pub properties: PanelRect,
    pub properties_above: bool,
}

impl ImageStrip {
    pub fn new(width: f32, slots: usize, english: bool) -> Self {
        let budget = available(width);
        let label = if english { 68. } else { 56. };
        let mut sizes: Vec<_> = items(slots).map(|item| item.width_with(label)).collect();
        let (button, row) = if primary_width(&sizes) <= budget {
            (label, 50.)
        } else {
            for (size, item) in sizes.iter_mut().zip(items(slots)) {
                *size = item.width_with(36.);
            }
            (36., 36.)
        };
        let width = primary_width(&sizes).min(budget);
        let rows = primary_rows(&sizes, width);
        Self {
            button,
            row,
            width,
            height: rows * row + (rows - 1.) * GAP + 2. * INSET,
        }
    }

    pub fn bottom_inset(self) -> f32 {
        bottom_inset(self.height)
    }

    pub fn place(
        self,
        width: f32,
        height: f32,
        position: Option<(f32, f32)>,
        property_size: (f32, f32),
    ) -> Placement {
        let monitor = PanelRect {
            x: 0.,
            y: IMAGE_HEADER,
            width,
            height: (height - IMAGE_HEADER - IMAGE_FOOTER).max(1.),
        };
        let (pw, ph) = property_size;
        let (x, y) = position.unwrap_or(((width - self.width) / 2., height - self.bottom_inset()));
        let top = monitor.y + 10.;
        let bottom = monitor.bottom() - 10.;
        let mut primary = PanelRect {
            x: x.clamp(MARGIN, (width - self.width - MARGIN).max(MARGIN)),
            y: y.clamp(top, (bottom - self.height).max(top)),
            width: self.width,
            height: self.height,
        };
        let properties_above =
            primary.y - top >= ph + PROPERTY_GAP || primary.y - top >= bottom - primary.bottom();
        let pw = pw.min(available(width));
        // Near the middle of a very short editor neither side may have room.
        // Keep both panels outside the header/footer, preserving their gap.
        if pw > 0. && ph > 0. && self.height + PROPERTY_GAP + ph <= monitor.height {
            if properties_above {
                primary.y = primary.y.max(monitor.y + PROPERTY_GAP + ph);
            } else {
                primary.y = primary
                    .y
                    .min(monitor.bottom() - self.height - PROPERTY_GAP - ph);
            }
        }
        let properties = PanelRect {
            x: (primary.x + (self.width - pw) / 2.)
                .clamp(MARGIN, (width - pw - MARGIN).max(MARGIN)),
            y: if properties_above {
                primary.y - PROPERTY_GAP - ph
            } else {
                primary.bottom() + PROPERTY_GAP
            },
            width: pw,
            height: ph,
        };
        Placement {
            monitor,
            primary,
            properties,
            properties_above,
        }
    }

    #[cfg(any(target_os = "macos", test))]
    pub(super) fn controls(self, slots: usize, output: &mut [std::mem::MaybeUninit<super::Spec>]) {
        let mut next = 0;
        super::flow(
            items(slots),
            self.width,
            |item| item.width_with(self.button),
            |item, x, row| {
                output[next].write(super::Spec::control(
                    item,
                    x,
                    row,
                    self.button,
                    self.row,
                    INSET,
                ));
                next += 1;
            },
        );
    }
}

fn bottom_inset(strip_height: f32) -> f32 {
    IMAGE_FOOTER + MARGIN + strip_height
}

// Preserve the original physical-pixel rounding for the Windows viewport.
// Reserve a constant property budget so switching tools doesn't change zoom.
pub(crate) fn fit_area(host: (u32, u32), dpi: f32, strip_height: f32) -> Rect {
    let margin = ((18. * dpi).round() as u32).min(host.0 / 4);
    let top = (((IMAGE_HEADER + 16.) * dpi).round() as u32).min(host.1 / 3);
    let properties = if host.0 as f32 / dpi < 860. {
        TWO_PROPERTY_ROWS
    } else {
        48.
    };
    let bottom = (((bottom_inset(strip_height) + properties + 16.) * dpi).round() as u32)
        .min(host.1.saturating_sub(top + (host.1 / 6).max(1)));
    Rect {
        x: margin,
        y: top,
        width: host.0.saturating_sub(margin * 2).max(1),
        height: host.1.saturating_sub(top + bottom).max(1),
    }
}

#[cfg(all(windows, test))]
#[test]
fn shared_image_toolbar_reserves_the_windows_two_row_property_height() {
    assert_eq!(TWO_PROPERTY_ROWS, crate::property_items::bar_height(2));
}

#[cfg(test)]
mod tests {
    use super::super::{rustshot_image_toolbar_layout, rustshot_image_toolbar_viewport, Spec};
    use super::*;
    use std::ptr::null;

    fn layout(
        slots: usize,
        window: [f32; 2],
        english: bool,
        position: Option<[f32; 2]>,
        properties: Option<[f32; 2]>,
    ) -> Vec<Spec> {
        let [w, h] = window;
        let position = position.as_ref().map_or(null(), |p| p.as_ptr());
        let properties = properties.as_ref().map_or(null(), |p| p.as_ptr());
        let mut records = [Spec::default(); 137];
        let n = unsafe {
            rustshot_image_toolbar_layout(
                slots,
                w,
                h,
                english,
                position,
                properties,
                records.as_mut_ptr(),
                records.len(),
            )
        };
        if n > 0 {
            assert_eq!(n, slots + 9);
        }
        records[..n].to_vec()
    }

    #[test]
    fn shared_image_toolbar_centers_labels_and_preserves_command_order() {
        for (english, width, button) in [(false, 634., 56.), (true, 754., 68.)] {
            let bar = layout(6, [860., 600.], english, None, Some([312., 42.]));
            assert_eq!(
                bar.iter().map(|s| s.kind).collect::<Vec<_>>(),
                [0, 0, 1, 2, 14, 4, 3, 3, 3, 3, 3, 3, 4, 9, 15]
            );
            let main = bar[0];
            assert_eq!((main.x, main.y), ((860. - width) / 2., 492.));
            assert_eq!((main.width, main.height), (width, 64.));
            assert_eq!((bar[1].x, bar[1].y), (274., 442.));
            assert_eq!((bar[2].x, bar[2].y, bar[2].height), (9., 16., 32.));
            assert_eq!(
                (bar[3].x, bar[3].y, bar[3].width, bar[3].height),
                (25., 7., button, 50.)
            );
            assert_eq!((bar[5].width, bar[5].height, bar[5].y), (1., 18., 23.));
            assert_eq!(bar[12].index, 1);
            for (i, tile) in bar[6..12].iter().enumerate() {
                assert_eq!(tile.index as usize, i);
                assert_eq!(tile.width, button);
            }
            assert_eq!(bar[14].x + button + 9., width);
            let compact = layout(6, [width + 23., 600.], english, None, None);
            assert_eq!((compact[0].width, compact[0].height), (434., 50.));
            assert_eq!(compact[1], Spec::default());
            assert_eq!((compact[3].width, compact[3].height), (36., 36.));
        }
    }

    #[test]
    fn shared_image_toolbar_keeps_wrapped_and_dragged_controls_visible() {
        for (slots, window, height) in [
            (0, [360., 240.], 64.),
            (6, [360., 240.], 88.),
            (9, [480., 360.], 88.),
            (24, [520., 400.], 126.),
        ] {
            for position in [
                None,
                Some([-500., -500.]),
                Some([220., 110.]),
                Some([800., 900.]),
            ] {
                let bar = layout(slots, window, true, position, Some([312., 42.]));
                let main = bar[0];
                let props = bar[1];
                assert_eq!(main.height, height);
                assert!(props.y + props.height + 8. == main.y || main.y + height + 8. == props.y);
                for s in [main, props] {
                    assert!(s.x >= 12. && s.x + s.width <= window[0] - 12.);
                    assert!(s.y >= IMAGE_HEADER && s.y + s.height <= window[1] - IMAGE_FOOTER);
                }
                for (i, s) in bar[2..].iter().enumerate() {
                    assert!(s.x >= 9. && s.x + s.width <= main.width - 9.);
                    assert!(s.y >= 7. && s.y + s.height <= main.height - 7.);
                    if i > 0 {
                        let prev = bar[i + 1];
                        assert!(prev.x + prev.width <= s.x || prev.y + prev.height <= s.y);
                    }
                }
            }
        }
    }

    #[test]
    fn shared_image_toolbar_rejects_overflow_and_does_not_fill_short_buffers() {
        let window = [480., 360.];
        for size in [
            [359., 360.],
            [480., 239.],
            [f32::INFINITY, 600.],
            [480., f32::NAN],
        ] {
            assert!(layout(6, size, false, None, None).is_empty());
        }
        for props in [
            [457., 42.],
            [100., 250.],
            [-1., 42.],
            [0., 42.],
            [32., f32::NAN],
        ] {
            assert!(layout(9, window, false, None, Some(props)).is_empty());
        }
        assert!(layout(128, window, false, None, None).is_empty());
        assert!(layout(usize::MAX, window, true, None, None).is_empty());
        assert!(layout(6, window, false, Some([0., f32::NAN]), None).is_empty());
        let mut s = Spec {
            kind: 99,
            ..Spec::default()
        };
        let n = unsafe {
            rustshot_image_toolbar_layout(6, 480., 360., true, null(), null(), &mut s, 1)
        };
        assert_eq!((n, s.kind), (15, 99));
    }

    #[test]
    fn shared_image_toolbar_fit_area_matches_physical_rounding_and_small_windows() {
        let mut out = [0.; 4];
        for (w, h, strip, expected) in [
            (860., 600., 64., [18., 68., 824., 360.]),
            (480., 360., 88., [18., 68., 444., 66.]),
            (360., 240., 88., [18., 68., 324., 40.]),
        ] {
            assert!(unsafe { rustshot_image_toolbar_viewport(w, h, strip, out.as_mut_ptr()) });
            assert_eq!(out, expected);
        }
        let last = out;
        for invalid in [0., 49., 300., f32::NAN, f32::INFINITY] {
            assert!(!unsafe {
                rustshot_image_toolbar_viewport(480., 360., invalid, out.as_mut_ptr())
            });
            assert_eq!(out, last);
        }
        let area = fit_area((650, 500), 1.25, 50.);
        assert_eq!(
            (area.x, area.y, area.width, area.height),
            (23, 85, 604, 180)
        );
    }
}
