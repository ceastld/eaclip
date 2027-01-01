//! Read-only inspection of already authorized, in-memory image snapshots.
use crate::macos_image_tools::ImageToolsError;

#[repr(C)]
struct Snapshot {
    bytes: *const u8,
    len: usize,
}

unsafe extern "C" {
    fn rustshot_inspect_open(parts: *const Snapshot, count: usize, read_only: bool) -> i32;
    fn rustshot_inspect_pick(part: *const Snapshot) -> i32;
    fn rustshot_inspect_barcodes(
        bytes: *const u8,
        length: usize,
        context: *mut std::ffi::c_void,
        sink: extern "C" fn(*mut std::ffi::c_void, *const u8, usize),
    ) -> i32;
    fn rustshot_inspect_busy() -> bool;
    #[cfg(all(test, target_os = "macos"))]
    fn rustshot_inspect_geometry_fixture() -> i32;
    #[cfg(all(test, target_os = "macos"))]
    fn rustshot_inspect_image_fixture() -> i32;
    #[cfg(all(test, target_os = "macos"))]
    fn rustshot_inspect_compare_fixture() -> i32;
}

fn valid_sizes(lengths: impl ExactSizeIterator<Item = usize>) -> bool {
    let mut remaining = 64 * 1024 * 1024;
    if !(1..=2).contains(&lengths.len()) {
        return false;
    }
    for len in lengths {
        if len == 0 || len > remaining {
            return false;
        }
        remaining -= len;
    }
    true
}

/// Present a single image or an ordered A/B comparison on the main thread.
/// The native side copies both slices before starting its decode worker.
pub fn open(images: &[Vec<u8>]) -> Result<(), ImageToolsError> {
    preview(images, false)
}

/// A read-only viewer permits one still image, zoom and pan. Its capabilities
/// are fixed when opened, including through an asynchronous image decode.
pub fn preview(images: &[Vec<u8>], read_only: bool) -> Result<(), ImageToolsError> {
    if (read_only && images.len() != 1) || !valid_sizes(images.iter().map(Vec::len)) {
        return Err(ImageToolsError::Selection);
    }
    let parts = images
        .iter()
        .map(|bytes| Snapshot {
            bytes: bytes.as_ptr(),
            len: bytes.len(),
        })
        .collect::<Vec<_>>();
    open_result(unsafe { rustshot_inspect_open(parts.as_ptr(), parts.len(), read_only) })
}

/// Open one image with the color picker active. A pair opened with `open`
/// can use the same picker on either image.
pub fn pick_color(image: &[u8]) -> Result<(), ImageToolsError> {
    if !valid_sizes([image.len()].into_iter()) {
        return Err(ImageToolsError::Selection);
    }
    let part = Snapshot {
        bytes: image.as_ptr(),
        len: image.len(),
    };
    open_result(unsafe { rustshot_inspect_pick(&part) })
}

