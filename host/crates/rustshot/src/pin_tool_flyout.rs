//! 贴图的工具栏有独立 HWND，悬停气泡不能裁在主栏里。
//! 只在这里处理跨窗悬停、定位和命令转发，组内工具及按钮使用截图画布的实现。
use super::{own_toolbar, toolbar_window, Command, PinToolbar};
use crate::{
    annotation::Tool,
    capture_toolbar::{flyout_root_id, flyout_tip},
    capture_view::CaptureView,
    gpui_capture::hwnd,
    pin_keys::toolbar_shortcuts,
    pin_model::Placement,
    pin_native as native,
    pin_toolbar_layout::PRIMARY_HEIGHT,
    pin_view::PinAction,
    toolbar_groups::Flyout,
    toolbar_layout::{
        PanelRect, ToolbarFlyout, ToolbarPanel, FLYOUT_GAP, FLYOUT_PADDING, FLYOUT_TIP_HEIGHT,
    },
};
use gpui::{
    div, prelude::*, px, rgb, App, AppContext, Context, Entity, Render, Window, WindowHandle,
};

pub(crate) struct PinToolFlyout {
    bar: WindowHandle<PinToolbar>,
    canvas: Entity<CaptureView>,
    flyout: Flyout,
    layout: ToolbarFlyout,
    hovered: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_toolbar_flyout_abuts_primary_and_avoids_properties_at_fractional_dpi() {
        let work = Placement {
            x: -1920,
            y: -300,
            width: 1920,
            height: 1080,
        };
        for dpi in [1., 1.25, 1.5, 2.] {
            for properties_above in [false, true] {
                let bar = crate::pin_toolbar_layout::PinToolbarLayout::new(
                    Placement {
                        x: work.x,
                        y: 0,
                        width: 400,
                        height: 200,
                    },
                    work,
                    dpi,
                )
                .primary;
                let (layout, p) = placement(
                    work,
                    bar,
                    dpi,
                    (40., PRIMARY_HEIGHT / 2.),
                    5,
                    properties_above,
                );
                assert_ne!(layout.above, properties_above);
                assert!(p.x >= work.x && p.x + p.width as i32 <= 0);
                assert_eq!(p.width, (182. * dpi).ceil() as u32);
                assert_eq!(p.height, (50. * dpi).ceil() as u32);
                if properties_above {
                    assert_eq!(p.y, bar.y + bar.height as i32);
                } else {
                    assert_eq!(p.y + p.height as i32, bar.y);
                }
            }
        }
    }
}

/// 在工作区的逻辑坐标下复用截图布局。尖角所在的透明区域也接收悬停，
/// 从主栏移入图标时两窗之间不留鼠标命中空隙。
fn placement(
    work: Placement,
    bar: Placement,
    dpi: f32,
    anchor: (f32, f32),
    count: usize,
    properties_above: bool,
) -> (ToolbarFlyout, Placement) {
    let monitor = PanelRect {
        x: 0.,
        // 截图的布局内缩 12 DIP。贴图浮窗允许紧邻工作区边缘，避免翻到属性栏上。
        y: -12.,
        width: work.width as f32 / dpi,
        height: work.height as f32 / dpi + 24.,
    };
    let primary = PanelRect {
        x: (bar.x - work.x) as f32 / dpi,
        y: (bar.y - work.y) as f32 / dpi,
        width: bar.width as f32 / dpi,
        height: bar.height as f32 / dpi,
    };
    // 单行优先在属性栏对侧展开，换行时贴近对应按钮。
    let above = if bar.height > (PRIMARY_HEIGHT * dpi).ceil() as u32 {
        anchor.1 < primary.height / 2.
    } else {
        !properties_above
    };
    let layout = ToolbarFlyout::place(monitor, primary, primary.x + anchor.0, count, above, &[]);
    let panel = layout.panel;
    let width = ((panel.width * dpi).ceil() as u32).min(work.width);
    let height = (((panel.height + FLYOUT_TIP_HEIGHT) * dpi).ceil() as u32).min(work.height);
    let y = if layout.above {
        bar.y - height as i32
    } else {
        bar.y + bar.height as i32
    };
    let bounds = Placement {
        x: work.x + ((panel.x * dpi).round() as i32).clamp(0, (work.width - width) as i32),
        y: y.clamp(work.y, work.y + (work.height - height) as i32),
        width,
        height,
    };
    (layout, bounds)
}

impl PinToolbar {
    pub(super) fn hover_group(&mut self, next: Option<Flyout>, cx: &mut Context<Self>) {
        if self.hovered_group == next {
            return;
        }
        let old = std::mem::replace(&mut self.hovered_group, next);
        let Some(canvas) = &self.canvas else {
            return;
        };
        let allowed = next.is_some()
            && self.owner.read(cx).is_ok_and(|v| {
                v.gesture.is_none()
                    && v.drag_request.is_none()
                    && !v.processing
                    && !v.saving
                    && !v
                        .context_menu
                        .is_some_and(|menu| menu.read(cx).is_ok_and(|m| m.is_open()))
            });
        canvas.update(cx, |v, cx| {
            if let Some(old) = old {
                v.flyout_root_hover(old, false, cx);
            }
            if let Some(next) = next.filter(|_| allowed && !v.saving && !v.processing) {
                v.flyout_root_hover(next, true, cx);
            }
        });
    }

