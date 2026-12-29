//! A passive tooltip drawn inside the existing clipboard window. Only the
//! hovered record ID goes to the host. File rows and embedded paths stay inert.
use crate::hover::{row_hover_content, Content, ImageSource, RowHoverInput, RowHoverSource};
use std::io::Cursor;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    id: String,
    favorite: bool,
    image: bool,
    index: usize,
    generation: u64,
    session: u64,
}

fn project(
    input: RowHoverInput<'_>,
    source: RowHoverSource,
    length: Option<i32>,
    images: bool,
    position: (usize, u64, u64),
) -> Option<Row> {
    if input.id.is_empty() {
        return None;
    }
    let image = match input.kind {
        "ImageClipItem" | "Image" if images => true,
        "TextClipItem" | "HtmlClipItem" | "QQRichTextItem" | "Text" | "Html" | "QQRichText" => {
            if length.unwrap_or_default() <= 36
                && ![input.summary, input.display_text].iter().any(|s| {
                    s.contains(['\n', '\r']) || s.ends_with("...") || s.chars().nth(36).is_some()
                })
            {
                return None;
            }
            false
        }
        _ => return None,
    };
    // No file chips, text-as-path inference or inline media for this surface.
    let plan = row_hover_content(
        source,
        RowHoverInput {
            file_paths: &[],
            im_rich_segments: &[],
            ..input
        },
    );
    let (id, favorite) = match if image { plan.row_media? } else { plan.row } {
        Content::HistoryText(id)
        | Content::Image {
            source: ImageSource::History(id),
            ..
        } => (id, false),
        Content::FavoriteText(id)
        | Content::Image {
            source: ImageSource::Favorite(id),
            ..
        } => (id, true),
        _ => return None,
    };
    let (index, generation, session) = position;
    Some(Row {
        id,
        favorite,
        image,
        index,
        generation,
        session,
    })
}

enum Preview {
    Text(String, usize),
    Image(image::RgbaImage, u32, u32),
}

fn decode(bytes: Vec<u8>, image: bool) -> Option<Preview> {
    if !image {
        let text = String::from_utf8(bytes).ok()?;
        if text.trim().is_empty() {
            return None;
        }
        let count = text.chars().count();
        let mut visible = text.chars().take(2048).collect::<String>();
        if count > 2048 {
            visible.push('…');
        }
        return Some(Preview::Text(visible, count));
    }
    use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat};
    if bytes.len() > 32 * 1024 * 1024 {
        return None;
    }
    let format = image::guess_format(&bytes).ok()?;
    let input = Cursor::new(bytes.as_slice());
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(65_535);
    limits.max_image_height = Some(65_535);
    limits.max_alloc = Some(192 * 1024 * 1024);
    let raster = match format {
        ImageFormat::Gif => {
            let mut decoder = image::codecs::gif::GifDecoder::new(input).ok()?;
            if !valid_size(decoder.dimensions()) {
                return None;
            }
            decoder.set_limits(limits).ok()?;
            let mut frames = decoder.into_frames();
            let first = frames.next()?.ok()?;
            if frames.next().is_some() {
                return None;
            }
            DynamicImage::ImageRgba8(first.into_buffer())
        }
        ImageFormat::Png => {
            let decoder =
                image::codecs::png::PngDecoder::with_limits(input, limits.clone()).ok()?;
            if decoder.is_apng().ok()? {
                return None;
            }
            oriented(decoder, limits)?
        }
        ImageFormat::WebP => {
            let decoder = image::codecs::webp::WebPDecoder::new(input).ok()?;
            if decoder.has_animation() {
                return None;
            }
            oriented(decoder, limits)?
        }
        ImageFormat::Jpeg | ImageFormat::Bmp => {
            let mut reader = image::ImageReader::with_format(input, format);
            reader.limits(limits.clone());
            oriented(reader.into_decoder().ok()?, limits)?
        }
        _ => return None,
    };
    let (w, h) = (raster.width(), raster.height());
    let mut pixels = if w.max(h) > 960 {
        raster.thumbnail(960, 960).into_rgba8()
    } else {
        raster.into_rgba8()
    };
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Some(Preview::Image(pixels, w, h))
}

fn valid_size((w, h): (u32, u32)) -> bool {
    w > 0 && h > 0 && w.max(h) <= 65_535 && u64::from(w) * u64::from(h) <= 32_000_000
}

