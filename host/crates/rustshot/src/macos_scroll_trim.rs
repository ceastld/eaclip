//! The scrolling panel hands off its final image once. The AppKit editor
//! works in source pixel coordinates until the user accepts the edit.
use super::{send_image, Session, Sink};
use crate::{capture::Image, long_clip::LongClip, long_clip_export::compose, stitch::ScrollAxis};
use std::{
    ffi::c_void,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::Arc,
};

const MAX_CUTS: usize = 128;
const MAX_HISTORY: usize = 64;

struct Document {
    image: Arc<Image>,
    clip: LongClip,
    undo: Vec<LongClip>,
    redo: Vec<LongClip>,
}

#[derive(Default, Clone, Copy)]
#[repr(C)]
struct Span {
    start: u32,
    end: u32,
    destination: u32,
}

// One bounded snapshot per change. AppKit only reads this on the main thread
// and can draw without consulting the document during background composition.
#[repr(C)]
struct State {
    width: u32,
    height: u32,
    output_width: u32,
    output_height: u32,
    cross_start: u32,
    cross_end: u32,
    horizontal: u32,
    can_undo: u32,
    can_redo: u32,
    cut_count: u32,
    kept_count: u32,
    cuts: [Span; MAX_CUTS],
    kept: [Span; MAX_CUTS + 1],
}

impl Document {
    fn new(image: Image, axis: ScrollAxis) -> Option<Self> {
        let clip = LongClip::new(image.width, image.height, axis).ok()?;
        clip.check_output().ok()?;
        if image.bgra.len() != (image.width * image.height * 4) as usize {
            return None;
        }
        Some(Self {
            image: Arc::new(image),
            clip,
            undo: Vec::new(),
            redo: Vec::new(),
        })
    }

    fn state(&self) -> State {
        let (width, height) = self.clip.source_size();
        let (output_width, output_height) = self.clip.output_size();
        let cross = self.clip.cross_range();
        let mut cuts = [Span::default(); MAX_CUTS];
        for (span, cut) in cuts.iter_mut().zip(self.clip.removed()) {
            span.start = cut.start;
            span.end = cut.end;
        }
        let mut kept = [Span::default(); MAX_CUTS + 1];
        let segments = self.clip.segments();
        for (span, segment) in kept.iter_mut().zip(&segments) {
            span.start = segment.source.start;
            span.end = segment.source.end;
            span.destination = segment.display_start;
        }
        State {
            width,
            height,
            output_width,
            output_height,
            cross_start: cross.start,
            cross_end: cross.end,
            horizontal: u32::from(self.clip.axis() == ScrollAxis::Horizontal),
            can_undo: u32::from(!self.undo.is_empty()),
            can_redo: u32::from(!self.redo.is_empty()),
            cut_count: self.clip.removed().len() as u32,
            kept_count: segments.len() as u32,
            cuts,
            kept,
        }
    }

    // The crop gesture only narrows existing edges. Moving an edge inward
    // must never silently restore an earlier cut touching that same edge.
    fn edit(&mut self, command: u32, a: u32, b: u32, c: u32, d: u32) -> Option<()> {
        let mut next = self.clip.clone();
        match command {
            1 => {
                next.delete(a..b).ok()?;
            }
            2 => {
                let (width, height) = next.source_size();
                if a >= c || b >= d || c > width || d > height {
                    return None;
                }
                let (long, cross) = if next.axis() == ScrollAxis::Horizontal {
                    (a..c, b..d)
                } else {
                    (b..d, a..c)
                };
                let segments = next.segments();
                let first = segments.first()?.source.start;
                let last = segments.last()?.source.end;
                let previous = next.cross_range();
                next.trim(
                    long.start.max(first)..long.end.min(last),
                    cross.start.max(previous.start)..cross.end.min(previous.end),
                )
                .ok()?;
            }
            3 if next.restore(a as usize) => {}
            4 if next.clear() => {}
            5 => {
                self.redo
                    .push(std::mem::replace(&mut self.clip, self.undo.pop()?));
                return Some(());
            }
            6 => {
                self.undo
                    .push(std::mem::replace(&mut self.clip, self.redo.pop()?));
                return Some(());
            }
            _ => return None,
        }
        if next == self.clip || next.removed().len() > MAX_CUTS {
            return None;
        }
        next.check_output().ok()?;
        if self.undo.len() == MAX_HISTORY {
            self.undo.remove(0);
        }
        self.undo.push(std::mem::replace(&mut self.clip, next));
        self.redo.clear();
        Some(())
    }

    fn output(&self) -> Option<Arc<Image>> {
        if self.clip.is_identity() {
            return Some(Arc::clone(&self.image));
        }
        Some(Arc::new(compose(&self.image, &self.clip).ok()?))
    }
}

// Creation runs on the drained stitcher queue. Editing runs on the main thread,
// then render runs with the document frozen and the controller retained.
#[no_mangle]
unsafe extern "C" fn rustshot_scroll_trim_create(
    raw: *const Session,
    context: *mut c_void,
    sink: Sink,
) -> *mut Document {
    catch_unwind(AssertUnwindSafe(|| {
        let session = unsafe { raw.as_ref()? };
        let image = session.stitcher.as_ref()?.try_image()?;
        let doc = Box::new(Document::new(image, session.options.axis)?);
        unsafe { send_image(Arc::clone(&doc.image), context, sink) };
        Some(Box::into_raw(doc))
    }))
    .ok()
    .flatten()
    .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
unsafe extern "C" fn rustshot_scroll_trim_edit(
    raw: *mut Document,
    command: u32,
    a: u32,
    b: u32,
    c: u32,
    d: u32,
    state: *mut State,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let doc = unsafe { raw.as_mut()? };
        if state.is_null() {
            return None;
        }
        if command != 0 {
            doc.edit(command, a, b, c, d)?;
        }
        unsafe { state.write(doc.state()) };
        Some(())
    }))
    .is_ok_and(|result| result.is_some())
}

