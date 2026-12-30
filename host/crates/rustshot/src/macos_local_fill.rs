//! Rectangles and freehand strokes share the same complete ring fill. AppKit
//! keeps the immutable drawing path. Only the sampled color goes into history.
use crate::local_fill::{erase_bgra, FillOptions, FillPath, FillStats, MAX_FILL_PIXELS};

#[derive(Debug, PartialEq, Eq)]
#[repr(i32)]
enum Rejected {
    Size = 1,
    Transparent = 2,
    Incomplete = 3,
    Unchanged = 4,
}

fn valid_area(width: u32, height: u32) -> bool {
    width != 0 && height != 0 && u64::from(width) * u64::from(height) <= MAX_FILL_PIXELS
}

// Called before Core Graphics allocates the scratch bitmap.
#[no_mangle]
extern "C" fn rustshot_local_fill_padding(width: u32, height: u32) -> u32 {
    let ring = u32::from(FillOptions::default().ring);
    if width == 0
        || height == 0
        || !valid_area(
            width.saturating_add(2 * ring),
            height.saturating_add(2 * ring),
        )
    {
        return 0;
    }
    ring
}

fn complete(stats: FillStats, expected: u32) -> bool {
    // Boundary fallbacks may use different colors for different pixels.
    // Only the ring path produces a single, complete, uniform fill.
    stats.path == FillPath::Ring && stats.requested == expected && stats.filled == expected
}

fn fill_color(
    scratch: &mut [u8],
    width: u32,
    height: u32,
    brush: Option<&[u8]>,
) -> Result<u32, Rejected> {
    let options = FillOptions::default();
    let ring = usize::from(options.ring);
    if !valid_area(width, height) {
        return Err(Rejected::Size);
    }
    let (w, h) = (width as usize, height as usize);
    let total = w * h;
    if w <= 2 * ring || h <= 2 * ring || scratch.len() != total * 4 {
        return Err(Rejected::Size);
    }
    if scratch.chunks_exact(4).any(|p| p[3] != 255) {
        return Err(Rejected::Transparent);
    }
    let mut rectangle = Vec::new();
    let mask = if let Some(mask) = brush {
        if mask.len() != total {
            return Err(Rejected::Size);
        }
        mask
    } else {
        rectangle
            .try_reserve_exact(total)
            .map_err(|_| Rejected::Size)?;
        rectangle.resize(total, 0u8);
        for y in ring..h - ring {
            rectangle[y * w + ring..(y + 1) * w - ring].fill(255);
        }
        &rectangle
    };
    // Never accept a clipped sampling border or infer the color from an
    // unpainted corner of a bent stroke. Gray8 is binary, with no feathering.
    let mut start = 0;
    let mut first = [0; 4];
    let mut uniform = true;
    let mut expected = 0;
    for (y, row) in mask.chunks_exact(w).enumerate() {
        for (x, &value) in row.iter().enumerate() {
            if value == 0 {
                continue;
            }
            if value != 255 || x < ring || y < ring || x >= w - ring || y >= h - ring {
                return Err(Rejected::Incomplete);
            }
            let i = (y * w + x) * 4;
            if expected == 0 {
                start = i;
                first.copy_from_slice(&scratch[i..i + 4]);
            }
            uniform = uniform && scratch[i..i + 4] == first;
            expected += 1;
        }
    }
    if expected == 0 {
        return Err(Rejected::Incomplete);
    }
    let stats = erase_bgra(scratch, width, height, w * 4, mask, w, options)
        .map_err(|_| Rejected::Incomplete)?;
    if !complete(stats, expected) {
        return Err(Rejected::Incomplete);
    }
    let pixel = &scratch[start..start + 4];
    if uniform && pixel == first {
        return Err(Rejected::Unchanged);
    }
    Ok(u32::from_be_bytes([0, pixel[2], pixel[1], pixel[0]]))
}

