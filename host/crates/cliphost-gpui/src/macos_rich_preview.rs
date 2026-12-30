//! Inert display runs for both Mac previews. Only checked text, styles and
//! bounded thumbnail pixels can leave the worker. No URLs or file access.
use crate::overlay::html::{
    decode_embedded_image, parse_html_preview_with_limits, HtmlBlock, HtmlCell, HtmlColor, HtmlImage,
    HtmlImageSource, HtmlInline, HtmlListMarker, HtmlPreviewLimits, HtmlTable, HtmlTextStyle,
};
use serde::Serialize;

const BOLD: u8 = 1;
const ITALIC: u8 = 2;
const UNDERLINE: u8 = 4;
const STRIKE: u8 = 8;
const MAX_RUNS: usize = 256;
const MAX_ROWS: usize = 64;
const MAX_COLUMNS: usize = 8;
const MAX_CELLS: usize = 128;
const MAX_CELL_CHARS: usize = 512;
const MAX_IMAGES: usize = 4;
const MAX_MARKUP: usize = 64 * 1024;
const MAX_HTML: usize = 1024 * 1024;

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
struct Run {
    text: String,
    flags: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    colors: Option<[u32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    image: Option<Picture>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Picture {
    width: u32,
    height: u32,
    #[serde(skip)]
    pixels: image::RgbaImage,
    #[serde(skip)]
    render: Option<std::sync::Arc<gpui::RenderImage>>,
}

#[derive(Debug, Default)]
pub(super) struct RichPreview {
    runs: Vec<Run>,
    pub(super) table: Option<Table>,
}

#[derive(Debug, Serialize)]
pub(super) struct Table {
    pub(super) rows: Vec<Vec<TableCell>>,
}

#[derive(Debug, Serialize)]
pub(super) struct TableCell {
    pub(super) text: String,
    pub(super) header: bool,
}

// Do not promote a zero-sized or CSS-dependent image to its natural size.
// Match the shared parser's pixel lengths and reject ambiguous dimensions.
fn pixel_length(value: &str) -> bool {
    let value = value.trim();
    let number = value.strip_suffix("px").unwrap_or(value);
    number.parse::<f32>().is_ok_and(|n| (1.0..=8192.0).contains(&n))
}

fn visible_style(css: &str) -> bool {
    let css = css.to_ascii_lowercase();
    if css.contains("/*") || css.contains('\\') || css.contains("url(") {
        return false;
    }
    css.split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .all(|declaration| {
            let Some((key, value)) = declaration.split_once(':') else {
                return false;
            };
            let value = value.trim();
            match key.trim() {
                "width" | "height" => pixel_length(value),
                "display" => matches!(value, "block" | "inline" | "inline-block"),
                "visibility" => value == "visible",
                "font" | "font-family" | "font-style" | "font-weight" | "font-size" | "color"
                | "background-color" | "text-decoration" | "text-align" | "white-space"
                | "vertical-align" | "line-height" | "border" | "border-radius" => true,
                _ => false,
            }
        })
}

// The shared inert parser drops scripts and resource references. A grid is
// positional. For pictures we also reject markup that can hide another image
// or switch its source using CSS or an alternate resource.
fn static_markup(html: &str, grid: bool) -> bool {
    use html5ever::{
        tendril::StrTendril,
        tokenizer::{BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer},
    };
    use std::cell::Cell;

    struct Guard {
        grid: bool,
        safe: Cell<bool>,
    }
    impl TokenSink for Guard {
        type Handle = ();
        fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
            if let Token::TagToken(tag) = token {
                if tag.kind == TagKind::StartTag {
                    let name = tag.name.as_ref();
                    let picture = !self.grid && name == "img";
                    let active = matches!(
                        name,
                        "script"
                            | "iframe"
                            | "object"
                            | "embed"
                            | "svg"
                            | "canvas"
                            | "video"
                            | "audio"
                            | "input"
                            | "form"
                            | "template"
                            | "caption"
                    ) || (self.grid && name == "img")
                        || (!self.grid
                            && matches!(
                                name,
                                "style"
                                    | "link"
                                    | "picture"
                                    | "source"
                                    | "noscript"
                                    | "details"
                                    | "dialog"
                                    | "select"
                                    | "datalist"
                            ));
                    if active
                        || tag.attrs.iter().any(|attr| {
                            let key = attr.name.local.as_ref();
                            matches!(key, "href" | "hidden" | "srcset" | "background")
                                || (key == "src" && !picture)
                                || (!self.grid
                                    && (matches!(key, "aria-hidden" | "popover")
                                        || (picture
                                            && matches!(key, "height" | "width")
                                            && !pixel_length(&attr.value))))
                                || key.starts_with("on")
                                || (matches!(key, "colspan" | "rowspan") && &*attr.value != "1")
                                || (key == "style"
                                    && if self.grid {
                                        let css =
                                            attr.value.to_ascii_lowercase().replace(char::is_whitespace, "");
                                        css.contains("url(")
                                            || css.contains("display:none")
                                            || css.contains("visibility:hidden")
                                    } else {
                                        !visible_style(&attr.value)
                                    })
                        })
                    {
                        self.safe.set(false);
                    }
                }
            }
            TokenSinkResult::Continue
        }
    }
    let tokenizer = Tokenizer::new(
        Guard {
            grid,
            safe: Cell::new(true),
        },
        Default::default(),
    );
    let input = BufferQueue::default();
    input.push_back(StrTendril::from(html));
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    tokenizer.sink.safe.get()
}

fn cell_text(cell: &HtmlCell) -> Option<(String, bool)> {
    if cell.column_span != 1 || cell.row_span != 1 {
        return None;
    }
    let mut text = String::new();
    let mut bold = true;
    for (i, block) in cell.blocks.iter().enumerate() {
        let (HtmlBlock::Paragraph(p) | HtmlBlock::Preformatted(p)) = block else {
            return None;
        };
        if p.marker.is_some() {
            return None;
        }
        if i != 0 {
            text.push('\n');
        }
        for inline in &p.inlines {
            match inline {
                HtmlInline::Text(run) => {
                    bold &= run.style.font_weight >= 600;
                    text.push_str(&run.text);
                }
                HtmlInline::LineBreak => text.push('\n'),
                HtmlInline::Image(_) => return None,
            }
        }
    }
    let header = cell.header || (bold && !text.is_empty());
    Some((text, header))
}

impl Table {
    fn project(table: &HtmlTable, body: &str) -> Option<Self> {
        let columns = table.rows.first()?.len();
        let count = table.rows.len();
        if !(1..=MAX_COLUMNS).contains(&columns)
            || count > MAX_ROWS
            || !(2..=MAX_CELLS).contains(&(columns * count))
        {
            return None;
        }
        // Compare each cell, including the empty ones. Collapsing whitespace
        // over the whole string could move a price under a different heading.
        let body = body.replace("\r\n", "\n").replace('\r', "\n");
        let mut chars = body.chars().peekable();
        let mut rows: Vec<Vec<TableCell>> = Vec::with_capacity(count);
        for (y, source) in table.rows.iter().enumerate() {
            if source.len() != columns {
                return None;
            }
            let mut row: Vec<TableCell> = Vec::with_capacity(columns);
            for (x, cell) in source.iter().enumerate() {
                let (html, header) = cell_text(cell)?;
                let mut text = String::new();
                if chars.next_if_eq(&'"').is_some() {
                    // Excel quotes multi-line cells and doubles literal quotes.
                    loop {
                        let ch = chars.next()?;
                        if ch == '"' && chars.next_if_eq(&'"').is_none() {
                            break;
                        }
                        text.push(ch);
                    }
                } else {
                    while let Some(ch) = chars.next_if(|&ch| ch != '\t' && ch != '\n') {
                        text.push(ch);
                    }
                }
                if x + 1 < columns {
                    chars.next_if_eq(&'\t')?;
                } else if y + 1 < count {
                    chars.next_if_eq(&'\n')?;
                }
                // A label and its value can be separated by a column or
                // row boundary instead of punctuation in the clipboard.
                let sensitive = |label: &TableCell| {
                    !text.is_empty()
                        && !label.text.is_empty()
                        && crate::sensitive_text::contains_sensitive_text(&format!("{}: {text}", label.text))
                };
                if (text != html && !(text.is_empty() && html == "\u{a0}"))
                    || text.chars().nth(MAX_CELL_CHARS).is_some()
                    || text.chars().any(|ch| {
                        (ch.is_control() && ch != '\n')
                            || matches!(ch, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                    })
                    || crate::sensitive_text::contains_sensitive_text(&text)
                    || row.last().is_some_and(sensitive)
                    || rows.first().is_some_and(|heading| sensitive(&heading[x]))
                {
                    return None;
                }
                row.push(TableCell { text, header });
            }
            rows.push(row);
        }
        // A single trailing record separator is normal for a spreadsheet.
        let _ = chars.next_if_eq(&'\n');
        chars.next().is_none().then_some(Self { rows })
    }
}

// Preserve hues while keeping pale source text readable on light surfaces
// and dark source text legible on dark ones. Never render invisible ink.
fn colors(color: HtmlColor) -> Option<[u32; 2]> {
    if color.alpha != 255 {
        return None;
    }
    let channels = [color.red, color.green, color.blue].map(u32::from);
    let [r, g, b] = channels;
    let luma = (299 * r + 587 * g + 114 * b) / 1000;
    let pack = |[r, g, b]: [u32; 3]| (r << 16) | (g << 8) | b;
    let light = channels.map(|v| v * 108 / luma.max(108));
    let dark = channels.map(|v| 255 - (255 - v) * 91 / (255 - luma).max(91));
    Some([pack(light), pack(dark)])
}

fn normalized(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Picture {
    fn decode(image: &HtmlImage, budget: &mut u64) -> Option<Self> {
        use image::{ImageDecoder, ImageFormat};
        use std::io::Cursor;
        let HtmlImageSource::EmbeddedData { uri, mime } = &image.source else {
            return None;
        };
        let metadata = uri.get(5..)?.split_once(',')?.0;
        if !metadata.eq_ignore_ascii_case(mime) && !metadata.eq_ignore_ascii_case(&format!("{mime};base64")) {
            return None;
        }
        let format = match mime.as_str() {
            "image/png" => ImageFormat::Png,
            "image/jpeg" => ImageFormat::Jpeg,
            _ => return None,
        };
        let (bytes, _) = decode_embedded_image(&image.source)?;
        if image::guess_format(&bytes).ok()? != format {
            return None;
        }
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(48 * 1024 * 1024);
        fn read(
            decoder: impl ImageDecoder,
            limits: image::Limits,
            budget: &mut u64,
        ) -> Option<image::DynamicImage> {
            let (w, h) = decoder.dimensions();
            *budget = budget.checked_sub(u64::from(w) * u64::from(h))?;
            super::oriented(decoder, limits)
        }
        let input = Cursor::new(bytes.as_slice());
        let raster = match format {
            ImageFormat::Png => {
                let decoder = image::codecs::png::PngDecoder::with_limits(input, limits.clone()).ok()?;
                if decoder.is_apng().ok()? {
                    return None;
                }
                read(decoder, limits, budget)?
            }
            ImageFormat::Jpeg => {
                let mut reader = image::ImageReader::with_format(input, format);
                reader.limits(limits.clone());
                read(reader.into_decoder().ok()?, limits, budget)?
            }
            _ => return None,
        };
        // Never magnify tiny source pixels or stretch a thumbnail. Surface
        // dimensions are constrained again when the user narrows the pane.
        let bound = |value: Option<f32>, max: u32| value.map_or(max, |n| (n.round() as u32).clamp(1, max));
        let w = bound(image.width_px, 320);
        let h = bound(image.height_px, 240);
        let pixels = if raster.width() > w || raster.height() > h {
            raster.thumbnail(w, h).into_rgba8()
        } else {
            raster.into_rgba8()
        };
        Some(Self {
            width: pixels.width(),
            height: pixels.height(),
            pixels,
            render: None,
        })
    }
}

impl RichPreview {
    fn append(&mut self, text: &str, style: &HtmlTextStyle) -> Option<()> {
        if text.is_empty() {
            return Some(());
        }
        let flags = u8::from(style.font_weight >= 600) * BOLD
            | u8::from(style.italic) * ITALIC
            | u8::from(style.underline) * UNDERLINE
            | u8::from(style.strikethrough) * STRIKE;
        let colors = style.color.and_then(colors);
        if let Some(run) = self.runs.last_mut() {
            if !run.text.is_empty() && run.flags == flags && run.colors == colors {
                run.text.push_str(text);
                return Some(());
            }
        }
        if self.runs.len() >= MAX_RUNS {
            return None;
        }
        self.runs.push(Run {
            text: text.to_owned(),
            flags,
            colors,
            image: None,
        });
        Some(())
    }

    /// Compare the projection with the *entire* authorized plain body.
    /// A mismatched HTML alternative must not reveal a different message.
    pub(super) fn project(html: &str, body: &str, limit: usize, masked: bool) -> Option<Self> {
        if html.len() > MAX_HTML
            || (masked && html.len() > MAX_MARKUP)
            || html.contains('\0')
            || body.trim().is_empty()
            || body.chars().nth(limit).is_some()
            || crate::sensitive_text::contains_sensitive_text(body)
            || (cliphost_core::cf_html::looks_like_complete_format(html)
                && cliphost_core::cf_html::fragment_range(html).is_none())
        {
            return None;
        }
        let preview = parse_html_preview_with_limits(
            html,
            &HtmlPreviewLimits {
                max_input_bytes: MAX_HTML,
                max_nodes: 2048,
                max_depth: 48,
                max_text_chars: limit,
                max_blocks: MAX_CELLS + 1, // Include the table block itself.
                // A text mask cannot cover sensitive information in pixels.
                max_images: if masked { 0 } else { MAX_IMAGES },
            },
        );
        if preview.truncated || preview.blocks.len() > 128 {
            return None;
        }
        if let [HtmlBlock::Table(table)] = preview.blocks.as_slice() {
            if html.len() > MAX_MARKUP || !static_markup(html, true) {
                return None;
            }
            return Some(Self {
                table: Some(Table::project(table, body)?),
                runs: Vec::new(),
            });
        }
        let mut out = Self::default();
        let mut pictures = Vec::new();
        let mut markup = html.len();
        let mut unmarked = String::new();
        let default = HtmlTextStyle::default();
        for (index, block) in preview.blocks.iter().enumerate() {
            let para = match block {
                HtmlBlock::Paragraph(p) | HtmlBlock::Preformatted(p) => p,
                HtmlBlock::Table(_) | HtmlBlock::Rule => return None,
            };
            if index > 0 {
                out.append("\n", &default)?;
                unmarked.push('\n');
            }
            if let Some(marker) = &para.marker {
                out.append(&"  ".repeat(para.indent.min(6)), &default)?;
                match marker {
                    HtmlListMarker::Ordered(n) => out.append(&format!("{n}. "), &default)?,
                    HtmlListMarker::Unordered => out.append("• ", &default)?,
                }
            }
            for inline in &para.inlines {
                let (text, style) = match inline {
                    HtmlInline::Text(run) => (run.text.as_str(), &run.style),
                    HtmlInline::LineBreak => ("\n", &default),
                    HtmlInline::Image(image) => {
                        let HtmlImageSource::EmbeddedData { uri, .. } = &image.source else {
                            return None;
                        };
                        if masked || pictures.len() >= MAX_IMAGES || out.runs.len() >= MAX_RUNS {
                            return None;
                        }
                        markup = markup.checked_sub(uri.len())?;
                        pictures.push((out.runs.len(), image));
                        out.runs.push(Run::default());
                        unmarked.push('\u{fffc}');
                        continue;
                    }
                };
                out.append(text, style)?;
                unmarked.push_str(text);
            }
        }
        let shown = out.runs.iter().map(|run| run.text.as_str()).collect::<String>();
        let expected = normalized(body);
        if markup > MAX_MARKUP
            || shown.chars().nth(limit.saturating_sub(pictures.len())).is_some()
            || shown
                .chars()
                .any(|ch| ch.is_control() && !matches!(ch, '\t' | '\r' | '\n'))
            || (normalized(&unmarked) != expected
                && normalized(&shown) != expected
                && (pictures.is_empty() || normalized(&unmarked.replace('\u{fffc}', "")) != expected))
            || crate::sensitive_text::contains_sensitive_text(&shown)
        {
            return None;
        }
        if !pictures.is_empty() {
            if !static_markup(html, false) {
                return None;
            }
            // Decode only after the whole document and plain alternative agree.
            let mut pixels = 4_000_000;
            for (index, image) in pictures {
                out.runs[index].image = Some(Picture::decode(image, &mut pixels)?);
            }
        }
        Some(out)
    }

    pub(super) fn has_images(&self) -> bool {
        self.runs.iter().any(|run| run.image.is_some())
    }

    #[cfg(any(all(target_os = "macos", feature = "fusion"), test))]
    pub(crate) fn encode(&self) -> Option<Vec<u8>> {
        let data = match &self.table {
            Some(table) => serde_json::to_vec(table),
            None => serde_json::to_vec(&self.runs),
        }
        .ok()?;
        if data.len() > MAX_MARKUP {
            return None;
        }
        if !self.has_images() {
            return Some(data);
        }
        // The existing JSON remains bounded. A binary attachment follows
        // only when needed, in run order with no original encoded resources.
        let mut wire = b"ECI1".to_vec();
        wire.extend_from_slice(&(data.len() as u32).to_le_bytes());
        wire.extend_from_slice(&data);
        for picture in self.runs.iter().filter_map(|r| r.image.as_ref()) {
            if picture.pixels.dimensions() != (picture.width, picture.height) {
                return None;
            }
            wire.extend_from_slice(&picture.pixels);
        }
        Some(wire)
    }

    // Prepare GPU-ready BGRA on the same worker that decoded the document.
    pub(super) fn for_hover(mut self) -> Self {
        for picture in self.runs.iter_mut().filter_map(|r| r.image.as_mut()) {
            let frame = super::bgra_frame(
                std::mem::take(&mut picture.pixels),
                image::Delay::from_numer_denom_ms(0, 1),
            );
            picture.render = Some(std::sync::Arc::new(gpui::RenderImage::new(vec![frame])));
        }
        self
    }

    #[cfg(target_os = "macos")]
    pub(super) fn release(&mut self, cx: &mut gpui::App) {
        for picture in self.runs.iter_mut().filter_map(|r| r.image.as_mut()) {
            if let Some(image) = picture.render.take() {
                cx.drop_image(image, None);
            }
        }
    }

    pub(super) fn view(&self, dark: bool, width: f32) -> gpui::Div {
        use gpui::{div, img, prelude::*, px, ObjectFit};
        let mut body = div().w_full().flex().flex_col();
        let mut start = 0;
        for (index, run) in self.runs.iter().enumerate() {
            let Some(pic) = &run.image else { continue };
            if start < index {
                body = body.child(
                    div()
                        .w_full()
                        .flex_none()
                        .child(Self::styled(&self.runs[start..index], dark)),
                );
            }
            if let Some(render) = &pic.render {
                let w = width.min(pic.width as f32);
                let h = (w * pic.height as f32 / pic.width as f32).max(1.);
                body = body.child(
                    img(render.clone())
                        .flex_none()
                        .w(px(w))
                        .h(px(h))
                        .object_fit(ObjectFit::Contain)
                        .id(("rich-image", render.id.0)),
                );
            }
            start = index + 1;
        }
        if start < self.runs.len() {
            body = body.child(
                div()
                    .w_full()
                    .flex_none()
                    .child(Self::styled(&self.runs[start..], dark)),
            );
        }
        body
    }

    fn styled(runs: &[Run], dark: bool) -> gpui::StyledText {
        use gpui::{px, rgb, FontStyle, FontWeight, HighlightStyle, StrikethroughStyle, UnderlineStyle};
        let mut text = String::new();
        let mut highlights = Vec::with_capacity(runs.len());
        for run in runs {
            let start = text.len();
            text.push_str(&run.text);
            highlights.push((
                start..text.len(),
                HighlightStyle {
                    font_weight: (run.flags & BOLD != 0).then_some(FontWeight::BOLD),
                    font_style: (run.flags & ITALIC != 0).then_some(FontStyle::Italic),
                    underline: (run.flags & UNDERLINE != 0).then_some(UnderlineStyle {
                        thickness: px(1.),
                        ..Default::default()
                    }),
                    strikethrough: (run.flags & STRIKE != 0).then_some(StrikethroughStyle {
                        thickness: px(1.),
                        ..Default::default()
                    }),
                    color: run.colors.map(|c| rgb(c[usize::from(dark)]).into()),
                    ..Default::default()
                },
            ));
        }
        gpui::StyledText::new(text).with_highlights(highlights)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(format: image::ImageFormat, w: u32, h: u32) -> String {
        let mut bytes = std::io::Cursor::new(Vec::new());
        let pixels = image::RgbImage::from_pixel(w, h, image::Rgb([211, 80, 23]));
        pixels.write_to(&mut bytes, format).unwrap();
        let payload: String = bytes.into_inner().iter().map(|b| format!("%{b:02x}")).collect();
        format!("data:{},{payload}", format.to_mime_type())
    }

    #[test]
    fn macos_quick_rich_projects_only_checked_png_jpeg_pixels_in_order() {
        let a = fixture(image::ImageFormat::Png, 2, 1);
        let b = fixture(image::ImageFormat::Jpeg, 120, 80);
        let html = format!("<b>甲</b><img src='{a}' alt='unused'>🦀<img width='30' src='{b}'>乙");
        let body = "甲\u{fffc}🦀\u{fffc}乙";
        let doc = RichPreview::project(&html, body, 4096, false).unwrap();
        let wire = doc.encode().unwrap();
        assert_eq!(&wire[..4], b"ECI1");
        let end = 8 + u32::from_le_bytes(wire[4..8].try_into().unwrap()) as usize;
        let json = std::str::from_utf8(&wire[8..end]).unwrap();
        for forbidden in ["data:", "unused", "src=", "pixels", "render"] {
            assert!(!json.contains(forbidden));
        }
        let data: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(data[0]["flags"], BOLD);
        assert_eq!(data[1]["image"], serde_json::json!({"width":2,"height":1}));
        assert_eq!(data[2]["text"], "🦀");
        assert_eq!(data[3]["image"], serde_json::json!({"width":30,"height":20}));
        assert_eq!(data[4]["text"], "乙");
        assert_eq!(&wire[end..end + 4], &[211, 80, 23, 255]);
        assert_eq!(wire.len() - end, 4 * (2 + 30 * 20));
        assert_eq!(
            super::super::quick_rich_preview(&html, "甲🦀乙", false),
            Some(wire)
        );
        assert!(super::super::quick_rich_preview(&html, "甲🦀乙", true).is_none());
        let hover = doc.for_hover();
        let picture = hover.runs[1].image.as_ref().unwrap();
        let render = picture.render.as_ref().unwrap();
        assert_eq!(&render.as_bytes(0).unwrap()[..4], &[23, 80, 211, 255]);
        let _ = hover.view(true, 80.);
        let _ = hover.view(false, 440.);
        assert!(hover.encode().is_none());
    }

    #[test]
    fn macos_hover_rich_images_apply_size_mask_and_resource_limits() {
        // One semitransparent magenta pixel, RGBA before GPUI conversion.
        let encoded = concat!(
            "ok<img src='data:image/png;base64,",
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z/C/",
            "AQAGfwJ/DEZYewAAAABJRU5ErkJggg=='>"
        );
        let bytes = super::super::quick_rich_preview(encoded, "ok", false).unwrap();
        assert_eq!(&bytes[bytes.len() - 4..], &[255, 0, 255, 128]);
        let url = fixture(image::ImageFormat::Png, 640, 480);
        let tag = format!("<img src='{url}'>");
        let preview = |html: &str| RichPreview::project(html, "ok", 2048, false);
        let doc = preview(&format!("ok{}", tag.repeat(4))).unwrap();
        assert_eq!(
            doc.runs[1].image.as_ref().unwrap().pixels.dimensions(),
            (320, 240)
        );
        assert!(preview(&format!("ok{}", tag.repeat(5))).is_none());
        assert!(preview(&format!("ok{}{}", " ".repeat(MAX_MARKUP), tag)).is_none());
        let large = fixture(image::ImageFormat::Png, 1500, 1500);
        assert!(preview(&format!("ok<img src='{large}'><img src='{large}'>")).is_none());
        let body = format!("ok{tag}");
        assert!(RichPreview::project(&body, "ok", 2048, true).is_none());
        assert!(RichPreview::project(&body, "ok", 2, false).is_none());
        assert!(RichPreview::project(&body, "ok", 3, false).is_some());
        assert!(RichPreview::project(&body, "no", 2048, false).is_none());
    }

    #[test]
    fn macos_hover_rich_images_reject_mismatched_or_hidden_sources() {
        let uri = fixture(image::ImageFormat::Png, 2, 2);
        let picture = format!("<img src='{uri}'>");
        let preview = |html: &str| RichPreview::project(html, "ok", 2048, false);
        for src in [
            uri.replace("png", "jpeg"),
            uri.replace("png", "gif"),
            uri.replace("png", "png;unexpected"),
            "file:///tmp/p.png".into(),
            "local.png".into(),
            "https://example.invalid/never.png".into(),
            "data:image/png;base64,AAAA".into(),
        ] {
            assert!(preview(&format!("ok{picture}<img src='{src}'>")).is_none());
        }
        for attr in [
            "onload='fetch()'",
            "style='opacity:0'",
            "srcset='external'",
            "width='0'",
            "height='.0px'",
            "style='width:calc(0px)'",
            "style='height:.0px'",
            "style='height:0%'",
            "style='width:var(--hidden)'",
            "style='width:NaN'",
            "style='height:.1px'",
        ] {
            assert!(preview(&format!("ok<img src='{uri}' {attr}>")).is_none());
        }
        for tag in ["details", "dialog"] {
            assert!(preview(&format!("ok<{tag}>{picture}</{tag}>")).is_none());
        }
        assert!(preview(&format!("ok<img src='{uri}' style='width:2px; height:1px'>")).is_some());
        assert!(preview(&format!("ok<style>img{{display:none}}</style>{picture}")).is_none());
        assert!(preview(&format!("ok<body><script>go()</script>{picture}</body>")).is_none());
        assert!(!preview(&format!("ok<span hidden>{picture}</span>"))
            .unwrap()
            .has_images());
        assert!(RichPreview::project(
            &format!("password=abc123{picture}"),
            "password=abc123",
            4096,
            false
        )
        .is_none());
    }

    #[test]
    fn macos_hover_table_matches_excel_cells_including_empty_columns_and_line_breaks() {
        let html = concat!(
            "<html xmlns:x='urn:schemas-microsoft-com:office:excel'><head><style>.xl{color:blue}</style></head>",
            "<body><!--StartFragment--><table><colgroup><col span='3'></colgroup>",
            "<thead><tr><th>编号</th><th></th><td><b>备注</b></td></tr></thead>",
            "<tbody><tr><td class='xl'>001</td><td>&nbsp;</td><td>甲🦀<br>二 &amp; &quot;三&quot;</td></tr>",
            "<tr><td></td><td>乙</td><td></td></tr></tbody></table><!--EndFragment--></body></html>"
        );
        let wrapped = cliphost_core::cf_html::build_clipboard_html(html, Some("https://example.invalid/"));
        let body = "编号\t\t备注\r\n001\t\t\"甲🦀\r\n二 & \"\"三\"\"\"\r\n\t乙\t\r\n";
        for source in [html, wrapped.as_str()] {
            let projected = RichPreview::project(source, body, 2048, false).unwrap();
            let rows = &projected.table.as_ref().unwrap().rows;
            assert_eq!((rows.len(), rows[0].len()), (3, 3));
            assert!(rows[0].iter().all(|cell| cell.header));
            assert_eq!(rows[1][0].text, "001");
            assert!(!rows[1][0].header);
            assert_eq!(rows[1][1].text, "");
            assert_eq!(rows[1][2].text, "甲🦀\n二 & \"三\"");
            assert_eq!(rows[2][0].text, "");
            assert_eq!(rows[2][2].text, "");
            let wire = super::super::quick_rich_preview(source, body, false).unwrap();
            let value: serde_json::Value = serde_json::from_slice(&wire).unwrap();
            assert_eq!(value["rows"][0][0]["header"], true);
            assert_eq!(value["rows"][1][2]["text"], rows[1][2].text);
            assert!(!String::from_utf8(wire).unwrap().contains("example.invalid"));
        }
    }

    #[test]
    fn macos_quick_table_rejects_shifted_values_unsafe_markup_and_secrets() {
        let html = "<table><tr><td>甲</td><td></td><td>乙</td></tr></table>";
        assert!(RichPreview::project(html, "甲\t\t乙", 2048, false).is_some());
        for wrong in [
            "甲 乙",
            "甲\t乙\t",
            "甲\t乙",
            "甲\t\t乙\t",
            "甲\t\t乙\n\n",
            "\"甲\t\t乙",
        ] {
            assert!(RichPreview::project(html, wrong, 2048, false).is_none());
        }
        for cell in [
            "<td rowspan='2'>乙</td>",
            "<td colspan='3'>乙</td>",
            "<td onclick='x()'>乙</td>",
            "<td><table><tr><td>乙</td></tr></table></td>",
            "<td><a href='file:///private/item'>乙</a></td>",
            "<td><img src='https://example.invalid/image'>乙</td>",
            "<td style='background:url(file:///never)'>乙</td>",
            "<td>乙<script>hidden</script></td>",
        ] {
            let html = format!("<table><tr><td>甲</td>{cell}</tr></table>");
            assert!(
                RichPreview::project(&html, "甲\t乙", 4096, false).is_none(),
                "{cell}"
            );
        }
        for (left, right) in [("密码", "demo"), ("甲", "password=demo"), ("甲", "乙\u{202e}")] {
            let html = format!("<table><tr><td>{left}</td><td>{right}</td></tr></table>");
            assert!(RichPreview::project(&html, &format!("{left}\t{right}"), 4096, false).is_none());
        }
        let html = "<table><tr><th>名称</th><th>密码</th></tr><tr><td>例</td><td>demo</td></tr></table>";
        assert!(RichPreview::project(html, "名称\t密码\n例\tdemo", 4096, false).is_none());
    }

    #[test]
    fn macos_quick_table_bounds_rows_columns_cells_and_total_characters() {
        let grid = |rows: usize, columns: usize, width: usize, limit: usize| {
            let text = "中".repeat(width);
            let cells = format!("<td>{text}</td>").repeat(columns);
            let html = format!("<table>{}</table>", format!("<tr>{cells}</tr>").repeat(rows));
            let body = vec![vec![text; columns].join("\t"); rows].join("\n");
            RichPreview::project(&html, &body, limit, false).is_some()
        };
        assert!(grid(64, 2, 1, 2048));
        assert!(grid(16, 8, 1, 2048));
        assert!(!grid(65, 1, 1, 2048));
        assert!(!grid(1, 9, 1, 2048));
        assert!(!grid(17, 8, 1, 2048));
        assert!(!grid(1, 2, 513, 4096));
        assert!(!grid(2, 3, 400, 2048));
        assert!(grid(2, 3, 400, 4096));
    }

    #[test]
    fn macos_hover_rich_styles_lists_and_breaks_are_bounded_text_runs() {
        let html = "<ol><li><b>甲🦀</b><br><i>二</i></li><li><span style='color:#a00000'><u>Blue</u></span></li></ol>";
        for body in ["甲🦀\r\n二\nBlue", "1. 甲🦀\n二\n2. Blue"] {
            let preview = RichPreview::project(html, body, 2048, false).unwrap();
            let text = preview.runs.iter().map(|r| r.text.as_str()).collect::<String>();
            assert_eq!(text, "1. 甲🦀\n二\n2. Blue");
            assert!(preview.runs.iter().any(|r| r.flags == BOLD && r.text == "甲🦀"));
            assert!(preview.runs.iter().any(|r| r.flags == ITALIC && r.text == "二"));
            let color = preview.runs.iter().find(|r| r.text == "Blue").unwrap();
            assert_eq!(color.flags, UNDERLINE);
            let [light, dark] = color.colors.unwrap();
            assert_eq!(light, 0xa00000);
            assert_ne!(light, dark);
        }
        let bullets = RichPreview::project("<ul><li><s>Old</s></li></ul>", "Old", 2048, false).unwrap();
        assert_eq!(bullets.runs[0].text, "• ");
        assert_eq!(bullets.runs.last().unwrap().flags, STRIKE);
    }

    #[test]
    fn macos_quick_rich_preview_never_exports_markup_links_hidden_text_or_images() {
        let input = "<p onclick='go()'><a href='file:///secret'>Safe</a><script>secret</script><span hidden>secret</span></p>";
        let preview = RichPreview::project(input, "Safe", 4096, false).unwrap();
        let wire = String::from_utf8(preview.encode().unwrap()).unwrap();
        assert!(wire.contains("Safe"));
        for forbidden in ["secret", "file:", "script", "href", "onclick", "go()", "<"] {
            assert!(!wire.contains(forbidden));
        }
        for src in [
            "https://example.invalid/x",
            "file:///private/image",
            "data:image/png;base64,AAAA",
        ] {
            let html = format!("<b>ok</b><img src='{src}'>");
            assert!(RichPreview::project(&html, "ok", 4096, false).is_none());
        }
    }

    #[test]
    fn macos_hover_rich_preview_rejects_mismatch_secrets_and_limits() {
        for (html, body) in [
            ("<b>other</b>", "visible"),
            ("<b>password=abc123</b>", "password=abc123"),
            ("<b>hello</b>", ""),
            ("<b>hello\0</b>", "hello"),
            ("<table><tr><td>cell</td></tr></table>", "cell"),
        ] {
            assert!(RichPreview::project(html, body, 2048, false).is_none());
        }
        let long = "甲".repeat(2049);
        assert!(RichPreview::project(&long, &long, 2048, false).is_none());
        assert!(
            RichPreview::project(&format!("<!--{}-->ok", "x".repeat(65536)), "ok", 4096, false).is_none()
        );
        assert!(RichPreview::project(&"<b>甲</b>乙".repeat(129), &"甲乙".repeat(129), 4096, false).is_none());
    }
}
