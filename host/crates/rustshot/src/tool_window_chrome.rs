//! 独立工具窗口（二维码、拼接、批处理、PDF 等）共用的外框：页面底色、预览台、选项行与底部操作栏。
//! 与主界面共享设置页的层次底色和按钮外观，只管绘制；状态与事件由各窗口挂接。
use crate::{
    capture_toolbar::Palette,
    settings_widgets::{self as widgets, ButtonKind, Surface},
};
use gpui::{
    div, prelude::*, px, rgb, AnyElement, App, Div, ElementId, FontWeight, SharedString, Stateful,
};

#[derive(Clone, Copy)]
pub(crate) struct Chrome {
    pub palette: Palette,
    pub surface: Surface,
}

pub(crate) fn chrome(cx: &App) -> Chrome {
    Chrome {
        palette: crate::theme::palette(cx),
        surface: widgets::surface(cx),
    }
}

/// 状态行的语气：空闲为灰点，进行中与完成为强调色，失败为红色。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    Idle,
    Busy,
    Done,
    Failed,
}

/// 整窗外壳：主体在上可伸缩，操作栏贴底。
pub(crate) fn shell(c: Chrome) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .bg(rgb(c.surface.page))
        .text_color(rgb(c.palette.foreground))
        .font_family("Microsoft YaHei UI")
        .text_size(px(14.))
}

/// 预览台：凹槽底色的圆角区域，内容居中。
pub(crate) fn stage(c: Chrome) -> Div {
    div()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded_lg()
        .border_1()
        .border_color(rgb(c.surface.line))
        .bg(rgb(c.surface.track))
}

/// 预览台空状态：淡色大图标和一句提示。
pub(crate) fn empty_state(
    icon: crate::toolbar_icons::Icon,
    text: impl Into<SharedString>,
    c: Chrome,
) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_3()
        .px_6()
        .child(crate::toolbar_icons::action(icon, c.palette.border).size(px(44.)))
        .child(
            div()
                .text_size(px(13.))
                .text_color(rgb(c.palette.muted))
                .text_center()
                .child(text.into()),
        )
}

/// 左侧短标签、右侧控件的选项行。
pub(crate) fn option_row(label: impl Into<SharedString>, c: Chrome) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .min_h(px(34.))
        .child(
            div()
                .min_w(px(64.))
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_size(px(13.))
                .text_color(rgb(c.palette.muted))
                .child(label.into()),
        )
}

/// 分段选项；忙碌时整组置灰且不响应。
pub(crate) fn segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    enabled: bool,
    c: Chrome,
) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(28.))
        .px(px(8.))
        .flex()
        .flex_grow()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded_md()
        .text_size(px(12.))
        .whitespace_nowrap()
        .text_color(rgb(c.palette.muted))
        .when(active, |item| {
            item.bg(rgb(c.surface.raised))
                .text_color(rgb(c.palette.foreground))
                .font_weight(FontWeight::SEMIBOLD)
                .shadow_sm()
        })
        .when(enabled, |item| {
            item.cursor_pointer()
                .when(!active, |item| {
                    item.hover(move |style| {
                        style
                            .bg(rgb(c.surface.nav_hover))
                            .text_color(rgb(c.palette.foreground))
                    })
                })
                .active(|style| style.opacity(0.8))
        })
        .when(!enabled, |item| item.opacity(0.5))
        .child(label.into())
}

/// 操作按钮；不可用时降低对比，调用者只在可用时挂接点击。
pub(crate) fn action(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    kind: ButtonKind,
    enabled: bool,
    c: Chrome,
) -> Stateful<Div> {
    widgets::button(id, label, kind, c.palette, c.surface)
        .px(px(11.))
        .whitespace_nowrap()
        .when(kind == ButtonKind::Secondary, |button| {
            button
                .bg(rgb(c.surface.card))
                .border_color(rgb(c.surface.line))
        })
        .when(!enabled, |button| button.opacity(0.45).cursor_default())
}

