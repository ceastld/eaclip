//! ScreenCaptureKit locks BGRA buffers on a single serial queue. Copy only the
//! visible row bytes while the buffer is locked. RustShot owns all subsequent
//! frames, overlap decisions, one-step undo and final pixel assembly.
use crate::{
    capture::Image,
    stitch::{ScrollAxis, StitchOptions, Stitcher, UpdateKind},
};
use std::{
    ffi::c_void,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::Arc,
};

#[path = "macos_scroll_trim.rs"]
mod trim;

struct Session {
    width: u32,
    height: u32,
    options: StitchOptions,
    stitcher: Option<Stitcher>,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct Progress {
    width: u32,
    height: u32,
    offset: u32,
    length: u32,
    undo: u32,
}

impl Session {
    fn push(&mut self, pixels: &[u8], stride: usize) -> Option<i32> {
        let row = self.width as usize * 4;
        let h = self.height as usize;
        if stride < row || pixels.len() < (h - 1).checked_mul(stride)?.checked_add(row)? {
            return None;
        }
        let mut bgra = Vec::new();
        bgra.try_reserve_exact(row * h).ok()?;
        for line in pixels.chunks(stride).take(h) {
            bgra.extend_from_slice(&line[..row]);
        }
        let frame = Image {
            width: self.width,
            height: self.height,
            bgra,
            readback_ms: 0.,
        };
        let Some(stitcher) = self.stitcher.as_mut() else {
            self.stitcher = Some(Stitcher::with_options(frame, self.options.clone()).ok()?);
            return Some(0);
        };
        let update = stitcher.process(frame).ok()?;
        Some(match update.kind {
            UpdateKind::Unchanged => 1,
            UpdateKind::ViewportOnly => 2,
            UpdateKind::Added => 3,
            UpdateKind::Rejected => 4,
            UpdateKind::Limit => 5,
        })
    }

    fn progress(&self) -> Option<Progress> {
        let stitcher = self.stitcher.as_ref()?;
        let frame = stitcher.snapshot().viewport;
        let (offset, length) = match self.options.axis {
            ScrollAxis::Vertical => (frame.y, frame.height),
            ScrollAxis::Horizontal => (frame.x, frame.width),
        };
        Some(Progress {
            width: stitcher.width,
            height: stitcher.height,
            offset,
            length,
            undo: u32::from(stitcher.can_undo()),
        })
    }

    // Project the shared strips directly. Materializing a full 32 MP image
    // for every preview would triple the live memory footprint.
    fn thumbnail(&self) -> Option<Image> {
        let snapshot = self.stitcher.as_ref()?.snapshot();
        let scale = (480. / f64::from(snapshot.width))
            .min(240. / f64::from(snapshot.height))
            .min(1.);
        let width = (f64::from(snapshot.width) * scale).round().max(1.) as u32;
        let height = (f64::from(snapshot.height) * scale).round().max(1.) as u32;
        let mut bgra = vec![0u8; (width * height * 4) as usize];
        for segment in snapshot.segments {
            let src = segment.source;
            let (ox, oy) = segment.origin;
            let left = (ox * width).div_ceil(snapshot.width);
            let right = ((ox + src.width) * width)
                .div_ceil(snapshot.width)
                .min(width);
            let top = (oy * height).div_ceil(snapshot.height);
            let bottom = ((oy + src.height) * height)
                .div_ceil(snapshot.height)
                .min(height);
            for y in top..bottom {
                let sy = y * snapshot.height / height - oy + src.y;
                for x in left..right {
                    let sx = x * snapshot.width / width - ox + src.x;
                    let from = ((sy * segment.image.width + sx) * 4) as usize;
                    let to = ((y * width + x) * 4) as usize;
                    bgra[to..to + 4].copy_from_slice(&segment.image.bgra[from..from + 4]);
                }
            }
        }
        Some(Image {
            width,
            height,
            bgra,
            readback_ms: 0.,
        })
    }
}

#[no_mangle]
extern "C" fn rustshot_scroll_create(
    width: u32,
    height: u32,
    horizontal: bool,
    borders: bool,
) -> *mut Session {
    let (cross, length) = if horizontal {
        (height, width)
    } else {
        (width, height)
    };
    if cross < 32
        || length < 64
        || width.max(height) > 16_384
        || u64::from(width) * u64::from(height) > 16_000_000
    {
        return std::ptr::null_mut();
    }
    let options = StitchOptions {
        axis: if horizontal {
            ScrollAxis::Horizontal
        } else {
            ScrollAxis::Vertical
        },
        detect_fixed_borders: borders,
        ..Default::default()
    };
    Box::into_raw(Box::new(Session {
        width,
        height,
        options,
        stitcher: None,
    }))
}

// All methods below run on the same serial queue or after it has drained.
// A null result or -1 stops the stream, never unwinds into Objective-C.
#[no_mangle]
unsafe extern "C" fn rustshot_scroll_push(
    raw: *mut Session,
    bytes: *const u8,
    len: usize,
    stride: usize,
    width: u32,
    height: u32,
    out: *mut Progress,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let session = unsafe { raw.as_mut()? };
        if bytes.is_null()
            || out.is_null()
            || len > isize::MAX as usize
            || (width, height) != (session.width, session.height)
        {
            return None;
        }
        // CVPixelBuffer stays locked throughout this call; no borrowed rows escape.
        let data = unsafe { std::slice::from_raw_parts(bytes, len) };
        let status = session.push(data, stride)?;
        if status != 1 {
            unsafe { out.write(session.progress()?) };
        }
        Some(status)
    }))
    .ok()
    .flatten()
    .unwrap_or(-1)
}

