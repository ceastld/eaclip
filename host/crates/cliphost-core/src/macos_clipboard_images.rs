//! One pasteboard item maps to one history image. Never unpack an image
//! through file URLs or hand out paths before the whole copy has passed.
use super::super::{
    image_identity_preparation, CaptureHub, CaptureNotifications, ClipImageDirs,
    MONITORED_CAPTURE_SAVE_ATTEMPTS, MONITORED_CAPTURE_SAVE_RETRY_DELAY,
};
use crate::{
    clipboard_sync::{MAX_IMAGE_BYTES, MAX_IMAGE_PIXELS},
    dto::clip_changed_delta,
    model::{ClipKind, ClipRecord},
    store::{AppStore, StoreError},
};
use image::{DynamicImage, ImageDecoder, ImageFormat};
use parking_lot::Mutex;
use std::{collections::HashSet, io::Cursor, path::Path};

// Also capped before AppKit resolves a multi-item image promise.
const MAX_ITEMS: usize = 20;
// Uncompressed 5K TIFF exceeds the encoded per-image limit.
const MAX_INPUT: usize = MAX_IMAGE_PIXELS as usize * 4 + 1024 * 1024;

#[derive(Default)]
pub(crate) struct Images {
    parts: Vec<(ImageFormat, Vec<u8>)>,
    bytes: usize,
    rejected: bool,
}

impl Images {
    pub(super) fn is_empty(&self) -> bool {
        self.parts.is_empty() && !self.rejected
    }

    pub(super) fn single(self, root: &Path, apps: Vec<String>) -> Option<ClipRecord> {
        if self.parts.len() != 1 {
            return None;
        }
        self.stage(root, apps)?.items.pop()
    }

    pub(super) fn push(&mut self, field: u32, bytes: &[u8]) -> bool {
        let format = match field {
            6 => ImageFormat::Png,
            7 => ImageFormat::Tiff,
            8 => ImageFormat::Jpeg,
            _ => ImageFormat::Gif,
        };
        if self.rejected
            || bytes.is_empty()
            || self.parts.len() >= MAX_ITEMS
            || bytes.len() > MAX_INPUT - self.bytes
            || (format != ImageFormat::Tiff && bytes.len() > MAX_IMAGE_BYTES)
        {
            self.rejected = true;
            return false;
        }
        self.bytes += bytes.len();
        self.parts.push((format, bytes.to_vec()));
        true
    }

    /// Decode the complete batch before a manual confirmation. Do not publish
    /// capture files or create history entries for a direct favorite.
    pub(crate) fn normalized(self) -> Option<Vec<(bool, Vec<u8>)>> {
        if self.rejected || self.parts.is_empty() {
            return None;
        }
        let mut pixels = MAX_IMAGE_PIXELS * 2;
        let mut remaining = MAX_IMAGE_BYTES * 2;
        let mut validated = Vec::with_capacity(self.parts.len());
        for (format, bytes) in self.parts {
            let bytes = normalize(format, bytes, &mut pixels)?;
            remaining = remaining.checked_sub(bytes.len())?;
            validated.push((format == ImageFormat::Gif, bytes));
        }
        Some(validated)
    }

    pub(super) fn stage(self, root: &Path, apps: Vec<String>) -> Option<ImageBatch> {
        let validated = self.normalized()?;
        let directory = ClipImageDirs::under(root).temp;
        directory.to_str()?;
        let mut batch = ImageBatch {
            items: Vec::with_capacity(validated.len()),
            apps,
            sync_png: None,
        };
        let single = validated.len() == 1;
        let source = batch.apps.first().map(String::as_str).unwrap_or_default();
        let time = chrono::Utc::now();
        for (gif, bytes) in validated {
            let mut item = ClipRecord::new_text("", source);
            item.kind = ClipKind::ImageClipItem;
            item.create_time = time;
            item.update_time = time;
            item.sub_index = batch.items.len() as i32;
            item.content_hash = crate::model::sha256_hex(&bytes);
            if !gif {
                item.perceptual_hash =
                    crate::model::perceptual_hash_png(&bytes).unwrap_or_default();
            }
            let extension = if gif { "gif" } else { "png" };
            let name = format!("clipboard-{}.{extension}", item.id);
            let path =
                crate::storage_core::resources::publish_bytes_compatible(&directory, &name, &bytes)
                    .ok()?;
            item.image_path = Some(path.to_string_lossy().into_owned());
            batch.items.push(item);
            if single && !gif {
                batch.sync_png = Some(bytes);
            }
        }
        Some(batch)
    }
}

