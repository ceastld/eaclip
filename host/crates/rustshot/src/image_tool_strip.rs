//! 图片标注工具条。保留用户自定义排序、工具分组与原有的数字快捷键。
use super::*;
use crate::toolbar_layout::ImageStrip;
use crate::toolbar_primary::{self, image, Kind};

pub(super) fn caption(tool: Tool) -> &'static str {
    match tool {
        Tool::Edit => tr!("选择", "Select"),
        Tool::Crop => tr!("裁剪", "Crop"),
        Tool::PixelEraser => tr!("橡皮擦", "Eraser"),
        Tool::Eraser => tr!("擦对象", "Remove"),
        Tool::Highlighter => tr!("荧光笔", "Highlight"),
        Tool::HighlighterRect => tr!("高亮框", "Mark box"),
        Tool::MosaicBrush => tr!("打码笔", "Pixel pen"),
        Tool::BlurBrush => tr!("模糊笔", "Blur pen"),
        Tool::SmartMosaic => tr!("智能打码", "Redact"),
        Tool::Lasso => tr!("套索", "Lasso"),
        Tool::Watermark => tr!("水印", "Stamp"),
        _ => tool.label(),
    }
}

impl CaptureView {
    pub(super) fn image_tool_strip(
        &self,
        layout: ToolbarLayout,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let strip = self.image_strip(f32::from(window.viewport_size().width));
        let mut bar = self
            .panel("primary-toolbar", layout.primary)
            .rounded(px(12.))
            .shadow_md()
            .px(px(toolbar_primary::PADDING_X))
            .py(px(image::STRIP_PADDING_Y))
            .flex()
            .flex_wrap()
            .gap(px(toolbar_primary::GAP))
            .items_center();
        let slots = self.toolbar_config.slots();
        let shown = self.shown_recognize_mode();
        let label = match shown {
            RecognizeMode::Text => tr!("识别", "OCR"),
            RecognizeMode::TextTranslate | RecognizeMode::ImageTranslate => {
                tr!("翻译", "Translate")
            }
            RecognizeMode::Table => tr!("表格", "Table"),
            RecognizeMode::Formula => tr!("公式", "Formula"),
            RecognizeMode::Qr => tr!("二维码", "QR code"),
        };
        let p = Palette::new(self.light_theme);
        for item in image::items(slots.len()) {
            bar = match item.kind {
                Kind::Grip => bar.child(self.toolbar_grip(layout.primary, cx)),
                Kind::Edit => bar.child(self.image_tool(strip, Slot::Tool(Tool::Edit), cx)),
                Kind::Crop => bar.child(self.image_tool(strip, Slot::Tool(Tool::Crop), cx)),
                Kind::Separator => bar.child(self.separator()),
                Kind::Slot => bar.child(self.image_tool(strip, slots[item.index], cx)),
                Kind::Recognize => bar.child(self.image_tile(
                    strip,
                    "ocr",
                    label,
                    shown.hint().get().into(),
                    toolbar_icons::action(recognize_icon(shown), p.foreground),
                    Action::Recognize(shown),
                    Some(Flyout::Recognize),
                    false,
                    cx,
                )),
                Kind::More => bar.child(self.image_tile(
                    strip,
                    "more",
                    tr!("更多", "More"),
                    tr!("全部工具与更多操作", "All tools and more actions").into(),
                    toolbar_icons::action(Icon::More, p.foreground),
                    Action::More,
                    None,
                    self.toolbar_panel.more(),
                    cx,
                )),
                _ => unreachable!("capture command in standalone image strip"),
            };
        }
        bar.child(self.probe("primary-toolbar"))
    }

    fn image_tool(
        &self,
        strip: ImageStrip,
        slot: Slot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (shown, group) = match slot {
            Slot::Tool(tool) => (tool, None),
            Slot::Group(group) => (
                self.tool_groups.shown(group, self.editor.tool, false),
                Some(group),
            ),
        };
        let active = self.editor.tool == shown;
        let p = Palette::new(self.light_theme);
        let (id, hint) = tool_description(shown);
        let hint = if shown == Tool::Crop {
            tr!(
                "拖动框选或调整裁剪边角",
                "Drag to crop or adjust the corners"
            )
        } else {
            hint
        };
        let context = self.shortcut_context();
        let tip = match group {
            Some(group) => {
                shortcut_hints::group_tooltip(hint, group, shown, context, &self.toolbar_config)
            }
            None => shortcut_hints::tooltip(
                hint,
                shortcut_hints::for_tool(shown, context, &self.toolbar_config),
            ),
        };
        self.image_tile(
            strip,
            id,
            caption(shown),
            tip.into(),
            toolbar_icons::icon(shown, if active { p.accent } else { p.foreground }),
            Action::Tool(shown),
            group.map(Flyout::Tools),
            active,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn image_tile(
        &self,
        strip: ImageStrip,
        id: &'static str,
        label: &'static str,
        tip: SharedString,
        icon: gpui::Svg,
        action: Action,
        flyout: Option<Flyout>,
        active: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = Palette::new(self.light_theme);
        let enabled = !matches!(action, Action::Recognize(_)) || !self.processing;
        let open = flyout.is_some() && self.flyout.open() == flyout;
        let labelled = strip.button > strip.row;
        let hover = if active { p.selected } else { p.hover };
        div()
            .relative()
            .id(flyout.map(flyout_root_id).unwrap_or(id))
            .w(px(strip.button))
            .h(px(strip.row))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .gap(px(2.))
            .text_color(rgb(if active { p.accent } else { p.foreground }))
            .when(active || open, |d| d.bg(rgb(hover)))
            .when(!enabled, |d| d.opacity(0.35))
            .child(icon)
            .when(labelled, |d| {
                d.child(
                    div()
                        .text_size(px(if crate::i18n::is_english() { 11. } else { 12. }))
                        .line_height(px(16.))
                        .whitespace_nowrap()
                        .child(label),
                )
            })
            .child(self.probe(id))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(move |s| s.bg(rgb(hover)))
                    .active(move |s| s.bg(rgb(p.track_hover)))
                    .when(!open && !(active && matches!(action, Action::More)), |d| {
                        d.tooltip(ui_kit::tip(tip))
                    })
                    .on_click(cx.listener(move |v, _, w, cx| v.perform(action, w, cx)))
                    .when_some(flyout, |d, flyout| {
                        d.child(self.probe(flyout_root_id(flyout)))
                            .on_hover(cx.listener(move |v, hovered: &bool, _, cx| {
                                v.flyout_root_hover(flyout, *hovered, cx)
                            }))
                            .child(
                                div()
                                    .id("expand")
                                    .absolute()
                                    .top_0()
                                    .right_0()
                                    .size(px(if labelled { 17. } else { 13. }))
                                    .rounded(px(4.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(move |s| s.bg(rgb(p.track_hover)))
                                    .child(
                                        toolbar_icons::action(Icon::ChevronUp, p.muted)
                                            .size(px(11.)),
                                    )
                                    .on_click(cx.listener(move |v, _, window, cx| {
                                        cx.stop_propagation();
                                        if v.toolbar_drag.is_some()
                                            || v.pointer_down_start.is_some()
                                            || v.editor.is_dragging()
                                        {
                                            return;
                                        }
                                        v.selection_size_input = None;
                                        v.toolbar_panel = ToolbarPanel::None;
                                        window.focus(&v.focus);
                                        v.flyout.show(flyout);
                                        cx.notify();
                                    })),
                            )
                    })
            })
    }
}
