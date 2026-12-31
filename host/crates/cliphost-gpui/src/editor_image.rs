//! Clipboard image viewport. Only the title belongs to the editor's draft.
//! Annotation uses the same read-only handoff as the history/favorite menus.

use super::*;
use gpui::{point, CursorStyle, DispatchPhase, ScrollDelta, Size};

const MAX_ZOOM: f32 = 32.;
const BUTTON_STEP: f32 = 1.2;

#[derive(Default, Clone, Copy, PartialEq)]
enum Zoom {
    #[default]
    Fit,
    Width,
    Manual(f32),
}

#[derive(Clone, Copy)]
enum Action {
    Fit,
    Width,
    Actual,
    Out,
    In,
}

#[derive(Default)]
pub(super) struct ImageViewport {
    area: Bounds<Pixels>,
    // Natural size in logical pixels. Zoom 1 means one device pixel per source pixel.
    native: Size<Pixels>,
    zoom: Zoom,
    pan: Point<Pixels>,
    drag: Option<Point<Pixels>>,
}

impl ImageViewport {
    fn fit(&self) -> f32 {
        if self.native.width == px(0.) {
            return 1.;
        }
        (self.area.size.width / self.native.width)
            .min(self.area.size.height / self.native.height)
            .min(1.)
    }

    fn scale(&self) -> f32 {
        match self.zoom {
            Zoom::Fit => self.fit(),
            Zoom::Width => (self.area.size.width / self.native.width).min(MAX_ZOOM),
            Zoom::Manual(scale) => scale,
        }
    }

    fn sync(&mut self, area: Bounds<Pixels>, (w, h): (u32, u32), dpi: f32) -> Bounds<Pixels> {
        let native = size(px(w as f32 / dpi), px(h as f32 / dpi));
        if self.area.size != area.size || self.native != native {
            if self.native.width > px(0.) {
                self.pan = self.pan * (native.width / self.native.width);
            }
            self.native = native;
            self.area = area;
            match self.zoom {
                Zoom::Manual(_) => self.limit_pan(),
                Zoom::Fit => self.apply(Action::Fit),
                Zoom::Width => self.apply(Action::Width),
            }
        }
        self.area = area;
        Bounds::centered_at(area.center() + self.pan, self.rendered_size())
    }

    fn rendered_size(&self) -> Size<Pixels> {
        let zoom = self.scale();
        self.native.map(|axis| axis * zoom)
    }

    fn limit_pan(&mut self) {
        // Leave a grabbable strip even when the pointer travels far outside the pane.
        let axis = |pan: Pixels, view: Pixels, image: Pixels| {
            let visible = px(32.).min(view / 2.).min(image / 2.);
            let limit = (view + image) / 2. - visible;
            pan.clamp(-limit, limit)
        };
        let rendered = self.rendered_size();
        self.pan = point(
            axis(self.pan.x, self.area.size.width, rendered.width),
            axis(self.pan.y, self.area.size.height, rendered.height),
        );
    }

    fn zoom_by(&mut self, factor: f32, anchor: Point<Pixels>) -> bool {
        let old = self.scale();
        // A fitted long screenshot can already be below 2%. Zooming out must never enlarge it.
        let new = (old * factor).clamp(self.fit().min(0.02).min(old), MAX_ZOOM);
        if old <= 0. || old == new || !new.is_finite() {
            return false;
        }
        self.pan = anchor - (anchor - self.pan) * (new / old);
        self.zoom = Zoom::Manual(new);
        self.limit_pan();
        true
    }

    fn wheel(&mut self, delta: ScrollDelta, position: Point<Pixels>) -> bool {
        let y = f32::from(delta.pixel_delta(px(16.)).y);
        if !y.is_finite() || y == 0. || self.drag.is_some() {
            return false;
        }
        // GPUI reports wheel-up as positive, for both lines and precision pixels.
        self.zoom_by((y * 0.002).exp(), position - self.area.center())
    }

