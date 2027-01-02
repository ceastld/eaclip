//! 图片贴图首次显示后静默识别。直接拖选产生非空选区后才进入选字模式。
use super::{ocr_task, PinView, TextSelectionStamp};
use crate::{
    geometry::Rect,
    pin_text_selection::SelectionText,
    ppocr::OcrProfile,
    preferences::Preferences,
    recognition::{self, OcrProvider, RecognizedText},
};
use gpui::{App, Context, Modifiers, Pixels, Point, Window};
use std::sync::{Arc, LazyLock};

// 工作区可能同时恢复多张贴图。先排队再渲染，避免每张都留一份位图等待引擎。
static AUTO_OCR: LazyLock<futures::lock::Mutex<()>> =
    LazyLock::new(|| futures::lock::Mutex::new(()));

fn fits_budget(rect: Rect) -> bool {
    (1..=4096).contains(&rect.width)
        && (1..=4096).contains(&rect.height)
        && u64::from(rect.width) * u64::from(rect.height) <= 4_000_000
}

pub(super) enum State {
    Off,
    Pending(OcrProfile),
    // 独立持有取消权，不借用阻挡拖动、缩放及导出的 processing 标志。
    Running(ocr_task::TaskSlot<TextSelectionStamp>),
    Ready,
}

impl State {
    pub(super) fn new(preferences: &Preferences, vector_text: bool) -> Self {
        if preferences.pin_auto_ocr && !vector_text {
            Self::Pending(preferences.ocr_profile)
        } else {
            Self::Off
        }
    }

    pub(super) fn ready(&self) -> bool {
        matches!(self, Self::Ready)
    }

    pub(super) fn validate_source(&mut self, stamp: TextSelectionStamp, generation: u64) {
        if let Self::Running(slot) = self {
            if !slot.source_matches(stamp, generation) {
                *self = Self::Off;
            }
        }
    }

    fn finish(
        &mut self,
        request: &ocr_task::Request<TextSelectionStamp>,
        current: TextSelectionStamp,
        generation: u64,
        selectable: bool,
    ) -> bool {
        let Self::Running(slot) = self else {
            return false;
        };
        match slot.finish(request, current, generation) {
            ocr_task::Receipt::Stale => return false,
            ocr_task::Receipt::Current if selectable => *self = Self::Ready,
            _ => *self = Self::Off,
        }
        self.ready()
    }
}

fn selectable_text(text: RecognizedText) -> Option<(Arc<RecognizedText>, SelectionText)> {
    if text.text.trim().is_empty() {
        return None;
    }
    let selection = SelectionText::from_recognized(&text);
    selection
        .has_geometry()
        .then(|| (Arc::new(text), selection))
}

impl PinView {
    pub(crate) fn compact_pin(&self) -> bool {
        let (width, height) = self.physical_geometry.size;
        crate::pin_model::compact_pin((
            width as f32 / self.last_scale_factor,
            height as f32 / self.last_scale_factor,
        ))
    }

    /// E 和右键菜单切换实际的选字能力，包括尚未返回的自动识别。
    /// 选区和键盘焦点仍由 text_mode 管理，后台识别不占用快捷键。
    pub(crate) fn text_selection_enabled(&self) -> bool {
        self.explicit_text_mode
            || (!self.chrome && !self.compact_pin() && !matches!(self.auto_ocr, State::Off))
    }

