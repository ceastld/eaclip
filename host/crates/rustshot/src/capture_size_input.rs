//! 选区精确尺寸：全局物理像素草稿只在确认后应用，字段键不穿透宿主。
use crate::{
    capture_view::{Action, CaptureView},
    geometry::{Rect, ScreenRect},
    i18n::Text,
    scene::SourceIdentity,
    selection_size::{SelectionSizeDraft, SizeInputError},
    text_field::{TextField, TextFieldEvent},
    toolbar_layout::ToolbarPanel,
};
use gpui::{
    div, prelude::*, px, rgb, Context, Entity, KeyDownEvent, Subscription, WeakEntity, Window,
};

pub(crate) const POPUP_WIDTH: f32 = 236.;
pub(crate) const PADDING: f32 = 8.;
const GAP: f32 = 6.;
const FOOTER: f32 = 26.;
// 外框与内边距、两行紧凑输入、两处行间距及操作行。
pub(crate) const POPUP_HEIGHT: f32 = 2. * (1. + PADDING + 24. + GAP) + FOOTER;

impl SizeInputError {
    fn message(self) -> String {
        match self {
            Self::Integer(field) => trf!("{field} 必须是整数", "{field} must be an integer"),
            Self::PositiveSize => tr!("宽高必须大于 0", "W and H must be positive").into(),
            Self::OutsideDesktop => tr!("选区超出桌面范围", "Outside desktop bounds").into(),
            Self::InvalidDesktop => tr!("桌面已变，请重新截图", "Capture again").into(),
        }
    }
}

pub(crate) struct SelectionSizeInput {
    /// 只在打开时记录窗口逻辑坐标。编辑和移动鼠标时不重新取点。
    pub(crate) trigger: (f32, f32),
    owner: WeakEntity<CaptureView>,
    desktop: ScreenRect,
    source: SourceIdentity,
    baseline: Rect,
    fields: [Entity<TextField>; 4],
    error: String,
    done: bool,
    _subscriptions: Vec<Subscription>,
}

impl SelectionSizeInput {
    fn new(
        owner: WeakEntity<CaptureView>,
        desktop: ScreenRect,
        source: SourceIdentity,
        crop: Rect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let draft = SelectionSizeDraft::from_crop(desktop, crop);
        let fields = [
            (draft.x, Text("X", "X")),
            (draft.y, Text("Y", "Y")),
            (draft.width, Text("W", "W")),
            (draft.height, Text("H", "H")),
        ]
        .map(|(text, label)| cx.new(|cx| TextField::new_settings(text, label, cx).compact()));
        let group: Vec<_> = fields.iter().map(Entity::downgrade).collect();
        let mut subscriptions = Vec::with_capacity(fields.len());
        for field in &fields {
            field.update(cx, |v, cx| v.configure_focus(group.clone(), window, cx));
            subscriptions.push(
                cx.subscribe_in(field, window, |v, _, event, w, cx| match event {
                    TextFieldEvent::Changed => {
                        v.error.clear();
                        cx.notify();
                    }
                    TextFieldEvent::Submit => v.submit(w, cx),
                }),
            );
        }
        let pointer = window.mouse_position();
        Self {
            trigger: (pointer.x.into(), pointer.y.into()),
            owner,
            desktop,
            source,
            baseline: crop,
            fields,
            error: String::new(),
            done: false,
            _subscriptions: subscriptions,
        }
    }

    fn composing(&self, cx: &Context<Self>) -> bool {
        self.fields
            .iter()
            .any(|field| field.read(cx).is_composing())
    }

    fn draft(&self, cx: &Context<Self>) -> SelectionSizeDraft {
        SelectionSizeDraft {
            x: self.fields[0].read(cx).text().to_owned(),
            y: self.fields[1].read(cx).text().to_owned(),
            width: self.fields[2].read(cx).text().to_owned(),
            height: self.fields[3].read(cx).text().to_owned(),
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.done {
            return;
        }
        if self.composing(cx) {
            self.error = tr!("请先完成输入", "Finish typing first").into();
            cx.notify();
            return;
        }
        let requested = match self.draft(cx).checked_rect(self.desktop) {
            Ok(rect) => rect,
            Err(error) => {
                self.error = error.message();
                cx.notify();
                return;
            }
        };
        let desktop = self.desktop;
        let source = self.source.clone();
        let baseline = self.baseline;
        let result = self.owner.update(cx, |view, cx| {
            if view.toolbar_panel != ToolbarPanel::SelectionSize
                || view.source.bounds != desktop
                || SourceIdentity::of(&view.source_pixels()) != source
                || view.saving
                || view.processing
                || view.pin_handoff_pending
                || view.toolbar_drag.is_some()
                || !window.is_window_active()
            {
                return Err(tr!("请重新打开尺寸输入", "Reopen size input"));
            }
            view.editor
                .apply_precise_crop(baseline, requested)
                .map_err(|_| tr!("请重新打开尺寸输入", "Reopen size input"))?;
            view.clear_pointer_tracking();
            view.perform(Action::Panel(ToolbarPanel::None), window, cx);
            window.focus(&view.focus);
            cx.notify();
            Ok(())
        });
        match result {
            Ok(Ok(())) => self.done = true,
            Ok(Err(error)) => self.error = error.into(),
            Err(_) => self.error = tr!("截图窗口已关闭", "Capture window closed").into(),
        }
        cx.notify();
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.done {
            return;
        }
        self.done = true;
        let _ = self.owner.update(cx, |view, cx| {
            if view.toolbar_panel == ToolbarPanel::SelectionSize {
                view.perform(Action::Panel(ToolbarPanel::None), window, cx);
                window.focus(&view.focus);
            }
        });
    }

    fn capture_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        if !matches!(key, "enter" | "escape") {
            return;
        }
        if !event.is_held && !event.keystroke.modifiers.modified() && !self.composing(cx) {
            match key {
                "enter" => self.submit(window, cx),
                "escape" => self.cancel(window, cx),
                _ => {}
            }
        }
        // 新按、长按、组合输入或修饰键都不进入宿主 Confirm/Cancel。
        cx.stop_propagation();
    }
}