// AppKit supplies one private, tightly packed, premultiplied BGRA bitmap.
// The optional Gray8 mask is tightly packed too. All pointers remain valid
// and disjoint for this synchronous call. NULL with length zero means a box.
#[no_mangle]
unsafe extern "C" fn rustshot_local_fill_color(
    scratch: *mut u8,
    length: usize,
    width: u32,
    height: u32,
    mask: *const u8,
    mask_len: usize,
    rgb: *mut u32,
) -> i32 {
    if scratch.is_null()
        || rgb.is_null()
        || !valid_area(width, height)
        || length != width as usize * height as usize * 4
        || (mask.is_null() && mask_len != 0)
        || (!mask.is_null() && mask_len != length / 4)
    {
        return Rejected::Size as i32;
    }
    std::panic::catch_unwind(|| {
        let data = unsafe { std::slice::from_raw_parts_mut(scratch, length) };
        let brush = (!mask.is_null()).then(|| unsafe { std::slice::from_raw_parts(mask, mask_len) });
        match fill_color(data, width, height, brush) {
            Ok(color) => {
                unsafe {
                    rgb.write(color);
                }
                0
            }
            Err(err) => err as i32,
        }
    })
    .unwrap_or(Rejected::Incomplete as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_fill_brush_samples_only_the_stroke_ring_and_leaves_gaps_intact() {
        // The diagonal's bounding box has a mostly blue border. Only green
        // pixels surround the actual stroke. Its top-left corner is unpainted.
        let mut pixels = [220, 20, 10, 255].repeat(32 * 20);
        let mut mask = vec![0u8; 32 * 20];
        for x in 2..30 {
            let y = 2 + (29 - x) * 15 / 27;
            mask[32 * y + x] = 255;
        }
        for (i, value) in mask.iter().enumerate() {
            if *value == 0 {
                continue;
            }
            for y in i / 32 - 2..=i / 32 + 2 {
                for x in i % 32 - 2..=i % 32 + 2 {
                    let j = y * 32 + x;
                    if mask[j] == 0 {
                        pixels[j * 4..j * 4 + 4].copy_from_slice(&[5, 183, 17, 255]);
                    }
                }
            }
        }
        let before = pixels.clone();
        let mut rgb = 0;
        let result = unsafe {
            rustshot_local_fill_color(
                pixels.as_mut_ptr(),
                pixels.len(),
                32,
                20,
                mask.as_ptr(),
                mask.len(),
                &mut rgb,
            )
        };
        assert_eq!(result, 0);
        assert_eq!(rgb, 0x11b705);
        for (i, &m) in mask.iter().enumerate() {
            let expected = if m == 0 {
                &before[i * 4..i * 4 + 4]
            } else {
                &[5, 183, 17, 255][..]
            };
            assert_eq!(&pixels[i * 4..i * 4 + 4], expected);
        }
        assert_eq!(
            fill_color(&mut pixels, 32, 20, Some(&mask)),
            Err(Rejected::Unchanged)
        );
    }

    #[test]
    fn local_fill_brush_rejects_empty_short_soft_and_clipped_masks() {
        let mut pixels = [40, 90, 200, 255].repeat(9 * 7);
        let mut mask = [0u8; 9 * 7];
        let mut rgb = 0xabcdef;
        let before = pixels.clone();
        for (index, value, len) in [(30, 0, 63), (30, 255, 62), (30, 9, 63), (28, 255, 63)] {
            mask.fill(0);
            mask[index] = value;
            let code = unsafe {
                rustshot_local_fill_color(
                    pixels.as_mut_ptr(),
                    pixels.len(),
                    9,
                    7,
                    mask.as_ptr(),
                    len,
                    &mut rgb,
                )
            };
            assert_ne!(code, 0);
            assert_eq!(pixels, before);
            assert_eq!(rgb, 0xabcdef);
        }
    }

    #[test]
    fn local_fill_rect_samples_the_ring_and_preserves_bgra_channels() {
        let mut pixels = [25, 70, 180, 255].repeat(8 * 7);
        for y in 2..5 {
            for x in 2..6 {
                let i = 4 * (8 * y + x);
                pixels[i..i + 4].copy_from_slice(&[231, 45, 21, 255]);
            }
        }
        pixels[..4].copy_from_slice(&[0, 0, 0, 255]);
        let mut rgb = 0;
        let status = unsafe {
            rustshot_local_fill_color(
                pixels.as_mut_ptr(),
                pixels.len(),
                8,
                7,
                std::ptr::null(),
                0,
                &mut rgb,
            )
        };
        assert_eq!(status, 0);
        assert_eq!(rgb, 0xb44619);
        assert_eq!(&pixels[..4], &[0, 0, 0, 255]);
        assert!(pixels[4..].chunks_exact(4).all(|p| p == [25, 70, 180, 255]));
        assert_eq!(fill_color(&mut pixels, 8, 7, None), Err(Rejected::Unchanged));
    }

    #[test]
    fn local_fill_rect_rejects_translucent_targets_and_samples_before_writing() {
        for index in [0, 2 * 5 + 2, 24] {
            let mut pixels = [4, 12, 24, 255].repeat(25);
            pixels[4 * index + 3] = 254;
            let before = pixels.clone();
            assert_eq!(
                fill_color(&mut pixels, 5, 5, None),
                Err(Rejected::Transparent)
            );
            assert_eq!(pixels, before);
        }
    }

    #[test]
    fn local_fill_rect_budget_includes_padding_and_rejects_partial_results() {
        assert_eq!(rustshot_local_fill_padding(1, 1), 2);
        assert_eq!(rustshot_local_fill_padding(0, 1), 0);
        assert_eq!(rustshot_local_fill_padding(7996, 3996), 2);
        assert_eq!(rustshot_local_fill_padding(7997, 3996), 0);
        assert_eq!(rustshot_local_fill_padding(u32::MAX, u32::MAX), 0);
        let mut pixels = [0u8; 4 * 24];
        let mut rgb = 0x123456;
        assert_ne!(
            unsafe {
                rustshot_local_fill_color(
                    pixels.as_mut_ptr(),
                    pixels.len(),
                    5,
                    5,
                    std::ptr::null(),
                    0,
                    &mut rgb,
                )
            },
            0
        );
        assert_eq!(rgb, 0x123456);
        for stats in [
            FillStats {
                path: FillPath::Boundary,
                requested: 4,
                filled: 4,
            },
            FillStats {
                path: FillPath::Ring,
                requested: 4,
                filled: 3,
            },
            FillStats {
                path: FillPath::Ring,
                requested: 3,
                filled: 3,
            },
        ] {
            assert!(!complete(stats, 4));
        }
    }
}
