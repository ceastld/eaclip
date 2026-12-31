//! 独立图片窗口的固定命令栏、状态栏。画布缩放只影响图片和标注。
use super::*;
use crate::{
    capture_toolbar::{ui_kit, Palette},
    toolbar_icons::{self, Icon},
    toolbar_layout::{PanelRect, IMAGE_FOOTER, IMAGE_HEADER},
};
use gpui::{div, rgb, FontWeight};

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Normal,
    Selected,
    Primary,
    Disabled,
}

impl CaptureView {
    #[allow(clippy::too_many_arguments)]
    fn image_command(
        &self,
        id: &'static str,
        icon: Option<Icon>,
        label: &'static str,
        tip: &'static str,
        action: Action,
        style: Style,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = Palette::new(self.light_theme);
        let fg = match style {
            Style::Selected => p.accent,
            Style::Primary => p.on_accent,
            _ => p.foreground,
        };
        let symbol = matches!(action, Action::ZoomImage(_));
        let primary = style == Style::Primary;
        let small = matches!(action, Action::All);
        div()
            .relative()
            .id(id)
            .h(px(if small { 26. } else { 32. }))
            .min_w(px(30.))
            .px(px(if primary {
                12.
            } else if label.is_empty() || symbol {
                5.
            } else {
                8.
            }))
            .flex_shrink_0()
            .flex()
            .gap(px(6.))
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .text_size(px(if symbol {
                18.
            } else if small {
                12.
            } else {
                13.
            }))
            .whitespace_nowrap()
            .text_color(rgb(fg))
            .when(style == Style::Selected, |b| b.bg(rgb(p.selected)))
            .when(primary, |b| {
                b.bg(rgb(p.accent)).font_weight(FontWeight::SEMIBOLD)
            })
            .when_else(
                style == Style::Disabled,
                |b| b.opacity(0.36),
                |b| {
                    b.cursor_pointer()
                        .hover(move |s| s.bg(rgb(if primary { p.accent_hover } else { p.hover })))
                        .active(move |s| s.bg(rgb(if primary { p.accent } else { p.track_hover })))
                        .on_click(cx.listener(move |v, _, w, cx| v.perform(action, w, cx)))
                },
            )
            .tooltip(ui_kit::tip(tip))
            .when_some(icon, |b, icon| {
                b.child(toolbar_icons::action(icon, fg).size(px(18.)))
            })
            .when(!label.is_empty(), |b| b.child(label))
            .child(self.probe(id))
    }

    fn image_band(
        &self,
        id: &'static str,
        width: f32,
        y: f32,
        height: f32,
    ) -> gpui::Stateful<gpui::Div> {
        self.panel(
            id,
            PanelRect {
                x: 0.,
                y,
                width,
                height,
            },
        )
        .rounded(px(0.))
        .shadow(vec![])
        .border_0()
        .flex()
        .items_center()
        .justify_between()
        .px(px(12.))
    }