fn oriented(
    mut decoder: impl image::ImageDecoder,
    limits: image::Limits,
) -> Option<image::DynamicImage> {
    if !valid_size(decoder.dimensions()) {
        return None;
    }
    decoder.set_limits(limits).ok()?;
    let orientation = decoder.orientation().ok()?;
    let mut raster = image::DynamicImage::from_decoder(decoder).ok()?;
    raster.apply_orientation(orientation);
    Some(raster)
}

#[cfg(target_os = "macos")]
pub(crate) use ui::Controller;

#[cfg(target_os = "macos")]
mod ui {
    use super::*;
    use crate::{hover::HOVER_DELAY, preview::ThemeTokens, view::color};
    use cliphost_core::{
        dto::{ClipboardItemDto, FavorItemDto},
        host::{HostState, NativeClipboardActionRequest},
        i18n::tr,
    };
    use gpui::{
        canvas, div, img, prelude::*, px, AnyElement, AnyTooltip, App, Bounds, Context,
        DispatchPhase, Entity, HitboxBehavior, MouseExitEvent, MouseMoveEvent, ObjectFit, Pixels,
        RenderImage, Task, Window,
    };
    use std::{cell::RefCell, rc::Rc, sync::Arc};

    struct Pending {
        row: Row,
        bounds: Bounds<Pixels>,
        ticket: Arc<NativeClipboardActionRequest>,
        _task: Task<()>,
        card: Option<Entity<Card>>,
    }

    #[derive(Clone, Default)]
    pub(crate) struct Controller(Rc<RefCell<Option<Pending>>>);

    fn available(window: &Window, cx: &App) -> bool {
        window.is_window_active() && !cx.has_active_drag() && !crate::appearance::hover_suppressed()
    }

    impl Controller {
        pub(crate) fn clear(&self) {
            self.0.borrow_mut().take();
        }

        pub(crate) fn history(
            &self,
            host: Arc<HostState>,
            item: &ClipboardItemDto,
            position: (usize, u64, u64),
            images: bool,
            theme: &ThemeTokens,
        ) -> Option<AnyElement> {
            let input = RowHoverInput {
                id: &item.id,
                kind: &item.kind,
                title: &item.title,
                summary: &item.summary,
                display_text: &item.display_text,
                file_paths: &[],
                im_rich_segments: &[],
            };
            let row = project(
                input,
                RowHoverSource::History,
                item.text_length,
                images,
                position,
            )?;
            Some(self.bind(host, row, theme))
        }

        pub(crate) fn favorite(
            &self,
            host: Arc<HostState>,
            item: &FavorItemDto,
            position: (usize, u64, u64),
            images: bool,
            theme: &ThemeTokens,
        ) -> Option<AnyElement> {
            if item.is_folder {
                return None;
            }
            let input = RowHoverInput {
                id: &item.id,
                kind: &item.kind,
                title: &item.title,
                summary: &item.summary,
                display_text: &item.summary,
                file_paths: &[],
                im_rich_segments: &[],
            };
            let row = project(
                input,
                RowHoverSource::Favorite,
                item.text_length,
                images,
                position,
            )?;
            Some(self.bind(host, row, theme))
        }