/// 图库弹层的实际宽度不含宿主导航和边距，只在跨过断点时重新排版。
pub(crate) fn compact_layout(window: &mut gpui::Window, cx: &mut App) -> (bool, AnyElement) {
    let state = window.use_keyed_state("tool-compact", cx, |window, _| {
        window.viewport_size().width < px(640.)
    });
    let compact = *state.read(cx);
    let probe = gpui::canvas(
        move |bounds, _, cx| {
            let next = bounds.size.width < px(640.);
            if next != compact {
                cx.defer(move |cx| {
                    state.update(cx, |value, cx| {
                        *value = next;
                        cx.notify();
                    })
                });
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full();
    (compact, probe.into_any_element())
}

/// 宽窗并排，窄窗先显示预览，参数区单独滚动。底栏始终留在这两块之外。
pub(crate) fn workspace(
    window: &mut gpui::Window,
    cx: &mut App,
    sidebar: Stateful<Div>,
    main: impl IntoElement,
) -> Div {
    let (stacked, probe) = compact_layout(window, cx);
    let sidebar = with_scrollbar("image-options-scroll", sidebar, window, cx);
    div()
        .relative()
        .flex_1()
        .min_h(px(0.))
        .min_w(px(0.))
        .flex()
        .when(stacked, |body| body.flex_col_reverse())
        .child(probe)
        .child(sidebar.when(stacked, |sidebar| {
            sidebar
                .w_full()
                .h(gpui::relative(0.46))
                .border_r(px(0.))
                .border_t_1()
        }))
        .child(main)
}

/// 采用实际滚动范围计算滑块。整段放得下时不显示，拖动或点击轨道都可定位。
fn thumb(viewport: f32, overflow: f32, offset: f32) -> Option<(f32, f32)> {
    if overflow <= 0. || viewport <= 24. {
        return None;
    }
    let height = (viewport * viewport / (viewport + overflow)).max(24.);
    let top = (viewport - height) * (-offset / overflow).clamp(0., 1.);
    Some((top, height))
}

pub(crate) fn with_scrollbar(
    key: &'static str,
    area: Stateful<Div>,
    window: &mut gpui::Window,
    cx: &mut App,
) -> Stateful<Div> {
    use gpui::{canvas, fill, point, size, Bounds, MouseButton, ScrollHandle};
    use std::{cell::Cell, rc::Rc};
    let state = window.use_keyed_state(key, cx, |_, _| {
        (ScrollHandle::new(), Rc::new(Cell::new(None::<f32>)))
    });
    let (scroll, drag) = state.read(cx).clone();
    let color = gpui::rgba((widgets::palette(cx).muted << 8) | 0x99);
    let metrics = {
        let scroll = scroll.clone();
        move || {
            thumb(
                f32::from(scroll.bounds().size.height),
                f32::from(scroll.max_offset().height),
                f32::from(scroll.offset().y),
            )
        }
    };
    let seek = {
        let scroll = scroll.clone();
        let metrics = metrics.clone();
        move |y: gpui::Pixels, grab: f32, window: &mut gpui::Window| {
            let Some((_, height)) = metrics() else { return };
            let bounds = scroll.bounds();
            let fraction =
                (f32::from(y - bounds.top()) - grab) / (f32::from(bounds.size.height) - height);
            scroll.set_offset(point(
                scroll.offset().x,
                -scroll.max_offset().height * fraction.clamp(0., 1.),
            ));
            window.refresh();
        }
    };
    area.track_scroll(&scroll)
        .on_mouse_down(MouseButton::Left, {
            let (scroll, drag, metrics, seek) =
                (scroll.clone(), drag.clone(), metrics.clone(), seek.clone());
            move |event, window, cx| {
                drag.set(None);
                let Some((top, height)) = metrics() else {
                    return;
                };
                let bounds = scroll.bounds();
                if event.position.x < bounds.right() - px(12.) {
                    return;
                }
                let grab = f32::from(event.position.y - bounds.top()) - top;
                if (0. ..=height).contains(&grab) {
                    drag.set(Some(grab));
                } else {
                    drag.set(Some(height / 2.));
                    seek(event.position.y, height / 2., window);
                }
                cx.stop_propagation();
            }
        })
        .on_mouse_move({
            let drag = drag.clone();
            move |event, window, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    drag.set(None);
                } else if let Some(grab) = drag.get() {
                    seek(event.position.y, grab, window);
                    cx.stop_propagation();
                }
            }
        })
        .on_mouse_up(MouseButton::Left, {
            let drag = drag.clone();
            move |_, _, _| drag.set(None)
        })
        .on_mouse_up_out(MouseButton::Left, move |_, _, _| drag.set(None))
        .child(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    let Some((top, height)) = metrics() else {
                        return;
                    };
                    let bounds = scroll.bounds();
                    let origin = point(bounds.right() - px(8.), bounds.top() + px(top));
                    window.paint_quad(
                        fill(Bounds::new(origin, size(px(4.), px(height))), color)
                            .corner_radii(px(2.)),
                    );
                },
            )
            // GPUI 把绝对定位的子节点也计入滚动范围。只挂绘制回调，不能再占一屏。
            .absolute()
            .left(px(16.))
            .top(px(16.))
            .size(px(0.)),
        )
}

