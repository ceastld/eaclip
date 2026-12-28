//! 选区左上角的尺寸/样式条；只渲染和发送宿主动作，不写入文档或输出像素。
//!
//! 布局：`W × H ⌄` │ `当前样式 ⌄ 调整` │ 刷新 ⋯。悬停或单击样式按钮展开横向气泡，
//! 悬停缩略图预览、单击应用、滚轮逐个切换；“调整”只打开当前样式的参数。
#[path = "capture_selection_bar_layout.rs"]
mod layout;
pub(crate) use layout::{SelectionBarDisplay, SelectionBarLayout, SelectionBarWidths};

use crate::{
    capture_toolbar::Palette,
    capture_view::{shapes::Mode, Action, CaptureView},
    geometry::Rect,
    selection_finish::FinishPreset,
    selection_finish_view::FinishSection,
    toolbar_groups::Flyout,
    toolbar_icons::{self, Icon},
    toolbar_layout::{PanelRect, ToolbarPanel},
};
use gpui::{div, prelude::*, px, rgb, Context, SharedString, Window};

/// 条内图标按钮与间距；宽度估算和渲染共用，避免两处数值漂移。
const BUTTON: f32 = 28.;
const GAP: f32 = 2.;
const SEPARATOR: f32 = 1. + 6.;
const ICON: f32 = 16.;
const SMALL_ICON: f32 = 12.;
const THUMB: f32 = 24.;
const STYLE_GAP: f32 = 5.;

struct SelectionBarHint(SharedString);
impl gpui::Render for SelectionBarHint {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::capture_toolbar::ui_kit::tip_body(crate::theme::palette(cx), &self.0)
    }
}

struct Labels {
    dimensions: String,
    coordinates: String,
    output: String,
}

fn text_width(window: &Window, text: &str) -> f32 {
    let line = window.text_system().shape_line(
        text.to_owned().into(),
        px(12.),
        &[gpui::TextRun {
            len: text.len(),
            font: window.text_style().font(),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        }],
        None,
    );
    f32::from(line.width).ceil() + 1.
}

fn separator(p: Palette) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .w(px(1.))
        .h(px(16.))
        .mx(px(3.))
        .bg(rgb(p.border))
}

impl CaptureView {
    fn selection_bar_labels(&self, selected: Rect) -> Labels {
        let output = self
            .effective_finish_style()
            .layout(selected.width, selected.height)
            .ok()
            .filter(|layout| {
                layout.output_width != selected.width || layout.output_height != selected.height
            })
            .map_or_else(String::new, |layout| {
                format!("{} × {}", layout.output_width, layout.output_height)
            });
        Labels {
            dimensions: format!("{} × {}", selected.width, selected.height),
            coordinates: format!(
                "({}, {})",
                self.source.bounds.left + selected.x as i32,
                self.source.bounds.top + selected.y as i32
            ),
            output,
        }
    }

    pub(crate) fn selection_bar_widths(
        &self,
        selected: Rect,
        window: &Window,
    ) -> SelectionBarWidths {
        let labels = self.selection_bar_labels(selected);
        // 面板两侧各有内边距 3 和边框 1。样式按钮占满剩余宽度，留 6px 文字余量。
        let frame = 2. * (3. + 1.) + 6.;
        let size = self.selection_size_chip_width(&labels, window);
        let refresh = if self.selection_bar_refresh() {
            BUTTON + GAP
        } else {
            0.
        };
        let shapes = if self.shape_host() {
            2. * (BUTTON + GAP)
        } else {
            0.
        };
        let fixed = frame + size + 2. * SEPARATOR + 2. * BUTTON + 5. * GAP + refresh + shapes;
        // 按最长的样式名取宽，切换时按钮和右侧入口都不移动。
        let name = FinishPreset::ALL
            .into_iter()
            .map(|look| text_width(window, look.label()))
            .fold(0., f32::max);
        let compact = fixed + 10. + THUMB;
        let dimensions = compact + STYLE_GAP + SMALL_ICON;
        SelectionBarWidths {
            details: dimensions + STYLE_GAP + name,
            dimensions,
            compact,
        }
    }

