//! A rectangular fill only needs the completed ring color. The caller owns
//! the scratch bitmap and never passes the editor's source or committed data.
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
    // Only the ring path produces a single, complete, uniform rectangle.
    stats.path == FillPath::Ring && stats.requested == expected && stats.filled == expected
}

fn rectangle_color(scratch: &mut [u8], width: u32, height: u32) -> Result<u32, Rejected> {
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
    let mut mask = Vec::new();
    mask.try_reserve_exact(total).map_err(|_| Rejected::Size)?;
    mask.resize(total, 0u8);
    let start = (ring * w + ring) * 4;
    let first: [u8; 4] = scratch[start..start + 4]
        .try_into()
        .map_err(|_| Rejected::Size)?;
    let mut uniform = true;
    for y in ring..h - ring {
        let a = y * w + ring;
        let b = (y + 1) * w - ring;
        mask[a..b].fill(255);
        uniform = uniform && scratch[4 * a..4 * b].chunks_exact(4).all(|p| p == first);
    }
    let stats = erase_bgra(scratch, width, height, w * 4, &mask, w, options)
        .map_err(|_| Rejected::Incomplete)?;
    let expected = ((w - 2 * ring) * (h - 2 * ring)) as u32;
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
// Both pointers remain valid and disjoint for this synchronous call.
#[no_mangle]
unsafe extern "C" fn rustshot_local_fill_color(
    scratch: *mut u8,
    length: usize,
    width: u32,
    height: u32,
    rgb: *mut u32,
) -> i32 {
    if scratch.is_null()
        || rgb.is_null()
        || !valid_area(width, height)
        || length != width as usize * height as usize * 4
    {
        return Rejected::Size as i32;
    }
    std::panic::catch_unwind(|| {
        let data = unsafe { std::slice::from_raw_parts_mut(scratch, length) };
        match rectangle_color(data, width, height) {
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
        let status =
            unsafe { rustshot_local_fill_color(pixels.as_mut_ptr(), pixels.len(), 8, 7, &mut rgb) };
        assert_eq!(status, 0);
        assert_eq!(rgb, 0xb44619);
        assert_eq!(&pixels[..4], &[0, 0, 0, 255]);
        assert!(pixels[4..].chunks_exact(4).all(|p| p == [25, 70, 180, 255]));
        assert_eq!(rectangle_color(&mut pixels, 8, 7), Err(Rejected::Unchanged));
    }

    #[test]
    fn local_fill_rect_rejects_translucent_targets_and_samples_before_writing() {
        for index in [0, 2 * 5 + 2, 24] {
            let mut pixels = [4, 12, 24, 255].repeat(25);
            pixels[4 * index + 3] = 254;
            let before = pixels.clone();
            assert_eq!(
                rectangle_color(&mut pixels, 5, 5),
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
            unsafe { rustshot_local_fill_color(pixels.as_mut_ptr(), pixels.len(), 5, 5, &mut rgb) },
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
