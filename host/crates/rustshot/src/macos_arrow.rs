//! Translate RSEArrowKind tags to the same presets used by CaptureView.
use crate::arrow_geometry::{preview, ArrowEnds, ArrowHead, ArrowPreset, Style};
use resvg::tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

fn preset(kind: u32) -> Option<ArrowPreset> {
    ArrowPreset::ALL.get(kind.checked_sub(1)? as usize).copied()
}

// Zero is the original Mac arrow. Keep it until a different head or
// endpoint is chosen. A negative result disables an unavailable segment.
#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_arrow_segment(kind: u32, index: u32) -> i32 {
    let mut style = Style::default();
    if kind == 0 {
        if index == 1 {
            return 0;
        }
        ArrowPreset::FilledSingle.apply(&mut style);
    } else if let Some(value) = preset(kind) {
        value.apply(&mut style);
    } else {
        return -1;
    }
    match index {
        0 => ArrowEnds::None.apply(&mut style),
        1 => ArrowEnds::Single.apply(&mut style),
        2 if style.arrow_head != ArrowHead::Dart => ArrowEnds::Both.apply(&mut style),
        3..=5 if ArrowEnds::of(style) != ArrowEnds::None => {
            [ArrowHead::Open, ArrowHead::Triangle, ArrowHead::Dart][index as usize - 3]
                .apply(&mut style);
        }
        _ => return -1,
    }
    let selected = ArrowPreset::of(style);
    ArrowPreset::ALL
        .iter()
        .position(|&p| p == selected)
        .map_or(-1, |i| i as i32 + 1)
}

/// The toolbar and popup both use this 30 × 16 pt, 2× alpha mask.
/// # Safety
/// The caller must supply a writable buffer of `capacity` bytes.
#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_arrow_preview(kind: u32, out: *mut u8, capacity: usize) -> bool {
    let Some(value) = preset(kind) else {
        return false;
    };
    if out.is_null() || capacity != 60 * 32 * 4 {
        return false;
    }
    let mut style = Style::default();
    value.apply(&mut style);
    let path = preview(style, 30., 16.);
    let Some(mut mask) = Pixmap::new(60, 32) else {
        return false;
    };
    let transform = Transform::from_scale(2., 2.);
    let paint = Paint::default();
    let mut lines = PathBuilder::new();
    let mut previous = None;
    for (a, b) in path.flattened() {
        if previous != Some(a) {
            lines.move_to(a.x, a.y);
        }
        lines.line_to(b.x, b.y);
        previous = Some(b);
    }
    if let Some(lines) = lines.finish() {
        let stroke = Stroke {
            width: 1.6,
            ..Stroke::default()
        };
        mask.stroke_path(&lines, &paint, &stroke, transform, None);
    }
    for contour in path.fills {
        let Some((start, rest)) = contour.split_first() else {
            continue;
        };
        let mut fill = PathBuilder::new();
        fill.move_to(start.x, start.y);
        for p in rest {
            fill.line_to(p.x, p.y);
        }
        fill.close();
        if let Some(fill) = fill.finish() {
            mask.fill_path(&fill, &paint, FillRule::Winding, transform, None);
        }
    }
    unsafe { std::ptr::copy_nonoverlapping(mask.data().as_ptr(), out, capacity) };
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_arrow_segments_cover_classic_and_all_desktop_presets() {
        let table = [
            [1, 0, 5, 2, 4, 6],
            [1, 2, 3, -1, -1, -1],
            [1, 2, 3, 2, 4, 6],
            [1, 2, 3, 3, 5, 6],
            [1, 4, 5, 2, 4, 6],
            [1, 4, 5, 3, 5, 6],
            [1, 6, -1, 2, 4, 6],
        ];
        for (kind, row) in table.iter().enumerate() {
            for (index, &target) in row.iter().enumerate() {
                assert_eq!(rustshot_arrow_segment(kind as u32, index as u32), target);
            }
        }
        assert_eq!(rustshot_arrow_segment(7, 1), -1);
        assert_eq!(rustshot_arrow_segment(2, 6), -1);
    }

    #[test]
    fn macos_arrow_previews_are_distinct_and_reject_stale_buffers() {
        let mut seen = std::collections::HashSet::new();
        let mut bytes = vec![0; 60 * 32 * 4];
        for kind in 1..=6 {
            assert!(unsafe { rustshot_arrow_preview(kind, bytes.as_mut_ptr(), bytes.len()) });
            let alpha: Vec<_> = bytes.iter().skip(3).step_by(4).copied().collect();
            assert!(alpha.iter().any(|&v| v == 255));
            assert!(alpha[..60].iter().all(|&v| v == 0));
            assert!(seen.insert(alpha));
        }
        let valid = bytes.clone();
        for (kind, n) in [(0, bytes.len()), (7, bytes.len()), (1, bytes.len() - 1)] {
            assert!(!unsafe { rustshot_arrow_preview(kind, bytes.as_mut_ptr(), n) });
            assert_eq!(bytes, valid);
        }
        assert!(!unsafe { rustshot_arrow_preview(1, std::ptr::null_mut(), bytes.len()) });
    }
}