    fn selection_size_chip_width(&self, labels: &Labels, window: &Window) -> f32 {
        text_width(window, &labels.dimensions) + 14. + SMALL_ICON + 4.
    }

    pub(crate) fn selection_size_button(
        &self,
        selected: Rect,
        bar: PanelRect,
        window: &Window,
    ) -> PanelRect {
        // 1px 边框 + 3px 内边距。按钮与弹窗都使用窗口 DIP。
        PanelRect {
            x: bar.x + 4.,
            y: bar.y + (bar.height - BUTTON) / 2.,
            width: self.selection_size_chip_width(&self.selection_bar_labels(selected), window),
            height: BUTTON,
        }
    }

    /// 样式组相对条左缘的 x；外观面板左缘对齐这里。
    pub(crate) fn selection_bar_style_x(&self, selected: Rect, window: &Window) -> f32 {
        let labels = self.selection_bar_labels(selected);
        // 边框 1 + padding 3，尺寸胶囊，分隔线两侧各一个 gap。
        4. + self.selection_size_chip_width(&labels, window) + 2. * GAP + SEPARATOR
    }

    /// 截图时条右侧带刷新；图片编辑和贴图没有可刷新的冻结桌面。
    fn selection_bar_refresh(&self) -> bool {
        self.image_canvas.is_none() && !self.pin_mode
    }

