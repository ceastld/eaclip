//! Pure pin processing. Parameters always refer to the unadjusted image.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Adjustments {
    pub turns: u8,
    pub flip_x: bool,
    pub flip_y: bool,
    pub grayscale: bool,
    pub invert: bool,
    pub brightness: i16,
}

impl Adjustments {
    pub fn rotated(mut self, delta: i8) -> Self {
        self.turns = (self.turns as i8 + delta).rem_euclid(4) as u8;
        if delta.rem_euclid(2) == 1 {
            std::mem::swap(&mut self.flip_x, &mut self.flip_y);
        }
        self
    }

    #[cfg(any(windows, test))]
    pub fn dimensions(self, w: u32, h: u32) -> (u32, u32) {
        if self.turns.is_multiple_of(2) {
            (w, h)
        } else {
            (h, w)
        }
    }

    // Unassociated Windows BGRA uses a ceiling of 255. For AppKit's
    // premultiplied RGBA both inversion and the brightness step scale by A.
    #[inline]
    pub(super) fn rgb(self, r: u8, g: u8, b: u8, ceiling: u8) -> [u8; 3] {
        let gray = ((r as u32 * 77 + g as u32 * 150 + b as u32 * 29 + 128) >> 8) as u8;
        let full = self.brightness as i32 * 255 / 100;
        let delta = if ceiling == 255 {
            full
        } else {
            (full.abs() * ceiling as i32 + 127) / 255 * full.signum()
        };
        [r, g, b].map(|channel| {
            let value = if self.grayscale { gray } else { channel } as i32;
            let value = if self.invert {
                ceiling as i32 - value
            } else {
                value
            };
            (value + delta).clamp(0, ceiling as i32) as u8
        })
    }
}

#[cfg(any(target_os = "macos", test))]
mod native {
    use super::Adjustments;

    // RSPinTuning in macos_pin.m. No C booleans or unchecked enum discriminants.
    #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
    #[repr(C)]
    struct Tuning {
        turns: u8,
        flip_x: u8,
        flip_y: u8,
        gray: u8,
        invert: u8,
        brightness: i8,
    }

    impl Tuning {
        fn settings(self) -> Adjustments {
            Adjustments {
                turns: self.turns % 4,
                flip_x: self.flip_x != 0,
                flip_y: self.flip_y != 0,
                grayscale: self.gray != 0,
                invert: self.invert != 0,
                brightness: i16::from(self.brightness).clamp(-100, 100),
            }
        }
    }

    #[cfg_attr(target_os = "macos", no_mangle)]
    extern "C" fn rustshot_pin_tune(previous: Tuning, digit: u8) -> Tuning {
        let mut next = previous.settings();
        match digit {
            0 => return Tuning::default(),
            1 => next = next.rotated(1),
            2 => next = next.rotated(-1),
            3 => next.flip_x = !next.flip_x,
            4 => next.flip_y = !next.flip_y,
            5 => next.grayscale = !next.grayscale,
            6 => next.invert = !next.invert,
            7 => next.brightness = (next.brightness + 10).min(100),
            8 => next.brightness = (next.brightness - 10).max(-100),
            _ => return previous,
        }
        Tuning {
            turns: next.turns,
            flip_x: next.flip_x.into(),
            flip_y: next.flip_y.into(),
            gray: next.grayscale.into(),
            invert: next.invert.into(),
            brightness: next.brightness as i8,
        }
    }

    // SAFETY: the caller owns a contiguous width*height RGBA bitmap exclusively
    // during this synchronous call. The CGContext already applied geometry.
    #[cfg_attr(target_os = "macos", no_mangle)]
    unsafe extern "C" fn rustshot_pin_tint(
        tuning: Tuning,
        pixels: *mut u8,
        width: usize,
        height: usize,
    ) -> bool {
        if pixels.is_null() || width == 0 || height == 0 || width > 40_000_000 / height {
            return false;
        }
        let settings = tuning.settings();
        if !settings.invert && !settings.grayscale && settings.brightness == 0 {
            return true;
        }
        let rgba = unsafe { std::slice::from_raw_parts_mut(pixels, width * height * 4) };
        for p in rgba.chunks_exact_mut(4) {
            let rgb = settings.rgb(p[0], p[1], p[2], p[3]);
            p[..3].copy_from_slice(&rgb);
        }
        true
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn tune(keys: &[u8]) -> Tuning {
            keys.iter()
                .fold(Tuning::default(), |state, &key| rustshot_pin_tune(state, key))
        }

        #[test]
        fn macos_pin_color_toggles_keep_geometry_and_clamp_brightness() {
            assert_eq!(tune(&[5, 3, 6, 1, 5]), tune(&[1, 4, 6]));
            assert_eq!(tune(&[3, 5, 6, 7, 0]), Tuning::default());
            assert_eq!(tune(&[7; 16]).brightness, 100);
            assert_eq!(tune(&[8; 16]).brightness, -100);
            assert_eq!(tune(&[1, 1, 2]).settings().dimensions(3, 7), (7, 3));
            assert_eq!(tune(&[5, 6, 7, 8, 5, 6]), Tuning::default());
        }

        #[test]
        fn macos_pin_color_processes_immutable_base_without_alpha_leaks() {
            let source = [250u8, 4, 0, 255, 128, 30, 3, 128, 0, 0, 0, 0];
            let render = |keys: &[u8]| {
                let mut rgba = source;
                assert!(unsafe { rustshot_pin_tint(tune(keys), rgba.as_mut_ptr(), 3, 1) });
                rgba
            };
            assert_eq!(render(&[7])[..4], [255, 29, 25, 255]);
            assert_eq!(render(&[7, 8]), source);
            assert_eq!(render(&[5, 6, 5]), render(&[6]));
            assert_eq!(render(&[5, 0]), source);
            assert_eq!(render(&[6, 7])[4..8], [13, 111, 128, 128]);
            assert_eq!(render(&[6, 7])[8..], [0; 4]);
            assert_eq!(tune(&[5]).settings().rgb(255, 0, 0, 255), [77; 3]);
            assert!(!unsafe { rustshot_pin_tint(tune(&[7]), std::ptr::null_mut(), 1, 1) });
        }
    }
}