#[no_mangle]
unsafe extern "C" fn rustshot_scroll_trim_render(
    raw: *const Document,
    context: *mut c_void,
    sink: Sink,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let image = unsafe { raw.as_ref()? }.output()?;
        unsafe { send_image(image, context, sink) };
        Some(())
    }))
    .is_ok_and(|result| result.is_some())
}

#[no_mangle]
unsafe extern "C" fn rustshot_scroll_trim_destroy(raw: *mut Document) {
    if !raw.is_null() {
        drop(unsafe { Box::from_raw(raw) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(horizontal: bool, length: u32) -> Document {
        let (width, height, axis) = if horizontal {
            (length, 6, ScrollAxis::Horizontal)
        } else {
            (6, length, ScrollAxis::Vertical)
        };
        let mut bgra = Vec::new();
        for y in 0..height {
            for x in 0..width {
                bgra.extend_from_slice(&[x as u8, y as u8, 30, 140]);
            }
        }
        Document::new(
            Image {
                width,
                height,
                bgra,
                readback_ms: 0.,
            },
            axis,
        )
        .unwrap()
    }

    #[test]
    fn cuts_crop_and_restore_match_composed_pixels_and_preview_on_both_axes() {
        for horizontal in [false, true] {
            let mut doc = fixture(horizontal, 14);
            for (start, end) in [(3, 5), (5, 7), (9, 11)] {
                doc.edit(1, start, end, 0, 0).unwrap();
            }
            assert_eq!(doc.clip.removed(), &[3..7, 9..11]);
            doc.edit(3, 1, 0, 0, 0).unwrap();
            let (w, h) = doc.clip.source_size();
            doc.edit(2, 1, 1, w - 1, h - 1).unwrap();
            let state = doc.state();
            assert_eq!(state.kept_count, 2);
            assert_eq!((state.kept[1].start, state.kept[1].destination), (7, 2));
            let image = doc.output().unwrap();
            assert_eq!(
                (image.width, image.height),
                if horizontal { (8, 4) } else { (4, 8) }
            );
            for (i, pixel) in image.bgra.chunks_exact(4).enumerate() {
                let x = i as u32 % image.width;
                let y = i as u32 / image.width;
                let map = |p: u32| if p < 2 { p + 1 } else { p + 5 };
                let (sx, sy) = if horizontal {
                    (map(x), y + 1)
                } else {
                    (x + 1, map(y))
                };
                assert_eq!(pixel, &[sx as u8, sy as u8, 30, 140]);
            }
            doc.edit(4, 0, 0, 0, 0).unwrap();
            assert!(Arc::ptr_eq(&doc.output().unwrap(), &doc.image));
            doc.edit(5, 0, 0, 0, 0).unwrap();
            assert_eq!(doc.output().unwrap().bgra, image.bgra);
            doc.edit(6, 0, 0, 0, 0).unwrap();
            assert!(doc.clip.is_identity());
        }
    }

    #[test]
    fn empty_or_invalid_edits_preserve_pixels_history_and_earlier_edges() {
        let mut doc = fixture(false, 20);
        doc.edit(1, 0, 5, 0, 0).unwrap();
        doc.edit(2, 1, 1, 5, 19).unwrap();
        doc.edit(2, 0, 0, 6, 17).unwrap();
        assert_eq!(doc.clip.removed(), &[0..5, 17..20]);
        assert_eq!(doc.clip.cross_range(), 1..5);
        doc.edit(5, 0, 0, 0, 0).unwrap();
        let before = doc.clip.clone();
        for (op, a, b, c, d) in [
            (1, 5, 5, 0, 0),
            (1, 7, 6, 0, 0),
            (1, 5, 19, 0, 0),
            (1, 3, 21, 0, 0),
            (2, 2, 1, 2, 8),
            (2, 0, 0, 6, 4),
            (2, 0, 0, 7, 8),
            (3, 9, 0, 0, 0),
        ] {
            assert!(doc.edit(op, a, b, c, d).is_none());
            assert_eq!(doc.clip, before);
        }
        assert_eq!(doc.redo.len(), 1);
        doc.edit(1, 6, 7, 0, 0).unwrap();
        assert!(doc.redo.is_empty());
    }

    #[test]
    fn cut_and_history_caps_reject_excess_without_shadow_images() {
        let mut doc = fixture(true, 400);
        for i in 0..MAX_CUTS as u32 {
            doc.edit(1, 2 * i + 1, 2 * i + 2, 0, 0).unwrap();
        }
        let before = doc.clip.clone();
        assert!(doc.edit(1, 300, 301, 0, 0).is_none());
        assert_eq!(doc.clip, before);
        assert_eq!(doc.undo.len(), MAX_HISTORY);
        assert_eq!(Arc::strong_count(&doc.image), 1);
        assert_eq!(doc.state().kept_count, 129);
        for (width, height) in [(0, 1), (1, 65_536), (8_000, 4_001), (5, 6)] {
            assert!(Document::new(
                Image {
                    width,
                    height,
                    bgra: vec![],
                    readback_ms: 0.
                },
                ScrollAxis::Vertical
            )
            .is_none());
        }
    }
}
