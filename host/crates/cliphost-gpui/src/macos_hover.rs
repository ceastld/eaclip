//! Managed images prefer a nonactivating side panel. Other cards stay inside
//! the list. Toolbar actions keep the hovered row and the ticket
//! that supplied its contents. Selection and embedded file paths stay inert.
use crate::hover::{row_hover_content, Content, ImageSource, RowHoverInput, RowHoverSource};
use gpui::{px, Bounds, Pixels, Point};
use std::io::Cursor;

#[path = "macos_rich_preview.rs"]
mod rich;
#[cfg(any(target_os = "macos", test))]
#[path = "macos_hover_side.rs"]
mod side;
#[path = "macos_hover_files.rs"]
mod files;
#[path = "macos_hover_pages.rs"]
mod pages;

const HOVER_TEXT_LIMIT: usize = 2048;

// A prefix can end in the middle of a token. Check the complete line at
// the cutoff on the worker, bounding even a single very long line. Short
// plain text still uses GPUI's normal range mask without clipping.
fn mask_allows_preview(text: &str, rich: bool) -> bool {
    const BUDGET: usize = 16 * 1024;
    let Some((cut, _)) = text.char_indices().nth(HOVER_TEXT_LIMIT) else {
        return !rich || !crate::sensitive_text::contains_sensitive_text(text);
    };
    let bytes = text.as_bytes();
    let end = if bytes[cut - 1] == b'\n' {
        cut
    } else if let Some(i) = bytes[cut..bytes.len().min(BUDGET)].iter().position(|&c| c == b'\n') {
        cut + i
    } else if bytes.len() <= BUDGET {
        bytes.len()
    } else {
        return false;
    };
    !crate::sensitive_text::contains_sensitive_text(&text[..end])
}

// Each preview owns its scroll handle. GPUI stores downward offsets as
// negative pixels, and can briefly overshoot either end during a fling.
fn text_thumb(height: f32, maximum: f32, offset: f32) -> Option<(f32, f32)> {
    if !height.is_finite() || !maximum.is_finite() || !offset.is_finite()
        || height <= 0. || maximum <= 0.
    {
        return None;
    }
    let length = (height * height / (height + maximum)).max(16.).min(height);
    let top = (height - length) * (-offset / maximum).clamp(0., 1.);
    Some((top, length))
}

#[cfg(any(all(target_os = "macos", feature = "fusion"), test))]
pub(crate) fn quick_rich_preview(html: &str, body: &str, masked: bool) -> Option<Vec<u8>> {
    rich::RichPreview::project(html, body, 4096, masked)?.encode()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    id: String,
    favorite: bool,
    image: bool,
    rich: bool,
    files: Option<FileList>,
    index: usize,
    generation: u64,
    session: u64,
}

// Shared by the two columns of one clipboard window. A new list, owner,
// masking policy or capture policy always starts with the normal delay.
#[derive(Clone, Copy, PartialEq, Eq)]
struct HoverSession {
    presentation: (isize, u64, u64, bool),
    session: u64,
    generations: (u64, Option<u64>),
    masked: bool,
    capture_epoch: u64,
}

type Switch = crate::hover::WarmSwitch<HoverSession, Option<side::Previous>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Copy,
    Pin,
    Annotate,
    OpenLink,
}

impl Row {
    fn actions(&self, capture: bool, pin: bool, edit: bool) -> Vec<Action> {
        if self.files.is_some() {
            return Vec::new();
        }
        let mut actions = vec![Action::Copy];
        if capture && pin {
            actions.push(Action::Pin);
        }
        if capture && self.image && edit {
            actions.push(Action::Annotate);
        }
        actions
    }

    fn link_body(&self, text: &str, count: usize) -> bool {
        !self.image
            && !self.rich
            && self.files.is_none()
            && count <= HOVER_TEXT_LIMIT
            && text.chars().count() == count
            && cliphost_core::macos_link::validated_url(text).is_some()
            && !crate::sensitive_text::contains_sensitive_text(text)
    }

    fn copy_request(&self) -> (&str, bool, bool) {
        (&self.id, self.favorite, self.image)
    }

    fn still_bound(&self, current: &Row, same_ticket: bool) -> bool {
        same_ticket && self == current
    }
}