    fn apply(&mut self, action: Action) {
        self.end_drag();
        match action {
            Action::In | Action::Out => {
                let factor = if matches!(action, Action::In) {
                    BUTTON_STEP
                } else {
                    1. / BUTTON_STEP
                };
                self.zoom_by(factor, Point::default());
            }
            Action::Fit | Action::Actual => {
                self.zoom = if matches!(action, Action::Fit) {
                    Zoom::Fit
                } else {
                    Zoom::Manual(1.)
                };
                self.pan = Point::default();
            }
            Action::Width => {
                self.zoom = Zoom::Width;
                // Show the start of a long screenshot, not a random paragraph in its middle.
                let overflow = self.native.height * self.scale() - self.area.size.height;
                self.pan = point(px(0.), overflow.max(px(0.)) / 2.);
            }
        }
    }

    pub(super) fn shortcut(&mut self, event: &KeyDownEvent) -> bool {
        let m = event.keystroke.modifiers;
        if !editor_command(&m) {
            return false;
        }
        let action = match event.keystroke.key.as_str() {
            "0" if !m.shift => Action::Fit,
            "1" if !m.shift => Action::Actual,
            "=" | "+" => Action::In,
            "-" if !m.shift => Action::Out,
            _ => return false,
        };
        self.apply(action);
        true
    }

    fn drag_to(&mut self, event: &gpui::MouseMoveEvent) -> bool {
        let Some(previous) = self.drag else {
            return false;
        };
        if !event.dragging() {
            return self.end_drag();
        }
        let delta = event.position - previous;
        if delta == Point::default() {
            return false;
        }
        self.drag = Some(event.position);
        self.zoom = Zoom::Manual(self.scale());
        self.pan = self.pan + delta;
        self.limit_pan();
        true
    }

    pub(super) fn end_drag(&mut self) -> bool {
        self.drag.take().is_some()
    }

    fn percent(&self) -> String {
        let percent = self.scale() * 100.;
        if percent < 0.1 {
            "<0.1%".into()
        } else if percent < 10. {
            format!("{percent:.1}%")
        } else {
            format!("{percent:.0}%")
        }
    }
}

