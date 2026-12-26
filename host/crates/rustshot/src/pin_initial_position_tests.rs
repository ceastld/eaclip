use super::{fitted_placement, fresh_origin};
use crate::pin_model::{fit, size, Placement};

#[test]
fn disconnected_screen_keeps_valid_zoom_and_refits_oversized_pins() {
    let work = Placement {
        x: 80,
        y: -1200,
        width: 1600,
        height: 1000,
    };
    assert_eq!(
        fitted_placement((800, 400), 0.5, work, None),
        ((680, -800), 0.5)
    );
    let (origin, zoom) = fitted_placement((3200, 1200), 1., work, None);
    assert_eq!(origin, fresh_origin((3200, 1200), work, None));
    assert_eq!(zoom, fit((3200, 1200), work));
}

#[test]
fn pin_center_uses_first_frame_dimensions_when_gpu_limit_is_smaller_than_work_area() {
    let work = Placement {
        x: -20_000,
        y: 0,
        width: 20_000,
        height: 1200,
    };
    let image = (32_768, 1000);
    // 显示器能放下更大的窗口，但首帧最多显示 16384 × 500 像素。
    assert_eq!(fresh_origin(image, work, None), (-18_192, 350));
    assert_eq!(
        fitted_placement(image, 0.75, work, None),
        ((-18_192, 350), 0.5)
    );
}

#[test]
fn pin_new_image_and_text_center_in_physical_work_area() {
    // A secondary display left of the primary with taskbars on the left and top.
    let work = Placement {
        x: -1872,
        y: -956,
        width: 1872,
        height: 1032,
    };
    assert_eq!(fresh_origin((640, 480), work, None), (-1256, -680));
    assert_eq!(fresh_origin((322, 108), work, None), (-1097, -494));
    assert_eq!(fresh_origin((1, 1), work, None), (-948, -452));
}

#[test]
fn pin_oversize_and_odd_windows_fit_after_zoom_and_rounding() {
    for work in [
        Placement {
            x: 0,
            y: 0,
            width: 1920,
            height: 1032,
        },
        Placement {
            x: -2560,
            y: 41,
            width: 2511,
            height: 1399,
        },
        Placement {
            x: 2560,
            y: -1080,
            width: 1080,
            height: 1872,
        },
    ] {
        for image in [
            (65535, 121),
            (7, 64500),
            (4000, 3000),
            (65, 39),
            (1023, 813),
        ] {
            let (x, y) = fresh_origin(image, work, None);
            let (w, h) = size(image, fit(image, work));
            let left = x - work.x;
            let top = y - work.y;
            let right = work.width as i32 - left - w as i32;
            let bottom = work.height as i32 - top - h as i32;
            assert!(left >= 0 && right >= 0 && top >= 0 && bottom >= 0);
            assert!((left - right).abs() <= 1 && (top - bottom).abs() <= 1);
        }
    }
}

#[test]
fn pin_requested_coordinates_remain_when_in_bounds_and_clamp_at_edges() {
    let work = Placement {
        x: -1600,
        y: 48,
        width: 1600,
        height: 852,
    };
    let position = |point| fresh_origin((500, 400), work, Some(point));
    assert_eq!(position((-777, 81)), (-777, 81));
    assert_eq!(position((-1, 899)), (-500, 500));
    assert_eq!(position((i32::MIN, i32::MIN)), (-1600, 48));
    assert_eq!(position((i32::MAX, i32::MAX)), (-500, 500));
}
