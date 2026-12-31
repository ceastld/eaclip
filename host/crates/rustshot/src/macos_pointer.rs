//! Tiny, synchronous transforms for the native pointer responders.
use crate::{pin_color_display::ColorDisplay, pointer_math};

#[no_mangle]
unsafe extern "C" fn rustshot_loupe_tile(
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    out: *mut [u32; 6],
) -> bool {
    let Some((r, (cx, cy))) = pointer_math::sample_tile(width, height, x, y) else {
        return false;
    };
    if out.is_null() {
        return false;
    }
    unsafe { out.write([r.x, r.y, r.width, r.height, cx, cy]) };
    true
}

#[no_mangle]
unsafe extern "C" fn rustshot_loupe_labels(
    rgb: u32,
    x: i32,
    y: i32,
    left: i32,
    top: i32,
    hex: bool,
    relative: bool,
    out: *mut [u8; 64],
) -> bool {
    if out.is_null() {
        return false;
    }
    let (Some(x), Some(y)) = (x.checked_add(left), y.checked_add(top)) else {
        return false;
    };
    let mut display = ColorDisplay::default();
    display.observe(hex, relative, true);
    let color = display.format_color((rgb | 0xff00_0000).to_le_bytes());
    let coords = display.format_coords((x, y), (left, top));
    if color.len() >= 24 || coords.len() >= 40 {
        return false;
    }
    let mut text = [0; 64];
    text[..color.len()].copy_from_slice(color.as_bytes());
    text[24..24 + coords.len()].copy_from_slice(coords.as_bytes());
    unsafe { out.write(text) };
    true
}

/// AppKit supplies the image rect in local points before and after zoom. Screen
/// coordinates can be negative. The previous sample is valid only if the frame,
/// projection, backing scale and anchor mode still match the previous event.
#[no_mangle]
unsafe extern "C" fn rustshot_pin_anchor(
    geometry: *const [f64; 10],
    reuse: bool,
    state: *mut [f64; 6],
) -> bool {
    if geometry.is_null() || state.is_null() {
        return false;
    }
    let g = unsafe { geometry.read() };
    let [x, y, px, py, bx, by, before, ax, ay, after] = g;
    if !g.iter().all(|v| v.is_finite()) || before <= 0. || after <= 0. {
        return false;
    }
    let prior = reuse.then(|| {
        let [sx, sy, ix, iy, _, _] = unsafe { state.read() };
        ((sx, sy), (ix, iy))
    });
    let (screen, pixel) =
        pointer_math::anchor_point(prior, (x + px, y + py), (px, py), (bx, by), before);
    let (ox, oy) = pointer_math::zoom_origin(screen, pixel, (ax, ay), after);
    let result = [screen.0, screen.1, pixel.0, pixel.1, ox, oy];
    if !result.iter().all(|v| v.is_finite()) {
        return false;
    }
    unsafe { state.write(result) };
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_loupe_labels_and_zoom_reject_invalid_inputs() {
        let mut text = [0; 64];
        unsafe {
            assert!(rustshot_loupe_labels(
                0x123456, 7, 9, -20, 30, true, false, &mut text
            ));
            assert_eq!(&text[..8], b"#123456\0");
            assert_eq!(&text[24..37], b"( -13 , 39 )\0");
            assert!(!rustshot_loupe_labels(
                0,
                i32::MAX,
                0,
                1,
                0,
                false,
                false,
                &mut text
            ));
            let mut zoom = [0.; 6];
            assert!(!rustshot_pin_anchor(&[0.; 10], false, &mut zoom));
            assert!(!rustshot_pin_anchor(&[f64::NAN; 10], false, &mut zoom));
        }
    }
}