impl EditorWindow {
    #[cfg(not(all(target_os = "macos", feature = "fusion")))]
    fn annotate_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_annotate
            || self.props_open
            || self.kind() != "ImageClipItem"
            || self.loading
            || self.saving
            || self.released
            || self.leave.is_some()
            || self.composing(cx)
        {
            return;
        }
        let Some(session) = self.lease.as_ref().map(|lease| lease.session.clone()) else {
            return;
        };
        let Some(request) = self.pending_tool.begin() else {
            return;
        };
        let generation = self.generation;
        let target = self.target.clone();
        let host = self.host.clone();
        self.annotation_error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let guard = request.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    host.edit_image_from_editor_guarded(
                        target.id(),
                        target.is_favorite(),
                        &session,
                        move || guard.is_active(),
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let active = this.pending_tool.complete(&request);
                if active == Some(true) && this.generation == generation && !this.released {
                    this.annotation_error = result.err();
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn image_canvas(
        &self,
        raster: Arc<image_preview::Preview>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.theme(self.dark);
        let checker = color(&theme.secondary);
        let tile = (style::metric("imageCheckerSize", 20.) / 2.).max(1.);
        let view = cx.weak_entity();
        let events = view.clone();
        let dimensions = raster.dimensions;
        // Use the same measured client rect for painting and hit testing, including
        // when a wrapped hint, an error or a dock resize changes the remaining space.
        let canvas = gpui::canvas(
            move |area, window, cx| {
                if area.size.width <= px(0.) || area.size.height <= px(0.) {
                    return None;
                }
                view.update(cx, |this, _| {
                    let viewport = &mut this.image_view;
                    let old = viewport.scale();
                    let bounds = viewport.sync(area, dimensions, window.scale_factor());
                    if old != viewport.scale() {
                        window.request_animation_frame();
                    }
                    bounds
                })
                .ok()
            },
            move |area, image, window, _| {
                let Some(image) = image else { return };
                window.with_content_mask(Some(gpui::ContentMask { bounds: area }), |window| {
                    let columns = (f32::from(area.size.width) / tile).ceil() as usize;
                    let rows = (f32::from(area.size.height) / tile).ceil() as usize;
                    for y in 0..rows {
                        for x in (y % 2..columns).step_by(2) {
                            window.paint_quad(gpui::fill(
                                Bounds::new(
                                    area.origin + point(px(x as f32 * tile), px(y as f32 * tile)),
                                    size(px(tile), px(tile)),
                                ),
                                checker,
                            ));
                        }
                    }
                    raster.paint(window, image);
                });

                // The press must originate on this canvas, but move/up may land anywhere.
                let moves = events.clone();
                window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = moves.update(cx, |this, cx| {
                            if this.image_view.drag_to(e) {
                                cx.notify();
                            }
                        });
                    }
                });
                window.on_mouse_event(move |e: &gpui::MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                        let _ = events.update(cx, |this, cx| {
                            if this.image_view.end_drag() {
                                cx.notify();
                            }
                        });
                    }
                });
            },
        )
        .size_full();

        div()
            .id("image-pan-zoom")
            .relative()
            .flex_1()
            .w_full()
            .min_h(px(style::metric("imageViewportMinHeight", 100.)))
            .border_1()
            .border_color(color(&theme.border))
            .rounded(px(style::metric("contentCardRadius", 6.)))
            .bg(color(&theme.surface))
            .overflow_hidden()
            .cursor(if self.image_view.drag.is_some() {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            })
            .child(canvas)
            .child(self.paint_metadata.control("image-pan-zoom", true))
            .on_scroll_wheel(cx.listener(|this, e: &gpui::ScrollWheelEvent, _, cx| {
                cx.stop_propagation();
                if this.image_view.wheel(e.delta, e.position) {
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if e.click_count == 2 {
                        this.image_view.apply(Action::Fit);
                    } else {
                        this.image_view.drag = Some(e.position);
                    }
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    fn image_toolbar(
        &self,
        (w, h): (u32, u32),
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = self.tokens.theme(self.dark);
        let mut bar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(style::metric("imageToolbarGap", 3.)))
            .text_size(px(self.tokens.typography.small_font_size))
            .text_color(color(&theme.text_muted));
        for (id, label, action) in [
            ("image-fit", tr("适配", "Fit"), Action::Fit),
            ("image-width", tr("适宽", "Fit width"), Action::Width),
            ("image-native", "1:1", Action::Actual),
            ("image-minus", "−", Action::Out),
            ("image-plus", "+", Action::In),
        ] {
            let active = matches!(
                (action, self.image_view.zoom),
                (Action::Fit, Zoom::Fit)
                    | (Action::Width, Zoom::Width)
                    | (Action::Actual, Zoom::Manual(1.))
            );
            if matches!(action, Action::Out) {
                bar = bar.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_center()
                        .child(format!("{w} × {h}")),
                );
            } else if matches!(action, Action::In) {
                bar = bar.child(
                    div()
                        .flex_none()
                        .min_w(px(style::metric("imagePercentMinWidth", 38.)))
                        .text_center()
                        .child(self.image_view.percent()),
                );
            }
            bar = bar.child(
                self.button_with_background(
                    id,
                    label,
                    color(if active {
                        &theme.secondary
                    } else {
                        &theme.surface
                    }),
                    color(&theme.hover),
                )
                .relative()
                .flex_none()
                .min_w(px(27.))
                .h(px(style::metric("contentTabHeight", 27.)))
                .px(px(style::metric("imageToolPaddingX", 7.)))
                .when(active, |b| {
                    b.text_color(color(&theme.accent))
                        .border_color(color(&theme.accent))
                })
                .child(self.paint_metadata.control(id, true))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.image_view.apply(action);
                    cx.notify();
                })),
            );
        }
        bar
    }

    pub(super) fn image_content_view(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.tokens.theme(self.dark);
        let mut content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(style::metric("contentFieldGap", 7.)));
        let mut row = div().flex().flex_none().items_center().gap(px(8.));
        if let Some(raster) = &self.raster {
            content = content
                .child(self.image_canvas(raster.clone(), cx))
                .child(self.image_toolbar(raster.dimensions, cx));
            let hint = if window.viewport_size().width < px(420.) {
                tr(
                    "滚轮缩放 · 双击适配",
                    "Scroll to zoom · Double-click to fit",
                )
            } else {
                tr(
                    "滚轮缩放 · 拖动查看 · 双击适配",
                    "Scroll to zoom · Drag to pan · Double-click to fit",
                )
            };
            row = row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(self.tokens.typography.small_font_size))
                    .text_color(color(&theme.text_muted))
                    .child(hint),
            );
        } else if let Some(path) = self.image.clone() {
            content = content.child(
                img(path)
                    .flex_1()
                    .w_full()
                    .min_h(px(100.))
                    .object_fit(gpui::ObjectFit::Contain)
                    .with_fallback(unavailable),
            );
        } else {
            return unavailable();
        }
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        let annotation = self.annotation_source();
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        let can_annotate = annotation.is_some();
        #[cfg(not(all(target_os = "macos", feature = "fusion")))]
        let can_annotate = self.can_annotate;
        if can_annotate {
            let pending = self.pending_tool.is_pending();
            let enabled = !pending && !self.saving && !self.composing(cx) && self.leave.is_none();
            let label = if pending {
                tr("打开中…", "Opening…")
            } else {
                tr("标注图片", "Annotate image")
            };
            let button = self.qa_button("image-annotate", label, false, enabled)
                .flex_none()
                .when(!enabled, |b| b.opacity(0.5).cursor_default());
            #[cfg(not(all(target_os = "macos", feature = "fusion")))]
            let button = button.on_click(cx.listener(|this, _, window, cx| this.annotate_image(window, cx)));
            #[cfg(all(target_os = "macos", feature = "fusion"))]
            let button = {
                let source = annotation.expect("annotation source checked above");
                // A press on A must not finish on B after selection-follow
                // reuses this window, including a fresh load of the same ID.
                let group = source.control_id();
                div().id(group).flex_none().child(button.when(enabled, |button| {
                    button.on_click(cx.listener(move |this, _, window, cx| {
                        this.annotate_macos_image(&source, window, cx)
                    }))
                }))
            };
            row = row.child(button);
        }
        content
            .child(row)
            .children(self.annotation_error.clone().map(|message| {
                div()
                    .flex_none()
                    .text_size(px(self.tokens.typography.small_font_size))
                    .text_color(color(&theme.error))
                    .child(message)
            }))
            .into_any_element()
    }
}

