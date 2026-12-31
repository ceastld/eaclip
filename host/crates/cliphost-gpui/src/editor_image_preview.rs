//! Native-resolution image tiles owned by a single editor item.
use gpui::{point, px, size, Bounds, Pixels, RenderImage, Window};
use std::sync::Arc;

const MAX_TEXTURE_SIDE: u32 = 16_384;
const TILE: u32 = 4096;

pub(super) struct Preview {
    pub(super) dimensions: (u32, u32),
    // The native editor must see the displayed bytes, even for favorites
    // whose catalog entries do not carry a content hash.
    #[cfg(any(all(target_os = "macos", feature = "fusion"), test))]
    pub(super) annotation_digest: Option<String>,
    tiles: Vec<Tile>,
}

struct Tile {
    bounds: Bounds<Pixels>,
    raster: Arc<RenderImage>,
}

impl Preview {
    /// Decode the first frame on the loading worker. Legacy .png files can
    /// actually contain JPEG or GIF bytes. Leave non-raster formats to GPUI.
    #[cfg(any(not(all(target_os = "macos", feature = "fusion")), test))]
    pub(super) fn load(path: &std::path::Path) -> Option<Self> {
        let reader = image::ImageReader::open(path)
            .ok()?
            .with_guessed_format()
            .ok()?;
        Self::from_pixels(reader.decode().ok()?.into_rgba8())
    }

    /// Decode only the already verified bytes. A notice must never cause
    /// another file read through the image fallback after the row changed.
    #[cfg(any(target_os = "macos", test))]
    pub(super) fn from_notice(bytes: &[u8]) -> Option<Self> {
        Self::verified_raster(bytes, 32 * 1024 * 1024, 32_000_000)
    }

