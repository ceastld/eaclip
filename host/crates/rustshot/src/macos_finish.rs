//! AppKit bridge for the shared, straight-alpha screenshot finish compositor.
//! Input and output at the FFI boundary are top-left premultiplied sRGB BGRA.
use crate::{
    capture::Image,
    selection_finish::{
        FinishPreset, SelectionFinishStyle, MAX_BORDER_THICKNESS, MAX_CORNER_RADIUS, MAX_SHADOW_BLUR,
    },
};
use std::ffi::c_void;

// Keep in sync with RSFStyle. Radius, thickness and blur are in source pixels.
// Zero turns the corresponding effect off. Colours are opaque 0xAARRGGBB.
#[derive(Clone, Copy)]
#[repr(C)]
struct Style {
    radius: u32,
    thickness: u32,
    inside: u32,
    blur: u32,
    opacity: u32,
    border: u32,
    shadow: u32,
}

impl Style {
    fn model(self) -> Option<SelectionFinishStyle> {
        if self.radius > MAX_CORNER_RADIUS as u32
            || self.thickness > MAX_BORDER_THICKNESS as u32
            || self.inside > 1
            || self.blur > MAX_SHADOW_BLUR as u32
            || self.opacity > 100
        {
            return None;
        }
        Some(SelectionFinishStyle {
            corner_enabled: self.radius > 0,
            corner_radius: self.radius as f32,
            border_enabled: self.thickness > 0,
            border_thickness: self.thickness as f32,
            border_inside: self.inside == 1,
            border_color: self.border | 0xff00_0000,
            shadow_enabled: self.blur > 0 && self.opacity > 0,
            shadow_blur: self.blur as f32,
            shadow_opacity: self.opacity as f32 / 100.,
            shadow_color: self.shadow | 0xff00_0000,
            remember_enabled: false,
        })
    }
}

#[no_mangle]
extern "C" fn rustshot_finish_preset(index: u32) -> Style {
    let s = FinishPreset::ALL
        .get(index as usize)
        .copied()
        .unwrap_or_default()
        .defaults();
    Style {
        radius: if s.corner_enabled {
            s.corner_radius as u32
        } else {
            0
        },
        thickness: if s.border_enabled {
            s.border_thickness as u32
        } else {
            0
        },
        inside: u32::from(s.border_inside),
        blur: if s.shadow_enabled {
            s.shadow_blur as u32
        } else {
            0
        },
        opacity: (s.shadow_opacity * 100.).round() as u32,
        border: s.border_color,
        shadow: s.shadow_color,
    }
}

fn bounded(width: u32, height: u32) -> bool {
    width > 0 && height > 0 && width <= 32_768 && height <= 32_768 && width * height <= 40_000_000
}

