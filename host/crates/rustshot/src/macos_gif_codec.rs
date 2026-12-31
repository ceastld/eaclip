//! Two streaming passes over the selected frames. The native side keeps the
//! source and destination open throughout, including while building the LUT.
use rustshot_gif_codec::Histogram;
use std::{
    borrow::Cow,
    io::{self, BufWriter, Write},
};

#[repr(C)]
#[derive(Clone, Copy)]
struct GifSpec {
    width: u32,
    height: u32,
    frames: u32,
    colors: u32,
    // 60 kHz display ticks. A zero duration denotes a still-image sequence.
    step: u32,
    duration: u32,
}

impl GifSpec {
    fn valid(self) -> bool {
        if !matches!(self.colors, 64 | 128 | 256)
            || self.width.min(self.height) == 0
            || self.width.max(self.height) > u32::from(u16::MAX)
        {
            return false;
        }
        let pixels = u64::from(self.width) * u64::from(self.height) * u64::from(self.frames);
        if self.duration == 0 {
            return (2..=4096).contains(&self.frames)
                && pixels <= 32_000_000
                && matches!(self.step, 6000 | 15000 | 30000 | 60000 | 120000);
        }
        self.width.max(self.height) <= 1280
            && pixels <= 64_000_000
            && self.duration <= 30 * 60000
            && matches!(self.step, 4000 | 6000 | 12000)
            && self.frames <= 300
            && self.frames == self.duration.div_ceil(self.step)
    }

    fn delay(self, index: u32) -> u16 {
        // Round absolute endpoints to preserve the 15 fps cadence. Preserve
        // the original Mac minimum of two centiseconds for fractional tails.
        let start = index * self.step;
        let mut end = start + self.step;
        if self.duration != 0 {
            end = end.min(self.duration);
        }
        ((end + 300) / 600 - (start + 300) / 600).max(2) as u16
    }
}

struct Limited<W> {
    out: W,
    remaining: usize,
}

