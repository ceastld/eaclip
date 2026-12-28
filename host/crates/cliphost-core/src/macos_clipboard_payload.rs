//! Own the bytes before returning from AppKit. Image decoding, CF_HTML and
//! history file publication belong to the capture worker.
use super::super::{
    after_csharp_preprocess, item_from_snapshot_with_transform, macos_rich, process_is_blacklisted,
    ClipImageDirs, ClipboardSnapshot, MAX_TEXT_UTF16,
};
use crate::clipboard_sync::{MAX_IMAGE_BYTES, MAX_IMAGE_PIXELS};
use crate::model::{ClipKind, ClipRecord};
use image::{DynamicImage, ImageDecoder, ImageFormat};
use std::io::Cursor;
use std::path::Path;

const MAX_PATH_BYTES: usize = 1024 * 1024;
// Uncompressed 5K screenshots exceed the encoded image limit.
const MAX_TIFF: usize = MAX_IMAGE_PIXELS as usize * 4 + 1024 * 1024;

#[derive(Default)]
pub(in crate::clipboard) struct Payload {
    pub(super) apps: Vec<String>,
    pub(super) blacklist: String,
    snapshot: ClipboardSnapshot,
    rtf: Option<Vec<u8>>,
    image: Option<(ImageFormat, Vec<u8>)>,
    path_bytes: usize,
}

impl Payload {
    pub(super) fn blocked(&self) -> bool {
        self.apps.iter().any(|name| {
            process_is_blacklisted(name, &self.blacklist)
                || process_is_blacklisted(&format!("{name}.app"), &self.blacklist)
        })
    }

    // Tags match EaField in macos_clipboard.m. Validate before copying.
    pub(super) fn accept(&mut self, field: u32, bytes: &[u8]) -> bool {
        if bytes.is_empty() {
            return false;
        }
        let string = |max| {
            (bytes.len() <= max)
                .then(|| std::str::from_utf8(bytes).ok())
                .flatten()
        };
        match field {
            1 | 2 => {
                let Some(name) = string(1024).map(str::trim).filter(|s| !s.is_empty()) else {
                    return false;
                };
                if name.chars().any(char::is_control) {
                    return false;
                }
                if !self.apps.iter().any(|app| app.eq_ignore_ascii_case(name)) {
                    if self.apps.len() >= 16 {
                        return false;
                    }
                    if field == 2 {
                        self.apps.insert(0, name.to_owned());
                    } else {
                        self.apps.push(name.to_owned());
                    }
                }
                !self.blocked()
            }
            3 => {
                let Some(text) = string(3 * MAX_TEXT_UTF16) else {
                    return false;
                };
                if text.encode_utf16().count() > MAX_TEXT_UTF16 {
                    return false;
                }
                self.snapshot.text = Some(text.to_owned());
                true
            }
            4 => {
                // Invalid/oversized markup may still accompany valid plain text.
                self.snapshot.html = string(macos_rich::MAX_RICH_BYTES)
                    .map(|s| s.trim_end_matches('\0'))
                    .filter(|s| !s.is_empty() && !s.contains('\0'))
                    .map(str::to_owned);
                self.snapshot.html.is_some()
            }
            10 if bytes.len() <= macos_rich::MAX_RICH_BYTES => {
                self.rtf = Some(bytes.to_vec());
                true
            }
            5 => {
                let Some(path) = string(32 * 1024) else {
                    return false;
                };
                if !path.starts_with('/')
                    || path.contains('\0')
                    || self.snapshot.files.len() >= 4096
                    || self.path_bytes + path.len() > MAX_PATH_BYTES
                {
                    return false;
                }
                self.path_bytes += path.len();
                self.snapshot.files.push(path.to_owned());
                true
            }
            6..=9 => {
                let format = match field {
                    6 => ImageFormat::Png,
                    7 => ImageFormat::Tiff,
                    8 => ImageFormat::Jpeg,
                    _ => ImageFormat::Gif,
                };
                let limit = if format == ImageFormat::Tiff {
                    MAX_TIFF
                } else {
                    MAX_IMAGE_BYTES
                };
                if bytes.len() > limit || self.image.is_some() {
                    return false;
                }
                self.image = Some((format, bytes.to_vec()));
                true
            }
            _ => false,
        }
    }

