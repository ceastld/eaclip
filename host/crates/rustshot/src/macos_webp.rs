//! AppKit supplies one contiguous, premultiplied sRGB bitmap. Neither the
//! bitmap nor either callback may outlive this synchronous worker call.
use super::*;
use std::{ffi::c_void, io};

const FILE_LIMIT: usize = 64 * 1024 * 1024;

impl io::Write for EncodeContext<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.append(bytes) {
            Ok(bytes.len())
        } else {
            Err(io::Error::other("WebP output refused"))
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Frame<'a> {
    pixels: &'a [u8],
    width: u32,
    height: u32,
    source_bytes: u64,
}

fn encode(
    frame: Frame<'_>,
    options: WebpEncoding,
    limit: usize,
    poll: &dyn Fn() -> bool,
) -> crate::Result<Vec<u8>> {
    options.validate()?;
    let Frame {
        pixels,
        width,
        height,
        source_bytes,
    } = frame;
    let count = u64::from(width) * u64::from(height);
    let lossy = options.mode == WebpMode::Lossy;
    let side = if lossy {
        webp::WEBP_MAX_DIMENSION
    } else {
        16_384
    };
    if width > side
        || height > side
        || !(1..=MAX_PIXELS).contains(&count)
        || pixels.len() as u64 != count * 4
        || limit == 0
        || limit > FILE_LIMIT
        || poll()
    {
        return Err(budget_error());
    }
    let external = sum(&[source_bytes, pixels.len() as u64])?;
    // The original, adjusted bitmap and straight-alpha copy coexist. For
    // VP8L reserve room for filtered pixels and the encoder's buffered stream
    // before its bounded Write calls begin. VP8 has its own native model.
    let scratch = if lossy {
        0
    } else {
        NATIVE_FIXED_BYTES + count * 12
    };
    fits(&[external, pixels.len() as u64, scratch])?;
    let mut straight = Vec::new();
    straight.try_reserve_exact(pixels.len())?;
    let peak = sum(&[external, straight.capacity() as u64, scratch])?;
    fits(&[peak])?;
    for chunk in pixels.chunks(COPY_CHUNK_BYTES) {
        if poll() {
            return Err("WebP canceled".into());
        }
        for pixel in chunk.chunks_exact(4) {
            let a = u32::from(pixel[3]);
            let rgb = |n: usize| {
                if a == 0 {
                    0
                } else {
                    ((u32::from(pixel[n]) * 255 + a / 2) / a).min(255) as u8
                }
            };
            let (r, g, b) = (rgb(0), rgb(1), rgb(2));
            straight.extend_from_slice(&if lossy {
                [b, g, r, pixel[3]]
            } else {
                [r, g, b, pixel[3]]
            });
        }
    }
    let cancel = AtomicBool::new(false);
    let bytes = if lossy {
        let image = Image {
            width,
            height,
            bgra: straight,
            readback_ms: 0.,
        };
        encode_configured(&image, options.quality, external, limit, &cancel, |ctx| {
            ctx.poll = Some(poll)
        })?
    } else {
        let mut ctx = EncodeContext::new(peak, limit, &cancel);
        ctx.poll = Some(poll);
        if !ctx.check_cancel() {
            return Err("WebP canceled".into());
        }
        write_lossless_rgba(&straight, width, height, &mut ctx)?;
        ctx.bytes
    };
    // Hand off a single immutable result. Charge the NSData copy too.
    fits(&[external, bytes.capacity() as u64, bytes.len() as u64])?;
    if poll()
        || !bytes.starts_with(b"RIFF")
        || bytes.get(8..12) != Some(&b"WEBP"[..])
        || u32::from_le_bytes(bytes[4..8].try_into()?) as usize + 8 != bytes.len()
    {
        return Err("Invalid or canceled WebP output".into());
    }
    Ok(bytes)
}

type Poll = unsafe extern "C" fn(*mut c_void) -> bool;
type Store = unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool;