    #[cfg(any(all(target_os = "macos", feature = "fusion"), test))]
    pub(super) fn from_editor(bytes: &[u8], digest: Option<String>) -> Option<Self> {
        use image::ImageFormat;
        use std::io::Cursor;
        // Long screenshots may still be zoomed and panned when their longest
        // side is beyond the native document limit. Keep animations read-only.
        let mut preview = Self::verified_raster(bytes, 64 * 1024 * 1024, 64_000_000)?;
        let (w, h) = preview.dimensions;
        if digest.is_some() && w.max(h) <= 32_768 && u64::from(w) * u64::from(h) <= 40_000_000 {
            let still = match image::guess_format(bytes).ok()? {
                ImageFormat::Png => image::codecs::png::PngDecoder::new(Cursor::new(bytes))
                    .ok().and_then(|decoder| decoder.is_apng().ok()) == Some(false),
                ImageFormat::WebP => image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))
                    .is_ok_and(|decoder| !decoder.has_animation()),
                ImageFormat::Gif => matches!(
                    crate::native_content::gif_layout(bytes, 160_000_000), Some((1, _))
                ),
                ImageFormat::Jpeg | ImageFormat::Bmp => true,
                _ => false,
            };
            if still {
                preview.annotation_digest = digest;
            }
        }
        Some(preview)
    }

    #[cfg(any(target_os = "macos", test))]
    fn verified_raster(bytes: &[u8], max_bytes: usize, max_pixels: u64) -> Option<Self> {
        use image::ImageDecoder;
        if bytes.is_empty() || bytes.len() > max_bytes {
            return None;
        }
        let format = image::guess_format(bytes).ok()?;
        if !matches!(
            format,
            image::ImageFormat::Png
                | image::ImageFormat::Gif
                | image::ImageFormat::Jpeg
                | image::ImageFormat::Bmp
                | image::ImageFormat::WebP
        ) {
            return None;
        }
        let reader = || image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
        let (w, h) = reader().into_dimensions().ok()?;
        if w == 0 || h == 0 || w.max(h) > 262_144 || u64::from(w) * u64::from(h) > max_pixels {
            return None;
        }
        let mut limits = image::Limits::default();
        limits.max_alloc = Some((max_bytes as u64) * 4);
        limits.max_image_width = Some(w);
        limits.max_image_height = Some(h);
        let mut source = reader();
        source.limits(limits);
        let mut decoder = source.into_decoder().ok()?;
        let orientation = decoder.orientation().ok()?;
        let mut raster = image::DynamicImage::from_decoder(decoder).ok()?;
        raster.apply_orientation(orientation);
        Self::from_pixels(raster.into_rgba8())
    }

    fn from_pixels(mut buffer: image::RgbaImage) -> Option<Self> {
        let (w, h) = buffer.dimensions();
        if w == 0 || h == 0 {
            return None;
        }
        // GPUI's atlas expects BGRA. Keep the original buffer for ordinary images.
        for pixel in buffer.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let mut tiles = Vec::new();
        let mut push = |x, y, pixels: image::RgbaImage| {
            let dimensions = size(px(pixels.width() as f32), px(pixels.height() as f32));
            tiles.push(Tile {
                bounds: Bounds::new(point(px(x as f32), px(y as f32)), dimensions),
                raster: Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])),
            });
        };
        if w.max(h) <= MAX_TEXTURE_SIDE {
            push(0, 0, buffer);
        } else {
            for y in (0..h).step_by(TILE as usize) {
                for x in (0..w).step_by(TILE as usize) {
                    push(
                        x,
                        y,
                        image::imageops::crop_imm(&buffer, x, y, TILE.min(w - x), TILE.min(h - y))
                            .to_image(),
                    );
                }
            }
        }
        Some(Self {
            dimensions: (w, h),
            #[cfg(any(all(target_os = "macos", feature = "fusion"), test))]
            annotation_digest: None,
            tiles,
        })
    }

    pub(super) fn paint(&self, window: &mut Window, image: Bounds<Pixels>) {
        let ratio = f32::from(image.size.width) / self.dimensions.0 as f32;
        let dpi = window.scale_factor();
        // At 1:1 an odd-sized image in an even-sized pane can land half a device
        // pixel off the grid. Snap the shared origin, never individual tile edges.
        let origin = if (ratio * dpi - 1.).abs() < 1e-6 {
            image.origin.map(|p| px((f32::from(p) * dpi).round() / dpi))
        } else {
            image.origin
        };
        let clip = window.content_mask().bounds;
        for tile in &self.tiles {
            let rect = Bounds::new(
                origin + tile.bounds.origin * ratio,
                tile.bounds.size.map(|n| n * ratio),
            );
            if !clip.intersects(&rect) {
                continue;
            }
            #[cfg(windows)]
            let result =
                window.paint_image_exact(rect, Default::default(), tile.raster.clone(), 0, false);
            #[cfg(not(windows))]
            let result =
                window.paint_image(rect, Default::default(), tile.raster.clone(), 0, false);
            if let Err(error) = result {
                log::warn!("Editor image draw failed: {error}");
            }
        }
    }

    pub(super) fn release(&self, window: &mut Window) {
        for tile in &self.tiles {
            let _ = window.drop_image(tile.raster.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_rasters_preserve_pixels_across_texture_boundaries_in_either_direction() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("long.png");
        for (w, h) in [(4, 20001), (20001, 4)] {
            let raw =
                image::RgbaImage::from_fn(w, h, |x, y| image::Rgba([(x + y) as u8, 92, 23, 130]));
            raw.save(&path).unwrap();
            let preview = Preview::load(&path).unwrap();
            assert_eq!(preview.dimensions, (w, h));
            assert_eq!(preview.tiles.len(), 5);
            let mut pixels = 0;
            for tile in preview.tiles {
                let buf = tile.raster.as_bytes(0).unwrap();
                let x = f32::from(tile.bounds.left()) as u32;
                let y = f32::from(tile.bounds.top()) as u32;
                assert_eq!(&buf[..4], &[23, 92, (x + y) as u8, 130]);
                assert!(tile.raster.size(0).width.0 <= MAX_TEXTURE_SIDE as i32);
                assert!(tile.raster.size(0).height.0 <= MAX_TEXTURE_SIDE as i32);
                pixels += buf.len() / 4;
            }
            assert_eq!(pixels, (w * h) as usize);
        }
    }
}
