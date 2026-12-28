//! AppKit reports a bottom-left desktop in points. Compute a common output
//! scale from just the displays touched by the selection. Every shared edge
//! is rounded once in that coordinate system, including negative origins.
const MAX_SCREENS: usize = 16;
const MAX_PIXELS: u64 = 40_000_000;
const MAX_SIDE: u32 = 32_768;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[repr(C)]
struct Area {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Area {
    fn valid(self) -> bool {
        [self.x, self.y, self.w, self.h]
            .into_iter()
            .all(|v| v.is_finite() && v.abs() <= 1_000_000.)
            && self.w > 0.
            && self.h > 0.
    }

    fn intersection(self, other: Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let w = (self.x + self.w).min(other.x + other.w) - x;
        let h = (self.y + self.h).min(other.y + other.h) - y;
        (w > 0. && h > 0.).then_some(Self { x, y, w, h })
    }

    fn map(self, origin: Self, sx: f64, sy: f64) -> Self {
        let x = ((self.x - origin.x) * sx).round();
        let y = ((self.y - origin.y) * sy).round();
        let w = ((self.x + self.w - origin.x) * sx).round() - x;
        let h = ((self.y + self.h - origin.y) * sy).round() - y;
        Self { x, y, w, h }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct Display {
    points: Area,
    width: u32,
    height: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct Tile {
    // CGImage cropping starts at the top; the destination bitmap starts at the bottom.
    source: Area,
    destination: Area,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct Canvas {
    width: u32,
    height: u32,
    pieces: u32,
    scale: f64,
}

fn plan(screens: &[Display], selection: Area, tiles: &mut [Tile]) -> Result<Canvas, i32> {
    if !selection.valid()
        || screens.is_empty()
        || screens.len() > MAX_SCREENS
        || tiles.len() != screens.len()
    {
        return Err(1);
    }
    let mut scale: f64 = 0.;
    for (i, screen) in screens.iter().enumerate() {
        let b = screen.points;
        if !b.valid()
            || screen.width == 0
            || screen.height == 0
            || screen.width.max(screen.height) > MAX_SIDE
            || screens[..i]
                .iter()
                .any(|s| b.intersection(s.points).is_some())
        {
            return Err(3);
        }
        if b.intersection(selection).is_some() {
            let sx = f64::from(screen.width) / b.w;
            let sy = f64::from(screen.height) / b.h;
            if !sx.is_finite() || !sy.is_finite() || (sx - sy).abs() > 0.02 {
                return Err(3);
            }
            scale = scale.max(sx.max(sy));
        }
    }
    let width = (selection.w * scale).round() as u32;
    let height = (selection.h * scale).round() as u32;
    if width == 0 || height == 0 {
        return Err(1);
    }
    if width.max(height) > MAX_SIDE || u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(2);
    }
    let mut pieces = 0;
    for (screen, tile) in screens.iter().zip(tiles) {
        *tile = Tile::default();
        let Some(part) = screen.points.intersection(selection) else {
            continue;
        };
        let destination = part.map(selection, scale, scale);
        if destination.w < 1. || destination.h < 1. {
            continue;
        }
        let sx = f64::from(screen.width) / screen.points.w;
        let sy = f64::from(screen.height) / screen.points.h;
        let mut source = part.map(screen.points, sx, sy);
        // Even a single Retina output pixel may cover half of a 1x pixel.
        if source.w == 0. {
            source.x = source.x.min(f64::from(screen.width - 1));
            source.w = 1.;
        }
        if source.h == 0. {
            source.y = source.y.min(f64::from(screen.height - 1));
            source.h = 1.;
        }
        source.y = f64::from(screen.height) - source.y - source.h;
        if source.x < 0.
            || source.y < 0.
            || source.x + source.w > f64::from(screen.width)
            || source.y + source.h > f64::from(screen.height)
            || destination.x + destination.w > f64::from(width)
            || destination.y + destination.h > f64::from(height)
        {
            return Err(3);
        }
        *tile = Tile {
            source,
            destination,
        };
        pieces += 1;
    }
    if pieces == 0 {
        return Err(1);
    }
    Ok(Canvas {
        width,
        height,
        pieces,
        scale,
    })
}

// The caller owns both arrays for this synchronous call. No AppKit object,
// pointer or buffer is retained. A failed plan must never be rendered.
#[no_mangle]
unsafe extern "C" fn rustshot_multiscreen_plan(
    displays: *const Display,
    count: usize,
    selection: Area,
    tiles: *mut Tile,
    out: *mut Canvas,
) -> i32 {
    if displays.is_null() || tiles.is_null() || out.is_null() || !(1..=MAX_SCREENS).contains(&count)
    {
        return 1;
    }
    let screens = unsafe { std::slice::from_raw_parts(displays, count) };
    let tiles = unsafe { std::slice::from_raw_parts_mut(tiles, count) };
    match plan(screens, selection, tiles) {
        Ok(canvas) => {
            unsafe { out.write(canvas) };
            0
        }
        Err(status) => status,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: f64, y: f64, w: f64, h: f64) -> Area {
        Area { x, y, w, h }
    }
    fn screen(x: f64, y: f64, w: u32, h: u32, scale: u32) -> Display {
        Display {
            points: area(x, y, w.into(), h.into()),
            width: w * scale,
            height: h * scale,
        }
    }

    #[test]
    fn mixed_density_selection_maps_negative_desktop_and_preserves_retina_edges() {
        let displays = [
            screen(-1920., -180., 1920, 1080, 1),
            screen(0., 0., 1440, 900, 2),
        ];
        let mut tiles = [Tile::default(); 2];
        let result = plan(&displays, area(-100., 10., 151., 70.), &mut tiles).unwrap();
        assert_eq!(
            (result.width, result.height, result.pieces, result.scale),
            (302, 140, 2, 2.)
        );
        assert_eq!(tiles[0].source, area(1820., 820., 100., 70.));
        assert_eq!(tiles[0].destination, area(0., 0., 200., 140.));
        assert_eq!(tiles[1].source, area(0., 1640., 102., 140.));
        assert_eq!(tiles[1].destination, area(200., 0., 102., 140.));
        let single = plan(&displays, area(-100., 10., 100., 70.), &mut tiles).unwrap();
        assert_eq!(
            (single.width, single.height, single.pieces, single.scale),
            (100, 70, 1, 1.)
        );
        assert_eq!(tiles[1].source, Area::default());
    }

    #[test]
    fn vertically_stacked_displays_leave_uncovered_pixels_transparent() {
        let displays = [screen(0., 0., 800, 600, 1), screen(400., 600., 480, 300, 2)];
        let mut tiles = [Tile::default(); 2];
        let result = plan(&displays, area(350., 550., 200., 150.), &mut tiles).unwrap();
        assert_eq!((result.width, result.height), (400, 300));
        assert_eq!(tiles[0].source, area(350., 0., 200., 50.));
        assert_eq!(tiles[0].destination, area(0., 0., 400., 100.));
        assert_eq!(tiles[1].source, area(0., 400., 300., 200.));
        assert_eq!(tiles[1].destination, area(100., 100., 300., 200.));
        assert_eq!(
            plan(&displays, area(20., 640., 160., 10.), &mut tiles).unwrap_err(),
            1
        );
    }

    #[test]
    fn fractional_boundaries_do_not_drop_a_column_or_overread() {
        let displays = [screen(-800., 0., 800, 600, 1), screen(0., 0., 800, 600, 2)];
        let mut tiles = [Tile::default(); 2];
        for start in 1..400 {
            let x = -(start as f64) / 4.;
            let result = plan(&displays, area(x, 0., 102., 36.), &mut tiles).unwrap();
            let a = tiles[0].destination;
            let b = tiles[1].destination;
            assert_eq!(a.x + a.w, b.x);
            assert_eq!(b.x + b.w, f64::from(result.width));
            assert!(tiles[0].source.x + tiles[0].source.w <= 800.);
        }
    }

    #[test]
    fn invalid_layout_and_memory_limits_fail_before_drawing() {
        let monitor = screen(0., 0., 3840, 2160, 2);
        let mut tiles = [Tile::default(); 2];
        assert_eq!(
            plan(&[monitor, monitor], monitor.points, &mut tiles).unwrap_err(),
            3
        );
        assert_eq!(
            plan(&[monitor], area(0., 0., 5000., 3000.), &mut tiles[..1]).unwrap_err(),
            2
        );
        assert_eq!(
            plan(&[monitor], area(f64::NAN, 0., 10., 10.), &mut tiles[..1]).unwrap_err(),
            1
        );
        assert_eq!(
            plan(&[monitor], area(0., 0., 0., 40.), &mut tiles[..1]).unwrap_err(),
            1
        );
    }
}