impl Render for SelectionSizeInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = crate::theme::palette(cx);
        let field = |label: &'static str, input: Entity<TextField>| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    div()
                        .w(px(14.))
                        .flex_shrink_0()
                        .text_center()
                        .text_color(rgb(palette.muted))
                        .child(label),
                )
                .child(div().flex_1().min_w_0().child(input))
        };
        let valid = self.error.is_empty();
        div()
            .id("selection-size-input")
            .w_full()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .text_size(px(12.))
            .line_height(px(16.))
            .capture_key_down(cx.listener(Self::capture_key))
            .on_key_down(cx.listener(|_, _: &KeyDownEvent, _, cx| cx.stop_propagation()))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(field("X", self.fields[0].clone()))
                    .child(field("Y", self.fields[1].clone())),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(field(tr!("宽", "W"), self.fields[2].clone()))
                    .child(field(tr!("高", "H"), self.fields[3].clone())),
            )
            .child(
                div()
                    .h(px(FOOTER))
                    .flex()
                    .items_center()
                    .gap(px(GAP))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.))
                            .line_height(px(13.))
                            .text_color(rgb(if valid { palette.muted } else { palette.danger }))
                            .child(if valid {
                                tr!("全局物理像素", "Screen pixels").to_owned()
                            } else {
                                self.error.clone()
                            }),
                    )
                    .child(
                        div()
                            .id("selection-size-cancel")
                            .flex_shrink_0()
                            .px(px(8.))
                            .py(px(4.))
                            .rounded_md()
                            .cursor_pointer()
                            .bg(rgb(palette.hover))
                            .child(tr!("取消  Esc", "Cancel  Esc"))
                            .on_click(cx.listener(|v, _, w, cx| {
                                v.cancel(w, cx);
                                cx.stop_propagation();
                            })),
                    )
                    .child(
                        div()
                            .id("selection-size-apply")
                            .flex_shrink_0()
                            .px(px(8.))
                            .py(px(4.))
                            .rounded_md()
                            .cursor_pointer()
                            .bg(rgb(palette.accent))
                            .text_color(rgb(palette.on_accent))
                            .child(tr!("应用  ↵", "Apply  ↵"))
                            .on_click(cx.listener(|v, _, w, cx| {
                                v.submit(w, cx);
                                cx.stop_propagation();
                            })),
                    ),
            )
    }
}

impl CaptureView {
    pub(crate) fn open_selection_size_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(crop) = self.editor.crop else {
            return false;
        };
        if self.pin_mode
            || self.image_canvas.is_some()
            || self.saving
            || self.processing
            || self.pin_handoff_pending
            || self.pointer_down_start.is_some()
            || self.toolbar_drag.is_some()
            || self.editor.local_fill_candidate().is_some()
        {
            return false;
        }
        if let Err(error) = self.editor.apply_precise_crop(crop, crop) {
            self.status = error.into();
            cx.notify();
            return false;
        }
        let desktop = self.source.bounds;
        let source = SourceIdentity::of(&self.source_pixels());
        let owner = cx.entity().downgrade();
        let input = cx.new(|cx| SelectionSizeInput::new(owner, desktop, source, crop, window, cx));
        let focus = input.read(cx).fields[0].read(cx).focus_handle.clone();
        window.focus(&focus);
        self.selection_size_input = Some(input);
        self.status.clear();
        cx.notify();
        true
    }

    pub(crate) fn render_selection_size_popup(&self) -> gpui::AnyElement {
        match &self.selection_size_input {
            Some(input) => div().child(input.clone()).into_any_element(),
            None => div()
                .child(tr!("请先选择截图区域", "Select a capture region first"))
                .into_any_element(),
        }
    }
}
