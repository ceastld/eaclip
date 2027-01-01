//! Shared GPUI/AppKit flyout behavior and geometry in top-left window points.
use crate::toolbar_primary::{primary_height, TOOL_WIDTH};
use std::time::Duration;

pub(crate) const FLYOUT_PADDING: f32 = 4.;
pub(crate) const FLYOUT_GAP: f32 = 3.;
pub(crate) const FLYOUT_TIP_WIDTH: f32 = 14.;
pub(crate) const FLYOUT_TIP_HEIGHT: f32 = 8.;

/// 悬停展开与离开收起的延时：快速掠过不弹出，移入气泡不闪断。
pub(crate) const HOVER_OPEN_DELAY: Duration = Duration::from_millis(60);
pub(crate) const HOVER_CLOSE_DELAY: Duration = Duration::from_millis(120);

/// 悬停展开状态机：进入按钮短暂停留后展开，离开按钮与气泡一段时间后收起。
/// 定时器触发时只按最新悬停状态求值。两端只负责调度和重绘。
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct FlyoutHover<T> {
    open: Option<T>,
    pending: Option<T>,
    over_root: Option<T>,
    over_panel: bool,
    generation: u64,
}
impl<T> Default for FlyoutHover<T> {
    fn default() -> Self {
        Self {
            open: None,
            pending: None,
            over_root: None,
            over_panel: false,
            generation: 0,
        }
    }
}

impl<T: Copy + Eq> FlyoutHover<T> {
    pub(crate) fn open(&self) -> Option<T> {
        self.open
    }
    /// 单击可直接展开，无需等悬停计时；已经悬停展开时保持打开。
    pub(crate) fn show(&mut self, flyout: T) {
        self.close();
        self.open = Some(flyout);
    }
    fn timer(&mut self) -> (u64, Duration) {
        self.generation = self.generation.wrapping_add(1);
        let delay = if self.pending.is_some() {
            HOVER_OPEN_DELAY
        } else {
            HOVER_CLOSE_DELAY
        };
        (self.generation, delay)
    }
    /// `allowed` 为 false（拖动、绘制或已有其它弹层）时只记录悬停，不排队展开。
    pub(crate) fn enter_root(&mut self, flyout: T, allowed: bool) -> Option<(u64, Duration)> {
        self.over_root = Some(flyout);
        if self.open == Some(flyout) {
            return None;
        }
        if !allowed {
            return None;
        }
        self.pending = Some(flyout);
        Some(self.timer())
    }
    pub(crate) fn leave_root(&mut self, flyout: T) -> Option<(u64, Duration)> {
        if self.over_root == Some(flyout) {
            self.over_root = None;
        }
        if self.pending == Some(flyout) {
            self.pending = None;
        }
        self.open.is_some().then(|| self.timer())
    }
    pub(crate) fn enter_panel(&mut self) {
        self.over_panel = true;
    }
    pub(crate) fn leave_panel(&mut self) -> Option<(u64, Duration)> {
        self.over_panel = false;
        self.open.is_some().then(|| self.timer())
    }
    /// 返回是否需要重绘。
    pub(crate) fn fire(&mut self, generation: u64) -> bool {
        if generation != self.generation {
            return false;
        }
        if let Some(pending) = self.pending.take() {
            if self.over_root == Some(pending) {
                self.open = Some(pending);
                self.over_panel = false;
                return true;
            }
        }
        if self.open.is_some() && self.over_root != self.open && !self.over_panel {
            self.open = None;
            return true;
        }
        false
    }
    /// 返回之前是否有展开的气泡。
    pub(crate) fn close(&mut self) -> bool {
        self.pending = None;
        self.over_panel = false;
        self.generation = self.generation.wrapping_add(1);
        self.open.take().is_some()
    }
}

// AppKit stores the value on its toolbar. Option<NonZeroU32> has the ABI of
// uint32_t, with 0 for None and tag + 1 for a button. No native view crosses FFI.
#[cfg(any(target_os = "macos", test))]
type NativeHover = FlyoutHover<std::num::NonZeroU32>;

#[cfg(any(target_os = "macos", test))]
#[repr(C)]
struct HoverReply {
    state: NativeHover,
    delay_ms: u32,
    changed: u32,
}

