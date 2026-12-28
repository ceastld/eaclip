//! Native-resolution image tiles owned by a single editor item.
use gpui::{point, px, size, Bounds, Pixels, RenderImage, Window};
use std::sync::Arc;

const MAX_TEXTURE_SIDE: u32 = 16_384;
const TILE: u32 = 4096;

pub(super) struct Preview {
    pub(super) dimensions: (u32, u32),
    tiles: Vec<Tile>,
}

struct Tile {
    bounds: Bounds<Pixels>,
    raster: Arc<RenderImage>,
}

impl Preview {
    /// Decode the first frame on the loading worker. Legacy .png files can
    /// actually contain JPEG or GIF bytes. Leave non-raster formats to GPUI.
    pub(super) fn load(path: &std::path::Path) -> Option<Self> {
        let reader = image::ImageReader::open(path)
            .ok()?
            .with_guessed_format()
            .ok()?;
        let mut buffer = reader.decode().ok()?.into_rgba8();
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