fn normalize(format: ImageFormat, bytes: Vec<u8>, remaining: &mut u64) -> Option<Vec<u8>> {
    if image::guess_format(&bytes).ok()? != format {
        return None;
    }
    if format == ImageFormat::Png {
        if !bytes.ends_with(b"\0\0\0\0IEND\xae\x42\x60\x82") {
            return None;
        }
        let image = crate::clipboard_sync::validate_image(&bytes).ok()?;
        *remaining = remaining.checked_sub(u64::from(image.width) * u64::from(image.height))?;
        return Some(bytes);
    }
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_IMAGE_PIXELS * 8);
    let mut reader = image::ImageReader::with_format(Cursor::new(&bytes), format);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let (w, h) = decoder.dimensions();
    let pixels = u64::from(w) * u64::from(h);
    if pixels == 0 || pixels > MAX_IMAGE_PIXELS {
        return None;
    }
    *remaining = remaining.checked_sub(pixels)?;
    let orientation = decoder.orientation().ok()?;
    let mut decoded = DynamicImage::from_decoder(decoder).ok()?;
    if format == ImageFormat::Gif {
        // Keep animation frames and timing instead of storing a flattened PNG.
        return (bytes.last() == Some(&0x3b)).then_some(bytes);
    }
    decoded.apply_orientation(orientation);
    let mut png = Cursor::new(Vec::new());
    decoded.write_to(&mut png, ImageFormat::Png).ok()?;
    (png.get_ref().len() <= MAX_IMAGE_BYTES).then(|| png.into_inner())
}

/// Own only paths returned by exclusive publication above. On failure, stale
/// consent, or a duplicate, the store never takes ownership of those files.
pub(in crate::clipboard) struct ImageBatch {
    items: Vec<ClipRecord>,
    pub(in crate::clipboard) apps: Vec<String>,
    // Move the normalized bytes once. Never reopen a path for automatic sync.
    pub(in crate::clipboard) sync_png: Option<Vec<u8>>,
}

impl Drop for ImageBatch {
    fn drop(&mut self) {
        for path in self.items.iter().filter_map(|i| i.image_path.as_deref()) {
            if std::fs::remove_file(path).is_err() {
                tracing::warn!("Could not remove a staged macOS clipboard image");
            }
        }
    }
}

impl ImageBatch {
    fn save(
        &mut self,
        store: &Mutex<AppStore>,
        allow_duplicate: bool,
        hidden: &HashSet<String>,
        current: &impl Fn() -> bool,
        allowed: &impl Fn(&[String]) -> bool,
    ) -> Result<Option<Vec<ClipRecord>>, StoreError> {
        let prepared = if allow_duplicate {
            None
        } else {
            Some(image_identity_preparation::prepare_batch(
                store,
                &self.items,
            )?)
        };
        // AppKit may synchronously call back into the host. Never query it
        // with SQLite locked, or reuse a version checked before a lock wait.
        let result = loop {
            if !current() || !allowed(&self.apps) {
                return Ok(None);
            }
            if let Some(db) = store.try_lock() {
                break db.persist_image_batch(&self.items, prepared.as_ref(), hidden, || {
                    allowed(&self.apps)
                })?;
            }
            drop(store.try_lock_for(MONITORED_CAPTURE_SAVE_RETRY_DELAY));
        };
        if let Some(saved) = &result {
            self.items.retain(|i| {
                !saved
                    .iter()
                    .any(|s| s.id == i.id || s.image_path == i.image_path)
            });
        }
        Ok(result)
    }

    pub(in crate::clipboard) fn publish(
        mut self,
        store: &Mutex<AppStore>,
        hub: &CaptureHub,
        allow_duplicate: bool,
        hidden: &HashSet<String>,
        notification: CaptureNotifications,
        current: impl Fn() -> bool,
        allowed: impl Fn(&[String]) -> bool,
    ) {
        for attempt in 0..MONITORED_CAPTURE_SAVE_ATTEMPTS {
            if !allowed(&self.apps) {
                return;
            }
            match self.save(store, allow_duplicate, hidden, &current, &allowed) {
                Ok(Some(saved)) => {
                    drop(self);
                    hub.push("clipChanged", clip_changed_delta(&saved, &[]));
                    notification.deliver(hub, saved);
                    return;
                }
                Ok(None) => return,
                Err(_) if attempt + 1 < MONITORED_CAPTURE_SAVE_ATTEMPTS => {
                    std::thread::sleep(MONITORED_CAPTURE_SAVE_RETRY_DELAY);
                }
                Err(_) => hub.notify_error(),
            }
        }
    }
}
