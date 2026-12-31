//! One explicitly chosen local image. The confirmation gets a fresh, bounded
//! PNG made from pixels. Only the managed asset receives the original bytes.
use super::*;
use crate::host::favorite_transfer::{picture, Picture};
use crate::macos_file_preview::{classify, Kind};
use image::{DynamicImage, ImageDecoder, ImageFormat};
use std::io::Cursor;

fn invalid() -> String {
    tr(
        "请选择不超过 32 MiB 的本机 PNG、JPEG 或 GIF。无法导入云端文件、链接、损坏或像素过大的图片。",
        "Choose a local PNG, JPEG or GIF up to 32 MiB. Cloud files, links, damaged or oversized images cannot be imported.",
    )
    .into()
}

pub(super) fn allowed_path(path: &Path) -> bool {
    path.to_str().and_then(classify) == Some(Kind::Image) && extension(path).is_some()
}

fn extension(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => Some("jpg"),
        "gif" => Some("gif"),
        "png" => Some("png"),
        _ => None,
    }
}

pub(super) struct Import {
    path: PathBuf,
    _pin: File,
    stamp: Stamp,
    original: Picture,
    preview: Vec<u8>,
    width: u32,
    height: u32,
}

impl Import {
    pub(super) fn read(path: &Path) -> Result<Self, String> {
        let expected = extension(path).ok_or_else(invalid)?;
        let pin = macos_local_paths::open_for_reveal(path, true).ok_or_else(invalid)?;
        let stamp = Stamp::read(&pin).map_err(|_| invalid())?;
        let bytes = macos_local_paths::read_pinned_preview(
            path,
            &pin,
            crate::clipboard_sync::MAX_IMAGE_BYTES,
        )
        .ok_or_else(invalid)?;
        stamp.verify(path)?;
        // Use the archive validator, including its full GIF animation budget.
        let mut remaining = crate::image_gif::snapshot::GIF_PIXEL_BUDGET;
        let original = picture(bytes, &mut remaining)
            .map_err(|_| invalid())?
            .filter(|pic| pic.extension == expected)
            .ok_or_else(invalid)?;
        let (preview, width, height) = thumbnail(&original).ok_or_else(invalid)?;
        stamp.verify(path)?;
        Ok(Self {
            path: path.to_owned(),
            _pin: pin,
            stamp,
            original,
            preview,
            width,
            height,
        })
    }

    pub(super) fn verify(&self) -> Result<(), String> {
        self.stamp.verify(&self.path)
    }

    pub(super) fn bytes(&self) -> &[u8] {
        &self.original.bytes
    }

    pub(super) fn preview(&self) -> (&[u8], &'static str, u32, u32, usize) {
        (
            &self.preview,
            self.original.extension,
            self.width,
            self.height,
            self.original.bytes.len(),
        )
    }

    pub(super) fn publish(&self, library: &Path) -> Result<Asset, String> {
        let directory = macos_local_paths::open_image_library(library).ok_or_else(failed)?;
        let leaf = format!(
            "favorite-{}.{}",
            Uuid::new_v4().simple(),
            self.original.extension
        );
        Asset::write_new(Arc::new(directory), library, &leaf, &self.original.bytes)
    }
}

fn thumbnail(pic: &Picture) -> Option<(Vec<u8>, u32, u32)> {
    let format = ImageFormat::from_extension(pic.extension)?;
    let mut reader = image::ImageReader::with_format(Cursor::new(&pic.bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(32768);
    limits.max_image_height = Some(32768);
    limits.max_alloc = Some(crate::clipboard_sync::MAX_IMAGE_PIXELS * 8);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().ok()?;
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    let (width, height) = (image.width(), image.height());
    if width.max(height) > 512 {
        image = image.thumbnail(512, 512);
    }
    let mut output = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image.into_rgba8())
        .write_to(&mut output, ImageFormat::Png)
        .ok()?;
    Some((output.into_inner(), width, height))
}

impl MacClipboardFavorite {
    /// Sanitized PNG, canonical extension, oriented dimensions and source size.
    pub fn local_image_preview(&self) -> Option<(&[u8], &'static str, u32, u32, usize)> {
        let Media::LocalImage(image) = &self.media else {
            return None;
        };
        Some(image.preview())
    }
}

impl HostState {
    /// Worker only. This operation never accesses the system pasteboard.
    pub fn macos_prepare_favorite_image(
        &self,
        path: &Path,
        parent: Option<&str>,
        revision: &str,
        ticket: &NativeClipboardActionRequest,
    ) -> Result<MacClipboardFavorite, String> {
        if !self.native_path_dialogs_enabled()
            || crate::NATIVE_ACCEPTANCE_BUILD
            || std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() == Ok("1")
            || !allowed_path(path)
        {
            return Err(invalid());
        }
        self.prepare_local_image(path, parent, revision, ticket)
    }

    pub(super) fn prepare_local_image(
        &self,
        path: &Path,
        parent: Option<&str>,
        revision: &str,
        ticket: &NativeClipboardActionRequest,
    ) -> Result<MacClipboardFavorite, String> {
        let selection = Selection::capture(self, parent, revision, ticket)?;
        let check = || -> Result<(), String> {
            let _operation = self.settings_operation.lock();
            let paths = self.inner.lock().paths.clone();
            selection.destination(&self.store().lock(), &paths)?;
            selection.verify(self)
        };
        check()?;
        let media = Media::LocalImage(Import::read(path)?);
        check()?;
        Ok(MacClipboardFavorite { selection, media })
    }
}

#[test]
fn macos_favorite_image_uses_local_visible_image_paths_only() {
    for name in ["p.JPG", "p.jpeg", "p.PnG", "p.GIF"] {
        assert!(allowed_path(&Path::new("/Users/alba/Pictures").join(name)));
    }
    for name in [
        "p.png",
        "/Users/alba/.hidden/p.png",
        "/Users/alba/Library/p.gif",
        "/Users/alba/OneDrive/p.png",
        "/Users/alba/Dropbox/p.jpeg",
        "/Users/alba/Desktop/../p.jpg",
        "/Users/alba/Desktop/p.webp",
        "/Users/alba/Desktop/p.png.exe",
    ] {
        assert!(!allowed_path(Path::new(name)), "{name}");
    }
}