    pub(crate) fn image_controls(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = Palette::new(self.light_theme);
        let size = window.viewport_size();
        let width = f32::from(size.width);
        use crate::image_commands::{Command, Header, HISTORY, OUTPUT, SCALE};
        let layout = Header::new(width);
        let compact = layout.compact;
        let image = self.image_canvas.as_ref().expect("image window");
        let busy = self.saving || self.processing || self.pin_handoff_pending;
        let output_rect = self.output_rect().ok();
        let output = !busy && output_rect.is_some();
        let enabled = |ready| {
            if ready && !busy {
                Style::Normal
            } else {
                Style::Disabled
            }
        };
        let selected = |active| {
            if active {
                Style::Selected
            } else {
                Style::Normal
            }
        };
        let percentage = image.viewport.zoom * 100.;
        let mut group = |commands: &[Command]| {
            let mut group = div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(layout.gap));
            for &command in commands {
                if command == Command::Pin && crate::file_launch_command::clipboard_only() {
                    continue;
                }
                let child = match command {
                    Command::Separator => self.separator().into_any_element(),
                    Command::Zoom => div()
                        .flex()
                        .items_center()
                        .bg(rgb(p.track))
                        .rounded(px(7.))
                        .child(self.image_command(
                            "image-zoom-out",
                            None,
                            "−",
                            tr!("缩小 · Ctrl+−", "Zoom out · Ctrl+−"),
                            Action::ZoomImage(1. / 1.1),
                            Style::Normal,
                            cx,
                        ))
                        .child(div().w(px(50.)).text_center().text_size(px(13.)).child(
                            if percentage < 10. {
                                format!("{percentage:.1}%")
                            } else {
                                format!("{percentage:.0}%")
                            },
                        ))
                        .child(self.image_command(
                            "image-zoom-in",
                            None,
                            "+",
                            tr!("放大 · Ctrl++", "Zoom in · Ctrl++"),
                            Action::ZoomImage(1.1),
                            Style::Normal,
                            cx,
                        ))
                        .into_any_element(),
                    Command::Open => self
                        .image_command(
                            "image-open",
                            Some(Icon::Folder),
                            if layout.shows_text(command) {
                                tr!("打开", "Open")
                            } else {
                                ""
                            },
                            tr!("打开图片 · Ctrl+O", "Open image · Ctrl+O"),
                            Action::OpenImage,
                            enabled(true),
                            cx,
                        )
                        .into_any_element(),
                    Command::Undo => self
                        .image_command(
                            "undo",
                            Some(Icon::Undo),
                            "",
                            tr!("撤销 · Ctrl+Z", "Undo · Ctrl+Z"),
                            Action::Undo,
                            enabled(self.editor.document.can_undo()),
                            cx,
                        )
                        .into_any_element(),
                    Command::Redo => self
                        .image_command(
                            "redo",
                            Some(Icon::Redo),
                            "",
                            tr!("重做 · Ctrl+Y", "Redo · Ctrl+Y"),
                            Action::Redo,
                            enabled(self.editor.document.can_redo()),
                            cx,
                        )
                        .into_any_element(),
                    Command::Fit => self
                        .image_command(
                            "image-fit",
                            Some(Icon::Fit),
                            if layout.shows_text(command) {
                                tr!("适应窗口", "Fit")
                            } else {
                                ""
                            },
                            tr!("适应窗口 · Ctrl+0", "Fit window · Ctrl+0"),
                            Action::FitImage,
                            selected(image.auto_fit),
                            cx,
                        )
                        .into_any_element(),
                    Command::Actual => self
                        .image_command(
                            "image-actual",
                            None,
                            "1:1",
                            tr!("原始大小 · Ctrl+1", "Actual size · Ctrl+1"),
                            Action::ActualImage,
                            selected(!image.auto_fit && image.viewport.zoom == 1.),
                            cx,
                        )
                        .into_any_element(),
                    Command::Pin => self
                        .image_command(
                            "pin",
                            Some(Icon::Pin),
                            if layout.shows_text(command) {
                                tr!("贴图", "Pin")
                            } else {
                                ""
                            },
                            tr!("贴到桌面", "Pin to desktop"),
                            Action::Pin,
                            enabled(output),
                            cx,
                        )
                        .into_any_element(),
                    Command::Save => self
                        .image_command(
                            "save",
                            Some(Icon::Save),
                            if !layout.shows_text(command) {
                                ""
                            } else if self.saving {
                                tr!("保存中…", "Saving…")
                            } else {
                                tr!("另存为", "Save as")
                            },
                            tr!("另存为 · Ctrl+S", "Save as · Ctrl+S"),
                            Action::Save,
                            enabled(output),
                            cx,
                        )
                        .into_any_element(),
                    Command::Copy => self
                        .image_command(
                            "copy",
                            Some(Icon::Copy),
                            if compact {
                                tr!("复制", "Copy")
                            } else {
                                tr!("复制图片", "Copy image")
                            },
                            tr!("复制图片 · Ctrl+C", "Copy image · Ctrl+C"),
                            Action::Copy,
                            if output {
                                Style::Primary
                            } else {
                                Style::Disabled
                            },
                            cx,
                        )
                        .into_any_element(),
                };
                group = group.child(child);
            }
            group
        };
        let history = group(&HISTORY).when(layout.wide, |g| g.flex_1());
        let zoom = group(&SCALE);
        let actions = group(&OUTPUT).when(layout.wide, |g| g.flex_1().justify_end());
        let header = self
            .image_band("image-header", width, 0., IMAGE_HEADER)
            .border_b_1()
            .child(history)
            .child(zoom)
            .child(actions);