/// Keep event numbers in sync with macos_editor_strip.h. A zero delay
/// schedules nothing; otherwise use the generation in the returned state.
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_popup_hover(
    mut state: NativeHover,
    event: u32,
    key: u32,
    generation: u64,
) -> HoverReply {
    let mut timer = None;
    let mut changed = false;
    match (event, std::num::NonZeroU32::new(key)) {
        (1, Some(root)) => timer = state.enter_root(root, true),
        (2, Some(root)) => timer = state.leave_root(root),
        (3, Some(root)) if state.open() == Some(root) => state.enter_panel(),
        (4, Some(root)) if state.open() == Some(root) => timer = state.leave_panel(),
        (5, Some(root)) => {
            state.show(root);
            changed = true;
        }
        (6, _) => changed = state.close(),
        (7, _) => changed = state.fire(generation),
        _ => {}
    }
    HoverReply {
        state,
        delay_ms: timer.map_or(0, |(_, delay)| delay.as_millis() as u32),
        changed: u32::from(changed),
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}
impl PanelRect {
    #[cfg(windows)]
    pub(crate) fn from_physical(rect: crate::geometry::Rect, scale: f32) -> Self {
        Self {
            x: rect.x as f32 / scale,
            y: rect.y as f32 / scale,
            width: rect.width as f32 / scale,
            height: rect.height as f32 / scale,
        }
    }
    pub fn right(self) -> f32 {
        self.x + self.width
    }
    pub fn bottom(self) -> f32 {
        self.y + self.height
    }
}

pub(crate) const ANGLE_SIZE: (f32, f32) = (236., 170.);

pub(crate) fn color_size(with_opacity: bool) -> (f32, f32) {
    (236., if with_opacity { 198. } else { 160. })
}

/// Compact property menus use the same spacing on both platforms.
pub(crate) mod choice {
    pub(crate) const PADDING: f32 = 4.;
    pub(crate) const ROW_HEIGHT: f32 = 32.;
    pub(crate) const ROW_GAP: f32 = 1.;
    pub(crate) const LEFT: f32 = 4.;
    pub(crate) const RIGHT: f32 = 8.;
    pub(crate) const ITEM_GAP: f32 = 6.;
    pub(crate) const SIZE: (f32, f32) = (164., 2. * (ROW_HEIGHT + ROW_GAP + PADDING));
    pub(crate) const ARROWS: usize = crate::arrow_geometry::ArrowPreset::ALL.len();
    pub(crate) const ARROW_SIZE: (f32, f32) =
        (196., ARROWS as f32 * (ROW_HEIGHT + ROW_GAP) + 2. * PADDING);
}

/// Row rectangle in panel coordinates, then the icon, label and check x
/// offsets relative to the row and the icon size, all in logical points.
///
/// # Safety
/// A non-null output must hold eight floats. Reject stale indices without writing.
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_property_choice_row(kind: u32, index: u32, out: *mut f32) -> bool {
    let (size, count, glyph) = match kind {
        3 => (choice::SIZE, 2, 16.),
        5 => (choice::ARROW_SIZE, choice::ARROWS as u32, 30.),
        _ => return false,
    };
    if index >= count || out.is_null() {
        return false;
    }
    // CaptureView::panel has a 1 pt border. The generic GPUI menu row
    // centers its 16 pt glyph in a 30 pt slot and trails a 16 pt check.
    let inset = 1. + choice::PADDING;
    let width = size.0 - 2. * inset;
    let slot = 30.;
    let icon = 16.;
    let values = [
        inset,
        inset + index as f32 * (choice::ROW_HEIGHT + choice::ROW_GAP),
        width,
        choice::ROW_HEIGHT,
        choice::LEFT + (slot - glyph) / 2.,
        choice::LEFT + slot + choice::ITEM_GAP,
        width - choice::RIGHT - icon,
        icon,
    ];
    unsafe { out.cast::<[f32; 8]>().write_unaligned(values) };
    true
}

// Shared sRGB palette in popup order, followed by the inline subset.
// Native saved palette indices have a separate legacy order.
pub(crate) const COLOR_PRESETS: [u32; 10] = [
    0xff4b5c, 0xff934f, 0xffd34d, 0x39c996, 0x2bb8c8, 0x5796ff, 0xbc8bff, 0xffffff, 0x8a94a0,
    0x161b22,
];
// The GPUI widgets and the AppKit property row use the same track
// padding, gaps and logical hit bounds.
pub(crate) const SEGMENT: f32 = 26.;
pub(crate) const SEGMENT_HEIGHT: f32 = 24.;
pub(crate) const TRACK_INSET: f32 = 2.;
pub(crate) const SEGMENT_GAP: f32 = 2.;
pub(crate) const ITEM_GAP: f32 = 4.;

pub(crate) fn segmented_width(count: usize) -> f32 {
    SEGMENT * count as f32 + SEGMENT_GAP * count.saturating_sub(1) as f32 + 2. * TRACK_INSET
}

#[cfg(any(target_os = "macos", test))]
#[repr(C)]
struct SegmentMetrics {
    width: f32,
    height: f32,
    padding: f32,
    gap: f32,
    outer: f32,
    pair: f32,
    triple: f32,
}

#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_segment_metrics() -> SegmentMetrics {
    SegmentMetrics {
        width: SEGMENT,
        height: SEGMENT_HEIGHT,
        padding: TRACK_INSET,
        gap: SEGMENT_GAP,
        outer: ITEM_GAP,
        pair: segmented_width(2),
        triple: segmented_width(3),
    }
}

// AppKit uses the same group as GPUI's Item::Swatches. There is no
// partially populated row between the full palette and the color field.
pub(crate) const SWATCH: f32 = 26.;
pub(crate) const COLOR_FIELD: f32 = 45.;

