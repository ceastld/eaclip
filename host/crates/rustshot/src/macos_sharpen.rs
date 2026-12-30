//! Core Graphics lends an exclusive premultiplied sRGB RGBA bitmap. Read
//! straight BGRA per pixel for the shared engine and commit only on success.
#[cfg(target_os = "macos")]
use crate::image_tool_sharpen as sharpen;
use crate::image_tools::{validate_output, ToolError, ToolLimits, ToolResult};
#[cfg(windows)]
use crate::image_transform::sharpen;
use std::ffi::c_void;

fn straight(p: &[u8]) -> [u8; 4] {
    let a = u32::from(p[3]);
    let channel = |c: u8| match a {
        0 | 255 => c,
        _ => ((u32::from(c) * 255 + a / 2) / a).min(255) as u8,
    };
    [channel(p[2]), channel(p[1]), channel(p[0]), p[3]]
}

fn process(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    amount: u16,
    check: impl Fn() -> ToolResult<()>,
) -> ToolResult<()> {
    check()?;
    let options = sharpen::SharpenOptions {
        amount_percent: amount,
        threshold: 0,
    };
    options.validate()?;
    let bytes = validate_output(width, height, ToolLimits::default())?;
    if rgba.len() != bytes {
        return Err(ToolError::Invalid("RGBA".into()));
    }
    if amount == 0 {
        return Ok(());
    }
    let mut output = sharpen::render_tiles(
        width,
        height,
        bytes,
        options,
        |i| straight(&rgba[i..i + 4]),
        &check,
    )?;
    for row in output.chunks_exact_mut(width as usize * 4) {
        check()?;
        for pixel in row.chunks_exact_mut(4) {
            pixel.swap(0, 2);
            let alpha = u16::from(pixel[3]);
            if alpha != 0 && alpha != 255 {
                for c in &mut pixel[..3] {
                    *c = ((u16::from(*c) * alpha + 127) / 255) as u8;
                }
            }
        }
    }
    check()?;
    rgba.copy_from_slice(&output);
    Ok(())
}

type Cancel = unsafe extern "C" fn(*mut c_void) -> bool;

// ToolOK / ToolInput / ToolSizeError / ToolCancel in macos_image_adjust.h.
// The caller keeps the context and pixel buffer alive and disjoint until
// return. The callback only polls cancellation, never the borrowed pixels.
#[no_mangle]
unsafe extern "C" fn rustshot_sharpen_rgba(
    data: *mut u8,
    len: usize,
    width: u32,
    height: u32,
    amount: u16,
    context: *mut c_void,
    cancel: Option<Cancel>,
) -> i32 {
    let Some(cancel) = cancel else { return 2 };
    if context.is_null()
        || data.is_null()
        || validate_output(width, height, ToolLimits::default()).ok() != Some(len)
    {
        return 3;
    }
    let result = std::panic::catch_unwind(|| {
        let pixels = unsafe { std::slice::from_raw_parts_mut(data, len) };
        process(pixels, width, height, amount, || {
            if unsafe { cancel(context) } {
                Err(ToolError::Cancelled)
            } else {
                Ok(())
            }
        })
    });
    match result {
        Ok(Ok(())) => 0,
        Ok(Err(ToolError::Cancelled)) => 6,
        Ok(Err(ToolError::Invalid(_))) => 3,
        _ => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::Image;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn sharpen_rgba_matches_shared_kernel_across_tiles_and_preserves_alpha() {
        let mut pixels = Vec::new();
        for _ in 0..4 {
            for x in 0..513 {
                let value = if x < 256 { 24 } else { 92 };
                let pixel = match x {
                    0 => [17, 31, 54, 0],
                    1 => [1, 0, 1, 1],
                    _ => [value, 70, 11, 128],
                };
                pixels.extend_from_slice(&pixel);
            }
        }
        let original = pixels.clone();
        let mut reference = Image {
            width: 513,
            height: 4,
            bgra: pixels.chunks_exact(4).flat_map(straight).collect(),
            readback_ms: 0.,
        };
        sharpen::apply(
            &mut reference,
            sharpen::SharpenOptions {
                amount_percent: 100,
                threshold: 0,
            },
            ToolLimits::default(),
            &AtomicBool::new(false),
        )
        .unwrap();
        process(&mut pixels, 513, 4, 0, || Ok(())).unwrap();
        assert_eq!(pixels, original);
        process(&mut pixels, 513, 4, 100, || Ok(())).unwrap();
        assert!(pixels[255 * 4] < 24 && pixels[256 * 4] > 92);
        assert_eq!(&pixels[..4], &original[..4]);
        for (i, p) in pixels.chunks_exact(4).enumerate() {
            let a = p[3];
            assert_eq!(a, original[4 * i + 3]);
            if a == 0 {
                continue;
            }
            for c in 0..3 {
                let expected = reference.bgra[4 * i + 2 - c];
                assert_eq!(
                    p[c],
                    ((u16::from(expected) * u16::from(a) + 127) / 255) as u8
                );
                assert!(p[c] <= a);
            }
        }
    }

    #[test]
    fn sharpen_rgba_cancels_mid_tile_without_committing_or_exceeding_limits() {
        unsafe extern "C" fn cancel(p: *mut c_void) -> bool {
            let count = unsafe { &mut *p.cast::<usize>() };
            *count += 1;
            *count >= 8
        }
        let mut count = 0usize;
        let ctx = std::ptr::from_mut(&mut count).cast::<c_void>();
        let mut pixels = [10, 20, 30, 255].repeat(512 * 16);
        pixels[4] = 80;
        let source = pixels.clone();
        let mut run = |width, height, amount| unsafe {
            rustshot_sharpen_rgba(
                pixels.as_mut_ptr(),
                pixels.len(),
                width,
                height,
                amount,
                ctx,
                Some(cancel),
            )
        };
        assert_eq!(run(65536, 1, 100), 3);
        assert_eq!(run(8001, 4000, 100), 3);
        assert_eq!(run(511, 16, 100), 3);
        assert_eq!(run(512, 16, 201), 3);
        assert_eq!(run(512, 16, 100), 6);
        assert!(count >= 8);
        assert_eq!(pixels, source);
    }
}
