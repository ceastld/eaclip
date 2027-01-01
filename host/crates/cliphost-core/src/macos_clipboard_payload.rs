//! Own the bytes before returning from AppKit. Image decoding, CF_HTML and
//! history file publication belong to the capture worker.
use super::super::{
    after_csharp_preprocess, file_drop_record, item_from_snapshot_with_transform, macos_rich,
    ClipboardSnapshot, MAX_TEXT_UTF16,
};
use super::images::{ImageBatch, Images};
use crate::model::{ClipKind, ClipRecord};
use std::path::Path;

const MAX_PATH_BYTES: usize = 1024 * 1024;

#[derive(Default)]
pub(in crate::clipboard) struct Payload {
    pub(in crate::clipboard) apps: Vec<String>,
    pub(super) blacklist: String,
    snapshot: ClipboardSnapshot,
    rtf: Option<Vec<u8>>,
    images: Images,
    path_bytes: usize,
}

impl Payload {
    #[cfg(target_os = "macos")]
    pub(super) fn favorite_media(self) -> Option<super::FavoriteMedia> {
        if self.blocked() {
            return None;
        }
        match (self.snapshot.files.is_empty(), self.images.is_empty()) {
            (false, true) => Some(super::FavoriteMedia::Files(self.snapshot.files)),
            (true, false) => Some(super::FavoriteMedia::Images(self.images)),
            _ => None,
        }
    }

    pub(super) fn blocked(&self) -> bool {
        super::blocked(&self.apps, &self.blacklist)
    }

    // Tags match EaField in macos_clipboard.m. Validate before copying.
    pub(super) fn accept(&mut self, field: u32, bytes: &[u8]) -> bool {
        if (6..=9).contains(&field) {
            return self.images.push(field, bytes);
        }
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
                    || path.starts_with("//")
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
            _ => false,
        }
    }

    pub(in crate::clipboard) fn has_images(&self) -> bool {
        !self.images.is_empty()
    }

    pub(in crate::clipboard) fn image_batch(self, root: &Path) -> Option<ImageBatch> {
        if self.blocked() || !self.snapshot.files.is_empty() {
            return None;
        }
        self.images.stage(root, self.apps)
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
        if self.has_images() {
            // Manual capture returns one record. Never publish a truncated batch.
            if !self.snapshot.files.is_empty() {
                return None;
            }
            return self.images.single(root, self.apps);
        }
        let source = self.apps.into_iter().next().unwrap_or_default();
        if !self.snapshot.files.is_empty() {
            // Finder file URLs are references only, even for temporary images.
            // Do not run Windows' volatile image importer on these paths.
            return Some(file_drop_record(&self.snapshot.files, &source));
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

#[cfg(test)]
#[test]
fn macos_rich_wrapper_html_only_roundtrip_preserves_visible_body() {
    let dir = tempfile::tempdir().unwrap();
    let read = |css: &str, plain: &[u8]| {
        let html = format!(
            "<html><head><style>{css}</style></head><body><p class=public>公开\
             <span class=private>内部</span></p></body></html>"
        );
        let mut input = Payload::default();
        assert!(input.accept(4, html.as_bytes()));
        if !plain.is_empty() {
            assert!(input.accept(3, plain));
        }
        input.into_record(dir.path(), false, false, "", &|_, _| None)
    };
    let item = read(".public{color:red}.private{display:none}", b"").unwrap();
    assert_eq!(item.body_text.as_deref(), Some("公开"));
    let html = macos_rich::output_fragment(item.html_data.as_deref().unwrap()).unwrap();
    assert!(!html.contains("内部"));
    assert!(html.contains("color:#ff0000"));
    let rtf = macos_rich::to_rtf(&html).unwrap();
    assert_eq!(macos_rich::from_rtf(&rtf).unwrap().0, "公开");
    let unknown = "p .private{visibility:hidden}";
    assert!(read(unknown, b"").is_none());
    let fallback = read(unknown, b"plain").unwrap();
    assert_eq!(fallback.body_text.as_deref(), Some("plain"));
    assert!(fallback.html_data.as_deref().and_then(macos_rich::output_fragment).is_none());
}