pub(crate) const fn swatch_row_width() -> f32 {
    SWATCH * (SWATCHES.len() + 1) as f32
}

#[cfg(any(target_os = "macos", test))]
#[repr(C)]
struct InkMetrics {
    count: u32,
    swatch: f32,
    row: f32,
    field: f32,
}

#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_ink_metrics() -> InkMetrics {
    InkMetrics {
        count: SWATCHES.len() as u32,
        swatch: SWATCH,
        row: swatch_row_width(),
        field: COLOR_FIELD,
    }
}

pub(crate) const SWATCHES: [(&str, u32); 8] = [
    ("red", COLOR_PRESETS[0]),
    ("orange", COLOR_PRESETS[1]),
    ("yellow", COLOR_PRESETS[2]),
    ("green", COLOR_PRESETS[3]),
    ("blue", COLOR_PRESETS[5]),
    ("purple", COLOR_PRESETS[6]),
    ("white", COLOR_PRESETS[7]),
    ("black", COLOR_PRESETS[9]),
];

#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_property_colour(index: u32) -> u32 {
    COLOR_PRESETS
        .get(index as usize)
        .copied()
        .unwrap_or(u32::MAX)
}

#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_property_swatch(index: u32) -> u32 {
    SWATCHES
        .get(index as usize)
        .map_or(u32::MAX, |&(_, color)| color)
}

/// Main and property strips in the same coordinate system as the canvas.
pub(crate) struct Placement {
    pub monitor: PanelRect,
    pub primary: PanelRect,
    pub properties: PanelRect,
    pub properties_above: bool,
}

impl Placement {
    pub(crate) fn popup(
        &self,
        width: f32,
        height: f32,
        anchor: Option<(f32, f32)>,
        properties: bool,
        compact_height: Option<f32>,
    ) -> PanelRect {
        let width = width.min((self.monitor.width - 24.).max(64.));
        let mut height = height.min((self.monitor.height - 24.).max(48.));
        let x = anchor
            .map_or(self.primary.right() - width, |p| p.0 - 16.)
            .clamp(
                self.monitor.x + 12.,
                (self.monitor.right() - width - 12.).max(self.monitor.x + 12.),
            );
        let before = if properties {
            self.properties.y.min(self.primary.y)
        } else {
            self.primary.y
        } - height
            - 8.;
        let after = if properties {
            self.properties.bottom().max(self.primary.bottom())
        } else {
            self.primary.bottom()
        } + 8.;
        let before_fits = before >= self.monitor.y + 12.;
        let after_fits = after + height <= self.monitor.bottom() - 12.;
        let y = match (self.properties_above, before_fits, after_fits) {
            (true, true, _) | (false, true, false) => before,
            (false, _, true) | (true, false, true) => after,
            _ => {
                // 上下都容不下时移到整组旁边，避免夹在两级栏之间。
                let left = self.primary.x.min(self.properties.x) - width - 8.;
                let right = self.primary.right().max(self.properties.right()) + 8.;
                let lateral = if left >= self.monitor.x + 12. {
                    Some(left)
                } else if right + width <= self.monitor.right() - 12. {
                    Some(right)
                } else {
                    None
                };
                if let Some(side_x) = lateral {
                    return PanelRect {
                        x: side_x,
                        y: self.properties.y.clamp(
                            self.monitor.y + 12.,
                            (self.monitor.bottom() - height - 12.).max(self.monitor.y + 12.),
                        ),
                        width,
                        height,
                    };
                }
                if let Some(minimum) = compact_height {
                    // Drop the hint before covering a toolbar. Keep the
                    // angle field accessible if the bars cannot both fit.
                    let room_above = before + height - (self.monitor.y + 12.);
                    let room_below = self.monitor.bottom() - 12. - after;
                    height = room_above
                        .max(room_below)
                        .clamp(minimum.min(height), height);
                    if room_above >= height {
                        self.primary.y.min(self.properties.y) - 8. - height
                    } else if room_below >= height {
                        after
                    } else if self.properties.y - 8. - height >= self.monitor.y + 12. {
                        self.properties.y - 8. - height
                    } else {
                        self.properties.bottom() + 8.
                    }
                } else if self.properties_above {
                    before
                } else {
                    after
                }
            }
        }
        .clamp(
            self.monitor.y + 12.,
            (self.monitor.bottom() - height - 12.).max(self.monitor.y + 12.),
        );
        PanelRect {
            x,
            y,
            width,
            height,
        }
    }
}

#[cfg(any(target_os = "macos", test))]
impl PanelRect {
    fn checked_child(self, [x, y, width, height]: [f32; 4]) -> Option<Self> {
        let r = Self {
            x,
            y,
            width,
            height,
        };
        (x >= self.x
            && y >= self.y
            && width > 0.
            && height > 0.
            && r.right() <= self.right()
            && r.bottom() <= self.bottom())
        .then_some(r)
    }