    pub(crate) fn selection_bar(
        &self,
        selected: Rect,
        layout: SelectionBarLayout,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let labels = self.selection_bar_labels(selected);
        let p = Palette::new(self.light_theme);
        let hint = |text: String| {
            move |_: &mut Window, cx: &mut gpui::App| -> gpui::AnyView {
                let text = text.clone();
                cx.new(|_| SelectionBarHint(text.into())).into()
            }
        };
        let size = self
            .chip(
                "selection-size-menu",
                labels.dimensions.clone(),
                self.toolbar_panel == ToolbarPanel::SelectionSize,
            )
            .px(px(7.))
            .gap(px(4.))
            .child(toolbar_icons::action(Icon::Chevron, p.muted).size(px(SMALL_ICON)))
            .tooltip(hint(trf!(
                "{} · {} · 点击输入精确位置和尺寸",
                "{} · {} · Click to enter exact position and size",
                labels.coordinates,
                labels.dimensions
            )))
            .on_click(cx.listener(|view, _, window, cx| {
                view.perform(Action::Panel(ToolbarPanel::SelectionSize), window, cx);
            }));
        let more_active = self.toolbar_panel.more()
            || !matches!(
                self.editor.tool,
                crate::annotation::Tool::Crop | crate::annotation::Tool::Edit
            ) && !self
                .toolbar_config
                .slots()
                .iter()
                .any(|slot| slot.contains(self.editor.tool));
        let current = self.finish_preset;
        let export = if labels.output.is_empty() {
            String::new()
        } else {
            trf!(" · 导出 {}", " · exports {}", labels.output)
        };
        let available = self.finish_form_available();
        let open = self.flyout.open() == Some(Flyout::SelectionStyle);
        let trigger = self
            .chip_enabled("selection-style-menu", "", open, available)
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(STYLE_GAP))
                    .child(self.finish_thumb(current, false))
                    .when(layout.display == SelectionBarDisplay::Details, |d| {
                        d.child(current.label())
                    })
                    .when(layout.display != SelectionBarDisplay::Compact, |d| {
                        d.child(toolbar_icons::action(Icon::Chevron, p.muted).size(px(SMALL_ICON)))
                    }),
            )
            .when(available, |d| {
                d.when(!open, |d| {
                    d.tooltip(hint(trf!(
                        "外观：{}{} · 悬停或单击选择，滚轮切换",
                        "Style: {}{} · hover or click to choose, wheel to switch",
                        current.label(),
                        export
                    )))
                })
                .on_hover(cx.listener(|view, hovered: &bool, _, cx| {
                    view.flyout_root_hover(Flyout::SelectionStyle, *hovered, cx);
                }))
                .on_click(cx.listener(|view, _, window, cx| {
                    if view.toolbar_panel != ToolbarPanel::None {
                        view.perform(Action::Panel(ToolbarPanel::None), window, cx);
                    }
                    if view.toolbar_panel == ToolbarPanel::None && view.finish_form_available() {
                        view.flyout.show(Flyout::SelectionStyle);
                        cx.notify();
                    }
                }))
            });
        let tuning = self.toolbar_panel == ToolbarPanel::Finish
            && self.finish_section == FinishSection::Tune;
        let tune = self
            .chip_enabled("selection-style-tune", "", tuning, available)
            .w(px(BUTTON))
            .child(toolbar_icons::action(Icon::Sliders, p.foreground).size(px(ICON)))
            .tooltip(hint(trf!("调整“{}”", "Adjust {}", current.label())))
            .when(available, |d| {
                d.on_click(cx.listener(|view, _, window, cx| {
                    if view.toolbar_panel != ToolbarPanel::Finish
                        || view.finish_section == FinishSection::Tune
                    {
                        view.perform(Action::Panel(ToolbarPanel::Finish), window, cx);
                    }
                    if view.toolbar_panel == ToolbarPanel::Finish {
                        view.finish_section = FinishSection::Tune;
                        cx.notify();
                    }
                }))
            });
        let style = div()
            .id("selection-style-group")
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(GAP))
            .child(trigger)
            .child(tune)
            .on_scroll_wheel(cx.listener(|view, event, _, cx| view.finish_look_wheel(event, cx)));
        self.panel("selection-bar", layout.panel)
            .px(px(3.))
            .flex()
            .items_center()
            .gap(px(GAP))
            .whitespace_nowrap()
            .child(size)
            .child(separator(p))
            .child(style)
            .child(separator(p))
            .when(self.shape_host(), |row| {
                let enabled = self.can_start_shapes();
                row.child(
                    self.chip_enabled("selection-polygon", "", false, enabled)
                        .w(px(BUTTON))
                        .child(toolbar_icons::action(Icon::Polyline, p.foreground).size(px(ICON)))
                        .tooltip(hint(
                            tr!("多边形截图 · Ctrl+Tab", "Polygon capture · Ctrl+Tab").into(),
                        ))
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.start_shapes(Mode::Polygon, window, cx)
                        })),
                )
                .child(
                    self.chip_enabled("selection-add-region", "＋", false, enabled)
                        .w(px(BUTTON))
                        .text_size(px(18.))
                        .tooltip(hint(
                            tr!(
                                "多孔截图 · 继续框选并自动拼接",
                                "Multi-region capture · add areas and stitch"
                            )
                            .into(),
                        ))
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.start_shapes(Mode::Regions, window, cx)
                        })),
                )
            })
            .when(self.selection_bar_refresh(), |row| {
                let enabled = self.can_refresh_capture();
                row.child(
                    self.chip_enabled("selection-bar-refresh", "", false, enabled)
                        .w(px(BUTTON))
                        .child(toolbar_icons::action(Icon::Refresh, p.foreground).size(px(ICON)))
                        .tooltip(hint(
                            tr!(
                                "刷新截图 · F5 · 保留选区和标注",
                                "Refresh · F5 · keep selection and annotations"
                            )
                            .into(),
                        ))
                        .on_click(cx.listener(|view, _, window, cx| {
                            if view.can_refresh_capture() {
                                view.perform(Action::Refresh, window, cx);
                            }
                        })),
                )
            })
            .child(
                self.chip("selection-bar-more", "", more_active)
                    .w(px(BUTTON))
                    .child(toolbar_icons::action(Icon::More, p.foreground).size(px(ICON)))
                    .tooltip(hint(
                        tr!("全部工具与更多操作", "All tools and more actions").into(),
                    ))
                    .on_click(cx.listener(|view, _, window, cx| {
                        let panel = if view.toolbar_panel.more() {
                            ToolbarPanel::None
                        } else {
                            ToolbarPanel::Actions
                        };
                        view.perform(Action::Panel(panel), window, cx);
                    })),
            )
    }
}