#[no_mangle]
unsafe extern "C" fn rustshot_scroll_current(raw: *const Session, out: *mut Progress) -> bool {
    let (Some(session), Some(out)) = (unsafe { raw.as_ref() }, unsafe { out.as_mut() }) else {
        return false;
    };
    let Some(progress) = session.progress() else {
        return false;
    };
    *out = progress;
    true
}

#[no_mangle]
unsafe extern "C" fn rustshot_scroll_undo(raw: *mut Session, out: *mut Progress) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let session = unsafe { raw.as_mut()? };
        if out.is_null() || !session.stitcher.as_mut()?.undo() {
            return None;
        }
        unsafe { out.write(session.progress()?) };
        Some(())
    }))
    .is_ok_and(|result| result.is_some())
}

type Sink = unsafe extern "C" fn(*mut c_void, *const u8, u32, u32, *mut c_void);

// The trim view can share one immutable buffer with CoreGraphics. Edits only
// retain geometry, never another copy of a full-resolution frame.
unsafe fn send_image(image: Arc<Image>, context: *mut c_void, sink: Sink) {
    let (width, height, pixels) = (image.width, image.height, image.bgra.as_ptr());
    let owner = Arc::into_raw(image).cast_mut().cast();
    unsafe { sink(context, pixels, width, height, owner) };
}

#[no_mangle]
unsafe extern "C" fn rustshot_scroll_release_pixels(owner: *mut c_void) {
    if !owner.is_null() {
        // The CoreGraphics provider holds an independent image, never a
        // reference into the session. Its release callback can run anywhere.
        drop(unsafe { Arc::from_raw(owner.cast::<Image>()) });
    }
}

#[no_mangle]
unsafe extern "C" fn rustshot_scroll_render(
    raw: *const Session,
    full: bool,
    context: *mut c_void,
    sink: Sink,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let session = unsafe { raw.as_ref()? };
        let image = if full {
            session.stitcher.as_ref()?.try_image()?
        } else {
            session.thumbnail()?
        };
        // Transfer the Vec without a second allocation of up to 128 MB.
        // All native failure paths release the owner exactly once too.
        unsafe { send_image(Arc::new(image), context, sink) };
        Some(())
    }))
    .is_ok_and(|result| result.is_some())
}