    fn intersects(self, other: Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    fn contains(self, x: f32, y: f32) -> bool {
        (self.x..=self.right()).contains(&x) && (self.y..=self.bottom()).contains(&y)
    }
}

/// # Safety
/// Each input rectangle contains four readable floats (x, y, w, h). The
/// output must hold four floats. A rejected frame leaves the output intact.
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_property_popup(
    kind: u32,
    width: f32,
    height: f32,
    overlay: bool,
    primary: *const f32,
    properties: *const f32,
    anchor_x: f32,
    anchor_y: f32,
    result: *mut f32,
) -> bool {
    // Only the angle popup can hide its hint and shrink. Other panels
    // need room for every control or the native host must use a fallback.
    let ((panel_width, panel_height), compact) = match kind {
        0 => (ANGLE_SIZE, Some(118.)),
        1 => (crate::parameter_values::POPUP_SIZE, None),
        2 => (color_size(false), None),
        3 => (choice::SIZE, None),
        4 => (color_size(true), None),
        5 => (choice::ARROW_SIZE, None),
        _ => return false,
    };
    if result.is_null()
        || primary.is_null()
        || properties.is_null()
        || !width.is_finite()
        || !height.is_finite()
    {
        return false;
    }
    let monitor = if overlay {
        PanelRect {
            x: 0.,
            y: 0.,
            width,
            height,
        }
    } else {
        crate::toolbar_primary::image::work_area(width, height)
    };
    if monitor.width < panel_width + 24. || monitor.height < compact.unwrap_or(panel_height) + 24. {
        return false;
    }
    let Some(primary) =
        monitor.checked_child(unsafe { primary.cast::<[f32; 4]>().read_unaligned() })
    else {
        return false;
    };
    let Some(properties) =
        monitor.checked_child(unsafe { properties.cast::<[f32; 4]>().read_unaligned() })
    else {
        return false;
    };
    if !properties.contains(anchor_x, anchor_y) {
        return false;
    }
    let layout = Placement {
        monitor,
        primary,
        properties,
        properties_above: properties.y < primary.y,
    };
    let panel = layout.popup(
        panel_width,
        panel_height,
        Some((anchor_x.round(), anchor_y)),
        true,
        compact,
    );
    if compact.is_none() && (panel.intersects(primary) || panel.intersects(properties)) {
        return false;
    }
    let values = [panel.x, panel.y, panel.width, panel.height];
    unsafe { result.cast::<[f32; 4]>().write_unaligned(values) };
    true
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ToolbarFlyout {
    pub panel: PanelRect,
    pub above: bool,
    /// 尖角相对气泡左缘的横坐标。
    pub tip_x: f32,
}

impl ToolbarFlyout {
    pub(crate) fn for_button(
        monitor: PanelRect,
        bar: PanelRect,
        anchor: (f32, f32),
        count: usize,
        avoid: &[PanelRect],
    ) -> Self {
        // 主栏换行时先贴近按钮所在行，减少气泡与按钮之间隔着的控件。
        let lower_row = bar.height > primary_height(1.) && anchor.1 > bar.y + bar.height / 2.;
        Self::place(monitor, bar, anchor.0, count, !lower_row, avoid)
    }

    pub(crate) fn place(
        monitor: PanelRect,
        bar: PanelRect,
        anchor_x: f32,
        count: usize,
        prefer_above: bool,
        avoid: &[PanelRect],
    ) -> Self {
        let left = monitor.x + 12.;
        let right = monitor.right() - 12.;
        let top = monitor.y + 12.;
        let bottom = monitor.bottom() - 12.;
        let insets = 2. * (FLYOUT_PADDING + 1.);
        let step = TOOL_WIDTH + FLYOUT_GAP;
        let count = count.max(1);
        let columns = (((right - left - insets + FLYOUT_GAP) / step) as usize).clamp(1, count);
        let size = |items| items as f32 * step - FLYOUT_GAP + insets;
        let width = size(columns);
        let height = size(count.div_ceil(columns));
        let x = (anchor_x - width / 2.).clamp(left, (right - width).max(left));
        let upper = (bar.y - FLYOUT_TIP_HEIGHT - height, true);
        let lower = (bar.bottom() + FLYOUT_TIP_HEIGHT, false);
        let candidates = if prefer_above {
            [upper, lower]
        } else {
            [lower, upper]
        };
        let fits = |y| y >= top && y + height <= bottom;
        let clear = |y| {
            avoid.iter().all(|rect| {
                x + width <= rect.x
                    || x >= rect.right()
                    || y + height <= rect.y
                    || y >= rect.bottom()
            })
        };
        let (y, above) = candidates
            .into_iter()
            .find(|&(y, _)| fits(y) && clear(y))
            .or_else(|| candidates.into_iter().find(|&(y, _)| fits(y)))
            .unwrap_or(if bar.y - top >= bottom - bar.bottom() {
                upper
            } else {
                lower
            });
        let tip_inset = FLYOUT_TIP_WIDTH / 2. + 4.;
        ToolbarFlyout {
            panel: PanelRect {
                x,
                y: y.clamp(top, (bottom - height).max(top)),
                width,
                height,
            },
            above,
            tip_x: (anchor_x - x).clamp(tip_inset, width - tip_inset),
        }
    }
}

#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_popup_delay(opening: bool) -> u32 {
    let delay = if opening {
        HOVER_OPEN_DELAY
    } else {
        HOVER_CLOSE_DELAY
    };
    delay.as_millis() as u32
}

/// # Safety
/// Non-null input pointers each address four readable floats (x, y, w, h).
/// The result must have room for six floats. It is untouched on failure.
/// The tip x coordinate is relative to the left edge of the returned panel.
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_toolbar_popup(
    width: f32,
    height: f32,
    bar: *const f32,
    avoid: *const f32,
    anchor_x: f32,
    anchor_y: f32,
    count: usize,
    result: *mut f32,
) -> bool {
    if result.is_null()
        || bar.is_null()
        || !width.is_finite()
        || !height.is_finite()
        || !(1..=64).contains(&count)
    {
        return false;
    }
    let monitor = PanelRect {
        x: 0.,
        y: 0.,
        width,
        height,
    };
    let Some(bar) = monitor.checked_child(unsafe { bar.cast::<[f32; 4]>().read_unaligned() })
    else {
        return false;
    };
    if !bar.contains(anchor_x, anchor_y) {
        return false;
    }
    let avoid = if avoid.is_null() {
        None
    } else {
        let Some(r) = monitor.checked_child(unsafe { avoid.cast::<[f32; 4]>().read_unaligned() })
        else {
            return false;
        };
        Some(r)
    };
    let popup =
        ToolbarFlyout::for_button(monitor, bar, (anchor_x, anchor_y), count, avoid.as_slice());
    let r = popup.panel;
    // A very small or transiently collapsed window cannot host all rows.
    if r.right() > width - 12. || r.bottom() > height - 12. {
        return false;
    }
    let values = [
        r.x,
        r.y,
        r.width,
        r.height,
        popup.tip_x,
        if popup.above { 1. } else { 0. },
    ];
    unsafe { result.cast::<[f32; 6]>().write_unaligned(values) };
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr;

    fn property(
        kind: u32,
        size: (f32, f32),
        overlay: bool,
        bar: [f32; 4],
        properties: [f32; 4],
        anchor: (f32, f32),
    ) -> Option<[f32; 4]> {
        let mut out = [-1.; 4];
        let ok = unsafe {
            rustshot_property_popup(
                kind,
                size.0,
                size.1,
                overlay,
                bar.as_ptr(),
                properties.as_ptr(),
                anchor.0,
                anchor.1,
                out.as_mut_ptr(),
            )
        };
        if !ok {
            assert_eq!(out, [-1.; 4]);
        }
        ok.then_some(out)
    }

    fn angle(
        size: (f32, f32),
        overlay: bool,
        bar: [f32; 4],
        properties: [f32; 4],
        anchor: (f32, f32),
    ) -> Option<[f32; 4]> {
        property(0, size, overlay, bar, properties, anchor)
    }

    #[test]
    fn shared_toolbar_popup_colors_match_the_grid_and_inline_swatches() {
        let colors = [
            0xff4b5c, 0xff934f, 0xffd34d, 0x39c996, 0x2bb8c8, 0x5796ff, 0xbc8bff, 0xffffff,
            0x8a94a0, 0x161b22,
        ];
        for (i, color) in colors.into_iter().enumerate() {
            assert_eq!(rustshot_property_colour(i as u32), color);
        }
        for (i, index) in [0, 1, 2, 3, 5, 6, 7, 9].into_iter().enumerate() {
            assert_eq!(rustshot_property_swatch(i as u32), colors[index]);
        }
        assert_eq!(rustshot_property_colour(10), u32::MAX);
        assert_eq!(rustshot_property_swatch(8), u32::MAX);
        assert_eq!(rustshot_property_colour(u32::MAX), u32::MAX);
        assert_eq!(rustshot_property_swatch(u32::MAX), u32::MAX);
        assert_eq!(color_size(true), (236., 198.));
    }

    #[test]
    fn shared_toolbar_popup_parameters_and_colors_use_full_size_on_either_canvas() {
        for (kind, w, h) in [(1, 300., 232.), (2, 236., 160.)] {
            let size = (800., 720.);
            let bar = [120., 270., 550., 48.];
            let props = [80., 220., 590., 42.];
            let anchor = (620., 244.);
            // The image header forces a flip. On a capture the color grid fits above.
            assert_eq!(
                property(kind, size, false, bar, props, anchor),
                Some([788. - w, 326., w, h])
            );
            let y = if kind == 2 { 52. } else { 326. };
            assert_eq!(
                property(kind, size, true, bar, props, anchor),
                Some([788. - w, y, w, h])
            );
            // The top and bottom are both occupied. The left side has room.
            assert_eq!(
                property(
                    kind,
                    (980., 310.),
                    true,
                    [360., 170., 320., 48.],
                    [360., 120., 320., 42.],
                    (380., 134.),
                ),
                Some([352. - w, 120_f32.min(298. - h), w, h])
            );
        }
    }

    #[test]
    fn shared_toolbar_popup_segments_match_arrow_and_stroke_groups() {
        let m = rustshot_segment_metrics();
        assert_eq!(m.height + 2. * m.padding, 28.);
        assert_eq!(m.pair, 2. * m.width + m.gap + 2. * m.padding);
        assert_eq!(2. * m.triple + m.outer, 176.);
        assert_eq!(m.pair, 58.);
    }

    #[test]
    fn shared_toolbar_popup_ink_metrics_include_the_custom_wheel() {
        let metrics = rustshot_ink_metrics();
        assert_eq!(metrics.count, 8);
        assert_eq!(metrics.swatch, 26.);
        assert_eq!(metrics.row, 234.);
        assert_eq!(metrics.field, 45.);
        assert_eq!(rustshot_property_swatch(metrics.count), u32::MAX);
    }

    #[test]
    fn shared_toolbar_popup_choice_rows_match_the_two_desktop_options() {
        let mut row = [-1.; 8];
        for (index, y) in [(0, 5.), (1, 38.)] {
            assert!(unsafe { rustshot_property_choice_row(3, index, row.as_mut_ptr()) });
            assert_eq!(row, [5., y, 154., 32., 11., 40., 130., 16.]);
            assert!(row[1] + row[3] <= choice::SIZE.1 - choice::PADDING);
        }
        let valid = row;
        for index in [2, u32::MAX] {
            assert!(!unsafe { rustshot_property_choice_row(3, index, row.as_mut_ptr()) });
            assert_eq!(row, valid);
        }
        assert!(!unsafe { rustshot_property_choice_row(3, 0, ptr::null_mut()) });
    }

    #[test]
    fn shared_toolbar_popup_arrow_rows_fit_the_six_preview_slots() {
        assert_eq!(choice::ARROW_SIZE, (196., 206.));
        let mut row = [-1.; 8];
        for i in 0..6 {
            assert!(unsafe { rustshot_property_choice_row(5, i, row.as_mut_ptr()) });
            let y = 5. + i as f32 * 33.;
            assert_eq!(row, [5., y, 186., 32., 4., 40., 162., 16.]);
            assert!(row[1] + row[3] <= choice::ARROW_SIZE.1 - choice::PADDING);
        }
        let valid = row;
        for (kind, index) in [(5, 6), (3, 2), (4, 0), (6, 0)] {
            assert!(!unsafe { rustshot_property_choice_row(kind, index, row.as_mut_ptr()) });
            assert_eq!(row, valid);
        }
    }

    #[test]
    fn shared_toolbar_popup_choice_and_opacity_respect_the_image_header() {
        let panel = |kind, overlay| {
            property(
                kind,
                (800., 720.),
                overlay,
                [120., 270., 550., 48.],
                [80., 220., 590., 42.],
                (620., 244.),
            )
        };
        for overlay in [false, true] {
            assert_eq!(panel(3, overlay), Some([604., 138., 164., 74.]));
        }
        assert_eq!(panel(4, true), Some([552., 14., 236., 198.]));
        assert_eq!(panel(4, false), Some([552., 326., 236., 198.]));
    }

    #[test]
    fn shared_toolbar_popup_properties_refuse_overlap_or_invalid_input_without_writes() {
        let bar = [28., 124., 420., 48.];
        let props = [20., 74., 440., 42.];
        let anchor = (80., 92.);
        // Only the compact angle panel fits here.
        assert!(property(0, (480., 260.), true, bar, props, anchor).is_some());
        for (kind, (w, h)) in [
            (1, crate::parameter_values::POPUP_SIZE),
            (2, color_size(false)),
            (3, choice::SIZE),
            (4, color_size(true)),
            (5, choice::ARROW_SIZE),
        ] {
            assert_eq!(property(kind, (480., 260.), true, bar, props, anchor), None);
            assert_eq!(
                property(kind, (800., 720.), true, bar, props, (80., 120.)),
                None
            );
            // A clipped popup could avoid both strips, but its controls would overflow.
            let narrow = [20., 124., 200., 48.];
            let row = [20., 74., 200., 42.];
            for size in [(w + 23., 720.), (900., h + 23.)] {
                assert_eq!(property(kind, size, true, narrow, row, anchor), None);
            }
        }
        assert_eq!(property(6, (800., 720.), true, bar, props, anchor), None);
    }

    #[test]
    fn shared_toolbar_popup_angle_matches_the_desktop_property_panel() {
        let bar = [120., 380., 550., 48.];
        let props = [80., 330., 590., 42.];
        let anchor = (620., 350.);
        let panel = angle((800., 720.), true, bar, props, anchor).unwrap();
        assert_eq!(panel, [552., 152., 236., 170.]);
        let monitor = PanelRect {
            x: 0.,
            y: 0.,
            width: 800.,
            height: 720.,
        };
        let desktop = Placement {
            monitor,
            primary: monitor.checked_child(bar).unwrap(),
            properties: monitor.checked_child(props).unwrap(),
            properties_above: true,
        }
        .popup(ANGLE_SIZE.0, ANGLE_SIZE.1, Some(anchor), true, None);
        assert_eq!(panel, [desktop.x, desktop.y, desktop.width, desktop.height]);
        // Flipping above the property row would cover the image header.
        assert_eq!(
            angle(
                (800., 720.),
                false,
                [120., 270., 550., 48.],
                [80., 220., 590., 42.],
                (240., 244.)
            ),
            Some([224., 326., 236., 170.])
        );
        // The image footer also excludes the lower side.
        assert_eq!(
            angle(
                (800., 720.),
                false,
                [120., 420., 550., 48.],
                [80., 476., 590., 42.],
                (240., 496.)
            ),
            Some([224., 242., 236., 170.])
        );
    }

    #[test]
    fn shared_toolbar_popup_angle_prefers_a_free_side_before_compacting() {
        let short = |x| {
            angle(
                (980., 310.),
                true,
                [x, 170., 320., 48.],
                [x, 120., 320., 42.],
                (x + 20., 133.),
            )
        };
        assert_eq!(short(300.), Some([56., 120., 236., 170.]));
        assert_eq!(short(90.), Some([418., 120., 236., 170.]));
        // No side is wide enough. Fit all buttons and omit the hint.
        assert_eq!(
            angle(
                (480., 340.),
                true,
                [28., 208., 420., 48.],
                [20., 158., 440., 42.],
                (80., 175.)
            ),
            Some([64., 12., 236., 138.])
        );
        assert_eq!(
            angle(
                (480., 260.),
                true,
                [28., 124., 420., 48.],
                [20., 74., 440., 42.],
                (80., 92.)
            ),
            Some([64., 124., 236., 118.])
        );
    }

    #[test]
    fn shared_toolbar_popup_angle_rejects_invalid_anchors_and_tiny_windows() {
        let bar = [20., 100., 208., 30.];
        let props = [12., 60., 216., 32.];
        for (size, overlay, point) in [
            ((259., 320.), true, (100., 72.)),
            ((260., 141.), true, (100., 72.)),
            ((260., 225.), false, (100., 72.)),
            ((800., 600.), false, (100., 110.)),
            ((800., 600.), true, (f32::NAN, 66.)),
            ((f32::INFINITY, 600.), true, (90., 70.)),
        ] {
            assert_eq!(angle(size, overlay, bar, props, point), None);
        }
        let bad = [12., 60., f32::NAN, 32.];
        assert_eq!(angle((800., 600.), true, bad, props, (100., 72.)), None);
        assert_eq!(angle((800., 600.), true, bar, bad, (100., 72.)), None);
        let mut out = [-1.; 4];
        unsafe {
            assert!(!rustshot_property_popup(
                0,
                800.,
                600.,
                true,
                ptr::null(),
                props.as_ptr(),
                100.,
                72.,
                out.as_mut_ptr()
            ));
            assert!(!rustshot_property_popup(
                0,
                800.,
                600.,
                true,
                bar.as_ptr(),
                ptr::null(),
                100.,
                72.,
                out.as_mut_ptr()
            ));
            assert!(!rustshot_property_popup(
                0,
                800.,
                600.,
                true,
                bar.as_ptr(),
                props.as_ptr(),
                100.,
                72.,
                ptr::null_mut()
            ));
        }
        assert_eq!(out, [-1.; 4]);
    }

    fn popup(
        size: (f32, f32),
        bar: [f32; 4],
        avoid: Option<[f32; 4]>,
        anchor: (f32, f32),
        count: usize,
    ) -> Option<[f32; 6]> {
        let mut out = [-1.; 6];
        let ok = unsafe {
            rustshot_toolbar_popup(
                size.0,
                size.1,
                bar.as_ptr(),
                avoid.as_ref().map_or(ptr::null(), |r| r.as_ptr()),
                anchor.0,
                anchor.1,
                count,
                out.as_mut_ptr(),
            )
        };
        if !ok {
            assert_eq!(out, [-1.; 6]);
        }
        ok.then_some(out)
    }

    #[test]
    fn shared_toolbar_popup_hover_crosses_gap_and_switches_after_dwell() {
        let step = rustshot_popup_hover;
        let first = step(NativeHover::default(), 1, 1, 0);
        assert_eq!(first.delay_ms, 60);
        let show = step(first.state, 7, 0, first.state.generation);
        assert_eq!(show.changed, 1);
        let gap = step(show.state, 2, 1, 0);
        assert_eq!(gap.delay_ms, 120);
        let panel = step(gap.state, 3, 1, 0);
        let keep = step(panel.state, 7, 0, gap.state.generation);
        assert_eq!(keep.changed, 0);
        assert_eq!(keep.state.open().unwrap().get(), 1);

        let close = step(keep.state, 4, 1, 0);
        let next = step(close.state, 1, 2, 0);
        assert_eq!((close.delay_ms, next.delay_ms), (120, 60));
        let stale = step(next.state, 7, 0, close.state.generation);
        assert_eq!(stale.changed, 0);
        assert_eq!(stale.state.open().unwrap().get(), 1);
        let switch = step(stale.state, 7, 0, next.state.generation);
        assert_eq!(switch.state.open().unwrap().get(), 2);
        let exit = step(switch.state, 2, 2, 0);
        let old_panel = step(exit.state, 3, 1, 0);
        let hide = step(old_panel.state, 7, 0, exit.state.generation);
        assert_eq!(hide.changed, 1);
        assert!(hide.state.open().is_none());
    }

    #[test]
    fn shared_toolbar_popup_hover_discards_skims_and_stale_timers() {
        assert_eq!(std::mem::size_of::<NativeHover>(), 24);
        assert_eq!(std::mem::size_of::<HoverReply>(), 32);
        let step = rustshot_popup_hover;
        let initial = NativeHover::default();
        assert_eq!(step(initial, 1, 0, 0).delay_ms, 0);
        assert_eq!(step(initial, u32::MAX, 1, 0).changed, 0);
        let skim = step(initial, 1, 3, 0);
        let left = step(skim.state, 2, 3, 0);
        assert_eq!(left.delay_ms, 0);
        assert_eq!(step(left.state, 7, 0, skim.state.generation).changed, 0);
        let pending = step(left.state, 1, 3, 0);
        let click = step(pending.state, 5, 4, 0);
        let stale = step(click.state, 7, 0, pending.state.generation);
        assert_eq!(stale.changed, 0);
        assert_eq!(stale.state.open().unwrap().get(), 4);
        let before_hide = step(stale.state, 1, 3, 0);
        let hidden = step(before_hide.state, 6, 0, 0);
        assert!(hidden.state.open().is_none() && hidden.state.pending.is_none());
        let again = step(hidden.state, 1, 3, 0);
        let old = step(again.state, 7, 0, before_hide.state.generation);
        assert_eq!(old.changed, 0);
        assert_eq!(step(old.state, 7, 0, again.state.generation).changed, 1);
    }

    #[test]
    fn shared_toolbar_popup_tracks_button_row_and_avoids_properties() {
        assert_eq!(rustshot_popup_delay(true), 60);
        assert_eq!(rustshot_popup_delay(false), 120);
        let size = (1200., 750.);
        let bar = [300., 400., 620., 48.];
        let anchor = (600., 424.);
        let upper = [491.5, 350., 217., 42., 108.5, 1.];
        assert_eq!(popup(size, bar, None, anchor, 6), Some(upper));
        assert_eq!(
            popup(size, bar, Some([350., 350., 500., 42.]), anchor, 6),
            Some([491.5, 456., 217., 42., 108.5, 0.])
        );
        let wrapped = [300., 400., 360., 82.];
        assert_eq!(popup(size, wrapped, None, anchor, 6), Some(upper));
        assert_eq!(
            popup(size, wrapped, None, (600., 458.), 6),
            Some([491.5, 490., 217., 42., 108.5, 0.])
        );
    }

    #[test]
    fn shared_toolbar_popup_wraps_and_keeps_its_tip_inside_the_panel() {
        let size = (212., 640.);
        let bar = [12., 12., 188., 82.];
        assert_eq!(
            popup(size, bar, None, (16., 36.), 6),
            Some([12., 102., 182., 77., 11., 0.])
        );
        assert_eq!(
            popup(size, bar, None, (199., 36.), 6),
            Some([18., 102., 182., 77., 171., 0.])
        );
    }

    #[test]
    fn shared_toolbar_popup_rejects_malformed_inputs_without_writing() {
        let size = (800., 600.);
        let bar = [20., 300., 620., 48.];
        let anchor = (300., 324.);
        for count in [0, 65, usize::MAX] {
            assert!(popup(size, bar, None, anchor, count).is_none());
        }
        for bad in [f32::NAN, f32::INFINITY, -1., 0.] {
            assert!(popup((bad, 600.), bar, None, anchor, 3).is_none());
            assert!(popup(size, [20., 300., bad, 48.], None, anchor, 3).is_none());
            assert!(popup(size, bar, Some([1., 1., 2., bad]), anchor, 3).is_none());
            assert!(popup(size, bar, None, (bad, 324.), 3).is_none());
            assert!(popup(size, bar, None, (300., bad), 3).is_none());
        }
        assert!(popup((80., 100.), [12., 12., 56., 48.], None, (33., 33.), 6).is_none());
        let mut out = [0.; 6];
        unsafe {
            assert!(!rustshot_toolbar_popup(
                800.,
                600.,
                ptr::null(),
                ptr::null(),
                300.,
                324.,
                6,
                out.as_mut_ptr()
            ));
            assert!(!rustshot_toolbar_popup(
                800.,
                600.,
                bar.as_ptr(),
                ptr::null(),
                300.,
                324.,
                6,
                ptr::null_mut()
            ));
        }
        assert_eq!(out, [0.; 6]);
    }
}