fn unavailable() -> AnyElement {
    div()
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .child(tr(
            "图片无法读取，原始内容仍会保留。",
            "Image unavailable. The original is retained.",
        ))
        .into_any_element()
}

#[cfg(all(test, windows, debug_assertions))]
#[path = "editor_image_smoke.rs"]
mod smoke;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_image_zoom_uses_the_platform_command_key() {
        let mut view = ImageViewport::default();
        let mut press = |key| view.shortcut(&KeyDownEvent {
            keystroke: gpui::Keystroke::parse(key).unwrap(),
            is_held: false,
        });
        for key in ["secondary-0", "secondary-1", "secondary-=", "secondary--"] {
            assert!(press(key));
        }
        assert!(!press("alt-secondary-1"));
        assert_eq!(press("cmd-0"), cfg!(target_os = "macos"));
        assert_eq!(press("ctrl-0"), !cfg!(target_os = "macos"));
    }

    fn area(width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(17.), px(142.)), size(px(width), px(height)))
    }

    fn assert_close(a: Point<Pixels>, b: Point<Pixels>) {
        assert!(
            (a.x - b.x).abs() < px(0.001) && (a.y - b.y).abs() < px(0.001),
            "{a:?} {b:?}"
        );
    }

    #[test]
    fn image_zoom_keeps_the_pointer_on_the_same_pixel() {
        for (up, down) in [
            (
                ScrollDelta::Lines(point(0., 3.)),
                ScrollDelta::Lines(point(0., -3.)),
            ),
            (
                ScrollDelta::Pixels(point(px(0.), px(4.5))),
                ScrollDelta::Pixels(point(px(0.), px(-4.5))),
            ),
        ] {
            let mut v = ImageViewport::default();
            let frame = area(360., 240.);
            let source = (1440, 960);
            let anchor = frame.center() + point(px(93.), px(-56.));
            let before = v.sync(frame, source, 1.5);
            let scale = v.scale();
            assert!(v.wheel(up, anchor));
            assert!(v.scale() > scale);
            let zoomed = v.sync(frame, source, 1.5);
            assert_close(
                (anchor - before.origin) / scale,
                (anchor - zoomed.origin) / v.scale(),
            );
            assert!(v.wheel(down, anchor));
            assert!((v.scale() - scale).abs() < 1e-6);
            assert_close(v.pan, Point::default());
        }
    }

    #[test]
    fn long_image_can_fit_below_two_percent_without_reversed_steps_or_zero_percent() {
        let mut v = ImageViewport::default();
        v.sync(area(320., 160.), (600, 64000), 1.);
        let initial = v.scale();
        assert!(initial < 0.02);
        assert_ne!(v.percent(), "0%");
        for y in [-3., 0., f32::NAN, f32::INFINITY] {
            assert!(!v.wheel(ScrollDelta::Lines(point(10., y)), v.area.center()));
        }
        v.apply(Action::Out);
        assert_eq!(v.scale(), initial);
        assert!(v.zoom == Zoom::Fit);
        v.apply(Action::In);
        assert!(v.scale() > initial && v.scale() < 0.02);
        v.apply(Action::Out);
        assert_eq!(v.scale(), initial);
        v.wheel(ScrollDelta::Lines(point(0., 1e6)), v.area.center());
        assert_eq!(v.scale(), MAX_ZOOM);
        assert!(!v.wheel(ScrollDelta::Lines(point(0., 3.)), v.area.origin));
    }

    #[test]
    fn fit_tracks_the_real_frame_and_actual_size_uses_device_pixels() {
        let mut v = ImageViewport::default();
        let source = (1200, 600);
        let first = v.sync(area(400., 300.), source, 1.5);
        assert_eq!(first.size, size(px(400.), px(200.)));
        assert_eq!(v.scale(), 0.5);
        let second = v.sync(area(520., 180.), source, 1.5);
        assert_eq!(second.size, size(px(360.), px(180.)));
        assert_eq!(second.center(), v.area.center());
        v.apply(Action::Actual);
        for dpi in [1., 1.5, 2.] {
            let full = v.sync(area(400., 300.), source, dpi);
            assert_eq!(full.size.map(|axis| axis * dpi), size(px(1200.), px(600.)));
            assert_eq!(v.percent(), "100%");
        }
        v.apply(Action::Fit);
        let small = v.sync(area(400., 300.), (80, 40), 2.);
        assert_eq!(small.size, size(px(40.), px(20.)));
    }

    #[test]
    fn width_starts_at_top_and_buttons_keep_the_central_pixel_after_pan() {
        let mut v = ImageViewport::default();
        let source = (960, 6000);
        v.sync(area(420., 300.), source, 1.25);
        v.apply(Action::Width);
        let frame = area(480., 320.);
        let image = v.sync(frame, source, 1.25);
        assert_eq!(image.size.width, frame.size.width);
        assert_eq!(image.origin, frame.origin);
        v.pan.y -= px(80.);
        let original = v.pan / v.scale();
        v.apply(Action::In);
        assert_close(v.pan / v.scale(), original);
        v.apply(Action::Out);
        assert_close(v.pan / v.scale(), original);
        v.apply(Action::Fit);
        assert_eq!(v.pan, Point::default());
    }

    #[test]
    fn dragging_requires_an_inside_press_and_never_loses_the_whole_image() {
        let mut v = ImageViewport::default();
        let frame = area(360., 240.);
        v.sync(frame, (600, 400), 1.);
        let mut movement = gpui::MouseMoveEvent {
            position: point(px(-2000.), px(4000.)),
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        };
        assert!(!v.drag_to(&movement));
        assert!(v.drag.is_none());
        v.drag = Some(frame.center());
        assert!(!v.wheel(ScrollDelta::Lines(point(0., 3.)), frame.center()));
        assert!(v.drag_to(&movement));
        let visible = frame.intersect(&v.sync(frame, (600, 400), 1.));
        assert!(visible.size.width >= px(32.) && visible.size.height >= px(32.));
        movement.pressed_button = None;
        assert!(v.drag_to(&movement));
        assert!(v.drag.is_none());
        v.drag = Some(frame.center());
        v.apply(Action::Fit);
        assert!(v.drag.is_none());
        assert_eq!(v.pan, Point::default());
    }

    #[test]
    fn dimensions_follow_image_bytes_even_with_a_legacy_png_suffix() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("legacy.png");
        image::RgbImage::new(24, 32)
            .save_with_format(&path, image::ImageFormat::Jpeg)
            .unwrap();
        assert_eq!(
            image_preview::Preview::load(&path).unwrap().dimensions,
            (24, 32)
        );
        std::fs::write(&path, b"unavailable").unwrap();
        assert!(image_preview::Preview::load(&path).is_none());
    }
}