// Only the display copy gets line breaks. Never offer navigation for a
// clipped target. The address is already the ASCII serialization for AppKit.
fn wrap_address(address: &str, width: f32, height: f32, advance: f32) -> Option<String> {
    if width < 216. || !advance.is_finite() || advance <= 0. || !address.is_ascii() {
        return None;
    }
    let columns = ((width - 4.) / advance.ceil()) as usize;
    if columns == 0 || address.len().div_ceil(columns) > (height / 19.) as usize {
        return None;
    }
    Some(
        address
            .as_bytes()
            .chunks(columns)
            .map(|chunk| std::str::from_utf8(chunk).expect("ASCII address"))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// List metadata only. Never stat, follow, or decode a file on pointer entry.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FileList {
    count: i32,
    visible: std::sync::Arc<str>,
    prefix: std::sync::Arc<[String]>,
}

impl FileList {
    fn fallback(&self, masked: bool) -> String {
        if masked && (self.prefix.is_empty() ||
            self.prefix.iter().take(8).any(|p| files::sensitive_path(p)))
        {
            return cliphost_core::i18n::tr("已遮挡", "Masked").into();
        }
        self.visible.to_string()
    }

    fn new(count: i32, paths: &[String]) -> Option<Self> {
        if count <= 0 || paths.is_empty() {
            return None;
        }
        let mut lines = vec![];
        for path in paths.iter().take(8) {
            if path.trim().is_empty() {
                continue;
            }
            // Use list text verbatim except for characters that could add a
            // fake row or reverse the apparent filename extension.
            let clean = |s: &str| {
                let mut chars = s.chars().map(|c| {
                    if c.is_control()
                        || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                    {
                        '�'
                    } else {
                        c
                    }
                });
                let mut line = chars.by_ref().take(220).collect::<String>();
                if chars.next().is_some() {
                    line.push('…');
                }
                line
            };
            if count == 1 {
                lines.push(clean(path));
            } else {
                let name = path
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .unwrap_or(path);
                lines.push(format!("{}  {}", lines.len() + 1, clean(name)));
            }
        }
        if lines.is_empty() {
            return None;
        }
        if count as usize > lines.len() {
            lines.push(format!("… +{}", count as usize - lines.len()));
        }
        Some(Self {
            count,
            visible: lines.join("\n").into(),
            prefix: files::prefix(count, paths).into(),
        })
    }
}

// GPUI leaves one pixel between the tooltip and its anchor on either side.
// Bridge the gap without keeping the preview open across unrelated rows.
fn over_card(card: Option<Bounds<Pixels>>, cursor: Point<Pixels>) -> bool {
    card.is_some_and(|rect| rect.dilate(px(2.)).contains(&cursor))
}

fn project(
    input: RowHoverInput<'_>,
    source: RowHoverSource,
    length: Option<i32>,
    images: bool,
    file_count: i32,
    position: (usize, u64, u64),
    include_short_text: bool,
) -> Option<Row> {
    if input.id.is_empty() {
        return None;
    }
    let mut files = None;
    let rich = matches!(
        input.kind,
        "HtmlClipItem" | "QQRichTextItem" | "Html" | "QQRichText"
    );
    let image = match input.kind {
        "ImageClipItem" | "Image" if images => true,
        "File" | "FileClipItem" | "Directory" => {
            files = Some(FileList::new(file_count, input.file_paths)?);
            false
        }
        "LinkClipItem" | "Link" => false,
        "TextClipItem" | "HtmlClipItem" | "QQRichTextItem" | "Text" | "Html" | "QQRichText" => {
            // Even short rows can carry meaningful formatting.
            if !include_short_text && !rich && length.unwrap_or_default() <= 36
                && ![input.summary, input.display_text].iter().any(|s| {
                    s.contains(['\n', '\r']) || s.ends_with("...") || s.chars().nth(36).is_some()
                        || s.contains("://")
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
        rich,
        files,
        index,
        generation,
        session,
    })
}

enum Preview {
    Text(String, usize),
    Image(Vec<image::Frame>, u32, u32),
}

fn bgra_frame(mut pixels: image::RgbaImage, delay: image::Delay) -> image::Frame {
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    image::Frame::from_parts(pixels, 0, 0, delay)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GifMode {
    Still,
    Hover,
    Quick,
}

pub(crate) struct GifPreview {
    pub(crate) frames: Vec<image::Frame>,
    pub(crate) source_frames: usize,
    original: (u32, u32),
}

fn gif_plan(w: u32, h: u32, count: usize, mode: GifMode) -> Option<(u32, u32, usize)> {
    if !valid_size((w, h)) || !(1..=1024).contains(&count) {
        return None;
    }
    let area = u64::from(w) * u64::from(h);
    if area * count as u64 > 160_000_000 {
        return None;
    }
    // A long animation can still have a useful first frame. Preserve the
    // source count so it never acquires the static image's Pin action.
    let quick = mode == GifMode::Quick;
    let wanted = match mode {
        GifMode::Still => 1,
        GifMode::Quick if count > 60 || area * count as u64 > 40_000_000 => 1,
        _ => count,
    };
    let budget = (if quick { 12 } else { 24 }) * 1024 * 1024;
    let edge = if quick { 640. } else { 960. };
    let scale = ((budget / 4 / wanted) as f64 / area as f64)
        .sqrt()
        .min(edge / w.max(h) as f64)
        .min(1.);
    let width = ((w as f64 * scale) as u32).max(1);
    let height = ((h as f64 * scale) as u32).max(1);
    (width as usize * height as usize * 4 * wanted <= budget).then_some((width, height, wanted))
}

// Limit both source work and retained BGRA frames. Shrink each composited
// canvas immediately so a 100-frame recording never retains 100 originals.
fn gif_preview(
    bytes: &[u8],
    limits: image::Limits,
    mode: GifMode,
    current: impl Fn() -> bool,
) -> Option<GifPreview> {
    use image::{AnimationDecoder, ImageDecoder};
    let mut decoder = image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).ok()?;
    let (w, h) = decoder.dimensions();
    if bytes.last() != Some(&0x3b) {
        return None;
    }
    let (count, _) = crate::native_content::gif_layout(bytes, 641_000_000)?;
    let (width, height, wanted) = gif_plan(w, h, count, mode)?;
    decoder.set_limits(limits).ok()?;
    let mut frames = Vec::with_capacity(wanted);
    let mut source = decoder.into_frames();
    for _ in 0..wanted {
        if !current() {
            return None;
        }
        let frame = source.next()?.ok()?;
        let delay = frame.delay();
        let mut pixels = frame.into_buffer();
        if pixels.dimensions() != (w, h) || !current() {
            return None;
        }
        // GIF canvas alpha is binary. Zero hidden RGB before resampling so
        // AppKit receives premultiplied BGRA even at a translucent edge.
        if mode == GifMode::Quick {
            for pixel in pixels.chunks_exact_mut(4) {
                if pixel[3] == 0 {
                    pixel[..3].fill(0);
                }
            }
        }
        let pixels = if (width, height) == (w, h) {
            pixels
        } else {
            image::imageops::thumbnail(&pixels, width, height)
        };
        frames.push(bgra_frame(pixels, delay));
    }
    if !current() || (wanted == count && source.next().is_some()) {
        return None;
    }
    Some(GifPreview {
        frames,
        source_frames: count,
        original: (w, h),
    })
}

fn image_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(65_535);
    limits.max_image_height = Some(65_535);
    limits.max_alloc = Some(192 * 1024 * 1024);
    limits
}

#[cfg(any(feature = "fusion", test))]
pub(crate) fn quick_gif(bytes: &[u8], current: impl Fn() -> bool) -> Option<GifPreview> {
    if bytes.len() > 32 * 1024 * 1024 || !current() {
        return None;
    }
    gif_preview(bytes, image_limits(), GifMode::Quick, current)
}

fn decode(bytes: Vec<u8>, image: bool) -> Option<Preview> {
    decode_preview(bytes, image, false)
}

fn decode_preview(bytes: Vec<u8>, image: bool, still_only: bool) -> Option<Preview> {
    if !image {
        let text = String::from_utf8(bytes).ok()?;
        if text.trim().is_empty() {
            return None;
        }
        let count = text.chars().count();
        let mut visible = text.chars().take(HOVER_TEXT_LIMIT).collect::<String>();
        if count > HOVER_TEXT_LIMIT {
            visible.push('…');
        }
        return Some(Preview::Text(visible, count));
    }
    use image::ImageFormat;
    if bytes.len() > 32 * 1024 * 1024 {
        return None;
    }
    let format = image::guess_format(&bytes).ok()?;
    let input = Cursor::new(bytes.as_slice());
    let limits = image_limits();
    let raster = match format {
        ImageFormat::Gif => {
            let mode = if still_only { GifMode::Still } else { GifMode::Hover };
            let gif = gif_preview(&bytes, limits, mode, || true)?;
            let (w, h) = gif.original;
            return Some(Preview::Image(gif.frames, w, h));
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
    let pixels = if w.max(h) > 960 {
        raster.thumbnail(960, 960).into_rgba8()
    } else {
        raster.into_rgba8()
    };
    Some(Preview::Image(
        vec![bgra_frame(pixels, image::Delay::from_numer_denom_ms(0, 1))],
        w,
        h,
    ))
}

fn valid_size((w, h): (u32, u32)) -> bool {
    w > 0 && h > 0 && w.max(h) <= 65_535 && u64::from(w) * u64::from(h) <= 32_000_000
}

/// The native quick panel receives an inert, size-limited thumbnail. The
/// hover view stores BGRA, while the PNG encoder consumes RGBA.
#[cfg(any(feature = "fusion", test))]
pub(crate) fn quick_thumbnail(bytes: Vec<u8>) -> Option<Vec<u8>> {
    thumbnail_png(bytes, 640, 3 * 1024 * 1024)
}

pub(crate) fn thumbnail_png(bytes: Vec<u8>, edge: u32, limit: usize) -> Option<Vec<u8>> {
    if limit == 0 {
        return None;
    }
    let image = image::DynamicImage::ImageRgba8(thumbnail_rgba(bytes, edge)?);
    let mut output = Cursor::new(Vec::new());
    image.write_to(&mut output, image::ImageFormat::Png).ok()?;
    (output.get_ref().len() <= limit).then(|| output.into_inner())
}

pub(crate) fn thumbnail_rgba(bytes: Vec<u8>, edge: u32) -> Option<image::RgbaImage> {
    if edge == 0 {
        return None;
    }
    let Preview::Image(mut frames, ..) = decode_preview(bytes, true, true)? else {
        return None;
    };
    let mut raster = frames.pop()?.into_buffer();
    for pixel in raster.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let image = image::DynamicImage::ImageRgba8(raster);
    let image = if image.width().max(image.height()) > edge {
        image.thumbnail(edge, edge)
    } else {
        image
    };
    Some(image.into_rgba8())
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
pub(crate) use ui::{Controller, Page};

#[cfg(target_os = "macos")]
mod ui {
    use super::*;
    use crate::{
        favorites::NativeFavoritesView,
        preview::ThemeTokens,
        view::{color, ClipboardColumn, ClipboardPreview, ListHoverTarget},
    };
    use cliphost_core::{
        dto::{ClipboardItemDto, FavorItemDto},
        host::{HostState, MacHoverRequest},
        i18n::tr,
    };
    use gpui::{
        canvas, div, img, prelude::*, AnyElement, AnyTooltip, App, Context, DispatchPhase, Entity,
        HitboxBehavior, MouseButton, MouseExitEvent, MouseMoveEvent, ObjectFit, RenderImage, Task,
        ScrollHandle, TooltipId, WeakEntity, Window,
    };
    use std::{
        cell::{Cell, RefCell},
        rc::{Rc, Weak},
        sync::Arc,
        time::Instant,
    };

    #[derive(Clone)]
    pub(crate) enum Page {
        Clipboard(WeakEntity<ClipboardPreview>),
        Favorites(WeakEntity<NativeFavoritesView>),
        Panel(WeakEntity<crate::panel::PanelWindow>),
    }

    impl Page {
        fn generations(&self, row: &Row, cx: &App) -> Option<(u64, Option<u64>)> {
            match self {
                Self::Clipboard(view) => {
                    let owner = view.upgrade()?;
                    let view = owner.read(cx);
                    Some((
                        view.page_generation,
                        view.phrase_enabled().then_some(view.phrases.content_generation),
                    ))
                }
                Self::Favorites(_) | Self::Panel(_) => Some((row.generation, None)),
            }
        }

        fn capture(&self, row: &Row, host: &HostState, cx: &App) -> Option<MacHoverRequest> {
            match self {
                Self::Panel(view) => {
                    let view = view.upgrade()?;
                    view.read(cx).macos_hover_request(&row.id)
                }
                Self::Clipboard(_) | Self::Favorites(_) => {
                    host.capture_native_clipboard_action(None).ok().as_ref().map(Into::into)
                }
            }
        }

        fn current(&self, row: &Row, cx: &App) -> bool {
            match self {
                Self::Clipboard(view) => view.upgrade().is_some_and(|view| {
                    let view = view.read(cx);
                    !view.snapshot
                        && !view.list_hover_blocked(cx)
                        && !view.search.read(cx).is_composing()
                        && (row.favorite || !view.history_delete_pending.contains(&row.id))
                        && (!row.image
                            || view.configuration["clipListImageHoverPreviewEnabled"].as_bool()
                                != Some(false))
                        && view.list_hover_current(
                            ListHoverTarget {
                                column: if row.favorite {
                                    ClipboardColumn::Phrases
                                } else {
                                    ClipboardColumn::History
                                },
                                index: row.index,
                                generation: row.generation,
                                session: row.session,
                            },
                            &row.id,
                        )
                }),
                Self::Panel(view) => row.favorite && view.upgrade().is_some_and(|view| {
                    view.read(cx).macos_hover_current(
                        &row.id, row.index, row.generation, row.session, row.image, cx,
                    )
                }),
                Self::Favorites(view) => {
                    row.favorite
                        && view.upgrade().is_some_and(|view| {
                            view.read(cx).macos_hover_current(
                                &row.id,
                                row.index,
                                row.generation,
                                row.session,
                                row.image,
                                cx,
                            )
                        })
                }
            }
        }

        fn actions(&self, row: &Row, cx: &App, capture: bool) -> Vec<Action> {
            let allowed = |key| match self {
                Self::Clipboard(view) if row.image && !row.favorite => {
                    view.upgrade().is_some_and(|view| {
                        ClipboardColumn::History.allows_preview_action(
                            key,
                            true,
                            &view.read(cx).configuration,
                        )
                    })
                }
                _ => true,
            };
            row.actions(capture, allowed("raishot-pin"), allowed("raishot-edit"))
        }
    }

    struct Pending {
        row: Row,
        session: HoverSession,
        switch: Rc<Cell<Switch>>,
        bounds: Bounds<Pixels>,
        ticket: Arc<MacHoverRequest>,
        _task: Task<()>,
        card: Option<Entity<Card>>,
        file_group: Option<std::sync::Weak<cliphost_core::macos_file_preview::FileGroup>>,
        side: Option<side::Panel>,
        // The registered mouse handler owns this marker. If a virtual row is
        // no longer painted, even keyboard scrolling retires the external card.
        live_row: Weak<()>,
        tooltip: Option<TooltipId>,
        anchor: Point<Pixels>,
        card_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    }

    impl Drop for Pending {
        fn drop(&mut self) {
            self.ticket.retire();
            // A rendered tooltip may outlive the row for another frame.
            // Revoke its file requests as soon as the owner clears the row.
            if let Some(group) = self.file_group.as_ref().and_then(std::sync::Weak::upgrade) {
                group.retire_hover();
            }
        }
    }

    impl Pending {
        fn remember_visible(&self) {
            if self.card.is_none()
                || self.live_row.upgrade().is_none()
                || (self.side.is_none() && self.card_bounds.get().is_none())
            {
                return;
            }
            let mut switch = self.switch.get();
            switch.leave(
                self.session,
                Instant::now(),
                self.side.as_ref().map(side::Panel::previous),
            );
            self.switch.set(switch);
        }
    }

    #[derive(Clone, Default)]
    pub(crate) struct Controller {
        pending: Rc<RefCell<Option<Pending>>>,
        switch: Rc<Cell<Switch>>,
    }

    fn available(window: &Window, cx: &App) -> bool {
        window.is_window_active() && !cx.has_active_drag() && !crate::appearance::hover_suppressed()
    }

    impl Controller {
        pub(crate) fn over_preview(&self, window: &Window) -> bool {
            self.pending
                .borrow()
                .as_ref()
                .is_some_and(|p| p.tooltip.is_some_and(|id| id.is_hovered(window))
                    || p.side.as_ref().is_some_and(|panel| panel.holds_pointer(window)))
        }

        pub(crate) fn clear(&self) {
            self.pending.borrow_mut().take();
            self.switch.set(Switch::default());
        }

        pub(crate) fn history(
            &self,
            host: Arc<HostState>,
            page: Page,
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
                file_paths: &item.file_paths,
                im_rich_segments: &[],
            };
            let row = project(
                input,
                RowHoverSource::History,
                item.text_length,
                images,
                item.file_count,
                position,
                false,
            )?;
            Some(self.bind(host, page, row, theme))
        }

        pub(crate) fn favorite(
            &self,
            host: Arc<HostState>,
            page: Page,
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
                file_paths: &item.file_paths,
                im_rich_segments: &[],
            };
            let row = project(
                input,
                RowHoverSource::Favorite,
                item.text_length,
                images,
                item.file_count,
                position,
                matches!(&page, Page::Panel(_)),
            )?;
            Some(self.bind(host, page, row, theme))
        }

        fn bind(
            &self,
            host: Arc<HostState>,
            page: Page,
            row: Row,
            theme: &ThemeTokens,
        ) -> AnyElement {
            let owner = self.clone();
            let paint = self.clone();
            let palette = theme.clone();
            canvas(
                move |bounds, window, cx| {
                    let bounds = bounds.intersect(&window.content_mask().bounds);
                    let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                    let mut state = owner.pending.borrow_mut();
                    if let Some(p) = state.as_ref().filter(|p| p.row == row) {
                        if p.bounds != bounds
                            || !available(window, cx)
                            || !p.ticket.current(&host)
                            || p.session.masked != cx.try_global::<gpui::TextPaintMask>().is_some()
                        {
                            owner.switch.set(Switch::default());
                            state.take();
                        } else if p.side.is_none()
                            && !bounds.contains(&window.mouse_position())
                            && !over_card(p.card_bounds.get(), window.mouse_position())
                        {
                            p.remember_visible();
                            state.take();
                        }
                    }
                    if let Some(pending) = state
                        .as_mut()
                        .filter(|p| p.row == row && p.bounds == bounds && p.side.is_none())
                    {
                        if let Some(card) = &pending.card {
                            let card_bounds = pending.card_bounds.clone();
                            pending.tooltip = Some(window.set_tooltip(AnyTooltip {
                                view: card.clone().into(),
                                mouse_position: pending.anchor,
                                check_visible_and_update: Rc::new(move |rect, window, cx| {
                                    card_bounds.set(Some(rect));
                                    available(window, cx)
                                        && (bounds.contains(&window.mouse_position())
                                            || over_card(Some(rect), window.mouse_position()))
                                }),
                            }));
                        }
                    }
                    (hitbox, bounds, host, row)
                },
                move |_, (hitbox, bounds, host, row), window, _| {
                    let live = Rc::new(());
                    if let Some(p) = paint.pending.borrow_mut().as_mut().filter(|p| p.row == row) {
                        p.live_row = Rc::downgrade(&live);
                    }
                    let scrolled = paint.clone();
                    let scroll_row = row.clone();
                    window.on_mouse_event(move |_: &gpui::ScrollWheelEvent, phase, window, _| {
                        if phase == DispatchPhase::Capture {
                            scrolled.switch.set(Switch::default());
                            if scroll_row.image {
                                scrolled.retire(&scroll_row, window);
                            }
                        }
                    });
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
                        if available(window, cx)
                            && paint.pending.borrow().as_ref().is_some_and(|p| {
                                p.card_bounds.get().is_some_and(|rect| {
                                    !rect.contains(&event.position)
                                        && over_card(Some(rect), event.position)
                                })
                            })
                        {
                            return;
                        }
                        if event.dragging() || !available(window, cx) {
                            paint.switch.set(Switch::default());
                            paint.retire(&row, window);
                        } else if !hitbox.is_hovered(window) {
                            paint.leave(&row, window);
                        } else {
                            paint.enter(&row, bounds, &host, &page, &palette, &live, window, cx);
                        }
                    });
                },
            )
            .absolute()
            .inset_0()
            .into_any_element()
        }

        fn leave(&self, row: &Row, window: &mut Window) {
            // MouseExit is also sent when crossing to a child panel. Let the
            // screen-coordinate hit test decide whether the pointer left.
            if let Some(p) = self.pending.borrow().as_ref().filter(|p| p.row == *row) {
                if p.side.is_some() {
                    return;
                }
                p.remember_visible();
            }
            self.retire(row, window);
        }

        fn retire(&self, row: &Row, window: &mut Window) {
            let old = self.pending.borrow_mut().take_if(|pending| pending.row == *row);
            if old.is_some_and(|pending| pending.card.is_some()) {
                window.refresh();
            }
        }

        fn enter(
            &self,
            row: &Row,
            bounds: Bounds<Pixels>,
            host: &Arc<HostState>,
            page: &Page,
            theme: &ThemeTokens,
            live: &Rc<()>,
            window: &mut Window,
            cx: &mut App,
        ) {
            if self
                .pending
                .borrow()
                .as_ref()
                .is_some_and(|p| (p.row == *row && p.bounds == bounds)
                    || (p.row.favorite != row.favorite
                        && p.side.as_ref().is_some_and(|panel| panel.crossing(window))))
            {
                return;
            }
            if let Some(previous) = self.pending.borrow_mut().take() {
                if previous.ticket.current(host) {
                    previous.remember_visible();
                } else {
                    self.switch.set(Switch::default());
                }
            }
            if cfg!(test)
                || cliphost_core::is_headless()
                || cliphost_core::NATIVE_ACCEPTANCE_BUILD
                || std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() == Ok("1")
            {
                return;
            }
            let Some(request) = page.capture(row, host, cx) else {
                self.switch.set(Switch::default());
                return;
            };
            let ticket = Arc::new(request);
            let request = ticket.clone();
            let key = row.clone();
            #[cfg(feature = "fusion")]
            let capture_epoch = crate::macos_capture_feature::epoch();
            #[cfg(not(feature = "fusion"))]
            let capture_epoch = 0;
            let masked = cx.try_global::<gpui::TextPaintMask>().is_some();
            let Some(generations) = page.generations(row, cx) else {
                self.switch.set(Switch::default());
                return;
            };
            let session = HoverSession {
                presentation: ticket.presentation(host),
                session: row.session,
                generations,
                masked,
                capture_epoch,
            };
            let (delay, previous) = self.switch.get().next(session, None, Instant::now());
            if !delay.is_zero() {
                self.switch.set(Switch::default());
            }
            let host = host.clone();
            let page = page.clone();
            let theme = theme.clone();
            let state = Rc::downgrade(&self.pending);
            let task = window.spawn(cx, async move |cx| {
                if !delay.is_zero() {
                    cx.background_executor().timer(delay).await;
                }
                let current = |window: &Window, cx: &App| {
                    #[cfg(feature = "fusion")]
                    if key.image && capture_epoch != crate::macos_capture_feature::epoch() {
                        return false;
                    }
                    available(window, cx)
                        && bounds.contains(&window.mouse_position())
                        && masked == cx.try_global::<gpui::TextPaintMask>().is_some()
                        && session.presentation == request.presentation(&host)
                        && page.current(&key, cx)
                        && state.upgrade().is_some_and(|s| {
                            s.borrow().as_ref().is_some_and(|p| {
                                p.live_row.upgrade().is_some()
                                    && key.still_bound(&p.row, Arc::ptr_eq(&p.ticket, &request))
                            })
                        })
                        && request.current(&host)
                };
                if !cx.update(|window, cx| current(window, cx)).unwrap_or(false) {
                    return;
                }
                let worker = host.clone();
                let token = request.clone();
                let source = key.clone();
                let preview = cx
                    .background_executor()
                    .spawn(async move {
                        if let Some(list) = source.files {
                            if !token.authorize(&worker, &source.id, source.favorite) {
                                return None;
                            }
                            // Only read names from the original record. Disk
                            // access requires a subsequent, explicit click.
                            let snapshot = if cfg!(feature = "fusion") && !list.prefix.is_empty() {
                                worker.macos_hover_files(
                                    &source.id, source.favorite, list.count as usize,
                                    &list.prefix, masked, token.as_ref(),
                                ).ok().map(|group| files::Snapshot::new(group, masked))
                            } else {
                                None
                            };
                            return Some((
                                Preview::Text(list.fallback(masked), list.count as usize),
                                None,
                                None,
                                None,
                                snapshot,
                                None,
                            ));
                        }
                        if source.image {
                            let bytes = worker
                                .macos_hover_item(&source.id, source.favorite, true, &token)
                                .ok()?;
                            let digest = blake3::hash(&bytes);
                            return Some((decode(bytes, true)?, Some(digest), None, None, None, None));
                        }
                        let (document, body) = worker.macos_hover_document(
                            &source.id, source.favorite, source.rich, masked, &token,
                        )?;
                        let digest = blake3::hash(body.as_bytes());
                        let pages = pages::Pages::new(&body)?;
                        let (first, page) = pages.page(&body, 0, source.rich, masked)?;
                        let preview = Preview::Text(first, pages.count);
                        let styled = match &preview {
                            Preview::Text(text, count) if source.rich && !page.hidden && *count <= HOVER_TEXT_LIMIT => {
                                let read = || worker.macos_hover_html(&source.id, source.favorite, text, &token);
                                read().and_then(|html| {
                                    let doc = rich::RichPreview::project(&html, text, HOVER_TEXT_LIMIT, masked)?;
                                    // A record can acquire new image content while retaining its text.
                                    if doc.has_images() && read()? != html {
                                        return None;
                                    }
                                    Some(doc.for_hover())
                                })
                            }
                            _ => None,
                        };
                        let link = match &preview {
                            Preview::Text(text, count) if source.link_body(text, *count) => worker
                                .macos_hover_link(&source.id, source.favorite, text, masked, token.as_ref()),
                            _ => None,
                        };
                        let reader = Reader {
                            document: Arc::new(document),
                            allow_pin: pages::Pages::can_pin(&body, masked),
                            pages,
                            page,
                            selected: None,
                            epoch: 0,
                        };
                        Some((preview, Some(digest), styled, link, None, Some(reader)))
                    })
                    .await;
                let Some((preview, digest, styled, link, files, reader)) = preview else {
                    return;
                };
                let _ = cx.update(|window, cx| {
                    if !current(window, cx)
                        || reader.as_ref().is_some_and(|r| !r.document.current(&host))
                    {
                        return;
                    }
                    if let Some(owner) = state.upgrade() {
                        if let Some(pending) = owner.borrow_mut().as_mut() {
                            pending.file_group = files.as_ref().map(|f| Arc::downgrade(&f.group));
                            let source = Source {
                                #[cfg(feature = "fusion")]
                                capture_epoch,
                                state: state.clone(),
                                host: host.clone(),
                                ticket: request.clone(),
                                row: key.clone(),
                                page: page.clone(),
                                digest,
                                masked,
                                link,
                                files,
                                reader,
                            };
                            pending.anchor = window.mouse_position();
                            let card = cx.new(|cx| Card::new(preview, styled, theme, source, cx));
                            let Ok(side) = card.read(cx).open_side(bounds, previous, window, cx) else {
                                return;
                            };
                            pending.side = side;
                            if pending.side.is_some() {
                                Self::follow_side(state.clone(), request.clone(), window, cx);
                            }
                            pending.card = Some(card);
                            window.refresh();
                        }
                    }
                });
            });
            *self.pending.borrow_mut() = Some(Pending {
                row: row.clone(),
                session,
                switch: self.switch.clone(),
                bounds,
                ticket,
                _task: task,
                card: None,
                file_group: None,
                side: None,
                live_row: Rc::downgrade(live),
                tooltip: None,
                anchor: window.mouse_position(),
                card_bounds: Rc::new(Cell::new(None)),
            });
            window.refresh();
        }

        fn follow_side(
            state: Weak<RefCell<Option<Pending>>>,
            ticket: Arc<MacHoverRequest>,
            window: &mut Window,
            cx: &mut App,
        ) {
            // Neither the window task nor AppKit owns the card. Dropping the
            // row dismisses its child synchronously and ends the timer.
            window.spawn(cx, async move |cx| loop {
                cx.background_executor().timer(std::time::Duration::from_millis(20)).await;
                let keep = cx.update(|window, cx| {
                    let Some(owner) = state.upgrade() else { return false };
                    let card = owner.borrow().as_ref()
                        .filter(|p| Arc::ptr_eq(&p.ticket, &ticket))
                        .and_then(|p| p.card.clone());
                    let Some(card) = card else { return false };
                    let action = card.read(cx).advance_side(&owner, window, cx);
                    match action {
                        None => {
                            owner.borrow_mut().take_if(|p| Arc::ptr_eq(&p.ticket, &ticket));
                            window.refresh();
                            false
                        }
                        Some(Some(action)) => {
                            card.update(cx, |card, cx| card.invoke(action, window, cx));
                            true
                        }
                        Some(None) => true,
                    }
                }).unwrap_or(false);
                if !keep { break; }
            }).detach();
        }
    }

    struct Reader {
        document: Arc<cliphost_core::host::MacHoverDocument>,
        allow_pin: bool,
        pages: pages::Pages,
        page: pages::Page,
        selected: Option<usize>,
        epoch: usize,
    }

    struct Source {
        #[cfg(feature = "fusion")]
        capture_epoch: u64,
        state: Weak<RefCell<Option<Pending>>>,
        host: Arc<HostState>,
        ticket: Arc<MacHoverRequest>,
        row: Row,
        page: Page,
        digest: Option<blake3::Hash>,
        masked: bool,
        link: Option<cliphost_core::host::MacHoverLink>,
        files: Option<files::Snapshot>,
        reader: Option<Reader>,
    }

    impl Source {
        fn actions(&self, cx: &App) -> Vec<Action> {
            if let Some(reader) = &self.reader {
                if reader.page.hidden || self.masked != cx.try_global::<gpui::TextPaintMask>().is_some() {
                    return Vec::new();
                }
                if reader.selected.is_some() {
                    return vec![Action::OpenLink];
                }
            }
            #[cfg(feature = "fusion")]
            let capture = crate::macos_capture_feature::current(self.capture_epoch);
            #[cfg(not(feature = "fusion"))]
            let capture = false;
            let mut actions = self.page.actions(&self.row, cx, capture);
            if self.reader.as_ref().is_some_and(|r| !r.allow_pin) {
                actions.retain(|action| *action != Action::Pin);
            }
            if self.link.is_some() && self.masked == cx.try_global::<gpui::TextPaintMask>().is_some() {
                actions.push(Action::OpenLink);
            }
            actions
        }

        fn current(&self, action: Action, window: &Window, cx: &App) -> bool {
            self.actions(cx).contains(&action) && self.bound(window, cx)
        }

        fn bound(&self, window: &Window, cx: &App) -> bool {
            available(window, cx)
                && self.masked == cx.try_global::<gpui::TextPaintMask>().is_some()
                && self.state.upgrade().is_some_and(|state| {
                    state.borrow().as_ref().is_some_and(|pending| {
                        self.row
                            .still_bound(&pending.row, Arc::ptr_eq(&self.ticket, &pending.ticket))
                            && pending.live_row.upgrade().is_some()
                            && match &pending.side {
                                Some(panel) => panel.image_frame(window).is_some(),
                                None => pending.tooltip.is_some_and(|id| id.is_hovered(window)),
                            }
                    })
                })
                && self.page.current(&self.row, cx)
                && self.ticket.current(&self.host)
                && self.reader.as_ref().is_none_or(|r| {
                    self.masked == cx.try_global::<gpui::TextPaintMask>().is_some()
                        && r.document.current(&self.host)
                })
        }
    }

    enum Prepared {
        Copied,
        #[cfg(feature = "fusion")]
        Image(rustshot::macos_pin::PreparedPreviewImage),
        #[cfg(feature = "fusion")]
        Text(Vec<u8>),
    }

    struct Card {
        theme: ThemeTokens,
        caption: String,
        text: String,
        scroll: ScrollHandle,
        styled: Option<rich::RichPreview>,
        image: Option<(Arc<RenderImage>, (u32, u32))>,
        source: Source,
        busy: bool,
        status: Option<&'static str>,
    }

    impl Card {
        fn open_side(
            &self,
            bounds: Bounds<Pixels>,
            previous: Option<side::Previous>,
            window: &Window,
            cx: &App,
        ) -> Result<Option<side::Panel>, ()> {
            let Some((image, size)) = self.image.as_ref() else { return Ok(None) };
            // Never project pixels onto a second surface while masking.
            if self.source.masked {
                return Ok(None);
            }
            let row = &self.source.row;
            let (_, sidebar) = self.source.page.generations(row, cx).ok_or(())?;
            let column = if row.favorite {
                ClipboardColumn::Phrases
            } else {
                ClipboardColumn::History
            };
            let preferred = column.preferred_preview_right(sidebar.is_some());
            side::Panel::open(
                window, bounds, preferred, previous, *size, image, &self.caption,
                &self.actions(cx, false), color(&self.theme.surface).l < 0.5,
            )
        }

        fn advance_side(
            &self,
            owner: &RefCell<Option<Pending>>,
            window: &Window,
            cx: &App,
        ) -> Option<Option<Action>> {
            let (image, _) = self.image.as_ref()?;
            if !available(window, cx)
                || cx.try_global::<gpui::TextPaintMask>().is_some()
                || !self.source.ticket.current(&self.source.host)
                || !self.source.page.current(&self.source.row, cx)
            {
                return None;
            }
            #[cfg(feature = "fusion")]
            if self.source.capture_epoch != crate::macos_capture_feature::epoch() {
                return None;
            }
            let actions = self.actions(cx, false);
            let mut state = owner.borrow_mut();
            let pending = state.as_mut()?;
            if pending.live_row.upgrade().is_none()
                || !self.source.row.still_bound(&pending.row, Arc::ptr_eq(&self.source.ticket, &pending.ticket))
            {
                return None;
            }
            let caption = match self.status {
                Some(status) => status,
                None => self.caption.as_str(),
            };
            let panel = pending.side.as_mut()?;
            let action = panel.tick(window, image, caption, self.busy, &actions);
            if action.is_none() && panel.returned_to_list(window) {
                pending.remember_visible();
            }
            action
        }

        fn new(
            preview: Preview,
            styled: Option<rich::RichPreview>,
            theme: ThemeTokens,
            source: Source,
            cx: &mut Context<Self>,
        ) -> Self {
            if source.files.is_some() {
                cx.on_release(|card, cx| {
                    if let Some(files) = card.source.files.as_mut() {
                        files.clear(cx, None);
                        files.group.retire_hover();
                    }
                }).detach();
            }
            if styled.as_ref().is_some_and(rich::RichPreview::has_images) {
                cx.on_release(|card, cx| {
                    if let Some(styled) = card.styled.as_mut() {
                        styled.release(cx);
                    }
                }).detach();
            }
            match preview {
                Preview::Text(text, count) => Self {
                    theme,
                    caption: if source.files.as_ref().is_some_and(|list| list.entries.iter().any(|e| e.reveal)) {
                        format!("{} · {count} · {}", tr("文件列表", "File list"),
                            tr("右键在 Finder 中显示", "Right-click to show in Finder"))
                    } else if source.row.files.is_some() {
                        format!("{} · {count}", tr("文件列表", "File list"))
                    } else if styled.is_some() {
                        format!("{} · {count}", tr("富文本预览", "Rich text"))
                    } else {
                        format!("{} · {count}", tr("文字预览", "Text preview"))
                    },
                    text,
                    scroll: ScrollHandle::new(),
                    styled,
                    image: None,
                    source,
                    busy: false,
                    status: None,
                },
                Preview::Image(frames, w, h) => {
                    let image = Arc::new(RenderImage::new(frames));
                    cx.on_release(|card, cx| {
                        if let Some((image, _)) = card.image.take() {
                            cx.drop_image(image, None);
                        }
                    })
                    .detach();
                    Self {
                        theme,
                        caption: if image.frame_count() > 1 {
                            format!("GIF · {w} × {h} px")
                        } else {
                            format!("{w} × {h} px")
                        },
                        text: String::new(),
                        scroll: ScrollHandle::new(),
                        styled: None,
                        image: Some((image, (w, h))),
                        source,
                        busy: false,
                        status: None,
                    }
                }
            }
        }

        fn dimensions(window: &Window) -> (f32, f32) {
            let width = (f32::from(window.viewport_size().width) - 32.).clamp(96., 440.);
            let height = (f32::from(window.viewport_size().height) * 0.5 - 64.).clamp(20., 330.);
            (width, height)
        }

        fn table(&self, width: f32) -> Option<&rich::Table> {
            let table = self.styled.as_ref()?.table.as_ref()?;
            (width >= table.rows.first()?.len() as f32 * 28.).then_some(table)
        }

        fn table_view(&self, table: &rich::Table) -> gpui::Div {
            let border = color(&self.theme.border);
            let header = color(&self.theme.hover);
            let mut grid = div()
                .w_full()
                .flex()
                .flex_col()
                .text_size(px(12.))
                .line_height(px(17.))
                .border_l_1()
                .border_t_1()
                .border_color(border);
            for row in &table.rows {
                let mut cells = div().flex().flex_none().w_full();
                for cell in row {
                    cells = cells.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h(px(24.))
                            .overflow_hidden()
                            .px(px(4.))
                            .py(px(3.))
                            .border_r_1()
                            .border_b_1()
                            .border_color(border)
                            .when(cell.header, |cell| {
                                cell.font_weight(gpui::FontWeight::BOLD).bg(header)
                            })
                            .child(cell.text.clone()),
                    );
                }
                grid = grid.child(cells);
            }
            grid
        }

        fn address_preview(&self, window: &Window, cx: &App) -> Option<String> {
            let address = match self.source.link.as_ref() {
                Some(link) => link.address(),
                None => {
                    let reader = self.source.reader.as_ref()?;
                    reader.page.links.get(reader.selected?)?.address()
                }
            };
            if self.source.masked != cx.try_global::<gpui::TextPaintMask>().is_some() {
                return None;
            }
            let (width, height) = Self::dimensions(window);
            let run = gpui::TextRun {
                len: 1,
                font: gpui::font("Menlo"),
                color: color(&self.theme.text).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window.text_system().shape_line("M".into(), px(13.), &[run], None);
            let available = if self.source.reader.as_ref().is_some_and(|r| r.selected.is_some()) {
                (height - 28.).max(20.)
            } else {
                height
            };
            wrap_address(address, width, available, f32::from(line.width))
        }

        fn actions(&self, cx: &App, address_fits: bool) -> Vec<Action> {
            let mut actions = self.source.actions(cx);
            if !address_fits {
                actions.retain(|action| *action != Action::OpenLink);
            }
            // Pinning or editing an animation as a still would lose frames.
            if self
                .image
                .as_ref()
                .is_some_and(|(image, _)| image.frame_count() > 1)
            {
                actions.retain(|action| *action == Action::Copy);
            }
            actions
        }

        fn invoke(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
            let Some(digest) = self.source.digest else {
                return;
            };
            if self.busy
                || !self.actions(cx, self.address_preview(window, cx).is_some()).contains(&action)
                || !self.source.current(action, window, cx)
            {
                return;
            }
            if action == Action::OpenLink {
                let Some(link) = self.source.link.take() else {
                    self.open_selected_address(window, cx);
                    return;
                };
                let result = link.open(&self.source.host);
                self.status = Some(if result.is_ok() {
                    tr("已打开网址", "URL opened")
                } else {
                    tr("无法打开网址", "Could not open URL")
                });
                cx.notify();
                return;
            }
            self.busy = true;
            self.status = Some(tr("处理中…", "Working…"));
            cx.notify();
            let host = self.source.host.clone();
            let ticket = self.source.ticket.clone();
            let row = self.source.row.clone();
            #[cfg(feature = "fusion")]
            let capture_epoch = self.source.capture_epoch;
            cx.spawn_in(window, async move |this, cx| {
                // The card retains just a thumbnail or a bounded text excerpt.
                // Recover the full original and reject edits under the same ID.
                let result: Result<Prepared, String> = if action == Action::Copy {
                    let prepared = cx
                        .background_executor()
                        .spawn(async move {
                            let (id, favorite, image) = row.copy_request();
                            host.prepare_macos_hover_copy(id, favorite, image, digest, &ticket)
                        })
                        .await;
                    // A slow read can outlive a row, a query, or a whole tab.
                    // Recheck the visible owner before handing off the copy.
                    let ready = this
                        .update_in(cx, |this, window, cx| {
                            if this.source.current(action, window, cx) {
                                return true;
                            }
                            this.busy = false;
                            this.status = None;
                            cx.notify();
                            false
                        })
                        .unwrap_or(false);
                    if !ready {
                        return;
                    }
                    cx.background_executor()
                        .spawn(async move { prepared.and_then(|commit| commit()).map(|_| Prepared::Copied) })
                        .await
                } else {
                    #[cfg(not(feature = "fusion"))]
                    { Err(tr("截图不可用", "Capture unavailable").into()) }
                    #[cfg(feature = "fusion")]
                    cx.background_executor()
                        .spawn(async move {
                            if !crate::macos_capture_feature::current(capture_epoch) {
                                return Err(tr("截图不可用", "Capture unavailable").into());
                            }
                            let bytes = host.macos_hover_item(
                                &row.id,
                                row.favorite,
                                row.image,
                                &ticket,
                            )?;
                            if blake3::hash(&bytes) != digest {
                                return Err(tr("内容已变化", "Content changed").into());
                            }
                            if !row.image {
                                return Ok(Prepared::Text(bytes));
                            }
                            rustshot::macos_pin::prepare_preview_image(&bytes)
                                .map(Prepared::Image)
                                .map_err(|_| tr("图片不可用", "Image unavailable").to_string())
                        })
                        .await
                };
                #[cfg(feature = "fusion")]
                if let Ok(Prepared::Image(prepared)) = result {
                    let placement = this.update_in(cx, |card, window, cx| {
                        if !card.source.current(action, window, cx) {
                            card.busy = false;
                            card.status = None;
                            cx.notify();
                            return None;
                        }
                        let owner = card.source.state.upgrade()?;
                        let state = owner.borrow();
                        match &state.as_ref()?.side {
                            Some(panel) => panel.image_frame(window).map(Some),
                            None => Some(None),
                        }
                    }).ok().flatten();
                    // An editor can synchronously make its window key. Do not
                    // hold GPUI window or entity borrows across that callback.
                    let ok = placement.is_some_and(|frame| {
                        crate::macos_capture_feature::current(capture_epoch)
                            && prepared.pin(frame, action == Action::Annotate).is_ok()
                    });
                    let _ = this.update_in(cx, |card, window, cx| {
                        card.busy = false;
                        if ok {
                            if let Some(owner) = card.source.state.upgrade() {
                                owner.borrow_mut().take_if(|p| Arc::ptr_eq(&p.ticket, &card.source.ticket));
                            }
                            window.refresh();
                        } else {
                            card.status = placement.is_some().then(|| tr("操作失败", "Action failed"));
                            cx.notify();
                        }
                    });
                    return;
                }
                let _ = this.update_in(cx, |this, window, cx| {
                    this.busy = false;
                    this.status = None;
                    if !this.source.current(action, window, cx) {
                        cx.notify();
                        return;
                    }
                    let ok = match result {
                        Ok(Prepared::Copied) => action == Action::Copy,
                        #[cfg(feature = "fusion")]
                        Ok(Prepared::Text(bytes)) => action == Action::Pin &&
                            std::str::from_utf8(&bytes).is_ok_and(|text| rustshot::macos_pin::pin_text(text).is_ok()),
                        _ => false,
                    };
                    this.status = Some(match action {
                        _ if !ok => tr("操作失败", "Action failed"),
                        Action::Copy => tr("已复制", "Copied"),
                        Action::Pin => tr("已贴图", "Pinned"),
                        Action::Annotate => tr("已打开标注", "Editor opened"),
                        Action::OpenLink => unreachable!("opened synchronously on click"),
                    });
                    cx.notify();
                });
            })
            .detach();
        }
    }

    #[cfg(feature = "fusion")]
    impl Card {
        fn reveal_file(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
            if self.busy || self.source.masked || !self.source.bound(window, cx) {
                return;
            }
            let Some(files) = self.source.files.as_ref() else { return };
            if !files.entries.get(index).is_some_and(|entry| entry.reveal) {
                return;
            }
            let group = files.group.clone();
            let host = self.source.host.clone();
            self.busy = true;
            self.status = Some(tr("正在 Finder 中定位…", "Showing in Finder…"));
            cx.notify();
            cx.spawn_in(window, async move |this, cx| {
                let worker = group.clone();
                let result = cx.background_executor().spawn(async move {
                    host.macos_hover_reveal_member(&worker, index)
                }).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    if !this.source.files.as_ref().is_some_and(|f| Arc::ptr_eq(&f.group, &group)) {
                        return;
                    }
                    this.busy = false;
                    this.status = None;
                    if this.source.bound(window, cx) && result.is_err() {
                        this.status = Some(tr("文件已变化或无法定位", "File changed or unavailable"));
                    }
                    cx.notify();
                });
            }).detach();
        }

        fn file_current(&self, index: usize, window: &Window, cx: &App) -> bool {
            self.source.files.as_ref()
                .and_then(|files| files.entries.get(index))
                .is_some_and(|entry| entry.kind.is_some())
                && self.source.masked == cx.try_global::<gpui::TextPaintMask>().is_some()
                && self.source.bound(window, cx)
        }

        fn preview_file(
            &mut self,
            index: usize,
            in_window: bool,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if self.busy || !self.file_current(index, window, cx) {
                return;
            }
            let Some(files) = self.source.files.as_mut() else { return };
            let expanded = files.detail.as_ref().is_some_and(|(i, _)| *i == index);
            if in_window && !expanded {
                return;
            }
            if !in_window && expanded {
                files.clear(cx, Some(window));
                self.status = None;
                cx.notify();
                return;
            }
            let group = files.group.clone();
            let host = self.source.host.clone();
            let masked = self.source.masked;
            self.busy = true;
            self.status = Some(tr("正在读取所选文件…", "Reading selected file…"));
            cx.notify();
            cx.spawn_in(window, async move |this, cx| {
                let worker = group.clone();
                let response = cx.background_executor().spawn(async move {
                    files::load(&host, &worker, index, in_window, masked)
                }).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.busy = false;
                    this.status = None;
                    cx.notify();
                    if !this.file_current(index, window, cx) {
                        return;
                    }
                    let Some(files) = this.source.files.as_mut() else { return };
                    if !Arc::ptr_eq(&files.group, &group) {
                        return;
                    }
                    match response {
                        Some(files::Response::Inline(detail)) => {
                            files.clear(cx, Some(window));
                            files.detail = Some((index, detail));
                            this.scroll.scroll_to_top_of_item(index);
                        }
                        Some(files::Response::Window(preview)) => {
                            if preview.open(this.source.capture_epoch).is_err() {
                                this.status = Some(tr("无法打开预览", "Cannot open preview"));
                            }
                        }
                        None => {
                            files.clear(cx, Some(window));
                            this.status = Some(tr("无法预览所选文件", "Cannot preview this file"));
                        }
                    }
                });
            }).detach();
        }

        fn file_rows(
            &self, list: &files::Snapshot, width: f32, height: f32, cx: &mut Context<Self>,
        ) -> Vec<gpui::Div> {
            use cliphost_core::macos_file_preview::Kind;
            let t = &self.theme;
            let hover = color(&t.hover);
            let accent = color(&t.accent);
            let muted = color(&t.text_muted);
            list.entries.iter().enumerate().map(|(index, entry)| {
                let detail = list.detail.as_ref().filter(|(i, _)| *i == index);
                let mut line = div().w_full().flex().items_center().gap(px(5.)).py(px(3.))
                    .child(div().text_color(muted).text_size(px(11.)).child(format!("{}", index+1)))
                    .child(div().flex_1().min_w_0().child(entry.label.clone()));
                if let Some(kind) = entry.kind {
                    let label = match (detail.is_some(), kind) {
                        (true, _) => tr("收起", "Collapse"),
                        (_, Kind::Text) => tr("预览文本", "Text"),
                        (_, Kind::Image) => tr("预览图片", "Image"),
                        (_, Kind::Video) => tr("预览视频…", "Video…"),
                    };
                    line = line.child(
                        div().id(("hover-file", index)).cursor_pointer().rounded_md()
                            .flex_none().text_size(px(12.)).text_color(accent)
                            .px(px(6.)).py(px(2.)).hover(move |s| s.bg(hover))
                            .when(self.busy, |b| b.opacity(0.5))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.preview_file(index, false, window, cx);
                            }))
                            .child(label),
                    );
                }
                if entry.reveal && width >= 210. {
                    line = line.child(
                        div().id(("hover-reveal", index)).cursor_pointer().rounded_md()
                            .flex_none().text_size(px(12.)).text_color(accent)
                            .px(px(6.)).py(px(2.)).hover(move |s| s.bg(hover))
                            .when(self.busy, |b| b.opacity(0.5))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.reveal_file(index, window, cx);
                            }))
                            .child(tr("定位", "Reveal")),
                    );
                }
                let mut row = div().w_full().flex().flex_col().flex_none()
                    .when(entry.reveal, |row| row.on_mouse_down(MouseButton::Right,
                        cx.listener(move |this, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.reveal_file(index, window, cx);
                        })))
                    .child(line);
                if let Some((_, detail)) = detail {
                    let mut panel = div().w_full().px(px(6.)).py(px(4.)).rounded_md().bg(hover);
                    let mut size = String::new();
                    let content = match detail {
                        files::Detail::Text(text, count) => {
                            if *count > HOVER_TEXT_LIMIT {
                                size = format!("{HOVER_TEXT_LIMIT}/{count}");
                            }
                            div().w_full().child(text.clone()).into_any_element()
                        }
                        files::Detail::Image(image, ratio) => {
                            let w = (width - 12.).max(1.);
                            img(image.clone()).w(px(w)).h(px((height - 65.).max(40.).min(w / ratio)))
                                .object_fit(ObjectFit::Contain).id(("file-preview", image.id.0))
                                .into_any_element()
                        }
                    };
                    panel = panel.child(div().w_full().flex().items_center().pb(px(4.))
                        .child(div().flex_1().text_color(muted).text_size(px(11.)).child(size))
                        .child(div().id(("hover-file-window", index)).cursor_pointer().text_color(accent)
                            .text_size(px(12.)).when(self.busy, |b| b.opacity(0.5))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.preview_file(index, true, window, cx);
                            }))
                            .child(tr("在窗口中查看…", "View in window…"))))
                        .child(content);
                    row = row.child(panel);
                }
                row
            }).collect()
        }
    }

    include!("macos_hover_reader.rs");

    impl Render for Card {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            if self.source.masked != cx.try_global::<gpui::TextPaintMask>().is_some()
            {
                return div();
            }
            let (width, height) = Self::dimensions(window);
            let t = &self.theme;
            let reader_epoch = self.reader_epoch();
            let controls = self.page_controls(cx);
            let fixed_height = controls.is_some();
            let height = if fixed_height { (height - 28.).max(20.) } else { height };
            let address = self.address_preview(window, cx);
            let table = self.table(width);
            let actions = self.actions(cx, address.is_some());
            let toolbar = div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(3.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .text_size(px(11.))
                        .line_height(px(16.))
                        .text_color(color(&t.text_muted))
                        .child(
                            self.status
                                .map(str::to_owned)
                                .unwrap_or_else(|| match table {
                                    Some(table) => format!(
                                        "{} · {} × {}",
                                        tr("表格", "Table"),
                                        table.rows.len(),
                                        table.rows[0].len(),
                                    ),
                                    None => self.caption.clone(),
                                }),
                        ),
                )
                .children(actions.into_iter().map(|action| {
                    let (id, label) = match action {
                        Action::Copy if !self.source.row.image => {
                            ("hover-copy", tr("复制文字", "Copy Text"))
                        }
                        Action::Copy => ("hover-copy", tr("复制", "Copy")),
                        Action::Pin => ("hover-pin", tr("贴图", "Pin")),
                        Action::Annotate => ("hover-annotate", tr("标注", "Annotate")),
                        Action::OpenLink => ("hover-open-link", tr("打开网址", "Open URL")),
                    };
                    let hover = color(&t.hover);
                    div()
                        .id(id)
                        .flex_none()
                        .px(px(7.))
                        .py(px(4.))
                        .rounded_md()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(color(&t.accent))
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .when(self.busy, |button| button.opacity(0.5))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            if this.reader_epoch() == reader_epoch {
                                this.invoke(action, window, cx);
                            }
                        }))
                        .child(label)
                }));
            let card = div()
                .block_mouse_except_scroll()
                .on_any_mouse_down(|_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_move(|_, _, cx| cx.stop_propagation())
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
                .child(toolbar)
                .children(controls);
            if let Some((image, (w, h))) = &self.image {
                let ratio = *w as f32 / *h as f32;
                card.child(
                    img(image.clone())
                        .w(px(width))
                        .h(px(height.min(width / ratio)))
                        .object_fit(ObjectFit::Contain)
                        .id(("hover-media", image.id.0)),
                )
            } else {
                let body = div()
                    .w_full()
                    .text_size(px(13.))
                    .line_height(px(19.))
                    .text_color(color(&t.text));
                if let Some(address) = address {
                    // Navigation requires the entire destination in one viewport.
                    return card.child(body.font_family("Menlo").whitespace_nowrap()
                        .when(fixed_height, |element| element.h(px(height))).child(address));
                }
                if self.source.reader.as_ref().is_some_and(|r| r.selected.is_some()) {
                    return card.child(body.h(px(height)).child(tr(
                        "放大窗口以查看完整网址。", "Enlarge the window to see the full URL."
                    )));
                }
                let content = if let Some(table) = table {
                    body.child(self.table_view(table))
                } else if let Some(styled) = self.styled.as_ref().filter(|s| s.table.is_none()) {
                    body.child(styled.view(color(&t.surface).l < 0.5, width))
                } else {
                    self.plain_body(body, cx)
                };
                let viewport = div()
                    .id("mac-hover-body")
                    .w_full()
                    .when(fixed_height, |element| element.h(px(height)))
                    .max_h(px(height))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll);
                #[cfg(feature = "fusion")]
                let viewport = if let Some(files) = self.source.files.as_ref() {
                    // Keep the anchor on the same side of the row when an
                    // inline detail expands under the pointer.
                    viewport.h(px(height)).text_size(px(13.)).line_height(px(19.)).text_color(color(&t.text))
                        .children(self.file_rows(files, width, height, cx))
                } else {
                    viewport.child(content)
                };
                #[cfg(not(feature = "fusion"))]
                let viewport = viewport.child(content);
                let scroll = self.scroll.clone();
                let thumb = scroll.clone();
                let ink = color(&t.text_muted).opacity(0.6);
                card.child(
                    div()
                        .relative()
                        .w_full()
                        // The inner scroll surface handles this event first. Keep
                        // its wheel and momentum off the list even at either end.
                        // Short previews, the toolbar and images pass through.
                        .on_scroll_wheel(move |_, _, cx| {
                            if scroll.max_offset().height > px(0.) {
                                cx.stop_propagation();
                            }
                        })
                        .child(viewport)
                        .child(
                            canvas(
                                |_, _, _| (),
                                move |mut bounds, _, window, _| {
                                    if let Some((top, length)) = text_thumb(
                                        bounds.size.height.into(),
                                        thumb.max_offset().height.into(),
                                        thumb.offset().y.into(),
                                    ) {
                                        bounds.origin.y += px(top);
                                        bounds.size.height = px(length);
                                        window.paint_quad(gpui::fill(bounds, ink).corner_radii(px(1.5)));
                                    }
                                },
                            )
                            .absolute()
                            .right(px(-5.))
                            .top_0()
                            .bottom_0()
                            .w(px(3.)),
                        ),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};

    fn synthetic_row() -> Row {
        Row {
            id: "hovered".into(),
            favorite: false,
            image: true,
            rich: false,
            files: None,
            index: 3,
            generation: 7,
            session: 11,
        }
    }

    #[test]
    fn macos_hover_switch_expires_on_session_mask_capture_and_column_changes() {
        use crate::hover::{HOVER_DELAY, WARM_GRACE};
        use std::time::{Duration, Instant};

        let mut switch = Switch::default();
        let t = Instant::now();
        let current = HoverSession {
            presentation: (42, 5, 6, true),
            session: 8,
            generations: (10, Some(11)),
            masked: false,
            capture_epoch: 1,
        };
        assert_eq!(switch.next(current, None, t).0, HOVER_DELAY);
        // Inline text has no saved geometry, but is still a visible preview.
        switch.leave(current, t, None);
        assert_eq!(switch.next(current, None, t + WARM_GRACE).0, Duration::ZERO);
        for stale in [
            HoverSession { presentation: (42, 5, 7, true), ..current },
            HoverSession { session: 9, ..current },
            HoverSession { generations: (12, Some(11)), ..current },
            HoverSession { generations: (10, Some(12)), ..current },
            HoverSession { generations: (10, None), ..current },
            HoverSession { masked: true, ..current },
            HoverSession { capture_epoch: 3, ..current },
        ] {
            assert_eq!(switch.next(stale, None, t).0, HOVER_DELAY);
        }
        assert_eq!(switch.next(current, None, t + HOVER_DELAY).0, HOVER_DELAY);
    }

    #[test]
    fn macos_capture_feature_hover_keeps_copy_for_history_and_favorites() {
        let mut row = synthetic_row();
        for favorite in [false, true] {
            row.favorite = favorite;
            for image in [false, true] {
                row.image = image;
                assert_eq!(row.actions(false, true, true), [Action::Copy]);
                assert_eq!(row.copy_request(), ("hovered", favorite, image));
            }
        }
    }

    #[test]
    fn macos_hover_tools_use_the_original_id_and_respect_image_and_build_settings() {
        use Action::*;
        let mut row = synthetic_row();
        assert_eq!(row.actions(true, true, true), [Copy, Pin, Annotate]);
        assert_eq!(row.actions(true, false, true), [Copy, Annotate]);
        assert_eq!(row.actions(true, true, false), [Copy, Pin]);
        assert_eq!(row.actions(false, true, true), [Copy]);
        assert_eq!(row.copy_request(), ("hovered", false, true));
        row.favorite = true;
        assert_eq!(row.copy_request(), ("hovered", true, true));
        row.image = false;
        assert_eq!(row.copy_request(), ("hovered", true, false));
        assert_eq!(row.actions(true, true, true), [Copy, Pin]);
    }

    #[test]
    fn macos_hover_link_only_offers_the_entire_visible_plain_address() {
        let url = "https://a.invalid/ok";
        let candidate = |kind, body| {
            project(
                RowHoverInput {
                    id: "item",
                    kind,
                    title: url,
                    summary: body,
                    display_text: body,
                    file_paths: &[],
                    im_rich_segments: &[],
                },
                RowHoverSource::History,
                Some(20),
                true,
                0,
                (0, 1, 2),
                false,
            )
        };
        assert!(candidate("TextClipItem", "title only").is_none());
        for kind in ["TextClipItem", "LinkClipItem"] {
            let row = candidate(kind, url).unwrap();
            assert!(row.link_body(url, url.len()));
            assert!(!row.link_body(url, url.len() + 1));
            let secret = "https://a.invalid/?token=test";
            assert!(!row.link_body(secret, secret.len()));
        }
        for kind in ["ImageClipItem", "HtmlClipItem", "QQRichTextItem"] {
            assert!(!candidate(kind, url).unwrap().link_body(url, url.len()));
        }
        let mut row = synthetic_row();
        row.image = false;
        row.files = FileList::new(1, &[url.into()]);
        assert!(!row.link_body(url, url.len()));

        let long = format!("{url}/{}", "a".repeat(32));
        let visible = wrap_address(&long, 220., 38., 8.).unwrap();
        assert_eq!(visible.lines().count(), 2);
        assert_eq!(visible.replace('\n', ""), long);
        assert!(wrap_address(&long, 220., 37., 8.).is_none());
        assert!(wrap_address(url, 160., 100., 8.).is_none());
        assert!(wrap_address(url, 220., 38., f32::NAN).is_none());
    }

    #[test]
    fn macos_hover_retired_ticket_or_recycled_row_rejects_toolbar_actions() {
        let original = synthetic_row();
        assert!(original.still_bound(&synthetic_row(), true));
        assert!(!original.still_bound(&synthetic_row(), false));
        for stale in [
            Row {
                id: "different".into(),
                ..synthetic_row()
            },
            Row {
                index: 6,
                ..synthetic_row()
            },
            Row {
                generation: 8,
                ..synthetic_row()
            },
            Row {
                session: 12,
                ..synthetic_row()
            },
            Row {
                favorite: true,
                ..synthetic_row()
            },
            Row {
                image: false,
                ..synthetic_row()
            },
        ] {
            assert!(!original.still_bound(&stale, true));
        }
    }

    #[test]
    fn macos_hover_preview_bridges_the_gap_above_or_below_the_pointer() {
        let card = Some(Bounds::new(
            gpui::point(px(8.), px(120.)),
            gpui::size(px(240.), px(80.)),
        ));
        for y in [119., 120., 140., 200., 201.] {
            assert!(over_card(card, gpui::point(px(180.), px(y))));
        }
        assert!(!over_card(card, gpui::point(px(180.), px(210.))));
        assert!(!over_card(card, gpui::point(px(255.), px(140.))));
        assert!(!over_card(None, gpui::point(px(180.), px(140.))));
    }

    #[test]
    fn macos_hover_panel_includes_short_text_and_preserves_favorite_identity() {
        let tile = |kind, images, compact| {
            project(
                RowHoverInput {
                    id: "panel-a",
                    kind,
                    title: "同名条目",
                    summary: "蓝色",
                    display_text: "蓝色",
                    file_paths: &[],
                    im_rich_segments: &[],
                },
                RowHoverSource::Favorite,
                Some(2),
                images,
                0,
                (7, 11, 31),
                compact,
            )
        };
        assert!(tile("Text", true, false).is_none());
        let text = tile("Text", true, true).unwrap();
        assert_eq!(text.copy_request(), ("panel-a", true, false));
        assert_eq!((text.index, text.generation, text.session), (7, 11, 31));
        assert!(tile("Image", false, true).is_none());
        assert!(tile("Image", true, true).unwrap().image);
        assert!(tile("Html", false, true).unwrap().rich);
        assert!(tile("Cmd", true, true).is_none());
        assert!(tile("Favorite", true, true).is_none());
    }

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
                0,
                (1, generation, 9),
                false,
            )
        };
        for (source, image, text) in [
            (RowHoverSource::History, "ImageClipItem", "TextClipItem"),
            (RowHoverSource::Favorite, "Image", "Text"),
        ] {
            let row = candidate(source, image, 0, true, 1).unwrap();
            assert_eq!(row.favorite, source == RowHoverSource::Favorite);
            assert!(row.image);
            assert_ne!(Some(row), candidate(source, image, 0, true, 2));
            assert!(candidate(source, image, 0, false, 1).is_none());
            assert!(!candidate(source, text, 300, false, 1).unwrap().image);
            assert!(candidate(source, text, 5, true, 1).is_none());
            assert!(candidate(source, "HtmlClipItem", 5, true, 1).unwrap().rich);
            assert!(candidate(source, "Html", 5, true, 1).unwrap().rich);
            for kind in ["Directory", "File", "FileClipItem", "ActionClipItem"] {
                assert!(candidate(source, kind, 500, true, 1).is_none());
            }
        }
    }

    #[test]
    fn macos_hover_scroll_checks_the_whole_cut_line_before_masking() {
        let ordinary = "第🦀行\n".repeat(1000);
        let cut = "🦀".repeat(HOVER_TEXT_LIMIT - 8);
        let sensitive = format!("{cut}\nnpm_examplevalue\n{}", "末".repeat(500));
        for rich in [false, true] {
            assert!(mask_allows_preview(&ordinary, rich));
            assert!(mask_allows_preview(&"字".repeat(3000), rich));
            assert!(!mask_allows_preview(&sensitive, rich));
            assert!(!mask_allows_preview(&format!("password=1234\n{ordinary}"), rich));
            assert!(!mask_allows_preview(&"🦀".repeat(5000), rich));
        }
        assert!(!mask_allows_preview("password=1234", true));
    }

    #[test]
    fn macos_hover_scroll_indicator_clamps_overscroll_and_hides_for_short_text() {
        assert_eq!(text_thumb(120., 0., 0.), None);
        assert_eq!(text_thumb(120., 120., 5.), Some((0., 60.)));
        assert_eq!(text_thumb(120., 120., -60.), Some((30., 60.)));
        assert_eq!(text_thumb(120., 120., -300.), Some((60., 60.)));
        assert_eq!(text_thumb(120., 50_000., -50_000.), Some((104., 16.)));
        assert_eq!(text_thumb(0., 30., 0.), None);
        assert_eq!(text_thumb(120., 120., f32::NAN), None);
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
        let Some(Preview::Image(frames, width, height)) = decode(bytes.into_inner(), true) else {
            panic!()
        };
        let scaled = frames[0].buffer();
        assert_eq!((width, height), (1920, 8));
        assert_eq!(scaled.dimensions(), (960, 4));
        assert_eq!(scaled.get_pixel(0, 0).0, [99, 42, 11, 200]);
        assert!(decode(b"invalid".to_vec(), true).is_none());
    }

    #[test]
    fn macos_quick_gif_budget_caps_retained_pixels_and_source_work() {
        use GifMode::*;
        assert_eq!(gif_plan(1000, 800, 51, Quick), Some((640, 512, 1)));
        assert_eq!(gif_plan(16, 8, 61, Quick), Some((16, 8, 1)));
        assert_eq!(gif_plan(16, 8, 61, Hover), Some((16, 8, 61)));
        assert_eq!(gif_plan(16, 8, 60, Still), Some((16, 8, 1)));
        let (w, h, count) = gif_plan(824, 800, 60, Quick).unwrap();
        assert_eq!(count, 60);
        assert!(w <= 640 && h <= 640 && w > h && h > 0);
        assert!(w as usize * h as usize * 4 * count <= 12 * 1024 * 1024);
        for (w, h, frames) in [(0, 1, 2), (1, 1, 0), (1, 1, 1025), (8000, 4000, 6)] {
            assert!(gif_plan(w, h, frames, Quick).is_none());
        }
    }

    #[test]
    fn macos_hover_rotates_exif_and_preserves_gif_timing_and_color() {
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
                    encoder
                        .encode_frame(image::Frame::from_parts(
                            pixels,
                            0,
                            0,
                            image::Delay::from_numer_denom_ms(60 + n as u32 * 20, 1),
                        ))
                        .unwrap();
                }
            }
            let Some(Preview::Image(frames, 2, 2)) = decode(gif.clone(), true) else {
                panic!()
            };
            let image = gpui::RenderImage::new(frames);
            assert_eq!(image.frame_count(), count as usize);
            for i in 0..image.frame_count() {
                assert_eq!(&image.as_bytes(i).unwrap()[..4], &[80, 20, i as u8, 255]);
                assert_eq!(
                    std::time::Duration::from(image.delay(i)).as_millis(),
                    60 + i as u128 * 20
                );
            }
            let quick = quick_thumbnail(gif.clone()).unwrap();
            let still = image::load_from_memory(&quick).unwrap().into_rgba8();
            assert_eq!(still.get_pixel(0, 0).0, [0, 20, 80, 255]);
            gif.pop();
            assert!(decode(gif, true).is_none());
        }
    }

    #[test]
    fn macos_hover_file_names_are_inert_bounded_and_do_not_change_text_actions() {
        let paths = vec!["/a/one.mov".into(), "/b/伪\n行\u{202e}.jpg".into()];
        let row = |kind, source| {
            project(
                RowHoverInput {
                    id: "row",
                    kind,
                    title: "",
                    display_text: "",
                    summary: "",
                    file_paths: &paths,
                    im_rich_segments: &[],
                },
                source,
                None,
                false,
                12,
                (0, 2, 3),
                false,
            )
            .unwrap()
        };
        for (kind, source) in [
            ("FileClipItem", RowHoverSource::History),
            ("File", RowHoverSource::Favorite),
        ] {
            let entry = row(kind, source);
            assert!(entry.actions(true, true, true).is_empty());
            assert_eq!(
                &*entry.files.unwrap().visible,
                "1  one.mov\n2  伪�行�.jpg\n… +10"
            );
        }
        let link = row("LinkClipItem", RowHoverSource::History);
        assert!(link.files.is_none());
        assert_eq!(link.actions(true, true, true), [Action::Copy, Action::Pin]);
        assert!(FileList::new(1, &[]).is_none());
        let many = FileList::new(50, &vec!["x".repeat(400); 50]).unwrap();
        assert_eq!(many.visible.lines().count(), 9);
        assert!(many.visible.ends_with("… +42"));
        assert!(many.visible.len() < 2048);
        let filtered = FileList::new(3, &[format!("/Users/test/{}password=abc123.md", " ".repeat(240))]).unwrap();
        assert_ne!(filtered.fallback(true), filtered.fallback(false));
        assert_eq!(filtered.fallback(true), cliphost_core::i18n::tr("已遮挡", "Masked"));
    }
}
