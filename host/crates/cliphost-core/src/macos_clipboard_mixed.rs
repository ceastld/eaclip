//! An additional public.html representation for interleaved history rows.
//! Only owned text and validated image representations enter the document.
use super::{clipboard_sync, ClipKind, ClipRecord, Item, PNG};
use crate::clipboard::macos_rich::MAX_RICH_BYTES;
use base64::{engine::general_purpose::STANDARD, write::EncoderWriter};
use image::{
    codecs::png::PngEncoder, DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader,
};
use std::io::{self, Cursor, Write};

/// Bound escaped text and encoded PNGs together, including base64 expansion.
/// A failed write discards the whole HTML document before AppKit sees it.
#[derive(Default)]
struct Document(Vec<u8>);

impl Write for Document {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_RICH_BYTES - self.0.len() {
            return Err(io::ErrorKind::WriteZero.into());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Document {
    fn text(&mut self, text: &str) -> Option<()> {
        let bytes = text.as_bytes();
        if bytes.len() > MAX_RICH_BYTES - self.0.len() {
            return None;
        }
        self.write_all(b"<span style=\"white-space:pre-wrap\">")
            .ok()?;
        let mut from = 0;
        for (i, &byte) in bytes.iter().enumerate() {
            let escaped: &[u8] = match byte {
                b'&' => b"&amp;",
                b'<' => b"&lt;",
                b'>' => b"&gt;",
                b'"' => b"&quot;",
                b'\'' => b"&#39;",
                b'\r' if bytes.get(i + 1) == Some(&b'\n') => b"",
                b'\r' | b'\n' => b"<br>",
                0 => return None,
                _ => continue,
            };
            self.write_all(&bytes[from..i]).ok()?;
            self.write_all(escaped).ok()?;
            from = i + 1;
        }
        self.write_all(&bytes[from..]).ok()?;
        self.write_all(b"</span>").ok()
    }

    fn image(&mut self, item: &Item, pixels_left: &mut u64) -> Option<()> {
        // Use only the already validated static PNG alternative. An animated
        // GIF or WebP has none, so it stays available in its original format.
        let (_, bytes) = item.iter().find(|(kind, _)| *kind == PNG)?;
        let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(clipboard_sync::MAX_IMAGE_PIXELS * 8);
        reader.limits(limits);
        let mut decoder = reader.into_decoder().ok()?;
        let (width, height) = decoder.dimensions();
        *pixels_left = pixels_left.checked_sub(u64::from(width) * u64::from(height))?;
        let orientation = decoder.orientation().ok()?;
        let mut image = DynamicImage::from_decoder(decoder).ok()?;
        image.apply_orientation(orientation);
        let mut rgba = image.into_rgba8();
        // Re-encode only pixels. Never embed EXIF, textual PNG chunks, a
        // capture path, or colors hidden under completely transparent pixels.
        for pixel in rgba.pixels_mut() {
            if pixel[3] == 0 {
                pixel.0 = [0; 4];
            }
        }
        self.write_all(b"<img alt=\"\" src=\"data:image/png;base64,")
            .ok()?;
        {
            let mut encoded = EncoderWriter::new(&mut *self, &STANDARD);
            PngEncoder::new(&mut encoded)
                .write_image(
                    rgba.as_raw(),
                    rgba.width(),
                    rgba.height(),
                    image::ExtendedColorType::Rgba8,
                )
                .ok()?;
            encoded.finish().ok()?;
        }
        self.write_all(b"\">").ok()
    }
}

/// Build in selection order, including duplicate occurrences. Use the Mac
/// rich-data limit (4 MiB) and a 40 MP aggregate work budget. Over-budget
/// batches keep the complete plain text and individual native image items.
pub(super) fn html(
    rows: &[ClipRecord],
    texts: &[(String, Option<String>)],
    images: &[Item],
) -> Option<Vec<u8>> {
    let mut doc = Document::default();
    let mut pixels_left = clipboard_sync::MAX_IMAGE_PIXELS;
    let mut texts = texts.iter();
    let mut images = images.iter();
    doc.write_all(b"<meta charset=\"utf-8\"><div>").ok()?;
    for (i, row) in rows.iter().enumerate() {
        if i != 0 {
            doc.write_all(b"<br>").ok()?;
        }
        match row.kind {
            ClipKind::ImageClipItem => doc.image(images.next()?, &mut pixels_left)?,
            ClipKind::TextClipItem
            | ClipKind::LinkClipItem
            | ClipKind::HtmlClipItem
            | ClipKind::QQRichTextItem => doc.text(&texts.next()?.0)?,
            _ => return None,
        }
    }
    if texts.next().is_some() || images.next().is_some() {
        return None;
    }
    doc.write_all(b"</div>").ok()?;
    Some(doc.0)
}
