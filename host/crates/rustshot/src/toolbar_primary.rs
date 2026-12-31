//! The capture toolbar uses one order and one set of logical dimensions.
//! GPUI wraps the children using these metrics. AppKit takes the same rows
//! as explicit top-left rectangles, independently of the display scale.

pub(crate) const TOOL_WIDTH: f32 = 32.;
pub(crate) const GRIP_WIDTH: f32 = 14.;
pub(crate) const PADDING_X: f32 = 8.;
pub(crate) const PADDING_Y: f32 = 7.;
pub(crate) const GAP: f32 = 2.;
pub(crate) const SEPARATOR_WIDTH: f32 = 1.;
pub(crate) const SEPARATOR_HEIGHT: f32 = 18.;
pub(crate) const SEPARATOR_MARGIN: f32 = 4.;
const INSET_X: f32 = PADDING_X + 1.; // panel border
const INSET_Y: f32 = PADDING_Y + 1.;

// Stable wire identifiers. Crop and More are editor-only GPUI controls.
// A screenshot has independent selection controls outside the main bar.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Grip = 1,
    Edit = 2,
    Slot = 3,
    Separator = 4,
    Undo = 5,
    Redo = 6,
    LongCapture = 7,
    Video = 8,
    Recognize = 9,
    Pin = 10,
    Save = 11,
    Cancel = 12,
    Confirm = 13,
    Crop = 14,
    More = 15,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub kind: Kind,
    pub index: usize,
}

impl Item {
    fn width(self) -> f32 {
        match self.kind {
            Kind::Grip => GRIP_WIDTH,
            Kind::Separator => SEPARATOR_WIDTH + 2. * SEPARATOR_MARGIN,
            _ => TOOL_WIDTH,
        }
    }
}

pub(crate) fn items(slots: usize, editor: bool) -> impl Iterator<Item = Item> {
    use Kind::*;
    let button = |kind| Item { kind, index: 0 };
    let separator = |index| Item {
        kind: Separator,
        index,
    };
    [button(Grip)]
        .into_iter()
        .chain(editor.then_some(button(Crop)))
        .chain([button(Edit)])
        .chain((0..slots).map(|index| Item { kind: Slot, index }))
        .chain([separator(0), button(Undo), button(Redo)])
        .chain(editor.then_some(button(More)))
        .chain([
            separator(1),
            button(LongCapture),
            button(Video),
            separator(2),
            button(Recognize),
            separator(3),
            button(Pin),
            button(Save),
            button(Cancel),
            button(Confirm),
        ])
}

pub(crate) fn widths(slots: usize, editor: bool) -> Vec<f32> {
    items(slots, editor).map(Item::width).collect()
}

pub(crate) fn primary_width(items: &[f32]) -> f32 {
    items.iter().sum::<f32>() + items.len().saturating_sub(1) as f32 * GAP + 2. * INSET_X
}

pub(crate) fn primary_height(rows: f32) -> f32 {
    rows * TOOL_WIDTH + (rows - 1.) * GAP + 2. * INSET_Y
}

fn flow<T: Copy>(
    items: impl IntoIterator<Item = T>,
    width: f32,
    measure: impl Fn(T) -> f32,
    mut place: impl FnMut(T, f32, f32),
) -> f32 {
    let mut rows = 1.;
    let mut used = 0.;
    for item in items {
        let size = measure(item);
        let mut start = if used == 0. { 0. } else { used + GAP };
        if start + size > width - 2. * INSET_X && used > 0. {
            rows += 1.;
            start = 0.;
        }
        place(
            item,
            INSET_X + start,
            INSET_Y + (rows - 1.) * (TOOL_WIDTH + GAP),
        );
        used = start + size;
    }
    rows
}

#[cfg(any(windows, test))]
pub(crate) fn primary_rows(items: &[f32], width: f32) -> f32 {
    flow(
        items.iter().copied(),
        width,
        std::convert::identity,
        |_, _, _| {},
    )
}