        fn bind(&self, host: Arc<HostState>, row: Row, theme: &ThemeTokens) -> AnyElement {
            let owner = self.clone();
            let paint = self.clone();
            let palette = theme.clone();
            canvas(
                move |bounds, window, cx| {
                    let bounds = bounds.intersect(&window.content_mask().bounds);
                    let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                    let mut state = owner.0.borrow_mut();
                    if state.as_ref().is_some_and(|p| {
                        p.row == row
                            && (p.bounds != bounds
                                || !available(window, cx)
                                || !bounds.contains(&window.mouse_position())
                                || !host.is_native_clipboard_action_current(&p.ticket))
                    }) {
                        state.take();
                    }
                    if let Some(pending) = state
                        .as_ref()
                        .filter(|p| p.row == row && p.bounds == bounds)
                    {
                        if let Some(card) = &pending.card {
                            window.set_tooltip(AnyTooltip {
                                view: card.clone().into(),
                                mouse_position: window.mouse_position(),
                                check_visible_and_update: Rc::new(move |_, window, cx| {
                                    available(window, cx)
                                        && bounds.contains(&window.mouse_position())
                                }),
                            });
                        }
                    }
                    (hitbox, bounds, host, row)
                },
                move |_, (hitbox, bounds, host, row), window, _| {
                    let exit = paint.clone();
                    let exit_row = row.clone();
                    window.on_mouse_event(move |_: &MouseExitEvent, phase, window, _| {
                        if phase == DispatchPhase::Bubble {
                            exit.leave(&exit_row, window);
                        }
                    });
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble {
                            return;
                        }
                        if event.dragging() || !hitbox.is_hovered(window) || !available(window, cx)
                        {
                            paint.leave(&row, window);
                        } else {
                            paint.enter(&row, bounds, &host, &palette, window, cx);
                        }
                    });
                },
            )
            .absolute()
            .inset_0()
            .into_any_element()
        }

        fn leave(&self, row: &Row, window: &mut Window) {
            let old = self.0.borrow_mut().take_if(|pending| pending.row == *row);
            if old.is_some_and(|pending| pending.card.is_some()) {
                window.refresh();
            }
        }

        fn enter(
            &self,
            row: &Row,
            bounds: Bounds<Pixels>,
            host: &Arc<HostState>,
            theme: &ThemeTokens,
            window: &mut Window,
            cx: &mut App,
        ) {
            if self
                .0
                .borrow()
                .as_ref()
                .is_some_and(|p| p.row == *row && p.bounds == bounds)
            {
                return;
            }
            self.clear();
            if cfg!(test)
                || cliphost_core::is_headless()
                || cliphost_core::NATIVE_ACCEPTANCE_BUILD
                || std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() == Ok("1")
            {
                return;
            }
            let Ok(request) = host.capture_native_clipboard_action(None) else {
                return;
            };
            let ticket = Arc::new(request);
            let request = ticket.clone();
            let key = row.clone();
            let host = host.clone();
            let theme = theme.clone();
            let state = Rc::downgrade(&self.0);
            let task = window.spawn(cx, async move |cx| {
                cx.background_executor().timer(HOVER_DELAY).await;
                let current = |window: &Window, cx: &App| {
                    available(window, cx)
                        && bounds.contains(&window.mouse_position())
                        && state.upgrade().is_some_and(|s| {
                            s.borrow()
                                .as_ref()
                                .is_some_and(|p| Arc::ptr_eq(&p.ticket, &request))
                        })
                        && host.is_native_clipboard_action_current(&request)
                };
                if !cx.update(|window, cx| current(window, cx)).unwrap_or(false) {
                    return;
                }
                let worker = host.clone();
                let token = request.clone();
                let preview = cx
                    .background_executor()
                    .spawn(async move {
                        let bytes = worker
                            .macos_rustshot_item(&key.id, key.favorite, key.image, &token)
                            .ok()?;
                        decode(bytes, key.image)
                    })
                    .await;
                let Some(preview) = preview else {
                    return;
                };
                let _ = cx.update(|window, cx| {
                    if !current(window, cx) {
                        return;
                    }
                    if let Some(state) = state.upgrade() {
                        if let Some(pending) = state.borrow_mut().as_mut() {
                            pending.card = Some(cx.new(|cx| Card::new(preview, theme, cx)));
                            window.refresh();
                        }
                    }
                });
            });
            *self.0.borrow_mut() = Some(Pending {
                row: row.clone(),
                bounds,
                ticket,
                _task: task,
                card: None,
            });
            window.refresh();
        }
    }

    struct Card {
        theme: ThemeTokens,
        caption: String,
        text: String,
        image: Option<(Arc<RenderImage>, f32)>,
    }

    impl Card {
        fn new(preview: Preview, theme: ThemeTokens, cx: &mut Context<Self>) -> Self {
            match preview {
                Preview::Text(text, count) => Self {
                    theme,
                    caption: format!("{} · {count}", tr("文字预览", "Text preview")),
                    text,
                    image: None,
                },
                Preview::Image(pixels, w, h) => {
                    let image = Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]));
                    cx.on_release(|card, cx| {
                        if let Some((image, _)) = card.image.take() {
                            cx.drop_image(image, None);
                        }
                    })
                    .detach();
                    Self {
                        theme,
                        caption: format!("{w} × {h} px"),
                        text: String::new(),
                        image: Some((image, w as f32 / h as f32)),
                    }
                }
            }
        }
    }

    impl Render for Card {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let width = (f32::from(window.viewport_size().width) - 32.).clamp(96., 440.);
            let height = (f32::from(window.viewport_size().height) * 0.5 - 64.).clamp(20., 330.);
            let t = &self.theme;
            let card = div()
                .w(px(width + 20.))
                .p(px(9.))
                .flex()
                .flex_col()
                .gap(px(5.))
                .rounded_md()
                .shadow_md()
                .border_1()
                .border_color(color(&t.border))
                .bg(color(&t.surface))
                .overflow_hidden()
                .child(
                    div()
                        .text_size(px(11.))
                        .line_height(px(16.))
                        .text_color(color(&t.text_muted))
                        .child(self.caption.clone()),
                );
            if let Some((image, ratio)) = &self.image {
                card.child(
                    img(image.clone())
                        .w(px(width))
                        .h(px(height.min(width / ratio)))
                        .object_fit(ObjectFit::Contain),
                )
            } else {
                card.child(
                    div()
                        .w_full()
                        .text_size(px(13.))
                        .line_height(px(19.))
                        .line_clamp((height / 19.) as usize)
                        .text_color(color(&t.text))
                        .overflow_hidden()
                        .child(self.text.clone()),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};

    #[test]
    fn macos_hover_only_projects_long_text_and_enabled_managed_images() {
        let files = vec!["/never/read/me.png".to_owned()];
        let segments =
            vec![serde_json::json!({"kind":"image","path":"https://example.invalid/x.png"})];
        let candidate = |source, kind, length, images, generation| {
            project(
                RowHoverInput {
                    id: "synthetic",
                    kind,
                    title: "",
                    summary: "short",
                    display_text: "short",
                    file_paths: &files,
                    im_rich_segments: &segments,
                },
                source,
                Some(length),
                images,
                (1, generation, 9),
            )
        };
        for (source, image, text) in [
            (RowHoverSource::History, "ImageClipItem", "HtmlClipItem"),
            (RowHoverSource::Favorite, "Image", "Text"),
        ] {
            let row = candidate(source, image, 0, true, 1).unwrap();
            assert_eq!(row.favorite, source == RowHoverSource::Favorite);
            assert!(row.image);
            assert_ne!(Some(row), candidate(source, image, 0, true, 2));
            assert!(candidate(source, image, 0, false, 1).is_none());
            assert!(!candidate(source, text, 300, false, 1).unwrap().image);
            assert!(candidate(source, text, 5, true, 1).is_none());
            for kind in ["Directory", "File", "FileClipItem", "ActionClipItem"] {
                assert!(candidate(source, kind, 500, true, 1).is_none());
            }
        }
    }

    #[test]
    fn macos_hover_bounds_text_without_breaking_unicode() {
        let text = "中🦀".repeat(1500);
        let Some(Preview::Text(visible, count)) = decode(text.into_bytes(), false) else {
            panic!()
        };
        assert_eq!(count, 3000);
        assert_eq!(visible, format!("{}…", "中🦀".repeat(1024)));
        assert!(decode(b" \n".to_vec(), false).is_none());
        assert!(decode(vec![0xff], false).is_none());
    }

    #[test]
    fn macos_hover_bounds_rasters_and_preserves_bgra_alpha() {
        assert!(!valid_size((0, 10)));
        assert!(!valid_size((65536, 1)));
        assert!(valid_size((8000, 4000)));
        assert!(!valid_size((8000, 4001)));
        let pixels = RgbaImage::from_pixel(1920, 8, Rgba([11, 42, 99, 200]));
        let mut bytes = Cursor::new(Vec::new());
        pixels.write_to(&mut bytes, ImageFormat::Png).unwrap();
        let Some(Preview::Image(scaled, width, height)) = decode(bytes.into_inner(), true) else {
            panic!()
        };
        assert_eq!((width, height), (1920, 8));
        assert_eq!(scaled.dimensions(), (960, 4));
        assert_eq!(scaled.get_pixel(0, 0).0, [99, 42, 11, 200]);
        assert!(decode(b"invalid".to_vec(), true).is_none());
    }

    #[test]
    fn macos_hover_rotates_exif_and_refuses_animation() {
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(5, 3)
            .write_to(&mut bytes, ImageFormat::Jpeg)
            .unwrap();
        let mut jpeg = bytes.into_inner();
        // A synthetic JPEG APP1 block containing only EXIF Orientation = 6.
        let orientation = b"\xff\xe1\0\x22Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        jpeg.splice(2..2, orientation.iter().copied());
        #[cfg(target_os = "macos")]
        {
            let thumbnail = crate::native_content::display_bitmap(&jpeg, 320).unwrap();
            assert_eq!((thumbnail.width, thumbnail.height), (3., 5.));
        }
        assert!(matches!(decode(jpeg, true), Some(Preview::Image(_, 3, 5))));

        for count in [1, 2] {
            let mut gif = Vec::new();
            {
                let mut encoder = image::codecs::gif::GifEncoder::new(&mut gif);
                for n in 0..count {
                    let pixels = RgbaImage::from_pixel(2, 2, Rgba([n, 20, 80, 255]));
                    encoder.encode_frame(image::Frame::new(pixels)).unwrap();
                }
            }
            assert_eq!(decode(gif, true).is_some(), count == 1);
        }
    }
}