pub(crate) fn progress(completed: usize, total: usize, c: Chrome) -> Div {
    let fraction = completed.min(total) as f32 / total.max(1) as f32;
    div()
        .w_full()
        .h(px(4.))
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(c.surface.line))
        .child(
            div()
                .h_full()
                .w(gpui::relative(fraction))
                .rounded_full()
                .bg(rgb(c.palette.accent)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumb_tracks_both_ends_and_keeps_a_minimum_hit_target() {
        assert_eq!(thumb(200., 0., 0.), None);
        assert_eq!(thumb(200., 200., 0.), Some((0., 100.)));
        assert_eq!(thumb(200., 200., -100.), Some((50., 100.)));
        assert_eq!(thumb(200., 200., -300.), Some((100., 100.)));
        assert_eq!(thumb(100., 2000., -2000.), Some((76., 24.)));
    }
}

/// 底部操作栏：左侧状态，右侧按钮（主操作放最右）。
pub(crate) fn footer(
    status: impl Into<SharedString>,
    tone: Tone,
    actions: impl IntoIterator<Item = AnyElement>,
    c: Chrome,
) -> Div {
    let status = status.into();
    let dot = match tone {
        Tone::Idle => c.palette.muted,
        Tone::Busy | Tone::Done => c.palette.accent,
        Tone::Failed => c.palette.danger,
    };
    div()
        .flex_shrink_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .px_4()
        .py(px(10.))
        .border_t_1()
        .border_color(rgb(c.surface.line))
        .bg(rgb(c.surface.card))
        .child(
            div()
                .flex_1()
                .min_w(px(132.))
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .size(px(7.))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(rgb(dot)),
                )
                .child(
                    div()
                        .id("tool-status")
                        .tooltip(widgets::hint(status.clone()))
                        .min_w(px(0.))
                        .truncate()
                        .text_size(px(12.))
                        .text_color(rgb(if tone == Tone::Failed {
                            c.palette.danger
                        } else {
                            c.palette.muted
                        }))
                        .child(status),
                ),
        )
        .child(
            div()
                .ml_auto()
                .flex()
                .flex_wrap()
                .max_w_full()
                .justify_end()
                .gap_2()
                .children(actions),
        )
}

/// 字段标题：小号半粗，用于参数区分组。
pub(crate) fn field_label(text: impl Into<SharedString>, c: Chrome) -> Div {
    div()
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(c.palette.foreground))
        .child(text.into())
}

/// 左侧参数栏：固定宽度、可纵向滚动，分组之间留白。
pub(crate) fn sidebar(id: &'static str, c: Chrome) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(SIDEBAR_WIDTH))
        .h_full()
        .min_h(px(0.))
        .flex_shrink_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_4()
        .p_4()
        .border_r_1()
        .border_color(rgb(c.surface.line))
        .bg(rgb(c.surface.card))
}

const SIDEBAR_WIDTH: f32 = 304.;

/// 参数栏中的一组：小标题在上，控件在下。
pub(crate) fn field(label: impl Into<SharedString>, c: Chrome) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap_2()
        .child(field_label(label, c))
}

/// 参数组的补充说明。
pub(crate) fn hint(text: impl Into<SharedString>, c: Chrome) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(18.))
        .text_color(rgb(c.palette.muted))
        .child(text.into())
}