#[no_mangle]
unsafe extern "C" fn rustshot_scroll_destroy(raw: *mut Session) {
    if !raw.is_null() {
        // Exactly one owner, released after the last queued frame.
        drop(unsafe { Box::from_raw(raw) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels(width: u32, height: u32, start: u32, horizontal: bool, padding: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let (a, b) = if horizontal {
                    (x + start, y)
                } else {
                    (y + start, x)
                };
                let v = (a * 719 + b).wrapping_mul(2_654_435_761);
                bytes.extend_from_slice(&[(v >> 24) as u8, (v >> 15) as u8, (v >> 8) as u8, 255]);
            }
            bytes.resize(bytes.len() + padding, 0xaa);
        }
        bytes
    }

    #[test]
    fn scrolled_pixels_match_source_on_both_axes_and_undo_restores_viewport() {
        for horizontal in [false, true] {
            let (w, h) = if horizontal { (280, 96) } else { (96, 280) };
            let raw = rustshot_scroll_create(w, h, horizontal, true);
            assert!(!raw.is_null());
            let mut progress = Progress::default();
            let stride = w as usize * 4 + 16;
            for (start, expected) in [(0, 0), (0, 1), (75, 3), (150, 3)] {
                let frame = pixels(w, h, start, horizontal, 16);
                assert_eq!(
                    unsafe {
                        rustshot_scroll_push(
                            raw,
                            frame.as_ptr(),
                            frame.len(),
                            stride,
                            w,
                            h,
                            &mut progress,
                        )
                    },
                    expected
                );
            }
            let (ow, oh) = if horizontal { (430, 96) } else { (96, 430) };
            assert_eq!(
                (
                    progress.width,
                    progress.height,
                    progress.offset,
                    progress.length,
                    progress.undo
                ),
                (ow, oh, 150, 280, 1)
            );
            let mut paused = Progress::default();
            assert!(unsafe { rustshot_scroll_current(raw, &mut paused) });
            assert_eq!(paused.offset, progress.offset);
            let image = unsafe { &*raw }.stitcher.as_ref().unwrap().image();
            assert_eq!(image.bgra, pixels(ow, oh, 0, horizontal, 0));
            let thumb = unsafe { &*raw }.thumbnail().unwrap();
            for y in 0..thumb.height {
                for x in 0..thumb.width {
                    let a = ((y * thumb.width + x) * 4) as usize;
                    let b = ((y * oh / thumb.height * ow + x * ow / thumb.width) * 4) as usize;
                    assert_eq!(thumb.bgra[a..a + 4], image.bgra[b..b + 4]);
                }
            }
            assert!(unsafe { rustshot_scroll_undo(raw, &mut progress) });
            assert_eq!(progress.offset, 75);
            assert_eq!(progress.undo, 0);
            unsafe { rustshot_scroll_destroy(raw) };
        }
    }

    #[test]
    fn rendered_pixels_outlive_the_stitcher_and_preserve_row_order() {
        struct Export {
            pixels: *const u8,
            len: usize,
            owner: *mut c_void,
        }
        unsafe extern "C" fn retain(
            ctx: *mut c_void,
            pixels: *const u8,
            w: u32,
            h: u32,
            owner: *mut c_void,
        ) {
            unsafe {
                ctx.cast::<Export>().write(Export {
                    pixels,
                    len: (w * h * 4) as usize,
                    owner,
                })
            };
        }
        let raw = rustshot_scroll_create(65, 142, false, true);
        let mut state = Progress::default();
        let bytes = pixels(65, 142, 0, false, 8);
        assert_eq!(
            unsafe {
                rustshot_scroll_push(raw, bytes.as_ptr(), bytes.len(), 268, 65, 142, &mut state)
            },
            0
        );
        let mut export = std::mem::MaybeUninit::<Export>::uninit();
        assert!(unsafe { rustshot_scroll_render(raw, true, export.as_mut_ptr().cast(), retain) });
        unsafe { rustshot_scroll_destroy(raw) };
        let result = unsafe { export.assume_init() };
        let output = unsafe { std::slice::from_raw_parts(result.pixels, result.len) };
        assert_eq!(output, pixels(65, 142, 0, false, 0));
        unsafe { rustshot_scroll_release_pixels(result.owner) };
    }

    #[test]
    fn invalid_or_resized_pixel_buffers_cannot_advance_the_seam() {
        assert!(rustshot_scroll_create(20, 128, false, false).is_null());
        assert!(rustshot_scroll_create(8192, 8192, false, false).is_null());
        let raw = rustshot_scroll_create(64, 128, false, false);
        let mut progress = Progress::default();
        let bytes = pixels(64, 128, 0, false, 0);
        for (len, stride, w, h) in [
            (12, 256, 64, 128),
            (bytes.len(), 8, 64, 128),
            (bytes.len(), 256, 128, 64),
        ] {
            assert_eq!(
                unsafe {
                    rustshot_scroll_push(raw, bytes.as_ptr(), len, stride, w, h, &mut progress)
                },
                -1
            );
        }
        assert!(unsafe { &*raw }.stitcher.is_none());
        unsafe { rustshot_scroll_destroy(raw) };
    }
}
