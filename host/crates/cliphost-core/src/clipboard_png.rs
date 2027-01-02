//! Packed Windows DIBs carry their color information separately from the pixels.
//! Copy the declaration without transforming samples or opening linked profiles.

use png::SrgbRenderingIntent as Intent;
use std::borrow::Cow;

const PROFILE_EMBEDDED: u32 = 0x4D42_4544;
const PROFILE_LINKED: u32 = 0x4C49_4E4B;
pub(super) const LCS_SRGB: u32 = 0x7352_4742;

/// A registered PNG is already encoded. Bound its chunks through IEND rather
/// than persisting unrelated HGLOBAL allocation bytes. A truncated stream must
/// not shadow a usable DIB. Leave pixel decoding to the decoder.
#[cfg(windows)]
pub(super) fn registered(mut bytes: Vec<u8>) -> Option<Vec<u8>> {
    const IEND_CRC: [u8; 4] = [0xae, 0x42, 0x60, 0x82];
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        return None;
    }
    let mut cursor = 8usize;
    let mut has_image = false;
    loop {
        let chunk = bytes.get(cursor..)?.get(..8)?;
        let size = u32::from_be_bytes(chunk[..4].try_into().ok()?) as usize;
        let end = cursor.checked_add(12)?.checked_add(size)?;
        if end > bytes.len() {
            return None;
        }
        match &chunk[4..] {
            b"IHDR" if cursor != 8 => return None,
            b"IDAT" if size != 0 => has_image = true,
            // A complete IEND always ends in this CRC. HGLOBAL padding can
            // otherwise make an interrupted final write look complete.
            b"IEND" if size == 0 && has_image && bytes[end - 4..end] == IEND_CRC => {
                bytes.truncate(end);
                return Some(bytes);
            }
            b"IEND" => return None,
            _ => {}
        }
        cursor = end;
    }
}

pub(super) enum Color<'a> {
    Unspecified,
    Srgb(Intent),
    Icc(&'a [u8]),
}

impl<'a> Color<'a> {
    /// The V5 header starts at byte zero. In a packed DIB, a profile follows
    /// the pixel array, possibly with a gap and extra allocation bytes.
    pub(super) fn from_v5(bytes: &'a [u8], pixel_end: usize) -> Option<Self> {
        let header = bytes.get(..super::BITMAPV5HEADER_SIZE)?;
        let field = |start: usize| u32::from_le_bytes(header[start..start + 4].try_into().unwrap());
        let space = field(56);
        let offset = field(112) as usize;
        let len = field(116) as usize;
        if offset != 0 || len != 0 {
            if !matches!(space, PROFILE_LINKED | PROFILE_EMBEDDED) || offset < pixel_end || len == 0
            {
                return None;
            }
            let profile = bytes.get(offset..offset.checked_add(len)?)?;
            // Invalid profile contents do not invalidate an independently
            // bounded pixel array. A linked profile contains a file name.
            if space == PROFILE_EMBEDDED && is_rgb_profile(profile) {
                return Some(Self::Icc(profile));
            }
        }
        if space == LCS_SRGB {
            return Some(Self::Srgb(match field(108) {
                1 => Intent::Saturation,           // LCS_GM_BUSINESS
                2 => Intent::RelativeColorimetric, // LCS_GM_GRAPHICS
                8 => Intent::AbsoluteColorimetric, // LCS_GM_ABS_COLORIMETRIC
                _ => Intent::Perceptual,           // LCS_GM_IMAGES or unspecified
            }));
        }
        Some(Self::Unspecified)
    }
}

// ICC headers and tag tables are big-endian. Check the envelope, not the
// vendor-specific tag contents. Do not copy trailing bytes outside the profile.
pub(super) fn is_rgb_profile(data: &[u8]) -> bool {
    if data.len() < 132 || &data[36..40] != b"acsp" || &data[16..20] != b"RGB " {
        return false;
    }
    let word = |bytes: &[u8]| u32::from_be_bytes(bytes.try_into().unwrap()) as usize;
    let tags = word(&data[128..132]);
    if word(&data[..4]) != data.len() || tags == 0 || tags > (data.len() - 132) / 12 {
        return false;
    }
    let table_end = 132 + tags * 12;
    data[132..table_end].chunks_exact(12).all(|tag| {
        let offset = word(&tag[4..8]);
        let size = word(&tag[8..12]);
        // Some writers pack consecutive curve tags without word padding.
        // We copy the bounded byte string and never dereference typed offsets.
        offset >= table_end
            && size >= 8
            && offset
                .checked_add(size)
                .is_some_and(|end| end <= data.len())
    })
}

pub(super) fn encode(
    pixels: &[u8],
    width: u32,
    height: u32,
    alpha: bool,
    color: Color<'_>,
) -> Option<Vec<u8>> {
    let mut info = png::Info::with_size(width, height);
    info.color_type = if alpha {
        png::ColorType::Rgba
    } else {
        png::ColorType::Rgb
    };
    info.bit_depth = png::BitDepth::Eight;
    match color {
        Color::Srgb(intent) => info.srgb = Some(intent),
        Color::Icc(bytes) => info.icc_profile = Some(Cow::Borrowed(bytes)),
        Color::Unspecified => {}
    }
    let mut out = Vec::new();
    let mut encoder = png::Encoder::with_info(&mut out, info).ok()?;
    encoder.set_compression(png::Compression::Fast);
    encoder.set_filter(png::Filter::Adaptive);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(pixels).ok()?;
    writer.finish().ok()?;
    Some(out)
}