fn decorate(
    style: Style,
    width: u32,
    height: u32,
    draw: impl FnOnce(&mut [u8]) -> bool,
) -> Option<Image> {
    let style = style.model()?;
    if !bounded(width, height) {
        return None;
    }
    let layout = style.layout(width, height).ok()?;
    if !bounded(layout.output_width, layout.output_height) {
        return None;
    }
    let count = (width * height) as usize;
    let mut bgra = Vec::new();
    bgra.try_reserve_exact(count * 4).ok()?;
    bgra.resize(count * 4, 0);
    if !draw(&mut bgra) {
        return None;
    }
    // The frame is rectangular even for a lasso or a packed selection. Keep
    // original transparent cutouts empty if an inner border crosses them.
    let mut holes = Vec::new();
    for (index, pixel) in bgra.chunks_exact_mut(4).enumerate() {
        let a = u32::from(pixel[3]);
        if a == 0 {
            if holes.is_empty() {
                let bytes = count.div_ceil(8);
                holes.try_reserve_exact(bytes).ok()?;
                holes.resize(bytes, 0_u8);
            }
            holes[index / 8] |= 1 << (index % 8);
            pixel.fill(0);
        } else if a != 255 {
            for c in &mut pixel[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    let mut output = style
        .compose(Image {
            width,
            height,
            bgra,
            readback_ms: 0.,
        })
        .ok()?;
    if !holes.is_empty() {
        let (x, y) = (layout.content_rect.x, layout.content_rect.y);
        for (i, bits) in holes.into_iter().enumerate() {
            let mut bits = bits;
            while bits != 0 {
                let j = (i * 8) as u32 + bits.trailing_zeros();
                let off = ((y + j / width) * output.width + x + j % width) as usize * 4;
                output.bgra[off..off + 4].fill(0);
                bits &= bits - 1;
            }
        }
    }
    for pixel in output.bgra.chunks_exact_mut(4) {
        let a = u32::from(pixel[3]);
        if a != 255 {
            for c in &mut pixel[..3] {
                *c = ((u32::from(*c) * a + 127) / 255) as u8;
            }
        }
    }
    Some(output)
}

#[repr(C)]
struct Output {
    width: u32,
    height: u32,
    bytes: *mut u8,
    len: usize,
}

// Draw synchronously into a Rust allocation. No foreign allocation is ever
// adopted by Vec, and no image reference or callback escapes this invocation.
#[no_mangle]
unsafe extern "C" fn rustshot_finish_render(
    style: Style,
    width: u32,
    height: u32,
    source: *const c_void,
    draw: unsafe extern "C" fn(*const c_void, *mut u8, usize) -> bool,
    out: *mut Output,
) -> bool {
    if source.is_null() || out.is_null() {
        return false;
    }
    std::panic::catch_unwind(|| {
        let Some(image) = decorate(style, width, height, |pixels| unsafe {
            draw(source, pixels.as_mut_ptr(), pixels.len())
        }) else {
            return false;
        };
        // Same boxed-slice ownership as rustshot_shape_render. Its data
        // provider callback rustshot_shape_release may run on any thread.
        let data = image.bgra.into_boxed_slice();
        unsafe {
            out.write(Output {
                width: image.width,
                height: image.height,
                len: data.len(),
                bytes: Box::into_raw(data).cast(),
            });
        }
        true
    })
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_finish_presets_match_shared_output_and_preserve_holes() {
        for (i, preset) in FinishPreset::ALL.iter().enumerate() {
            let style = rustshot_finish_preset(i as u32);
            let expected = preset
                .defaults()
                .compose(Image {
                    width: 48,
                    height: 40,
                    bgra: [120, 50, 14, 255].repeat(48 * 40),
                    readback_ms: 0.,
                })
                .unwrap();
            let result = decorate(style, 48, 40, |pixels| {
                pixels.copy_from_slice(&[120, 50, 14, 255].repeat(48 * 40));
                true
            })
            .unwrap();
            assert_eq!(
                (result.width, result.height),
                (expected.width, expected.height)
            );
            for (a, b) in result.bgra.chunks_exact(4).zip(expected.bgra.chunks_exact(4)) {
                assert_eq!(a[3], b[3]);
                for c in 0..3 {
                    assert_eq!(a[c] as u32, (b[c] as u32 * b[3] as u32 + 127) / 255);
                }
            }
        }
        let mut style = rustshot_finish_preset(4);
        style.inside = 1;
        let result = decorate(style, 48, 40, |pixels| {
            pixels.fill(255);
            pixels[24 * 4..25 * 4].fill(0);
            pixels[4000..4004].copy_from_slice(&[3, 19, 84, 127]);
            true
        })
        .unwrap();
        let pad = ((result.width - 48) / 2) as usize;
        let off = (pad * result.width as usize + pad) * 4;
        assert_eq!(result.bgra[off + 96..off + 100], [0; 4]);
        let at = off + 4 * (1000 / 48 * result.width as usize + 1000 % 48);
        assert_eq!(result.bgra[at..at + 4], [3, 19, 84, 127]);
    }

    #[test]
    fn macos_finish_validates_growth_before_reading_pixels() {
        let mut style = rustshot_finish_preset(4);
        for (w, h) in [(0, 1), (32768, 30), (8000, 5000), (u32::MAX, u32::MAX)] {
            assert!(decorate(style, w, h, |_| panic!("unexpected draw")).is_none());
        }
        style.radius = 61;
        assert!(decorate(style, 8, 8, |_| panic!("invalid radius")).is_none());
        assert!(decorate(rustshot_finish_preset(1), 8, 8, |_| false).is_none());
    }
}
