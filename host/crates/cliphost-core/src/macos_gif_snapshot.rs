//! In-memory conversion for one explicit Copy as GIF. Never turn an
//! animation into its first frame or leave a file behind on cancellation.
use crate::clipboard_sync::{MAX_IMAGE_BYTES, MAX_IMAGE_PIXELS};
use crate::i18n::tr;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use std::io::{self, Cursor, Write};

#[derive(Default)]
struct Output(Vec<u8>);

impl Write for Output {
    fn write(&mut self, part: &[u8]) -> io::Result<usize> {
        if part.len() > MAX_IMAGE_BYTES - self.0.len() {
            return Err(io::Error::other(tr(
                "GIF 超过 32 MiB。",
                "The GIF exceeds 32 MiB.",
            )));
        }
        self.0.extend_from_slice(part);
        Ok(part.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn dimensions(decoder: &dyn ImageDecoder) -> Result<u64, String> {
    let (w, h) = decoder.dimensions();
    let pixels = u64::from(w) * u64::from(h);
    if pixels == 0 || pixels > MAX_IMAGE_PIXELS || w.max(h) > u32::from(u16::MAX) {
        return Err(tr(
            "图片尺寸超出 GIF 限制。",
            "The image dimensions exceed the GIF limit.",
        )
        .into());
    }
    Ok(pixels)
}

pub(crate) const GIF_PIXEL_BUDGET: u64 = 160_000_000;

// Validate every frame, sharing a decoded-pixel budget across a batch.
// Keep the original palette, looping, disposal method, timing and metadata.
pub(crate) fn validate_animation(source: &[u8], remaining: &mut u64) -> Result<(), String> {
    if source.len() > MAX_IMAGE_BYTES || source.last() != Some(&0x3b) {
        return Err(tr("GIF 数据不完整。", "The GIF data is incomplete.").into());
    }
    let mut gif =
        image::codecs::gif::GifDecoder::new(Cursor::new(source)).map_err(|e| e.to_string())?;
    let pixels = dimensions(&gif)?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_IMAGE_PIXELS * 8);
    gif.set_limits(limits).map_err(|e| e.to_string())?;
    let mut count = 0;
    for frame in gif.into_frames() {
        frame.map_err(|e| e.to_string())?;
        count += 1;
        if count > 1024 || *remaining < pixels {
            return Err(tr("GIF 动画过大。", "The animated GIF is too large.").into());
        }
        *remaining -= pixels;
    }
    if count == 0 {
        return Err(tr("GIF 没有可用帧。", "The GIF has no usable frames.").into());
    }
    Ok(())
}

pub(crate) fn encode(source: Vec<u8>) -> Result<Vec<u8>, String> {
    if source.is_empty() || source.len() > MAX_IMAGE_BYTES {
        return Err(tr(
            "请选择不超过 32 MiB 的图片。",
            "Choose an image up to 32 MiB.",
        )
        .into());
    }
    let format = image::guess_format(&source).map_err(|e| e.to_string())?;
    if format == ImageFormat::Gif {
        let mut remaining = GIF_PIXEL_BUDGET;
        validate_animation(&source, &mut remaining)?;
        return Ok(source);
    }
    let input = Cursor::new(source.as_slice());
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_IMAGE_PIXELS * 8);
    let mut decoder: Box<dyn ImageDecoder + '_> = match format {
        ImageFormat::Png => {
            if !source.ends_with(b"\0\0\0\0IEND\xae\x42\x60\x82") {
                return Err(tr("PNG 数据不完整。", "The PNG data is incomplete.").into());
            }
            let png = image::codecs::png::PngDecoder::with_limits(input, limits.clone())
                .map_err(|e| e.to_string())?;
            if png.is_apng().map_err(|e| e.to_string())? {
                return Err(tr(
                    "暂不支持将 APNG 动画转为 GIF。",
                    "Converting animated PNG to GIF is unavailable.",
                )
                .into());
            }
            Box::new(png)
        }
        ImageFormat::WebP => {
            let webp = image::codecs::webp::WebPDecoder::new(input).map_err(|e| e.to_string())?;
            if webp.has_animation() {
                return Err(tr(
                    "暂不支持将 WebP 动画转为 GIF。",
                    "Converting animated WebP to GIF is unavailable.",
                )
                .into());
            }
            Box::new(webp)
        }
        ImageFormat::Jpeg | ImageFormat::Bmp => {
            let mut reader = ImageReader::with_format(input, format);
            reader.limits(limits.clone());
            Box::new(reader.into_decoder().map_err(|e| e.to_string())?)
        }
        _ => {
            return Err(tr(
                "请选择 PNG、JPEG、BMP、静态 WebP 或 GIF 图片。",
                "Choose a PNG, JPEG, BMP, still WebP or GIF image.",
            )
            .into())
        }
    };
    dimensions(&*decoder)?;
    decoder.set_limits(limits).map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().map_err(|e| e.to_string())?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    image.apply_orientation(orientation);
    let mut out = Output::default();
    image::codecs::gif::GifEncoder::new_with_speed(&mut out, 10)
        .encode_frame(image::Frame::new(image.into_rgba8()))
        .map_err(|e| e.to_string())?;
    if out.0.last() != Some(&0x3b) {
        return Err(tr("GIF 输出不完整。", "The GIF output is incomplete.").into());
    }
    Ok(out.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_gif_snapshot_keeps_transparency_and_refuses_incomplete_images() {
        let mut original = image::RgbaImage::from_pixel(5, 2, image::Rgba([0, 160, 220, 255]));
        original.put_pixel(1, 1, image::Rgba([0, 0, 0, 0]));
        let mut png = Cursor::new(Vec::new());
        original.write_to(&mut png, ImageFormat::Png).unwrap();
        let mut bytes = png.into_inner();
        let gif = encode(bytes.clone()).unwrap();
        assert_eq!(image::guess_format(&gif).unwrap(), ImageFormat::Gif);
        assert_eq!(image::load_from_memory(&gif).unwrap().to_rgba8(), original);
        bytes.pop();
        assert!(encode(bytes).is_err());
        assert!(encode(vec![]).is_err());
        assert!(encode(b"GIF89a;".to_vec()).is_err());
        assert!(encode(b"broken".to_vec()).is_err());
    }

    #[test]
    fn macos_gif_snapshot_preserves_all_frames_and_rejects_a_truncated_tail() {
        let mut data = Vec::new();
        {
            let mut writer = image::codecs::gif::GifEncoder::new(&mut data);
            writer
                .set_repeat(image::codecs::gif::Repeat::Infinite)
                .unwrap();
            for level in [32, 128, 255] {
                writer
                    .encode_frame(image::Frame::from_parts(
                        image::RgbaImage::from_pixel(6, 4, image::Rgba([level, 0, 110, 255])),
                        0,
                        0,
                        image::Delay::from_numer_denom_ms(120, 1),
                    ))
                    .unwrap();
            }
        }
        assert_eq!(encode(data.clone()).unwrap(), data);
        let mut budget = 6 * 4 * 5;
        validate_animation(&data, &mut budget).unwrap();
        assert_eq!(budget, 6 * 4 * 2);
        assert!(validate_animation(&data, &mut budget).is_err());
        // Corrupt the last image descriptor but keep the GIF trailer and
        // the first two decodable frames intact.
        let last_frame = data.windows(3).rposition(|w| w == [0x21, 0xf9, 4]).unwrap();
        let mut damaged = data[..last_frame + 8].to_vec();
        damaged.extend_from_slice(&[0x2c, 0, 0, 0x3b]);
        assert!(image::load_from_memory(&damaged).is_ok());
        assert!(encode(damaged).is_err());
        data.pop();
        assert!(encode(data).is_err());
    }
}