    pub(in crate::clipboard) fn into_record(
        mut self,
        root: &Path,
        ignore_ws: bool,
        collect_quicker: bool,
        expression: &str,
        transform: &dyn Fn(&str, &str) -> Option<String>,
    ) -> Option<ClipRecord> {
        if self.blocked() {
            return None;
        }
        let source = self.apps.into_iter().next().unwrap_or_default();
        if let Some((format, bytes)) = self.image {
            if image::guess_format(&bytes).ok()? != format {
                return None;
            }
            if format == ImageFormat::Png {
                if !bytes.ends_with(b"\0\0\0\0IEND\xae\x42\x60\x82") {
                    return None;
                }
                crate::clipboard_sync::validate_image(&bytes).ok()?;
                self.snapshot.png = Some(bytes);
            } else {
                let mut limits = image::Limits::default();
                limits.max_alloc = Some(MAX_IMAGE_PIXELS * 8);
                let mut reader = image::ImageReader::with_format(Cursor::new(&bytes), format);
                reader.limits(limits);
                let mut decoder = reader.into_decoder().ok()?;
                let (w, h) = decoder.dimensions();
                if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_IMAGE_PIXELS {
                    return None;
                }
                let orientation = decoder.orientation().ok()?;
                let mut decoded = DynamicImage::from_decoder(decoder).ok()?;
                if format == ImageFormat::Gif {
                    if bytes.last() != Some(&0x3b) {
                        return None;
                    }
                    // Preserve original frames and timing, never publish a flattened GIF as PNG.
                    let name = format!("clipboard-{}.gif", uuid::Uuid::new_v4().simple());
                    let path = crate::storage_core::resources::publish_bytes_compatible(
                        &ClipImageDirs::under(root).temp,
                        &name,
                        &bytes,
                    )
                    .ok()?;
                    let mut item = ClipRecord::new_text("", source);
                    item.kind = ClipKind::ImageClipItem;
                    item.image_path = Some(path.to_string_lossy().into_owned());
                    item.content_hash = crate::model::sha256_hex(&bytes);
                    return after_csharp_preprocess(item, expression, ignore_ws, transform);
                }
                decoded.apply_orientation(orientation);
                let mut png = Cursor::new(Vec::new());
                decoded.write_to(&mut png, ImageFormat::Png).ok()?;
                if png.get_ref().len() > MAX_IMAGE_BYTES {
                    return None;
                }
                self.snapshot.png = Some(png.into_inner());
            }
            self.snapshot.has_image_format = true;
        }
        let rich = self
            .snapshot
            .html
            .take()
            .and_then(|html| {
                let body = self
                    .snapshot
                    .text
                    .take()
                    .or_else(|| macos_rich::html_text(&html))?;
                Some((body, html))
            })
            .or_else(|| {
                let (body, html) = macos_rich::from_rtf(self.rtf.as_deref()?)?;
                Some((self.snapshot.text.take().unwrap_or(body), html))
            });
        if let Some((body, html)) = rich {
            // AppKit can synthesize a string representation of a rich-only
            // copy using U+2028 or U+2029. Normalize only its rich-text
            // projection. Standalone plain text stays byte-for-byte intact.
            let body = if body.contains(['\u{2028}', '\u{2029}']) {
                body.replace(['\u{2028}', '\u{2029}'], "\n")
            } else {
                body
            };
            // Keep rich text in the existing CF_HTML schema. The Windows IM
            // upgrade can follow local <img> paths and must not run on Mac.
            let mut item = ClipRecord::new_text(body, source);
            item.kind = ClipKind::HtmlClipItem;
            item.html_source_url = crate::cf_html::try_parse_source_url(&html);
            item.html_data = Some(if crate::cf_html::looks_like_complete_format(&html) {
                html
            } else {
                crate::cf_html::build_clipboard_html(&html, item.html_source_url.as_deref())
            });
            return after_csharp_preprocess(item, expression, ignore_ws, transform);
        }
        let mut record = item_from_snapshot_with_transform(
            self.snapshot,
            root,
            &source,
            ignore_ws,
            collect_quicker,
            expression,
            transform,
        )?;
        // The shared converter adds .exe for the Windows icon cache.
        record.source_process_name = source;
        Some(record)
    }
}
