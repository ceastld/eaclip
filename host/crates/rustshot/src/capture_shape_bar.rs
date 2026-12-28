//! 非矩形选区的浮动工具条。空格可换边，拖选期间隐藏，避免挡住画面。
use super::{paint, CaptureView, Command, Draft, Mode};
use crate::{capture_toolbar::Palette, geometry::Rect, toolbar_layout::PanelRect};
use gpui::{div, prelude::*, px, rgb, AnyElement, Context};

impl CaptureView {
    pub(crate) fn shape_overlay(
        &self,
        draft: &Draft,
        scale: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let multi = draft.mode == Mode::Regions;
        let canvas = self.source.full();
        let outline = if multi {
            let drag = self.pointer_down_start.map(|start| {
                (
                    Rect::drag(start, self.pointer, canvas.width, canvas.height),
                    draft.drag_add,
                )
            });
            paint::regions(draft.plan.selected(), drag, scale)
        } else {
            paint::polygon(&draft.vertices, self.pointer_sample, scale)
        };
        if self.pointer_down_start.is_some() {
            return outline;
        }
        let monitor = self.source.screen_rect(self.source.current);
        let width = (monitor.width as f32 / scale - 12.).clamp(1., 560.);
        let height = 72.;
        let rect = PanelRect {
            x: monitor.x as f32 / scale + (monitor.width as f32 / scale - width) / 2.,
            y: monitor.y as f32 / scale
                + if draft.bar_top {
                    16.
                } else {
                    (monitor.height as f32 / scale - height - 16.).max(0.)
                },
            width,
            height,
        };
        let palette = Palette::new(self.light_theme);
        let button = |id: &'static str, label: &'static str, command, active, enabled| {
            let enabled = enabled && !self.saving;
            self.chip_enabled(id, label, active, enabled)
                .px_2()
                .when(enabled, |button| {
                    button.on_click(cx.listener(move |view, _, w, cx| {
                        view.shape_command(command, w, cx);
                    }))
                })
        };
        let ready = draft.ready();
        let undo = if multi {
            !draft.ops.is_empty()
        } else {
            !draft.vertices.is_empty()
        };
        let row = div()
            .flex()
            .items_center()
            .gap(px(3.))
            .child(button(
                "shape-rect",
                tr!("矩形", "Rect"),
                Command::Switch(None),
                false,
                true,
            ))
            .child(button(
                "shape-polygon",
                tr!("多边形", "Polygon"),
                Command::Switch(Some(Mode::Polygon)),
                !multi,
                true,
            ))
            .child(button(
                "shape-regions",
                tr!("多孔", "Multi"),
                Command::Switch(Some(Mode::Regions)),
                multi,
                true,
            ))
            .when(multi, |row| {
                row.child(self.separator())
                    .child(button(
                        "shape-add",
                        tr!("＋ 加选", "+ Add"),
                        Command::Subtract(false),
                        !draft.subtract,
                        true,
                    ))
                    .child(button(
                        "shape-remove",
                        tr!("− 减选", "− Cut"),
                        Command::Subtract(true),
                        draft.subtract,
                        true,
                    ))
            })
            .child(div().flex_1())
            .child(button(
                "shape-undo",
                tr!("撤销", "Undo"),
                Command::Undo,
                false,
                undo,
            ))
            .child(button(
                "shape-copy",
                tr!("复制", "Copy"),
                Command::Copy,
                false,
                ready,
            ))
            .child(
                div()
                    .id("shape-done")
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(28.))
                    .px_2()
                    .rounded_md()
                    .bg(rgb(palette.accent))
                    .text_color(rgb(palette.on_accent))
                    .when(ready && !self.saving, |button| {
                        button
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.88))
                            .on_click(cx.listener(|view, _, w, cx| {
                                view.shape_command(Command::Finish, w, cx);
                            }))
                    })
                    .when(!ready || self.saving, |button| button.opacity(0.4))
                    .child(if multi {
                        tr!("拼接并编辑", "Stitch & edit")
                    } else {
                        tr!("闭合", "Close shape")
                    }),
            );
        let hint = if !self.status.is_empty() {
            self.status.clone()
        } else if multi {
            let size = if ready {
                format!("{} × {}   ·   ", draft.plan.width, draft.plan.height)
            } else {
                String::new()
            };
            size + tr!(
                "拖动框选，Alt 拖动减选   ·   Enter 拼接   ·   空格移动工具条",
                "Drag to add, Alt-drag to cut   ·   Enter stitches   ·   Space moves bar"
            )
        } else {
            tr!("单击添加顶点，点起点、双击或右键闭合   ·   退格撤销   ·   空格移动工具条",
                "Click vertices, first point / double-click / right-click to close   ·   Space moves bar").to_owned()
        };
        let bar = self
            .panel("shape-bar", rect)
            .px_2()
            .py_1()
            .flex()
            .flex_col()
            .justify_center()
            .gap_1()
            .whitespace_nowrap()
            .child(row)
            .child(
                div()
                    .px_2()
                    .text_color(rgb(palette.muted))
                    .text_ellipsis()
                    .overflow_hidden()
                    .child(hint),
            );
        div()
            .absolute()
            .size_full()
            .child(outline)
            .child(bar)
            .into_any_element()
    }
}
