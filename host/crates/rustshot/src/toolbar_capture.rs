//! Placement in logical points. The hosts measure their controls and provide
//! the tallest property row so changing tools never nudges the primary row.
use crate::toolbar_popup::PanelRect;

pub(crate) fn place(
    monitor: PanelRect,
    part: PanelRect,
    position: Option<(f32, f32)>,
    (width, main_height): (f32, f32),
    reserve_height: f32,
) -> (PanelRect, bool) {
    let group_height = main_height + 8. + reserve_height;
    let below_fits = part.bottom() + 10. + group_height <= monitor.bottom() - 12.;
    let preferred_y = if below_fits {
        part.bottom() + 10.
    } else {
        part.y - main_height - 10.
    };
    let (px, py) = position.unwrap_or((part.right() - width, preferred_y));
    let properties_above = position.map_or(!below_fits, |(_, y)| {
        y + main_height / 2. < part.y + part.height / 2.
    });
    let x = px.clamp(
        monitor.x + 12.,
        (monitor.right() - width - 12.).max(monitor.x + 12.),
    );
    let min_y = monitor.y
        + 12.
        + if properties_above {
            reserve_height + 8.
        } else {
            0.
        };
    let max_y = monitor.bottom()
        - main_height
        - 12.
        - if properties_above {
            0.
        } else {
            reserve_height + 8.
        };
    let y = py.clamp(min_y, max_y.max(min_y));
    (
        PanelRect {
            x,
            y,
            width,
            height: main_height,
        },
        properties_above,
    )
}

pub(crate) fn properties(
    monitor: PanelRect,
    primary: PanelRect,
    above: bool,
    width: f32,
    height: f32,
) -> PanelRect {
    PanelRect {
        x: (primary.right() - width).clamp(
            monitor.x + 12.,
            (monitor.right() - width - 12.).max(monitor.x + 12.),
        ),
        y: if above {
            primary.y - height - 8.
        } else {
            primary.bottom() + 8.
        },
        width,
        height,
    }
}

#[cfg(any(target_os = "macos", test))]
#[repr(C)]
struct Bars {
    primary: PanelRect,
    properties: PanelRect,
}

#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
extern "C" fn rustshot_capture_bars(
    monitor: PanelRect,
    crop: PanelRect,
    requested: PanelRect,
    manual: bool,
    strip: PanelRect,
    line: f32,
) -> Bars {
    let sane = |v: f32| v.is_finite() && v.abs() <= 16_777_216.;
    let valid = |rect: PanelRect| {
        [rect.x, rect.y, rect.width, rect.height]
            .into_iter()
            .all(sane)
            && rect.width > 0.
            && rect.height > 0.
    };
    if !valid(monitor)
        || !valid(crop)
        || !valid(requested)
        || !sane(line)
        || line <= 0.
        || !sane(strip.width)
        || !sane(strip.height)
        || strip.width < 0.
        || strip.height < 0.
    {
        let empty = PanelRect {
            x: 0.,
            y: 0.,
            width: 0.,
            height: 0.,
        };
        return Bars {
            primary: empty,
            properties: empty,
        };
    }
    let max_height = (monitor.height - requested.height - 32.).max(0.);
    let reserve = line.max(strip.height).min(max_height);
    let (mut primary, above) = place(
        monitor,
        crop,
        manual.then_some((requested.x, requested.y)),
        (requested.width, requested.height),
        reserve,
    );
    primary.x = primary.x.round();
    primary.y = primary.y.round();
    Bars {
        primary,
        properties: properties(monitor, primary, above, strip.width, strip.height),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, width: f32, height: f32) -> PanelRect {
        PanelRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn shared_capture_bar_follows_edges_and_returns_from_manual_drag() {
        let monitor = rect(0., 0., 1200., 750.);
        let size = rect(30., 80., 620., 48.);
        let strip = rect(0., 0., 380., 42.);
        let at = |y, manual| {
            rustshot_capture_bars(monitor, rect(300., y, 500., 220.), size, manual, strip, 42.)
        };
        assert_eq!(at(100., false).primary, rect(180., 330., 620., 48.));
        assert_eq!(at(100., false).properties.y, 386.);
        let drag = at(100., true);
        assert_eq!(drag.primary, size);
        assert_eq!(drag.properties, rect(270., 30., 380., 42.));
        assert_eq!(at(480., true).primary, drag.primary);
        let auto = at(480., false);
        assert_eq!(auto.primary, rect(180., 422., 620., 48.));
        assert_eq!(auto.properties.y, 372.);
        assert_eq!(at(f32::NAN, true).primary.width, 0.);
    }

    #[test]
    fn shared_capture_bar_preserves_the_monitor_and_measured_property_height() {
        let monitor = rect(-960., -120., 960., 760.);
        let crop = rect(-900., 340., 810., 240.);
        let strip = rect(0., 0., 700., 86.);
        let requested = rect(-1500., -300., 620., 48.);
        let result = rustshot_capture_bars(monitor, crop, requested, true, strip, 42.);
        assert_eq!(result.primary, rect(-948., -14., 620., 48.));
        assert_eq!(result.properties, rect(-948., -108., 700., 86.));
        let (primary, above) = place(monitor, crop, Some((-1500., -300.)), (620., 48.), 86.);
        assert!(above);
        assert_eq!(result.primary, primary);
        assert_eq!(
            result.properties,
            properties(monitor, primary, above, 700., 86.)
        );
    }
}
