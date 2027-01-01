//! The capture toolbar uses one order and one set of logical dimensions.
//! GPUI wraps the children using these metrics. AppKit takes the same rows
//! as explicit top-left rectangles, independently of the display scale.

#[path = "toolbar_capture.rs"]
pub(crate) mod capture;
#[path = "toolbar_image.rs"]
pub(crate) mod image;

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
        self.width_with(TOOL_WIDTH)
    }

    fn width_with(self, button: f32) -> f32 {
        match self.kind {
            Kind::Grip => GRIP_WIDTH,
            Kind::Separator => SEPARATOR_WIDTH + 2. * SEPARATOR_MARGIN,
            _ => button,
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
        place(item, INSET_X + start, rows - 1.);
        used = start + size;
    }
    rows
}

pub(crate) fn primary_rows(items: &[f32], width: f32) -> f32 {
    flow(
        items.iter().copied(),
        width,
        std::convert::identity,
        |_, _, _| {},
    )
}

/// Native index order is shared with RSEBarButton in macos_editor_strip.h.
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_toolbar_color(light: bool, index: usize) -> u32 {
    let p = crate::ui_palette::Palette::new(light);
    [
        p.background,
        p.foreground,
        p.muted,
        p.border,
        p.hover,
        p.selected,
        p.accent,
        p.track,
        p.track_hover,
    ]
    .get(index)
    .copied()
    .unwrap_or_default()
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

#[cfg(any(target_os = "macos", test))]
impl Spec {
    fn panel(rect: crate::toolbar_popup::PanelRect) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
            ..Self::default()
        }
    }

    fn control(item: Item, x: f32, row: f32, button: f32, height: f32, inset: f32) -> Self {
        let (margin, width, h) = match item.kind {
            Kind::Grip => (0., GRIP_WIDTH, TOOL_WIDTH),
            Kind::Separator => (SEPARATOR_MARGIN, SEPARATOR_WIDTH, SEPARATOR_HEIGHT),
            _ => (0., button, height),
        };
        Self {
            kind: item.kind as u32,
            index: item.index as u32,
            x: x + margin,
            y: inset + row * (height + GAP) + (height - h) / 2.,
            width,
            height: h,
        }
    }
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
    let rows = flow(items(slots, false), width, Item::width, |item, x, row| {
        output[next].write(Spec::control(item, x, row, TOOL_WIDTH, TOOL_WIDTH, INSET_Y));
        next += 1;
    });
    output[0].write(Spec {
        width,
        height: primary_height(rows),
        ..Spec::default()
    });
    required
}

#[cfg(any(target_os = "macos", test))]
fn image_window(width: f32, height: f32) -> bool {
    (360.0..=1_048_576.0).contains(&width) && (240.0..=1_048_576.0).contains(&height)
}

/// Primary and property panels use window coordinates. Child rectangles
/// start at index 2 and are relative to the primary panel. Return zero if
/// the host needs its compact fallback instead of clipping any commands.
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_image_toolbar_layout(
    slots: usize,
    width: f32,
    height: f32,
    english: bool,
    position: *const f32,
    property_size: *const f32,
    specs: *mut Spec,
    capacity: usize,
) -> usize {
    if slots > 128 || !image_window(width, height) {
        return 0;
    }
    // Both optional inputs, when present, are two readable floats.
    let position = (!position.is_null()).then(|| unsafe { (*position, *position.add(1)) });
    let (pw, ph) = if property_size.is_null() {
        (0., 0.)
    } else {
        unsafe { (*property_size, *property_size.add(1)) }
    };
    if position.is_some_and(|(x, y)| !x.is_finite() || !y.is_finite())
        || !(0.0..=image::available(width)).contains(&pw)
        || !(0.0..=height).contains(&ph)
        || (pw == 0.) != (ph == 0.)
    {
        return 0;
    }
    let strip = image::ImageStrip::new(width, slots, english);
    let placement = strip.place(width, height, position, (pw, ph));
    let main = placement.primary;
    let props = placement.properties;
    let fits = |rect: crate::toolbar_popup::PanelRect| {
        rect.y >= placement.monitor.y && rect.bottom() <= placement.monitor.bottom()
    };
    let separate = if placement.properties_above {
        props.bottom() <= main.y
    } else {
        main.bottom() <= props.y
    };
    if !fits(main) || (pw > 0. && (!fits(props) || !separate)) {
        return 0;
    }
    let required = image::items(slots).count() + 2;
    if specs.is_null() || capacity < required {
        return required;
    }
    // SAFETY: The caller reserves capacity aligned records for this call.
    let output = unsafe {
        std::slice::from_raw_parts_mut(specs.cast::<std::mem::MaybeUninit<Spec>>(), required)
    };
    output[0].write(Spec::panel(main));
    output[1].write(if pw > 0. {
        Spec::panel(props)
    } else {
        Spec::default()
    });
    strip.controls(slots, &mut output[2..]);
    required
}

#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_image_toolbar_viewport(
    width: f32,
    height: f32,
    strip_height: f32,
    out: *mut f32,
) -> bool {
    if out.is_null()
        || !image_window(width, height)
        || !(50.0..=height - image::IMAGE_HEADER - image::IMAGE_FOOTER).contains(&strip_height)
    {
        return false;
    }
    let area = image::fit_area((width as u32, height as u32), 1., strip_height);
    // SAFETY: The host passes four writable floats measured in window points.
    unsafe {
        out.cast::<[f32; 4]>().write([
            area.x as f32,
            area.y as f32,
            area.width as f32,
            area.height as f32,
        ]);
    }
    true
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
        assert_eq!(
            rustshot_toolbar_color(true, 0),
            crate::ui_palette::Palette::new(true).background
        );
        assert_eq!(
            rustshot_toolbar_color(false, 6),
            crate::ui_palette::Palette::new(false).accent
        );
        assert_eq!(rustshot_toolbar_color(false, 7), crate::ui_palette::Palette::new(false).track);
        assert_eq!(rustshot_toolbar_color(true, 8), crate::ui_palette::Palette::new(true).track_hover);
        assert_eq!(rustshot_toolbar_color(false, 9), 0);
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
                p.track,
                p.track_hover,
            ];
            for (index, color) in expected.into_iter().enumerate() {
                assert_eq!(rustshot_toolbar_color(light, index), color);
            }
        }
    }
}