fn open_result(code: i32) -> Result<(), ImageToolsError> {
    match code {
        0 => Ok(()),
        1 => Err(ImageToolsError::MainThread),
        2 => Err(ImageToolsError::Busy),
        _ => Err(ImageToolsError::Unavailable),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarcodeError {
    Busy,
    Image,
    NoText,
    InvalidText,
    Unavailable,
}

/// Worker only. Returns plain text for review. The native reader has no
/// access to the pasteboard, file names, applications or URL handlers.
pub fn read_barcodes(image: &[u8]) -> Result<String, BarcodeError> {
    if image.is_empty() || image.len() > 32 * 1024 * 1024 {
        return Err(BarcodeError::Image);
    }
    extern "C" fn collect(ctx: *mut std::ffi::c_void, ptr: *const u8, len: usize) {
        if ctx.is_null() || ptr.is_null() || !(1..=1024 * 1024).contains(&len) {
            return;
        }
        // SAFETY: the caller supplies a live, exclusively borrowed Vec. The
        // native callback runs once synchronously and lends its NSData bytes.
        unsafe {
            *ctx.cast::<Vec<u8>>() = std::slice::from_raw_parts(ptr, len).to_vec();
        }
    }
    let mut text = Vec::<u8>::new();
    let code = unsafe {
        rustshot_inspect_barcodes(
            image.as_ptr(),
            image.len(),
            std::ptr::from_mut(&mut text).cast(),
            collect,
        )
    };
    match code {
        0 => printable_codes(text),
        2 => Err(BarcodeError::Busy),
        3 => Err(BarcodeError::Image),
        5 => Err(BarcodeError::InvalidText),
        6 => Err(BarcodeError::NoText),
        _ => Err(BarcodeError::Unavailable),
    }
}

fn printable_codes(bytes: Vec<u8>) -> Result<String, BarcodeError> {
    let value = String::from_utf8(bytes).map_err(|_| BarcodeError::InvalidText)?;
    // Preserve ordinary Unicode and multiline codes verbatim. Do not show
    // misleading, reordered URLs or silently truncate a binary payload.
    if value.trim().is_empty()
        || value.chars().any(|c| {
            (c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return Err(BarcodeError::InvalidText);
    }
    Ok(value)
}

// The adjustment window and history menu use the same payload policy. The
// caller lends the Vision result for this synchronous check only.
#[no_mangle]
unsafe extern "C" fn rustshot_adjust_handoff_codes(ptr: *const u8, len: usize) -> bool {
    if ptr.is_null() || !(1..=1024 * 1024).contains(&len) {
        return false;
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    printable_codes(bytes.to_vec()).is_ok()
}

/// A visible inspector has no pending edits and does not block quitting.
pub fn is_busy() -> bool {
    unsafe { rustshot_inspect_busy() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_inspect_limits() {
        assert_eq!(pick_color(&[]), Err(ImageToolsError::Selection));
        let limit = 64 * 1024 * 1024;
        assert!(valid_sizes([limit].into_iter()));
        assert!(valid_sizes([1, limit - 1].into_iter()));
        assert!(!valid_sizes([limit, 1].into_iter()));
        assert!(!valid_sizes([1, usize::MAX].into_iter()));
        assert_eq!(open(&[]), Err(ImageToolsError::Selection));
        assert_eq!(
            preview(&[vec![1], vec![2]], true),
            Err(ImageToolsError::Selection)
        );
        assert_eq!(open(&[vec![1], vec![]]), Err(ImageToolsError::Selection));
        assert_eq!(
            open(&[vec![1], vec![2], vec![3]]),
            Err(ImageToolsError::Selection)
        );
    }

    #[test]
    fn macos_inspect_barcode_preserves_plain_payloads_and_rejects_control_text() {
        let text = "https://example.invalid/\n\n物品\t一\r\n二";
        assert_eq!(printable_codes(text.as_bytes().to_vec()).unwrap(), text);
        for raw in ["\0abc", "  ", "name\u{202e}exe", "a\u{2067}b"] {
            assert_eq!(
                printable_codes(raw.as_bytes().to_vec()),
                Err(BarcodeError::InvalidText)
            );
        }
        assert_eq!(read_barcodes(&[]), Err(BarcodeError::Image));
    }

    #[test]
    fn macos_adjust_handoff_barcode_review_rejects_binary_and_misleading_payloads() {
        let valid = |bytes: &[u8]| unsafe {
            rustshot_adjust_handoff_codes(bytes.as_ptr(), bytes.len())
        };
        assert!(valid("https://example.invalid/\n\n商品\tA".as_bytes()));
        for value in [" ", "a\u{2069}", "\0", "a\u{202d}b"] {
            assert!(!valid(value.as_bytes()));
        }
        assert!(!valid(&[0xff]));
        assert!(!valid(&vec![b'a'; 1024 * 1024 + 1]));
        assert!(!unsafe { rustshot_adjust_handoff_codes(std::ptr::null(), 1) });
    }

    #[test]
    fn macos_inspect_barcode_reads_synthetic_code128_without_a_window() {
        // Same Code B "AB12" modules as the Windows regression fixture, with
        // generous quiet zones and a taller raster for the Vision detector.
        let runs = concat!("211214", "111323", "131123", "123221", "223211", "221132", "2331112");
        let mut row = vec![255u8; 96];
        for (i, digit) in runs.bytes().enumerate() {
            row.extend(std::iter::repeat_n(
                if i % 2 == 0 { 0 } else { 255 },
                (digit - b'0') as usize * 6,
            ));
        }
        row.extend([255; 96]);
        let mut pixels = vec![255; row.len() * 288];
        for line in pixels.chunks_mut(row.len()).skip(48).take(192) {
            line.copy_from_slice(&row);
        }
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, row.len() as u32, 288);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&pixels)
            .unwrap();
        assert_eq!(read_barcodes(&bytes).as_deref(), Ok("AB12"));
        assert_eq!(read_barcodes(b"invalid"), Err(BarcodeError::Image));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_inspect_geometry_and_distance() {
        assert_eq!(unsafe { rustshot_inspect_geometry_fixture() }, 0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_inspect_decodes_samples_and_compares() {
        assert_eq!(unsafe { rustshot_inspect_image_fixture() }, 0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_inspect_sync_zoom_swap_and_source_hit_testing() {
        assert_eq!(unsafe { rustshot_inspect_compare_fixture() }, 0);
    }
}