    pub(super) fn dismiss_flyout(&mut self, cx: &mut App) {
        if let Some(canvas) = &self.canvas {
            canvas.update(cx, |v, cx| {
                if v.flyout.close() {
                    cx.notify();
                }
            });
        }
        self.remove_flyout_window(cx);
    }

    fn remove_flyout_window(&mut self, cx: &mut App) {
        if let Some(handle) = self.flyout.take() {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, w, _| w.remove_window());
            });
        }
    }

    pub(super) fn sync_flyout(&mut self, w: &Window, cx: &mut Context<Self>) {
        let Some(canvas) = self.canvas.clone() else {
            return;
        };
        let v = canvas.read(cx);
        let Some(flyout) = v.flyout.open() else {
            self.remove_flyout_window(cx);
            return;
        };
        let point = self.positions.borrow().get(flyout_root_id(flyout)).copied();
        let Some(anchor) =
            point.filter(|_| v.toolbar_panel == ToolbarPanel::None && !v.saving && !v.processing)
        else {
            self.dismiss_flyout(cx);
            return;
        };
        let Some(bar) = w.window_handle().downcast::<Self>() else {
            return;
        };
        let Ok(bounds) = native::rect(hwnd(w)) else {
            return;
        };
        let work = native::work_area((
            bounds.x + bounds.width as i32 / 2,
            bounds.y + bounds.height as i32 / 2,
        ));
        let dpi = w.scale_factor();
        let topmost = self.owner.read(cx).is_ok_and(|v| v.state.topmost);
        let (layout, p) = placement(
            work,
            bounds,
            dpi,
            anchor,
            flyout.tools(false).count(),
            self.properties_above,
        );
        if let Some(handle) = self.flyout {
            if handle
                .update(cx, |panel, w, cx| {
                    panel.flyout = flyout;
                    panel.layout = layout;
                    native::place_later(hwnd(w), p, Some(topmost), false, cx);
                    cx.notify();
                })
                .is_ok()
            {
                return;
            }
        }
        let parent = hwnd(w).0 as usize;
        match cx.open_window(toolbar_window(p, dpi), move |w, cx| {
            own_toolbar(w, parent);
            native::place_later(hwnd(w), p, Some(topmost), true, cx);
            cx.new(|_| PinToolFlyout {
                bar,
                canvas,
                flyout,
                layout,
                hovered: false,
            })
        }) {
            Ok(handle) => self.flyout = Some(handle),
            Err(error) => {
                self.dismiss_flyout(cx);
                let _ = self.owner.update(cx, |v, _, cx| {
                    v.status = error.to_string();
                    cx.notify();
                });
            }
        }
    }
}

impl Render for PinToolFlyout {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Windows 的 WM_MOUSELEAVE 只刷新窗口悬停标记，不能只依赖元素 on_hover。
        let hovered = w.is_window_hovered();
        if hovered != self.hovered {
            self.hovered = hovered;
            self.canvas.update(cx, |v, cx| {
                if v.flyout.open() == Some(self.flyout) {
                    v.flyout_panel_hover(hovered, cx);
                }
            });
        }
        let v = self.canvas.read(cx);
        let current = toolbar_shortcuts::current_tool(v.editor.tool, v.pin_editing);
        let shown = match self.flyout {
            Flyout::Tools(group) => v.tool_groups.shown(group, current, false),
            _ => current,
        };
        let p = crate::theme::palette(cx);
        let ToolbarFlyout {
            above,
            panel,
            tip_x,
        } = self.layout;
        let mut icons = div().w_full().flex().flex_wrap().gap(px(FLYOUT_GAP));
        for tool in self.flyout.tools(false) {
            icons = icons.child(v.tool_flyout_tile(tool, shown).on_click(cx.listener(
                move |panel, _, _, cx| {
                    let command = match tool {
                        Tool::Crop => Command::Pin(PinAction::Crop),
                        _ => Command::Draw(tool, None),
                    };
                    let _ = panel.bar.update(cx, |bar, _, cx| bar.command(command, cx));
                },
            )));
        }
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(if above { 0. } else { FLYOUT_TIP_HEIGHT }))
                    .w_full()
                    .h(px(panel.height))
                    .p(px(FLYOUT_PADDING))
                    .rounded(px(crate::ui_palette::metrics().card_radius))
                    .bg(rgb(p.background))
                    .border_1()
                    .border_color(rgb(p.border))
                    .child(icons),
            )
            .child(flyout_tip(
                tip_x,
                if above { panel.height - 1. } else { 0. },
                above,
                p,
            ))
    }
}