/// Background, foreground, muted text, border, hover, selection and accent.
pub(crate) const fn colors(light: bool) -> [u32; 7] {
    if light {
        [
            0xfafcfe, 0x374351, 0x667482, 0xdce3e9, 0xeaf0f3, 0xdcefe7, 0x126d4e,
        ]
    } else {
        [
            0x1d222a, 0xd9e2e9, 0x8997a6, 0x3d4651, 0x303a45, 0x28473d, 0x40ce9d,
        ]
    }
}

#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_toolbar_color(light: bool, index: usize) -> u32 {
    colors(light).get(index).copied().unwrap_or_default()
}

#[cfg(any(target_os = "macos", test))]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Spec {
    kind: u32,
    index: u32,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

/// Return the required element count, including the panel at index zero.
/// A missing or short buffer is a size query and is never partially filled.
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_toolbar_layout(
    slots: usize,
    available: f32,
    specs: *mut Spec,
    capacity: usize,
) -> usize {
    if slots > 128 || !available.is_finite() || available < TOOL_WIDTH + 2. * INSET_X {
        return 0;
    }
    let sizes = widths(slots, false);
    let required = sizes.len() + 1;
    if specs.is_null() || capacity < required {
        return required;
    }
    let width = primary_width(&sizes).min(available);
    // SAFETY: The caller provides aligned, writable space for capacity records.
    // The contents may be uninitialized and are never read by this function.
    let output = unsafe {
        std::slice::from_raw_parts_mut(specs.cast::<std::mem::MaybeUninit<Spec>>(), required)
    };
    let mut next = 1;
    let rows = flow(items(slots, false), width, Item::width, |item, x, y| {
        let separator = item.kind == Kind::Separator;
        let height = if separator {
            SEPARATOR_HEIGHT
        } else {
            TOOL_WIDTH
        };
        output[next].write(Spec {
            kind: item.kind as u32,
            index: item.index as u32,
            x: if separator { x + SEPARATOR_MARGIN } else { x },
            y: y + (TOOL_WIDTH - height) / 2.,
            width: if separator {
                SEPARATOR_WIDTH
            } else {
                item.width()
            },
            height,
        });
        next += 1;
    });
    output[0].write(Spec {
        width,
        height: primary_height(rows),
        ..Spec::default()
    });
    required
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(slots: usize, available: f32) -> Vec<Spec> {
        let n = unsafe { rustshot_toolbar_layout(slots, available, std::ptr::null_mut(), 0) };
        assert_eq!(n, slots + 16);
        let mut specs = vec![Spec::default(); n];
        assert_eq!(
            unsafe { rustshot_toolbar_layout(slots, available, specs.as_mut_ptr(), n) },
            n
        );
        specs
    }

    #[test]
    fn shared_capture_primary_geometry_and_action_order() {
        assert_eq!(std::mem::size_of::<Spec>(), 24);
        let bar = layout(6, 1800.);
        assert_eq!((bar[0].width, bar[0].height), (620., 48.));
        assert_eq!(
            bar.iter().map(|s| s.kind).collect::<Vec<_>>(),
            [0, 1, 2, 3, 3, 3, 3, 3, 3, 4, 5, 6, 4, 7, 8, 4, 9, 4, 10, 11, 12, 13]
        );
        let indices = |kind| {
            bar.iter()
                .filter(|s| s.kind == kind)
                .map(|s| s.index)
                .collect::<Vec<_>>()
        };
        assert_eq!(indices(3), [0, 1, 2, 3, 4, 5]);
        assert_eq!(indices(4), [0, 1, 2, 3]);
        for (i, expected) in [
            (1usize, [9., 8., 14., 32.]),
            (2, [25., 8., 32., 32.]),
            (3, [59., 8., 32., 32.]),
            (9, [267., 15., 1., 18.]),
            (16, [432., 8., 32., 32.]),
            (21, [579., 8., 32., 32.]),
        ] {
            let s = bar[i];
            assert_eq!([s.x, s.y, s.width, s.height], expected);
        }
        assert_eq!(layout(6, 620.), bar);
        assert_eq!(layout(6, 619.)[0].height, 82.);
        assert_eq!(layout(6, 318.)[0].height, 116.);
    }

    #[test]
    fn shared_capture_primary_wraps_custom_tools_and_keeps_editor_controls() {
        for slots in [0, 1, 6, 7, 35, 128] {
            let editor: Vec<_> = items(slots, true).collect();
            assert_eq!(editor[1].kind, Kind::Crop);
            assert_eq!(editor[slots + 6].kind, Kind::More);
            let capture = editor
                .into_iter()
                .filter(|item| !matches!(item.kind, Kind::Crop | Kind::More));
            assert!(capture.eq(items(slots, false)));
            let sizes = widths(slots, false);
            assert_eq!(
                primary_width(&widths(slots, true)),
                primary_width(&sizes) + 68.
            );
            for available in [64., 143.5, 283., 521., 620., 900., 8192.] {
                let bar = layout(slots, available);
                let panel = bar[0];
                assert_eq!(panel.width, primary_width(&sizes).min(available));
                assert_eq!(
                    panel.height,
                    primary_height(primary_rows(&sizes, panel.width))
                );
                for (i, s) in bar[1..].iter().enumerate() {
                    assert!(s.x >= 9. && s.x + s.width <= panel.width - 9.);
                    assert!(s.y >= 8. && s.y + s.height <= panel.height - 8.);
                    if i != 0 {
                        let previous = bar[i];
                        assert!(
                            previous.x + previous.width <= s.x
                                || previous.y + previous.height <= s.y
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn shared_capture_primary_rejects_unsafe_sizes_and_preserves_short_buffers() {
        let mut sentinel = Spec {
            kind: 42,
            ..Spec::default()
        };
        unsafe {
            assert_eq!(rustshot_toolbar_layout(6, 800., &mut sentinel, 1), 22);
            for available in [f32::NAN, f32::INFINITY, -1., 49.] {
                assert_eq!(rustshot_toolbar_layout(6, available, &mut sentinel, 1), 0);
            }
            assert_eq!(
                rustshot_toolbar_layout(usize::MAX, 800., &mut sentinel, 1),
                0
            );
        }
        assert_eq!(sentinel.kind, 42);
        assert_eq!(rustshot_toolbar_color(true, 0), 0xfafcfe);
        assert_eq!(rustshot_toolbar_color(false, 6), 0x40ce9d);
        assert_eq!(rustshot_toolbar_color(false, 7), 0);
    }

    #[cfg(windows)]
    #[test]
    fn shared_capture_primary_matches_windows_grouped_toolbar_and_palette() {
        use crate::{
            annotation::Tool, capture_toolbar::Palette, geometry::Rect,
            toolbar_config::ToolbarConfig, toolbar_layout::ToolbarLayout,
        };
        let slots = ToolbarConfig::default().slots();
        assert_eq!(slots.len(), 6);
        for width in [342, 643, 644, 1920] {
            let monitor = Rect::full(width, 1080);
            let native = ToolbarLayout::new_capture_with_tools(
                monitor,
                monitor,
                1.,
                None,
                Tool::Crop,
                &slots,
            )
            .primary;
            let spec = layout(slots.len(), width as f32 - 24.)[0];
            assert_eq!((spec.width, spec.height), (native.width, native.height));
        }
        for light in [false, true] {
            let p = Palette::new(light);
            let expected = [
                p.background,
                p.foreground,
                p.muted,
                p.border,
                p.hover,
                p.selected,
                p.accent,
            ];
            for (index, color) in expected.into_iter().enumerate() {
                assert_eq!(rustshot_toolbar_color(light, index), color);
            }
        }
    }
}
