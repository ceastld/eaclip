//! Sampling and pointer anchoring in source-pixel space, independent of the host.
use crate::geometry::Rect;

/// The sample must stay under the pointer when the tile hits a canvas edge.
pub(crate) fn sample_tile(width: u32, height: u32, px: u32, py: u32) -> Option<(Rect, (u32, u32))> {
    if px >= width || py >= height {
        return None;
    }
    let mut tile = Rect::full(width.min(24), height.min(24));
    tile.x = px.saturating_sub(12).min(width - tile.width);
    tile.y = py.saturating_sub(12).min(height - tile.height);
    Some((tile, (px - tile.x, py - tile.y)))
}

pub(crate) type Pair = (f64, f64);

/// screen, source pixel. Callers invalidate the pair when the host moves or
/// changes its view transform. Keep subpixel precision across rounded frames.
pub(crate) fn anchor_point(
    previous: Option<(Pair, Pair)>,
    screen: Pair,
    local: Pair,
    offset: Pair,
    zoom: f64,
) -> (Pair, Pair) {
    previous
        .filter(|(p, _)| (p.0 - screen.0).abs() <= 0.01 && (p.1 - screen.1).abs() <= 0.01)
        .unwrap_or_else(|| {
            (
                screen,
                ((local.0 - offset.0) / zoom, (local.1 - offset.1) / zoom),
            )
        })
}

pub(crate) fn zoom_origin(screen: Pair, image: Pair, offset: Pair, zoom: f64) -> Pair {
    (
        screen.0 - offset.0 - image.0 * zoom,
        screen.1 - offset.1 - image.1 * zoom,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_loupe_tile_tracks_the_actual_pixel_at_all_edges() {
        for (w, h) in [(1, 1), (4, 18), (640, 480), (u32::MAX, u32::MAX)] {
            for (x, y) in [(0, 0), (w - 1, 0), (w - 1, h - 1), (w / 2, h / 2)] {
                let (tile, center) = sample_tile(w, h, x, y).unwrap();
                assert!(tile.valid(w, h) && tile.width <= 24 && tile.height <= 24);
                assert_eq!((x, y), (tile.x + center.0, tile.y + center.1));
                assert!(center.0 < tile.width && center.1 < tile.height);
            }
            assert_eq!(sample_tile(w, h, w, 0), None);
        }
        assert_eq!(sample_tile(7, 0, 0, 0), None);
    }

    #[test]
    fn pin_pointer_projection_preserves_fractional_anchor_across_rounding() {
        let screen = (-995.25, 421.5);
        let offset = (0., 16.);
        let mut origin = (-1123., 327.);
        let mut zoom = 0.5;
        let mut anchor = None;
        for target in [0.71, 1.38, 0.83, 0.50].into_iter().cycle().take(400) {
            let local = (screen.0 - origin.0, screen.1 - origin.1);
            let p = anchor_point(anchor, screen, local, offset, zoom);
            anchor = Some(p);
            zoom = target;
            let (x, y) = zoom_origin(p.0, p.1, offset, zoom);
            origin = (x.round(), y.round());
        }
        assert_eq!(origin, (-1123., 327.));
        let moved = anchor_point(anchor, (-994.25, 421.5), (128.75, 94.5), offset, zoom);
        assert_eq!(moved.1, (257.5, 157.));
    }
}