        let full = self.source.full();
        let dimensions = if let Some(r) = output_rect {
            let mut size = format!("{} × {}", r.width, r.height);
            if let Ok(layout) = self.shown_finish_style().layout(r.width, r.height) {
                if (layout.output_width, layout.output_height) != (r.width, r.height) {
                    size.push_str(&format!(
                        " → {} × {}",
                        layout.output_width, layout.output_height
                    ));
                }
            }
            size
        } else {
            tr!("待框选", "No selection").to_owned()
        };
        let hint = self.image_hint();
        let footer = self
            .image_band(
                "image-footer",
                width,
                f32::from(size.height) - IMAGE_FOOTER,
                IMAGE_FOOTER,
            )
            .border_t_1()
            .gap(px(10.))
            .child(div().flex_shrink_0().child(dimensions))
            .child(self.separator())
            .child(
                div()
                    .id("image-hint")
                    .min_w(px(0.))
                    .flex_1()
                    .truncate()
                    .text_color(rgb(if self.status.is_empty() {
                        p.muted
                    } else if self.image_discard_armed.is_some() {
                        p.danger
                    } else {
                        p.foreground
                    }))
                    .when(compact || !self.status.is_empty(), |line| {
                        line.tooltip(ui_kit::tip(hint.to_owned()))
                    })
                    .child(hint.to_owned()),
            )
            .when(self.editor.crop != Some(full), |bar| {
                bar.child(self.image_command(
                    "image-full",
                    None,
                    tr!("重置裁剪", "Reset crop"),
                    tr!("恢复完整图片", "Restore full image"),
                    Action::All,
                    enabled(true),
                    cx,
                ))
            });
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(header)
            .child(footer)
    }

    fn image_hint(&self) -> &str {
        if !self.status.is_empty() {
            &self.status
        } else if self.editor.has_arrow_draft() {
            tr!(
                "单击确定箭头终点 · Shift 约束角度 · Esc 取消",
                "Click to set endpoint · Shift snaps angle · Esc cancels"
            )
        } else if self.editor.has_polyline() {
            tr!(
                "单击添加节点 · Enter 或右键完成",
                "Click to add points · Enter or right-click to finish"
            )
        } else if self.editor.crop.is_none() {
            tr!("在图片上拖动，框选裁剪区域", "Drag on the image to crop")
        } else {
            match self.editor.tool {
                Tool::Edit if self.editor.selected_ids().is_empty() => tr!(
                    "滚轮缩放   ·   按住中键拖动画布   ·   Ctrl + 单击多选",
                    "Wheel to zoom   ·   Middle-drag to pan   ·   Ctrl+click to multi-select"
                ),
                Tool::Edit => tr!(
                    "拖动移动标注   ·   Delete 删除   ·   Ctrl + 滚轮缩放",
                    "Drag to move   ·   Delete removes   ·   Ctrl+wheel to zoom"
                ),
                Tool::Crop if self.editor.crop == Some(self.source.full()) => tr!(
                    "拖动框选裁剪区域   ·   Shift 锁定正方形",
                    "Drag to crop   ·   Hold Shift for a square"
                ),
                Tool::Crop => tr!(
                    "拖动边角调整大小   ·   拖动内部移动选区",
                    "Drag edges to resize or drag inside to move"
                ),
                _ => crate::capture_toolbar::tool_description(self.editor.tool).1,
            }
        }
    }
}