impl<W: Write> Write for Limited<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.remaining {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let n = self.out.write(bytes)?;
        self.remaining -= n;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

fn encode(
    spec: GifSpec,
    destination: impl Write,
    mut read: impl FnMut(u32, &mut [u8]) -> bool,
    mut status: impl FnMut(u32) -> bool,
) -> crate::Result<()> {
    if !spec.valid() || !status(0) {
        return Err("invalid or retired GIF job".into());
    }
    let (width, height) = (spec.width as usize, spec.height as usize);
    let count = width * height;
    let mut rgba = vec![0u8; count * 4];
    let mut histogram = Histogram::new();
    for i in 0..spec.frames {
        if !status(0) || !read(i, &mut rgba) {
            return Err("GIF sample unavailable".into());
        }
        // Include narrow colored features and single-pixel edges. The
        // histogram always holds 32768 bins regardless of the clip length.
        for group in rgba.chunks(65536 * 4) {
            if !status(0) {
                return Err("GIF cancelled".into());
            }
            for p in group.chunks_exact(4) {
                histogram.sample_rgb([p[0], p[1], p[2]]);
            }
        }
        if !status(i + 1) {
            return Err("GIF cancelled".into());
        }
    }
    let colors = spec.colors as usize;
    let palette = histogram.build_with_colors(colors, &mut |_| status(0))?;
    let writer = BufWriter::new(Limited {
        out: destination,
        remaining: 64 * 1024 * 1024,
    });
    let mut encoder = gif::Encoder::new(
        writer,
        spec.width as u16,
        spec.height as u16,
        &palette.table[..colors * 3],
    )?;
    encoder.set_repeat(gif::Repeat::Infinite)?;
    let mut indexed = Vec::with_capacity(count);
    for i in 0..spec.frames {
        if !status(0) || !read(i, &mut rgba) {
            return Err("GIF frame unavailable".into());
        }
        indexed.clear();
        for group in rgba.chunks(65536 * 4) {
            if !status(0) {
                return Err("GIF cancelled".into());
            }
            indexed.extend(
                group
                    .chunks_exact(4)
                    .map(|p| palette.index([p[0], p[1], p[2]])),
            );
        }
        encoder.write_frame(&gif::Frame {
            width: spec.width as u16,
            height: spec.height as u16,
            delay: spec.delay(i),
            dispose: gif::DisposalMethod::Keep,
            buffer: Cow::Borrowed(&indexed),
            ..Default::default()
        })?;
        if !status(spec.frames + i + 1) {
            return Err("GIF cancelled".into());
        }
    }
    encoder.into_inner()?.flush()?;
    Ok(())
}

#[cfg(target_os = "macos")]
#[no_mangle]
unsafe extern "C" fn rustshot_gif_write(
    spec: GifSpec,
    fd: i32,
    reader: *mut std::ffi::c_void,
    read: extern "C" fn(*mut std::ffi::c_void, u32, *mut u8) -> bool,
    observer: *mut std::ffi::c_void,
    status: extern "C" fn(*mut std::ffi::c_void, u32) -> bool,
) -> bool {
    use std::{fs::File, os::fd::BorrowedFd};
    if fd < 0 || reader.is_null() || observer.is_null() || !spec.valid() {
        return false;
    }
    std::panic::catch_unwind(|| {
        // The caller holds the private staging descriptor and both callbacks
        // for this synchronous operation. No pointer, path or pixel survives.
        let Ok(owned) = (unsafe { BorrowedFd::borrow_raw(fd) }).try_clone_to_owned() else {
            return false;
        };
        encode(
            spec,
            File::from(owned),
            |i, dst| read(reader, i, dst.as_mut_ptr()),
            |done| status(observer, done),
        )
        .is_ok()
    })
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn movie(colors: u32) -> GifSpec {
        GifSpec {
            width: 64,
            height: 64,
            frames: 4,
            colors,
            step: 4000,
            duration: 13300,
        }
    }

    fn pixels(index: u32, dst: &mut [u8]) -> bool {
        for (offset, p) in dst.chunks_exact_mut(4).enumerate() {
            let x = (offset % 64) as u8;
            let y = (offset / 64) as u8;
            p.copy_from_slice(&[x * 4, y * 4, index as u8 * 80, 255]);
        }
        true
    }

    #[test]
    fn macos_gif_palette_limits_decoded_colors_and_preserves_timing() {
        for limit in [64, 128, 256] {
            for photos in [false, true] {
                let mut spec = movie(limit);
                if photos {
                    spec.duration = 0;
                    spec.step = 15000;
                }
                let mut bytes = Vec::new();
                let mut progress = vec![];
                encode(spec, &mut bytes, pixels, |done| {
                    if done > 0 {
                        progress.push(done);
                    }
                    true
                })
                .unwrap();
                assert_eq!(progress, [1, 2, 3, 4, 5, 6, 7, 8]);
                let mut options = gif::DecodeOptions::new();
                options.set_color_output(gif::ColorOutput::RGBA);
                let mut input = options.read_info(bytes.as_slice()).unwrap();
                assert_eq!(input.global_palette().unwrap().len(), limit as usize * 3);
                let mut used = BTreeSet::new();
                let mut delays = vec![];
                let mut levels = vec![];
                while let Some(frame) = input.read_next_frame().unwrap() {
                    assert!(frame.palette.is_none());
                    assert_eq!((frame.width, frame.height), (64, 64));
                    delays.push(frame.delay);
                    levels.push(frame.buffer[2]);
                    for p in frame.buffer.chunks_exact(4) {
                        assert_eq!(p[3], 255);
                        used.insert([p[0], p[1], p[2]]);
                    }
                }
                assert!(levels.windows(2).all(|p| p[1] > p[0]));
                assert_eq!(delays, if photos { [25; 4] } else { [7, 6, 7, 2] });
                assert!(used.len() > limit as usize / 2 && used.len() <= limit as usize);
            }
        }
    }

    #[test]
    fn macos_gif_palette_aborts_on_invalid_input_cancellation_or_write_failure() {
        let spec = movie(64);
        for invalid in [
            GifSpec { colors: 0, ..spec },
            GifSpec { colors: 96, ..spec },
            GifSpec {
                frames: 301,
                ..spec
            },
            GifSpec { step: 0, ..spec },
            GifSpec {
                width: u32::MAX,
                ..spec
            },
            GifSpec { height: 0, ..spec },
            GifSpec {
                width: 1280,
                height: 1280,
                frames: 100,
                duration: 400000,
                ..spec
            },
            GifSpec {
                step: 6000,
                duration: 0,
                frames: 4097,
                ..spec
            },
        ] {
            assert!(encode(invalid, io::sink(), |_, _| panic!(), |_| true).is_err());
        }
        for stop in [0, 1, 4, 5, 8] {
            assert!(encode(spec, io::sink(), pixels, |done| done != stop).is_err());
        }
        let mut calls = 0;
        assert!(encode(
            spec,
            io::sink(),
            |i, dst| {
                calls += 1;
                calls <= 5 && pixels(i, dst)
            },
            |_| true
        )
        .is_err());
        let mut small = [0u8; 32];
        assert!(encode(spec, &mut small[..], pixels, |_| true).is_err());
    }
}