    pub(crate) fn start_auto_ocr(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let State::Pending(profile) = self.auto_ocr else {
            return;
        };
        self.auto_ocr = State::Off;
        if self.processing
            || self.text.is_some()
            || !self.annotation_preview.visible()
            || !self.text_mark_canvas_idle(cx)
        {
            return;
        }
        // 截图可能只贴出虚拟桌面的一小块。按实际裁剪范围判断，忽略外框和缩放。
        let rect = match &self.canvas {
            Some(canvas) => {
                let Ok(rect) = canvas.read(cx).output_rect() else {
                    return;
                };
                rect
            }
            None => self.content_rect(),
        };
        if !fits_budget(rect) {
            return;
        }
        let stamp = self.text_selection_source(cx);
        let mut slot = ocr_task::TaskSlot::default();
        let (request, token) = slot.begin(stamp, self.copy_layout_generation);
        self.auto_ocr = State::Running(slot);
        cx.spawn_in(window, async move |view, cx| {
            let _guard = AUTO_OCR.lock().await;
            // 排队时只持有弱引用。轮到本窗口时再核对来源，避免已关闭的贴图滞留整张底图。
            let Ok(snapshot) = view.update_in(cx, |v, _, cx| {
                if token.is_cancelled()
                    || v.text_selection_source(cx) != stamp
                    || !v.text_mark_canvas_idle(cx)
                {
                    return None;
                }
                v.auto_ocr_snapshot(rect, cx).ok()
            }) else {
                return;
            };
            let result = if let Some(snapshot) = snapshot {
                cx.background_executor()
                    .spawn(async move {
                        token.checkpoint().ok()?;
                        let image = snapshot.render().ok()?;
                        drop(snapshot);
                        let text = recognition::recognize_with_profile_cancellable(
                            image,
                            OcrProvider::default(),
                            profile,
                            &token,
                        )
                        .ok()?;
                        selectable_text(text)
                    })
                    .await
            } else {
                None
            };
            let _ = view.update_in(cx, |v, _, cx| {
                let current = v.text_selection_source(cx);
                if !v.auto_ocr.finish(
                    &request,
                    current,
                    v.copy_layout_generation,
                    result.is_some(),
                ) {
                    return;
                }
                if let Some((text, selection)) = result {
                    v.install_ocr_selection(&text, selection, stamp, rect, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn text_hit(
        &self,
        pos: Point<Pixels>,
        modifiers: Modifiers,
        w: &Window,
        cx: &App,
    ) -> bool {
        self.text_selection_enabled()
            && (self.explicit_text_mode || self.auto_ocr.ready())
            && !self.color_pick
            && !self.processing
            && !self.saving
            && !modifiers.alt
            && !modifiers.control
            && self.gesture.is_none()
            && self.drag_request.is_none()
            && (self.state.locked || !self.window_drag_edge(pos, w))
            && self.text_mark_canvas_idle(cx)
            && self.text_selection_stamp == Some(self.text_selection_source(cx))
            && self
                .text_selection
                .as_ref()
                .is_some_and(|text| text.has_text_at(self.text_point(pos, w)))
    }

    /// 原生贴图验收使用固定字框，不依赖本机 OCR 引擎或模型下载。
    pub(crate) fn install_auto_ocr_for_smoke(&mut self, text: RecognizedText, cx: &App) {
        let (text, selection) = selectable_text(text).expect("贴图验收文字应可选");
        self.auto_ocr = State::Ready;
        self.install_ocr_selection(
            &text,
            selection,
            self.text_selection_source(cx),
            self.content_rect(),
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{annotation::Point, recognition::RecognizedLine};

    #[test]
    fn pin_auto_ocr_uses_pixel_and_side_limits_independently() {
        for (width, height) in [
            (1, 1),
            (1920, 1080),
            (2560, 1440),
            (2000, 2000),
            (900, 4096),
        ] {
            assert!(fits_budget(Rect::full(width, height)));
            assert!(fits_budget(Rect::full(height, width)));
        }
        for (width, height) in [
            (0, 1),
            (2001, 2000),
            (3840, 2160),
            (120, 4097),
            (u32::MAX, u32::MAX),
        ] {
            assert!(!fits_budget(Rect::full(width, height)));
            assert!(!fits_budget(Rect::full(height, width)));
        }
    }

    #[test]
    fn pin_auto_ocr_respects_model_toggle_and_native_text() {
        let mut prefs = Preferences::default();
        prefs.ocr_profile = OcrProfile::Small;
        assert!(matches!(
            State::new(&prefs, false),
            State::Pending(OcrProfile::Small)
        ));
        assert!(matches!(State::new(&prefs, true), State::Off));
        prefs.pin_auto_ocr = false;
        assert!(matches!(State::new(&prefs, false), State::Off));
    }

    #[test]
    fn pin_auto_ocr_only_installs_current_selectable_results() {
        let source = (7, None, None, None, true);
        let changed = (8, None, None, None, true);
        for (current, generation, selectable, expected) in [
            (source, 1, true, true),
            (source, 1, false, false),
            (changed, 1, true, false),
            (source, 2, true, false),
        ] {
            let mut slot = ocr_task::TaskSlot::default();
            let (request, _) = slot.begin(source, 1);
            let mut state = State::Running(slot);
            assert!(!state.ready());
            assert_eq!(
                state.finish(&request, current, generation, selectable),
                expected
            );
            assert_eq!(state.ready(), expected);
            assert!(!state.finish(&request, source, 1, true));
        }
    }

    #[test]
    fn pin_auto_ocr_rejects_late_results_after_cancel_or_source_change() {
        let source = (7, None, None, None, true);
        for replaced in [false, true] {
            let mut slot = ocr_task::TaskSlot::default();
            let (request, token) = slot.begin(source, 1);
            let mut state = State::Running(slot);
            state.validate_source(source, 1);
            assert!(!token.is_cancelled());
            if replaced {
                state = State::Off;
            } else {
                state.validate_source((7, None, None, None, false), 1);
            }
            assert!(token.is_cancelled());
            assert!(!state.finish(&request, source, 1, true));
            assert!(!state.ready());
        }
    }

    #[test]
    fn pin_auto_ocr_requires_positioned_text_and_allows_drag_in_cropped_content() {
        let recognized = |body: &str, rect| RecognizedText {
            text: body.into(),
            regions: vec![],
            words: vec![],
            lines: vec![RecognizedLine {
                text: body.into(),
                rect,
                horizontal_direction: Default::default(),
                geometry: None,
                graphemes: None,
            }],
        };
        let bounds = Some(Rect::full(100, 20));
        assert!(selectable_text(recognized("  ", bounds)).is_none());
        assert!(selectable_text(recognized("文字", None)).is_none());
        let (_, mut selection) = selectable_text(recognized("文字", bounds)).unwrap();
        selection.translate(300., 50.);
        let start = Point { x: 301., y: 60. };
        let end = Point { x: 399., y: 60. };
        assert!(selection.has_text_at(start));
        assert!(!selection.has_text_at(Point { x: 1., y: 10. }));
        let (anchor, _) = selection.begin(start, 1).unwrap();
        assert_eq!(
            selection
                .selected(selection.extend(&anchor, end))
                .as_deref(),
            Some("文字")
        );
    }
}
