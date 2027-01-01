//! 尺寸/外观条布局；只把已投影的物理像素几何转换一次到窗口 DIP。
use crate::toolbar_popup::{PanelRect, ToolbarFlyout};
#[cfg(windows)]
use crate::{
    geometry::Rect, selection_action_layout::SelectionActionLayout,
    selection_chrome::SelectionChrome,
};

const HEIGHT: f32 = 34.;
const AVOID_GAP: f32 = 4.;
const CORNER_INSET: f32 = 12.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelectionBarDisplay {
    /// 样式按钮带样式名。
    Details,
    /// 只显示样式缩略图与下拉箭头。
    Dimensions,
    /// 样式按钮只留缩略图，保留旁边的调整按钮。
    Compact,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SelectionBarWidths {
    pub details: f32,
    pub dimensions: f32,
    pub compact: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SelectionBarLayout {
    pub panel: PanelRect,
    pub display: SelectionBarDisplay,
    monitor: PanelRect,
    /// 选区在窗口 DIP 中的范围，外观面板据此优先放到选区外。
    selection: PanelRect,
}

fn valid(rect: PanelRect) -> bool {
    rect.x.is_finite()
        && rect.y.is_finite()
        && rect.width.is_finite()
        && rect.height.is_finite()
        && rect.width > 0.
        && rect.height > 0.
        && rect.right().is_finite()
        && rect.bottom().is_finite()
}

fn overlap(panel: PanelRect, avoid: &[PanelRect]) -> f32 {
    avoid
        .iter()
        .copied()
        .filter(|rect| valid(*rect))
        .map(|rect| {
            let width = (panel.right().min(rect.right() + AVOID_GAP)
                - panel.x.max(rect.x - AVOID_GAP))
            .max(0.);
            let height = (panel.bottom().min(rect.bottom() + AVOID_GAP)
                - panel.y.max(rect.y - AVOID_GAP))
            .max(0.);
            width * height
        })
        .sum()
}

/// 正数向外扩，负数向内缩；内缩到无面积时返回零宽高。
fn grow(rect: PanelRect, by: f32) -> PanelRect {
    PanelRect {
        x: rect.x - by,
        y: rect.y - by,
        width: (rect.width + 2. * by).max(0.),
        height: (rect.height + 2. * by).max(0.),
    }
}

fn intersects(a: PanelRect, b: PanelRect) -> bool {
    a.right().min(b.right()) - a.x.max(b.x) > 0.01
        && a.bottom().min(b.bottom()) - a.y.max(b.y) > 0.01
}

fn contains(outer: PanelRect, inner: PanelRect) -> bool {
    inner.x >= outer.x - 0.01
        && inner.y >= outer.y - 0.01
        && inner.right() <= outer.right() + 0.01
        && inner.bottom() <= outer.bottom() + 0.01
}

/// 点到矩形的最短距离；点在矩形内为 0。
fn distance(rect: PanelRect, x: f32, y: f32) -> f32 {
    let dx = (rect.x - x).max(0.).max(x - rect.right());
    let dy = (rect.y - y).max(0.).max(y - rect.bottom());
    dx.hypot(dy)
}

/// 方位罚分：上方最自然，其次左外侧、下方、右外侧；压在选区内挡内容，只作外面放不下时的退路。
fn side_penalty(panel: PanelRect, selection: PanelRect, inside: bool) -> f32 {
    if inside {
        400.
    } else if panel.bottom() <= selection.y + 0.01 {
        0.
    } else if panel.right() <= selection.x + 0.01 {
        24.
    } else if panel.y >= selection.bottom() - 0.01 {
        32.
    } else {
        40.
    }
}

impl SelectionBarLayout {
    /// 候选位置按“到选区左上角的最短距离 + 方位罚分”打分，取最小者。
    ///
    /// 硬约束：在显示器内；与工具栏、属性栏、OCR 面板留出间距；不骑在选区边框上——
    /// 要么在选区外留出控制点间距，要么完全在选区内侧。控制点不再单独当障碍，
    /// 否则贴着工具栏的位置会因零点几像素相交被否决，条被赶到屏幕角落。
    #[cfg(windows)]
    pub(crate) fn new(
        monitor: Rect,
        chrome: &SelectionChrome,
        ui_scale: f32,
        avoid: &[PanelRect],
        widths: SelectionBarWidths,
    ) -> Self {
        let scale = if ui_scale.is_finite() && ui_scale >= 1. / 64. {
            ui_scale
        } else {
            1.
        };
        let monitor = PanelRect {
            x: monitor.x as f32 / scale,
            y: monitor.y as f32 / scale,
            width: monitor.width as f32 / scale,
            height: monitor.height as f32 / scale,
        };
        let crop = chrome.0;
        let crop_left = crop.left as f32 / scale;
        let crop_top = crop.top as f32 / scale;
        let crop_right = crop.right as f32 / scale;
        let crop_bottom = crop.bottom as f32 / scale;
        let selection = PanelRect {
            x: crop_left,
            y: crop_top,
            width: (crop_right - crop_left).max(0.),
            height: (crop_bottom - crop_top).max(0.),
        };
        let edge = crate::selection_chrome::HANDLE_SIZE as f32 / 2. / scale + AVOID_GAP;
        Self::for_view(monitor, selection, edge, avoid, widths)
    }

    fn for_view(
        monitor: PanelRect,
        selection: PanelRect,
        edge: f32,
        avoid: &[PanelRect],
        widths: SelectionBarWidths,
    ) -> Self {
        let outer = grow(selection, edge);
        let inner = grow(selection, -edge);
        let blocked: Vec<PanelRect> = avoid.iter().copied().filter(|r| valid(*r)).collect();
        let height = HEIGHT.min(monitor.height);
        let choices = [
            (SelectionBarDisplay::Details, widths.details, 0.),
            (SelectionBarDisplay::Dimensions, widths.dimensions, 8.),
            (SelectionBarDisplay::Compact, widths.compact, 16.),
        ];
        let mut best: Option<(f32, Self)> = None;
        let mut fallback: Option<((f32, f32), Self)> = None;
        for (display, desired, display_penalty) in choices {
            let desired = if desired.is_finite() && desired > 0. {
                desired
            } else {
                widths.compact.max(1.)
            };
            if desired > monitor.width && display != SelectionBarDisplay::Compact {
                continue;
            }
            let width = desired.min(monitor.width);
            let clamp_x = |x: f32| x.clamp(monitor.x, (monitor.right() - width).max(monitor.x));
            let clamp_y = |y: f32| y.clamp(monitor.y, (monitor.bottom() - height).max(monitor.y));
            let mut points = Vec::new();
            // 选区上下：与选区左/右缘对齐，或紧贴某个障碍物的左右边。
            let mut xs = vec![selection.x, selection.right() - width];
            let mut ys = vec![selection.y, selection.bottom() - height];
            for rect in &blocked {
                xs.extend([rect.right() + AVOID_GAP, rect.x - AVOID_GAP - width]);
                ys.extend([rect.bottom() + AVOID_GAP, rect.y - AVOID_GAP - height]);
            }
            for &x in &xs {
                points.push((x, selection.y - edge - height));
                points.push((x, selection.bottom() + edge));
            }
            // 选区左右外侧：与选区上/下缘对齐，或贴着障碍物上下边。
            for &y in &ys {
                points.push((selection.x - edge - width, y));
                points.push((selection.right() + edge, y));
            }
            // 叠在障碍物上方/下方。
            for rect in &blocked {
                for x in [selection.x, rect.x, rect.right() - width] {
                    points.push((x, rect.y - AVOID_GAP - height));
                    points.push((x, rect.bottom() + AVOID_GAP));
                }
            }
            // 选区内侧四角，外面都放不下时才用。
            for x in [inner.x, inner.right() - width] {
                for y in [inner.y, inner.bottom() - height] {
                    points.push((x, y));
                }
            }
            // 显示器角落：最后手段。
            for x in [
                monitor.x + CORNER_INSET,
                monitor.right() - width - CORNER_INSET,
            ] {
                for y in [
                    monitor.y + CORNER_INSET,
                    monitor.bottom() - height - CORNER_INSET,
                ] {
                    points.push((x, y));
                }
            }
            for (x, y) in points {
                if !x.is_finite() || !y.is_finite() {
                    continue;
                }
                let panel = PanelRect {
                    x: clamp_x(x),
                    y: clamp_y(y),
                    width,
                    height,
                };
                let placed = Self {
                    panel,
                    display,
                    monitor,
                    selection,
                };
                let inside = valid(inner) && contains(inner, panel);
                let straddles = intersects(panel, outer) && !inside;
                let score = distance(panel, selection.x, selection.y)
                    + side_penalty(panel, selection, inside)
                    + display_penalty;
                let covered = overlap(panel, &blocked);
                if covered == 0. && !straddles {
                    if best.as_ref().map_or(true, |(s, _)| score < *s) {
                        best = Some((score, placed));
                    }
                } else {
                    // 全部受阻时保留可访问入口：先少挡障碍物，再少压选区边框，再近。
                    let key = (covered + if straddles { 1. } else { 0. }, score);
                    if fallback.as_ref().map_or(true, |(k, _)| key < *k) {
                        fallback = Some((key, placed));
                    }
                }
            }
        }
        best.map(|(_, placed)| placed)
            .or(fallback.map(|(_, placed)| placed))
            .unwrap_or(Self {
                panel: PanelRect {
                    x: monitor.x,
                    y: monitor.y,
                    width: widths.compact.min(monitor.width).max(0.),
                    height,
                },
                display: SelectionBarDisplay::Compact,
                monitor,
                selection,
            })
    }

    #[cfg(windows)]
    pub(crate) fn actions(self) -> SelectionActionLayout {
        SelectionActionLayout::anchored(self.panel, self.monitor)
    }

    /// 尺寸按钮在选区条最左边。让第一列输入靠近落点，避开工具条和识别面板；
    /// 选区外侧放不下时宁可短暂覆盖选区，也不绕到很远的另一端。
    pub(crate) fn size_popup(
        self,
        button: PanelRect,
        trigger: Option<(f32, f32)>,
        avoid: &[PanelRect],
    ) -> PanelRect {
        use crate::selection_size::popup::{POPUP_HEIGHT, POPUP_WIDTH};

        let (x, y) = trigger
            .filter(|&(x, y)| {
                x >= button.x && x <= button.right() && y >= button.y && y <= button.bottom()
            })
            .unwrap_or((button.x + button.width / 2., button.y + button.height / 2.));
        let bar = self.panel;
        let monitor = self.monitor;
        let width = POPUP_WIDTH.min(monitor.width);
        let height = POPUP_HEIGHT.min(monitor.height);
        let start = x - width / 4.;
        let above = bar.y - AVOID_GAP - height;
        let below = bar.bottom() + AVOID_GAP;
        // An image footer spans the window. Keep the drawing tools above
        // it usable when a clear position is within one popup of the row.
        let footer = bar.x <= monitor.x
            && bar.right() >= monitor.right()
            && bar.bottom() == monitor.bottom();
        let mut best = None;
        let mut consider = |left: f32, top: f32| {
            let rect = PanelRect {
                x: left.clamp(monitor.x, (monitor.right() - width).max(monitor.x)),
                y: top.clamp(monitor.y, (monitor.bottom() - height).max(monitor.y)),
                width,
                height,
            };
            // 必须保留尺寸按钮和选区条。其它面板按遮挡比例避让，代价封顶，
            // 防止小选区夹在屏幕边缘和主工具栏之间时把弹窗推到主栏另一端。
            let area = (width * height).max(1.);
            let covered = (overlap(rect, avoid) / area).min(1.);
            let selection = overlap(rect, &[self.selection]) / area;
            let travel = distance(rect, x, y)
                + (rect.x - start).abs() * 0.1
                + 12. * selection
                + if covered > 0. {
                    10. + 48. * covered
                } else {
                    0.
                };
            let clear_near_footer = footer
                && covered == 0.
                && distance(rect, x, y) <= height + bar.height + 4. * AVOID_GAP;
            let rank = (
                intersects(rect, button),
                intersects(rect, bar),
                !clear_near_footer,
                travel,
            );
            if best.as_ref().is_none_or(|(score, _)| rank < *score) {
                best = Some((rank, rect));
            }
        };
        consider(start, below);
        consider(start, above);
        for r in avoid.iter().copied().filter(|r| valid(*r)) {
            for left in [r.x - width - AVOID_GAP, r.right() + AVOID_GAP] {
                consider(left, below);
                consider(left, above);
            }
            consider(start, r.y - height - AVOID_GAP);
            consider(start, r.bottom() + AVOID_GAP);
        }
        consider(bar.x - width - AVOID_GAP, y - height / 2.);
        consider(bar.right() + AVOID_GAP, y - height / 2.);
        best.unwrap().1
    }

    /// 气泡贴着尺寸条，优先朝选区外展开。主栏拖到别的显示器时仍跟随尺寸条。
    pub(crate) fn style_flyout(
        self,
        anchor_x: f32,
        count: usize,
        avoid: &[PanelRect],
    ) -> ToolbarFlyout {
        ToolbarFlyout::place(
            self.monitor,
            self.panel,
            anchor_x,
            count,
            self.panel.y < self.selection.bottom(),
            avoid,
        )
    }

    /// 外观面板不挡正在预览的圆角：条外侧 → 选区左 → 选区右，最后才贴着条盖住选区。
    /// `anchor_x` 是效果按钮组左缘，面板与它左对齐。
    #[cfg(windows)]
    pub(crate) fn style_popup(self, width: f32, height: f32, anchor_x: f32) -> PanelRect {
        let monitor = self.monitor;
        let width = if width.is_finite() {
            width.clamp(0., monitor.width)
        } else {
            monitor.width
        };
        let height = if height.is_finite() {
            height.clamp(0., monitor.height)
        } else {
            monitor.height
        };
        let clamp_x = |x: f32| x.clamp(monitor.x, (monitor.right() - width).max(monitor.x));
        let clamp_y = |y: f32| y.clamp(monitor.y, (monitor.bottom() - height).max(monitor.y));
        let bar = self.panel;
        let selection = self.selection;
        let anchor = clamp_x(if anchor_x.is_finite() {
            anchor_x
        } else {
            bar.x
        });
        let rect = |x, y| PanelRect {
            x,
            y,
            width,
            height,
        };
        let above = bar.y - AVOID_GAP - height;
        let below = bar.bottom() + AVOID_GAP;
        if bar.bottom() <= selection.y + 0.5 && above >= monitor.y {
            return rect(anchor, above);
        }
        if bar.y + 0.5 >= selection.bottom() && below + height <= monitor.bottom() {
            return rect(anchor, below);
        }
        let side_y = clamp_y(bar.y.min(selection.y).max(monitor.y));
        let left = selection.x - AVOID_GAP - width;
        if left >= monitor.x {
            return rect(left, side_y);
        }
        let right = selection.right() + AVOID_GAP;
        if right + width <= monitor.right() {
            return rect(right, side_y);
        }
        if below + height <= monitor.bottom() {
            rect(anchor, below)
        } else {
            rect(anchor, clamp_y(above))
        }
    }
}

/// The editor and capture host have different visible rows. Both pass the
/// actual button, click and view-space crop into the GPUI placement policy.
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_selection_size_popup(
    monitor: PanelRect,
    selection: PanelRect,
    row: PanelRect,
    button: PanelRect,
    primary: PanelRect,
    properties: PanelRect,
    click_x: f32,
    click_y: f32,
) -> PanelRect {
    use crate::selection_size::popup::{POPUP_HEIGHT, POPUP_WIDTH};
    let empty = PanelRect {
        x: 0.,
        y: 0.,
        width: 0.,
        height: 0.,
    };
    if !valid(monitor)
        || !valid(selection)
        || !valid(row)
        || !valid(button)
        || !contains(monitor, row)
        || !contains(row, button)
        || monitor.width < POPUP_WIDTH
        || monitor.height < POPUP_HEIGHT
    {
        return empty;
    }
    let layout = SelectionBarLayout {
        panel: row,
        display: SelectionBarDisplay::Details,
        monitor,
        selection,
    };
    let popup = layout.size_popup(button, Some((click_x, click_y)), &[primary, properties]);
    if !contains(monitor, popup) || intersects(popup, row) {
        return empty;
    }
    popup
}

#[cfg(test)]
#[test]
fn shared_size_input_anchors_on_capture_and_image_rows_and_rejects_stale_buttons() {
    let rect = |x, y, width, height| PanelRect {
        x,
        y,
        width,
        height,
    };
    let view = rect(0., 0., 840., 720.);
    let selection = rect(52.5, 160.25, 610., 384.);
    let row = rect(52.5, 116., 366., 34.);
    let button = rect(57.5, 119., 110., 28.);
    let primary = rect(120., 560., 620., 48.);
    let properties = rect(240., 616., 500., 42.);
    let place = |area, bar, control, x, y| {
        rustshot_selection_size_popup(area, selection, bar, control, primary, properties, x, y)
    };
    let top = place(view, row, button, 160., 131.);
    assert_eq!(top, rect(101., 8., 236., 104.));
    let keyboard = place(view, row, button, -1., -1.);
    assert_eq!(keyboard.x, 53.5);
    assert_eq!(place(view, row, button, f32::NAN, 110.), keyboard);
    let image = rect(0., 52., 480., 308.);
    let footer = rect(0., 328., 480., 32.);
    let size = rect(8., 331., 112., 26.);
    assert_eq!(
        place(image, footer, size, -1., -1.),
        rect(5., 220., 236., 104.)
    );
    assert_eq!(place(view, row, size, 12., 338.).width, 0.);
    assert_eq!(place(image, footer, button, -1., -1.).width, 0.);
    assert_eq!(
        place(rect(0., 0., 200., 80.), row, button, 80., 20.).width,
        0.
    );
    assert_eq!(
        place(rect(f32::NAN, 0., 840., 720.), row, button, 12., 12.).width,
        0.
    );
}

#[cfg(test)]
#[test]
fn shared_size_input_keeps_the_narrow_pin_toolbar_accessible() {
    let rect = |x, y, width, height| PanelRect {
        x,
        y,
        width,
        height,
    };
    // Logical points, from the 540 x 540 pin editor at 2x.
    let viewport = rect(0., 52., 540., 488.);
    let footer = rect(0., 508., 540., 32.);
    let button = rect(8., 511., 112., 26.);
    let tools = rect(53., 446., 434., 50.);
    let properties = rect(32., 396., 476., 42.);
    for (click_x, click_y) in [(-1., -1.), (9., 512.), (119., 536.)] {
        let popup = rustshot_selection_size_popup(
            viewport,
            rect(42., 68., 456., 285.),
            footer,
            button,
            tools,
            properties,
            click_x,
            click_y,
        );
        assert!(valid(popup) && contains(viewport, popup));
        assert!(!intersects(popup, footer));
        assert_eq!(overlap(popup, &[tools, properties]), 0.);
        assert!(popup.x <= button.right());
        assert_eq!(popup.bottom(), properties.y - AVOID_GAP);
    }
}

#[cfg(any(target_os = "macos", test))]
#[repr(C)]
struct NativeSelectionBar {
    row: PanelRect,
    panel: PanelRect,
    trigger: f32,
    tip_x: f32,
    above: u32,
}

// The canvas has already converted the crop into top-left window points.
// Pass the measured native controls on either side of the style chip.
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_selection_bar(
    width: f32,
    height: f32,
    crop: PanelRect,
    primary: PanelRect,
    properties: PanelRect,
    before: f32,
    after: f32,
) -> NativeSelectionBar {
    let monitor = PanelRect {
        x: 0.,
        y: 0.,
        width,
        height,
    };
    let fixed = before + after;
    let widths = SelectionBarWidths {
        details: fixed + 106.,
        dimensions: fixed + 50.,
        compact: fixed + 34.,
    };
    let count = crate::selection_finish::FinishPreset::ALL.len();
    let avoid = [primary, properties];
    let place = |bar: SelectionBarLayout| {
        let trigger = match bar.display {
            SelectionBarDisplay::Details => 106.,
            SelectionBarDisplay::Dimensions => 50.,
            SelectionBarDisplay::Compact => 34.,
        };
        let x = bar.panel.x + before + trigger / 2.;
        let bubble = bar.style_flyout(x, count, &avoid);
        NativeSelectionBar {
            row: bar.panel,
            panel: bubble.panel,
            trigger,
            tip_x: bubble.tip_x,
            above: bubble.above as u32,
        }
    };
    // A three-point handle on either side of the crop plus the shared gap.
    let layout = |avoid: &[PanelRect]| {
        SelectionBarLayout::for_view(monitor, crop, 3. + AVOID_GAP, avoid, widths)
    };
    let initial = place(layout(&avoid));
    if intersects(initial.panel, primary) {
        // At the top of a small window there can be room for just the
        // selection strip above the main toolbar. Try the far side before
        // giving up the quick picker. The tuning sheet remains available.
        let gap = initial.panel.height + crate::toolbar_popup::FLYOUT_TIP_HEIGHT;
        let reserved = PanelRect {
            y: primary.y - gap,
            height: primary.height + gap * 2.,
            ..primary
        };
        let other = place(layout(&[reserved, properties]));
        if !intersects(other.panel, primary)
            && !intersects(other.row, primary)
            && !intersects(other.row, properties)
        {
            return other;
        }
    }
    initial
}

#[cfg(test)]
#[test]
fn shared_finish_picker_places_rows_and_previews_around_the_primary_bar() {
    let rect = |x, y, width, height| PanelRect {
        x,
        y,
        width,
        height,
    };
    for (screen, crop, primary) in [
        (
            rect(0., 0., 1200., 750.),
            rect(175., 75., 850., 600.),
            rect(405., 62., 620., 48.),
        ),
        (
            rect(0., 0., 360., 500.),
            rect(28., 143., 304., 214.),
            rect(12., 62., 336., 82.),
        ),
        (
            rect(0., 0., 1200., 750.),
            rect(76., 42., 1048., 568.),
            rect(504., 620., 620., 48.),
        ),
        (
            rect(0., 0., 480., 360.),
            rect(0., 0., 480., 360.),
            rect(12., 62., 440., 82.),
        ),
    ] {
        let layout = rustshot_selection_bar(
            screen.width,
            screen.height,
            crop,
            primary,
            rect(0., 0., 0., 0.),
            126.,
            134.,
        );
        let row = layout.row;
        let popup = layout.panel;
        assert!(contains(screen, row) && contains(screen, popup));
        assert!(!intersects(row, primary) && !intersects(popup, primary));
        assert!(!intersects(row, popup));
        assert_eq!(row.width, 260. + layout.trigger);
        assert_eq!(popup.x + layout.tip_x, row.x + 126. + layout.trigger / 2.);
    }
}

#[cfg(all(windows, test))]
mod tests {
    use super::*;

    fn widths() -> SelectionBarWidths {
        SelectionBarWidths {
            details: 430.,
            dimensions: 300.,
            compact: 190.,
        }
    }

    fn crop(x: u32, y: u32, width: u32, height: u32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn layout(
        monitor: Rect,
        selected: Rect,
        scale: f32,
        avoid: &[PanelRect],
    ) -> SelectionBarLayout {
        SelectionBarLayout::new(
            monitor,
            &SelectionChrome::projected(selected, 1., (0., 0.)),
            scale,
            avoid,
            widths(),
        )
    }

    fn inside(bar: SelectionBarLayout, monitor: Rect, scale: f32) {
        assert!(bar.panel.x >= monitor.x as f32 / scale - 0.01);
        assert!(bar.panel.y >= monitor.y as f32 / scale - 0.01);
        assert!(bar.panel.right() <= (monitor.x as f32 + monitor.width as f32) / scale + 0.01);
        assert!(bar.panel.bottom() <= (monitor.y as f32 + monitor.height as f32) / scale + 0.01);
    }

    fn size_button(bar: SelectionBarLayout) -> PanelRect {
        PanelRect {
            x: bar.panel.x + 4.,
            y: bar.panel.y + 3.,
            width: 90.,
            height: 28.,
        }
    }

    #[test]
    fn size_popup_follows_click_on_first_button_not_far_end_of_bar() {
        let bar = layout(Rect::full(1800, 1000), crop(650, 400, 800, 380), 1., &[]);
        let button = size_button(bar);
        let y = button.y + 14.;
        for x in [button.x + 8., button.right() - 8.] {
            let popup = bar.size_popup(button, Some((x, y)), &[]);
            assert_eq!(popup.bottom(), bar.panel.y - AVOID_GAP);
            assert_eq!(popup.x + popup.width / 4., x);
            assert_eq!(distance(popup, x, y), 21.);
            assert!(!intersects(popup, bar.panel));
            assert!(!intersects(popup, bar.selection));
        }
        let center = bar.size_popup(button, None, &[]);
        for point in [(f32::NAN, y), (bar.panel.right(), y), (0., 0.)] {
            assert_eq!(bar.size_popup(button, Some(point), &[]), center);
        }
    }

    #[test]
    fn size_popup_flips_at_edges_and_slides_around_other_panels() {
        let mut bar = layout(Rect::full(1100, 660), crop(200, 350, 600, 200), 1., &[]);
        bar.panel = PanelRect {
            x: 0.,
            y: 0.,
            width: 430.,
            height: HEIGHT,
        };
        let below = bar.size_popup(size_button(bar), None, &[]);
        assert_eq!(below.x, 0.);
        assert_eq!(below.y, bar.panel.bottom() + AVOID_GAP);
        bar.panel.y = bar.monitor.height - HEIGHT;
        let above = bar.size_popup(size_button(bar), None, &[]);
        assert_eq!(above.bottom(), bar.panel.y - AVOID_GAP);

        bar.panel.y = 150.;
        bar.monitor.height = 330.;
        let usual = bar.size_popup(size_button(bar), None, &[]);
        let other = bar.size_popup(size_button(bar), None, &[usual]);
        assert_eq!(overlap(other, &[usual, bar.panel]), 0.);
        assert_eq!(other.x, usual.x);
        let narrow = [usual, other].map(|r| PanelRect { width: 38., ..r });
        let side = bar.size_popup(size_button(bar), None, &narrow);
        assert_eq!(overlap(side, &narrow), 0.);
        assert_eq!(side.x, narrow[0].right() + AVOID_GAP);
    }

    #[test]
    fn size_popup_near_top_left_does_not_jump_past_wide_primary_toolbar() {
        let primary = PanelRect {
            x: 12.,
            y: 110.,
            width: 720.,
            height: 48.,
        };
        let bar = layout(Rect::full(1024, 768), crop(20, 20, 80, 80), 1., &[primary]);
        let button = size_button(bar);
        let popup = bar.size_popup(button, None, &[primary]);
        assert!(distance(popup, button.x + 45., button.y + 14.) <= 22.);
        assert!(!intersects(popup, bar.panel));
    }

    #[test]
    fn size_popup_stays_on_bar_monitor_at_fractional_dpi_even_when_space_is_tight() {
        for (width, height) in [(1280, 900), (440, 270), (180, 90)] {
            let monitor = crop(1920, 240, width, height);
            for scale in [1., 1.25, 1.5, 2.] {
                let bar = layout(monitor, monitor, scale, &[]);
                let button = size_button(bar);
                let popup = bar.size_popup(button, None, &[]);
                assert!(contains(bar.monitor, popup), "{scale}x {popup:?}");
                assert_eq!(popup.width, (width as f32 / scale).min(236.));
                assert_eq!(popup.height, (height as f32 / scale).min(104.));
                if bar.monitor.height >= HEIGHT + 2. * (popup.height + AVOID_GAP) {
                    assert!(!intersects(popup, button));
                    assert!(distance(popup, button.x + 45., button.y + 14.) < 24.);
                }
            }
        }
    }

    #[test]
    fn selection_bar_prefers_above_and_is_not_squeezed_to_a_tiny_selection() {
        let monitor = Rect::full(1200, 900);
        let bar = layout(monitor, crop(100, 200, 1, 1), 1., &[]);
        assert_eq!(bar.display, SelectionBarDisplay::Details);
        assert_eq!(bar.panel.width, 430.);
        assert_eq!(bar.panel.x, 100.);
        assert!(bar.panel.bottom() < 200.);
        inside(bar, monitor, 1.);
    }

    #[test]
    fn selection_bar_uses_below_when_the_selection_touches_the_top() {
        let monitor = Rect::full(1200, 900);
        let selected = crop(100, 0, 500, 300);
        let bar = layout(monitor, selected, 1., &[]);
        assert!(bar.panel.y > 300.);
        inside(bar, monitor, 1.);
    }

    #[test]
    fn selection_bar_fullscreen_fallback_avoids_all_eight_handles_and_main_toolbar() {
        let monitor = Rect::full(1000, 700);
        let main = PanelRect {
            x: 100.,
            y: 640.,
            width: 750.,
            height: 44.,
        };
        let bar = layout(monitor, monitor, 1., &[main]);
        assert_eq!(overlap(bar.panel, &[main]), 0.);
        let chrome = SelectionChrome::projected(monitor, 1., (0., 0.));
        for handle in chrome.handles() {
            let b = handle.bounds();
            let blocked = PanelRect {
                x: b.left as f32,
                y: b.top as f32,
                width: (b.right - b.left) as f32,
                height: (b.bottom - b.top) as f32,
            };
            assert_eq!(overlap(bar.panel, &[blocked]), 0.);
        }
        inside(bar, monitor, 1.);
    }

    #[test]
    fn selection_bar_keeps_entries_when_ocr_covers_the_preferred_position() {
        let monitor = Rect::full(1100, 800);
        let ocr = PanelRect {
            x: 0.,
            y: 0.,
            width: 550.,
            height: 500.,
        };
        let toolbar = PanelRect {
            x: 250.,
            y: 600.,
            width: 700.,
            height: 44.,
        };
        let bar = layout(monitor, crop(100, 250, 400, 300), 1., &[ocr, toolbar]);
        assert_eq!(overlap(bar.panel, &[ocr, toolbar]), 0.);
        inside(bar, monitor, 1.);
    }

    #[test]
    fn selection_bar_drops_style_label_then_chevron_by_measured_width() {
        for (width, expected) in [
            (600, SelectionBarDisplay::Details),
            (360, SelectionBarDisplay::Dimensions),
            (240, SelectionBarDisplay::Compact),
        ] {
            let monitor = Rect::full(width, 800);
            let bar = layout(monitor, crop(0, 100, 1, 1), 1., &[]);
            assert_eq!(bar.display, expected);
            inside(bar, monitor, 1.);
        }
    }

    #[test]
    fn selection_bar_style_flyout_faces_outwards_and_avoids_other_bars() {
        use crate::toolbar_layout::FLYOUT_TIP_HEIGHT;

        let screen = Rect::full(1200, 800);
        let bar = layout(screen, crop(100, 250, 400, 300), 1., &[]);
        let anchor = bar.panel.x + 150.;
        let top = bar.style_flyout(anchor, 5, &[]);
        assert!(top.above);
        assert_eq!(top.panel.bottom() + FLYOUT_TIP_HEIGHT, bar.panel.y);
        assert_eq!(top.panel.x + top.tip_x, anchor);
        let flipped = bar.style_flyout(anchor, 5, &[top.panel]);
        assert!(!flipped.above);
        assert_eq!(flipped.panel.y - FLYOUT_TIP_HEIGHT, bar.panel.bottom());

        let below = layout(screen, crop(100, 0, 400, 300), 1., &[]);
        assert!(below.panel.y >= 300.);
        assert!(!below.style_flyout(below.panel.x + 150., 5, &[]).above);
    }

    #[test]
    fn selection_bar_projects_fractional_zoom_and_negative_offset_only_once() {
        let monitor = crop(1000, 0, 1600, 1200);
        let selected = crop(850, 200, 100, 80);
        let chrome = SelectionChrome::projected(selected, 1.25, (-12.5, 20.25));
        let bar = SelectionBarLayout::new(monitor, &chrome, 1.5, &[], widths());
        assert!((bar.panel.x - chrome.0.left as f32 / 1.5).abs() < 0.01);
        assert!(
            (bar.panel.bottom() - (chrome.0.top as f32 / 1.5 - 6. / 1.5 - AVOID_GAP)).abs() < 0.01
        );
        inside(bar, monitor, 1.5);
    }

    fn disjoint(a: PanelRect, b: PanelRect) -> bool {
        a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y
    }

    #[test]
    fn style_popup_prefers_outside_the_selection() {
        let monitor = Rect::full(1600, 1000);
        let dip = |r: Rect| PanelRect {
            x: r.x as f32,
            y: r.y as f32,
            width: r.width as f32,
            height: r.height as f32,
        };
        // 常规：条在选区上方，面板放在条上方。
        let selected = crop(500, 500, 400, 300);
        let bar = layout(monitor, selected, 1., &[]);
        let popup = bar.style_popup(296., 326., bar.panel.x + 120.);
        assert!(popup.bottom() <= bar.panel.y);
        assert!(disjoint(popup, dip(selected)));
        // 贴顶：条退到选区下方/角落，面板改放选区左侧。
        let selected = crop(500, 0, 400, 300);
        let bar = layout(monitor, selected, 1., &[]);
        let popup = bar.style_popup(296., 326., bar.panel.x);
        assert!(disjoint(popup, dip(selected)));
        // 高选区贴顶贴左：条进角落/选区内，左侧放不下，改放右侧。
        let selected = crop(0, 0, 400, 900);
        let bar = layout(monitor, selected, 1., &[]);
        let popup = bar.style_popup(296., 326., bar.panel.x);
        assert!(disjoint(popup, dip(selected)));
        assert!(popup.x >= 400.);
        // 全屏：无处可放时仍在显示器内。
        let bar = layout(monitor, monitor, 1., &[]);
        let popup = bar.style_popup(296., 326., bar.panel.x);
        assert!(popup.x >= 0. && popup.right() <= 1600.);
        assert!(popup.y >= 0. && popup.bottom() <= 1000.);
    }

    /// 截图里的情况：选区靠下，主工具栏放在选区上方占住了“上方”。
    /// 旧算法把条推到工具栏右边或屏幕角落；现在应贴在选区左外侧、顶边对齐。
    #[test]
    fn selection_bar_stays_next_to_the_selection_when_the_toolbar_takes_above() {
        let monitor = Rect::full(1280, 720);
        let selected = crop(520, 470, 430, 236);
        let toolbar = PanelRect {
            x: 250.,
            y: 412.,
            width: 700.,
            height: 48.,
        };
        let bar = layout(monitor, selected, 1., &[toolbar]);
        assert_eq!(overlap(bar.panel, &[toolbar]), 0.);
        assert!(bar.panel.right() <= 520. - 6. - AVOID_GAP + 0.01);
        assert_eq!(bar.panel.y, 470.);
        assert!(distance(bar.panel, 520., 470.) < 20.);
        inside(bar, monitor, 1.);
    }

    /// 贴着工具栏的位置不因控制点被否决：选区右上角紧挨工具栏右端时，条仍在选区附近。
    #[test]
    fn selection_bar_beside_the_toolbar_is_not_rejected_by_corner_handles() {
        let monitor = Rect::full(1600, 900);
        let selected = crop(40, 500, 600, 380);
        let toolbar = PanelRect {
            x: 0.,
            y: 440.,
            width: 640.,
            height: 48.,
        };
        let bar = layout(monitor, selected, 1., &[toolbar]);
        assert_eq!(overlap(bar.panel, &[toolbar]), 0.);
        assert!(distance(bar.panel, 40., 500.) < 700.);
        assert!(bar.panel.y > 300., "不能退到屏幕顶部角落：{:?}", bar.panel);
        inside(bar, monitor, 1.);
    }

    /// 任意位置都不骑在选区边框上：要么留出控制点间距在外，要么完全在内侧。
    #[test]
    fn selection_bar_never_straddles_the_selection_edge() {
        let monitor = Rect::full(1280, 720);
        let edge = 6. + AVOID_GAP;
        for (x, y, w, h) in [
            (0, 0, 1280, 720),
            (0, 0, 600, 720),
            (300, 0, 500, 200),
            (600, 600, 600, 120),
            (100, 100, 60, 40),
            (1000, 300, 280, 200),
        ] {
            let selected = crop(x, y, w, h);
            let sel = PanelRect {
                x: x as f32,
                y: y as f32,
                width: w as f32,
                height: h as f32,
            };
            let toolbar = PanelRect {
                x: (sel.right() - 700.).max(12.),
                y: (sel.bottom() + 10.).min(720. - 60.),
                width: 700.,
                height: 48.,
            };
            let bar = layout(monitor, selected, 1., &[toolbar]);
            let outer = grow(sel, edge);
            let inner = grow(sel, -edge);
            assert!(
                !intersects(bar.panel, outer) || contains(inner, bar.panel),
                "{:?} 压在选区 {:?} 边框上",
                bar.panel,
                sel
            );
            inside(bar, monitor, 1.);
        }
    }

    #[test]
    fn selection_bar_stays_on_monitor_at_each_screen_edge_and_mixed_dpi() {
        let monitor = crop(1200, 100, 1400, 1000);
        for scale in [1., 1.25, 1.5, 2.] {
            for selected in [
                crop(1200, 100, 100, 100),
                crop(2500, 100, 100, 100),
                crop(1200, 1000, 100, 100),
                crop(2500, 1000, 100, 100),
            ] {
                let bar = layout(monitor, selected, scale, &[]);
                inside(bar, monitor, scale);
            }
        }
    }
}