#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_webp_encode(
    data: *const u8,
    length: usize,
    width: u32,
    height: u32,
    source_bytes: u64,
    lossy: bool,
    quality: u32,
    job: *mut c_void,
    poll: Option<Poll>,
    sink: *mut c_void,
    store: Option<Store>,
) -> bool {
    let (Some(poll), Some(store)) = (poll, store) else {
        return false;
    };
    if data.is_null()
        || length == 0
        || length as u64 > MAX_PIXELS * 4
        || job.is_null()
        || sink.is_null()
        || !(1..=100).contains(&quality)
    {
        return false;
    }
    std::panic::catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: caller retains the context, job and sink during this call.
        // The two callbacks only poll cancellation and copy complete bytes.
        let pixels = unsafe { std::slice::from_raw_parts(data, length) };
        let frame = Frame {
            pixels,
            width,
            height,
            source_bytes,
        };
        let options = WebpEncoding {
            mode: if lossy {
                WebpMode::Lossy
            } else {
                WebpMode::Lossless
            },
            quality: quality as u8,
        };
        let Ok(bytes) = encode(frame, options, FILE_LIMIT, &|| unsafe { poll(job) }) else {
            return false;
        };
        unsafe { !poll(job) && store(sink, bytes.as_ptr(), bytes.len()) }
    }))
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Vec<u8> {
        let mut pixels = Vec::new();
        for y in 0..32 {
            for x in 0..64 {
                pixels.extend_from_slice(&match x / 16 {
                    0 => [0, 0, 0, 0],
                    1 => [117, 23, 7, 128],
                    2 => [10, 45, 210, 255],
                    _ => [x * 3, y * 7, (x ^ y) * 3, 255],
                });
            }
        }
        pixels
    }

    #[test]
    fn macos_webp_round_trip_keeps_alpha_and_color_channels() {
        let pixels = fixture();
        let encode_at = |mode, quality| {
            encode(
                Frame {
                    pixels: &pixels,
                    width: 64,
                    height: 32,
                    source_bytes: 8192,
                },
                WebpEncoding { mode, quality },
                FILE_LIMIT,
                &|| false,
            )
            .unwrap()
        };
        let lossless = encode_at(WebpMode::Lossless, 90);
        let low = encode_at(WebpMode::Lossy, 10);
        let high = encode_at(WebpMode::Lossy, 95);
        assert_ne!(low, high);
        for encoded in [&lossless, &low, &high] {
            let decoded = image::load_from_memory_with_format(encoded, image::ImageFormat::WebP)
                .unwrap()
                .to_rgba8();
            assert_eq!(decoded.dimensions(), (64, 32));
            for (dst, src) in decoded.pixels().zip(pixels.chunks_exact(4)) {
                assert_eq!(dst[3], src[3]);
            }
            assert!(decoded.get_pixel(39, 12)[2] > 160);
        }
        let precise = image::load_from_memory(&lossless).unwrap().to_rgba8();
        assert_eq!(precise.get_pixel(24, 12).0, [233, 46, 14, 128]);
    }

    #[test]
    fn macos_webp_ffi_refuses_invalid_or_canceled_jobs_without_output() {
        unsafe extern "C" fn poll(job: *mut c_void) -> bool {
            unsafe { *job.cast::<bool>() }
        }
        unsafe extern "C" fn store(sink: *mut c_void, data: *const u8, len: usize) -> bool {
            unsafe {
                let out = &mut *sink.cast::<Vec<u8>>();
                if !out.is_empty() {
                    return false;
                }
                out.extend_from_slice(std::slice::from_raw_parts(data, len));
            }
            true
        }
        let pixels = fixture();
        for (width, quality, mut stopped) in [
            (64, 0, false),
            (65, 95, false),
            (64, 95, true),
            (64, 95, false),
        ] {
            let mut output = Vec::<u8>::new();
            let accepted = unsafe {
                rustshot_webp_encode(
                    pixels.as_ptr(),
                    pixels.len(),
                    width,
                    32,
                    8192,
                    true,
                    quality,
                    std::ptr::from_mut(&mut stopped).cast(),
                    Some(poll),
                    std::ptr::from_mut(&mut output).cast(),
                    Some(store),
                )
            };
            let valid = !stopped && width == 64 && quality == 95;
            assert_eq!(accepted, valid);
            assert_eq!(output.is_empty(), !valid);
        }
    }

    #[test]
    fn macos_webp_enforces_limits_and_cancellation_before_publication() {
        let pixels = fixture();
        for mode in [WebpMode::Lossless, WebpMode::Lossy] {
            let attempt = |resident, limit, poll: &dyn Fn() -> bool| {
                encode(
                    Frame {
                        pixels: &pixels,
                        width: 64,
                        height: 32,
                        source_bytes: resident,
                    },
                    WebpEncoding { mode, quality: 80 },
                    limit,
                    poll,
                )
            };
            assert!(attempt(MAX_RESIDENT_BYTES, FILE_LIMIT, &|| false).is_err());
            assert!(attempt(0, 12, &|| false).is_err());
            let calls = std::cell::Cell::new(0);
            assert!(attempt(0, FILE_LIMIT, &|| {
                calls.set(calls.get() + 1);
                calls.get() >= 3
            })
            .is_err());
            assert!(calls.get() >= 3);
        }
    }
}
