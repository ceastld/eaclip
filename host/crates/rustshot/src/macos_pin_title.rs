//! AppKit marshalling for pin titles. Coordinates are screen points, not pixels.
use crate::pin_title_rules::{normalize_title, strip_origin, visible_title, Placement, TitlePosition};

const MAX_DRAFT_BYTES: usize = 16 * 1024;

fn title(bytes: &[u8]) -> Option<String> {
    if bytes.len() > MAX_DRAFT_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let normalized = normalize_title(&text.replace(['\u{2028}', '\u{2029}'], " "));
    Some(visible_title(&normalized).unwrap_or_default().to_owned())
}

// Caller borrows immutable UTF-8 and provides a separate writable result buffer.
// Zero means explicitly clear. A failed conversion must leave the old title intact.
#[no_mangle]
unsafe extern "C" fn rustshot_pin_title(
    bytes: *const u8,
    len: usize,
    dst: *mut u8,
    capacity: usize,
) -> i32 {
    if dst.is_null() || len > MAX_DRAFT_BYTES || (len > 0 && bytes.is_null()) {
        return -1;
    }
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(bytes, len) }
    };
    let Some(value) = title(bytes).filter(|value| value.len() <= capacity) else {
        return -1;
    };
    unsafe { dst.copy_from_nonoverlapping(value.as_ptr(), value.len()) };
    value.len() as i32
}

// Flip to a top-left coordinate system without assuming a primary monitor.
// Round the owner outward and the work area inward, even at negative origins.
fn placement([x, y, w, h]: [f64; 4], owner: bool) -> Option<Placement> {
    if ![x, y, w, h].iter().all(|v| v.abs() <= 1_000_000.) || w < 1. || h < 1. {
        return None;
    }
    let start = |a: f64| if owner { a.floor() } else { a.ceil() };
    let end = |a: f64| if owner { a.ceil() } else { a.floor() };
    Some(Placement {
        x: start(x) as i32,
        y: start(-y - h) as i32,
        width: (end(x + w) - start(x)) as u32,
        height: (end(-y) - start(-y - h)) as u32,
    })
}

fn origin(owner: [f64; 4], work: [f64; 4], w: u32, h: u32, above: bool) -> Option<[f64; 2]> {
    let owner = placement(owner, true)?;
    let work = placement(work, false)?;
    if !(1..=360).contains(&w) || !(1..=128).contains(&h) || w > work.width || h > work.height {
        return None;
    }
    let side = if above {
        TitlePosition::Top
    } else {
        TitlePosition::Bottom
    };
    let (top, bottom) = (work.y, work.y + work.height as i32);
    let (x, y) = strip_origin(owner, (w, h), 4, side, work);
    // Never move a title onto a different display when the pin fills its own.
    (y >= top && y + h as i32 <= bottom).then_some([x as f64, -f64::from(y) - f64::from(h)])
}

#[no_mangle]
unsafe extern "C" fn rustshot_pin_title_origin(
    owner: *const [f64; 4],
    work: *const [f64; 4],
    w: u32,
    h: u32,
    above: bool,
    result: *mut [f64; 2],
) -> bool {
    if owner.is_null() || work.is_null() || result.is_null() {
        return false;
    }
    let Some(point) = origin(unsafe { *owner }, unsafe { *work }, w, h, above) else {
        return false;
    };
    unsafe { result.write(point) };
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_pin_title_limits_unicode_and_hides_blank_or_default() {
        for text in ["", "   \t", " 贴图\n", "　\r\n"] {
            assert_eq!(title(text.as_bytes()).as_deref(), Some(""));
        }
        assert_eq!(title("  a\r\n字\u{2028}📍 ".as_bytes()).unwrap(), "a  字 📍");
        let input = "📍".repeat(257);
        let mut output = [0; 1024];
        let write = |buf: &mut [u8]| unsafe {
            rustshot_pin_title(input.as_ptr(), input.len(), buf.as_mut_ptr(), buf.len())
        };
        assert_eq!(write(&mut output[..1023]), -1);
        assert!(output.iter().all(|b| *b == 0));
        assert_eq!(write(&mut output), 1024);
        assert_eq!(output.as_slice(), "📍".repeat(256).as_bytes());
        assert!(title(&[0xff]).is_none());
        assert!(title(&vec![b'a'; MAX_DRAFT_BYTES + 1]).is_none());
    }

    #[test]
    fn macos_pin_title_clamps_flips_and_never_covers_pixels() {
        let work = [-1920., -180., 1920., 1040.];
        let owner = [-1918.25, -100.5, 48., 52.];
        let pos = |r, above| origin(r, work, 120, 24, above);
        assert_eq!(pos(owner, false), Some([-1920., -129.]));
        assert_eq!(pos(owner, true), Some([-1920., -44.]));
        assert_eq!(pos([-220., -180., 180., 68.], false), Some([-190., -108.]));
        assert_eq!(pos([-220., 792., 180., 68.], true), Some([-190., 764.]));
        assert!(pos(work, false).is_none());
        assert!(pos([f64::NAN, 0., 1., 1.], true).is_none());
        let mut point = [0.; 2];
        assert!(unsafe { rustshot_pin_title_origin(&owner, &work, 120, 24, true, &mut point) });
        assert_eq!(point, [-1920., -44.]);
    }
}
