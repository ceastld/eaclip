//! In-memory conversion for one explicit Copy as GIF. Never turn an
//! animation into its first frame or leave a file behind on cancellation.
use crate::clipboard_sync::{MAX_IMAGE_BYTES, MAX_IMAGE_PIXELS};
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use std::io::{self, Cursor, Write};

#[derive(Default)]
struct Output(Vec<u8>);

impl Write for Output {
    fn write(&mut self, part: &[u8]) -> io::Result<usize> {
        if part.len() > MAX_IMAGE_BYTES - self.0.len() {
            return Err(io::Error::other("GIF 超过 32 MiB。"));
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
        return Err("图片尺寸超出 GIF 限制。".into());
    }
    Ok(pixels)
}

pub(crate) fn encode(source: Vec<u8>) -> Result<Vec<u8>, String> {
    if source.is_empty() || source.len() > MAX_IMAGE_BYTES {
        return Err("请选择不超过 32 MiB 的图片。".into());
    }
    let format = image::guess_format(&source).map_err(|e| e.to_string())?;
    let input = Cursor::new(source.as_slice());
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_IMAGE_PIXELS * 8);
    if format == ImageFormat::Gif {
        if source.last() != Some(&0x3b) {
            return Err("GIF 数据不完整。".into());
        }
        let mut gif = image::codecs::gif::GifDecoder::new(input).map_err(|e| e.to_string())?;
        let pixels = dimensions(&gif)?;
        gif.set_limits(limits).map_err(|e| e.to_string())?;
        // Validate one frame at a time, including the tail. Preserve the
        // original palette, looping, disposal method, timing and metadata.
        let mut frames = gif.into_frames();
        let max_frames = (160_000_000 / pixels).min(1024);
        for index in 0..=max_frames {
            match frames.next() {
                None if index == 0 => return Err("GIF 没有可用帧。".into()),
                None => break,
                Some(Err(e)) => return Err(e.to_string()),
                Some(Ok(_)) if index == max_frames => return Err("GIF 动画过大。".into()),
                Some(Ok(_)) => {}
            }
        }
        drop(frames);
        return Ok(source);
    }
    let mut decoder: Box<dyn ImageDecoder + '_> = match format {
        ImageFormat::Png => {
            if !source.ends_with(b"\0\0\0\0IEND\xae\x42\x60\x82") {
                return Err("PNG 数据不完整。".into());
            }
            let png = image::codecs::png::PngDecoder::with_limits(input, limits.clone())
                .map_err(|e| e.to_string())?;
            if png.is_apng().map_err(|e| e.to_string())? {
                return Err("暂不支持将 APNG 动画转为 GIF。".into());
            }
            Box::new(png)
        }
        ImageFormat::WebP => {
            let webp = image::codecs::webp::WebPDecoder::new(input).map_err(|e| e.to_string())?;
            if webp.has_animation() {
                return Err("暂不支持将 WebP 动画转为 GIF。".into());
            }
            Box::new(webp)
        }
        ImageFormat::Jpeg | ImageFormat::Bmp => {
            let mut reader = ImageReader::with_format(input, format);
            reader.limits(limits.clone());
            Box::new(reader.into_decoder().map_err(|e| e.to_string())?)
        }
        _ => return Err("请选择 PNG、JPEG、BMP、静态 WebP 或 GIF 图片。".into()),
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
        return Err("GIF 输出不完整。".into());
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
        data.pop();
        assert!(encode(data).is_err());
    }
}