/// 单选分段组：选中值高亮，点击交给 `pick`；不可用时整组置灰。
pub(crate) fn choice<T: 'static, V: Copy + PartialEq + 'static>(
    id: &'static str,
    options: &[(&'static str, V)],
    current: V,
    enabled: bool,
    c: Chrome,
    cx: &mut gpui::Context<T>,
    pick: fn(&mut T, V, &mut gpui::Window, &mut gpui::Context<T>),
) -> Div {
    let mut group = widgets::segmented(c.surface).max_w_full();
    for (index, (label, value)) in options.iter().copied().enumerate() {
        let item = segment((id, index), label, value == current, enabled, c);
        group = group.child(if enabled {
            item.on_click(cx.listener(move |view, _, window, cx| pick(view, value, window, cx)))
        } else {
            item
        });
    }
    group
}

/// 数值步进：[−] 值 [+]；到边界的一侧置灰。
#[allow(clippy::too_many_arguments)]
pub(crate) fn stepper<T: 'static>(
    id: &'static str,
    value: impl Into<SharedString>,
    can_decrease: bool,
    can_increase: bool,
    c: Chrome,
    cx: &mut gpui::Context<T>,
    decrease: impl Fn(&mut T, &mut gpui::Window, &mut gpui::Context<T>) + 'static,
    increase: impl Fn(&mut T, &mut gpui::Window, &mut gpui::Context<T>) + 'static,
) -> Div {
    let step = |index: usize, label: &'static str, enabled: bool| {
        div()
            .id((id, index))
            .size(px(28.))
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .rounded_md()
            .text_size(px(15.))
            .text_color(rgb(if enabled {
                c.palette.foreground
            } else {
                c.palette.border
            }))
            .when(enabled, |step| {
                step.cursor_pointer()
                    .hover(move |style| style.bg(rgb(c.palette.hover)))
            })
            .child(label)
    };
    let minus = step(0, "−", can_decrease);
    let plus = step(1, "+", can_increase);
    widgets::segmented(c.surface)
        .flex_nowrap()
        .flex_grow()
        .max_w(px(206.))
        .child(if can_decrease {
            minus.on_click(cx.listener(move |view, _, window, cx| decrease(view, window, cx)))
        } else {
            minus
        })
        .child(
            div()
                .min_w(px(56.))
                .flex_1()
                .px_2()
                .flex()
                .justify_center()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(value.into()),
        )
        .child(if can_increase {
            plus.on_click(cx.listener(move |view, _, window, cx| increase(view, window, cx)))
        } else {
            plus
        })
}

/// 预览台上方的细条：左侧说明，右侧放少量导航或视图按钮。
pub(crate) fn stage_bar(c: Chrome) -> Div {
    div()
        .flex_shrink_0()
        .min_h(px(32.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .text_size(px(12.))
        .text_color(rgb(c.palette.muted))
}

/// 有序列表的一行：序号、名称与次要说明；调用者在右侧追加操作。
pub(crate) fn list_row(
    id: impl Into<ElementId>,
    number: usize,
    title: impl Into<SharedString>,
    detail: Option<SharedString>,
    c: Chrome,
) -> Stateful<Div> {
    list_row_with(id, number, None, title, detail, c)
}

/// 同 [`list_row`]，序号后可放一个小缩略图。
pub(crate) fn list_row_with(
    id: impl Into<ElementId>,
    number: usize,
    leading: Option<AnyElement>,
    title: impl Into<SharedString>,
    detail: Option<SharedString>,
    c: Chrome,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .min_h(px(40.))
        .px_2()
        .rounded_md()
        .hover(move |style| style.bg(rgb(c.surface.nav_hover)))
        .child(
            div()
                .min_w(px(22.))
                .flex_shrink_0()
                .text_size(px(12.))
                .text_color(rgb(c.palette.muted))
                .child(number.to_string()),
        )
        .children(leading)
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_col()
                .child(div().truncate().text_size(px(13.)).child(title.into()))
                .when_some(detail, |text, detail| {
                    text.child(
                        div()
                            .truncate()
                            .text_size(px(11.))
                            .text_color(rgb(c.palette.muted))
                            .child(detail),
                    )
                }),
        )
}

/// 列表行右侧的小图标按钮。
pub(crate) fn row_icon<T: 'static>(
    id: impl Into<ElementId>,
    icon: crate::toolbar_icons::Icon,
    enabled: bool,
    c: Chrome,
    cx: &mut gpui::Context<T>,
    on_click: impl Fn(&mut T, &mut gpui::Window, &mut gpui::Context<T>) + 'static,
) -> AnyElement {
    use crate::toolbar_icons::Icon;
    let hint = match icon {
        Icon::Copy => Some(tr!("复制", "Copy")),
        Icon::Edit => Some(tr!("编辑", "Edit")),
        Icon::ChevronLeft => Some(tr!("上一个", "Previous")),
        Icon::ChevronRight => Some(tr!("下一个", "Next")),
        Icon::ChevronUp => Some(tr!("上一页", "Previous page")),
        Icon::Chevron => Some(tr!("下一页", "Next page")),
        Icon::Close => Some(tr!("移除", "Remove")),
        _ => None,
    };
    let button = widgets::icon_button(id, icon, enabled, c.palette)
        .when_some(hint, |item, hint| item.tooltip(widgets::hint(hint)));
    if enabled {
        button
            .on_click(cx.listener(move |view, _, window, cx| on_click(view, window, cx)))
            .into_any_element()
    } else {
        button.into_any_element()
    }
}
