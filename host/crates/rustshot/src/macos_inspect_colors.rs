//! AppKit hands over only the selected colors, never an image or a file name.
#[path = "image_tool_colors.rs"]
mod colors;
use self::colors::{ColorFormat, ColorValue, MAX_SAMPLES};

fn format_samples(input: &[u8], count: usize, format: u32) -> Option<String> {
    let format = match format {
        0 => ColorFormat::Hex,
        1 => ColorFormat::Rgb,
        2 => ColorFormat::Hsl,
        3 => ColorFormat::Hsv,
        _ => return None,
    };
    if !(1..=MAX_SAMPLES).contains(&count) || input.len() > MAX_SAMPLES * 257 {
        return None;
    }
    // A converter field is exactly one line. For palettes the picker supplies
    // one canonical hex value per line, oldest first, including duplicates.
    let mut lines = std::str::from_utf8(input).ok()?.split('\n');
    let mut result = String::new();
    for index in 0..count {
        let line = lines.next()?;
        if line.chars().any(char::is_control) {
            return None;
        }
        let color = ColorValue::parse(line).ok()?;
        if index != 0 {
            result.push('\n');
        }
        result.push_str(&color.formatted(format));
    }
    lines.next().is_none().then_some(result)
}

// Input and output are disjoint caller-owned buffers. No partial results.
#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_inspect_colors(
    input: *const u8,
    len: usize,
    count: usize,
    format: u32,
    output: *mut u8,
    capacity: usize,
) -> usize {
    if input.is_null() || output.is_null() || len == 0 || len > MAX_SAMPLES * 257 {
        return 0;
    }
    let bytes = unsafe { std::slice::from_raw_parts(input, len) };
    let Some(text) = format_samples(bytes, count, format) else {
        return 0;
    };
    if text.len() > capacity {
        return 0;
    }
    unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), output, text.len()) };
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_inspect_colors_preserve_sample_order_alpha_and_conversions() {
        let input = b"#f00\n#0000FF80\n#00000000\n#f00";
        let expected = "#FF0000\n#0000FF80\n#00000000\n#FF0000";
        for format in 0..=3 {
            let palette = format_samples(input, 4, format).unwrap();
            assert_eq!(format_samples(palette.as_bytes(), 4, 0).unwrap(), expected);
        }
        for color in [
            "#0000ff80",
            "rgba(0, 0, 255, 0.5)",
            "hsla(240, 100%, 50%, 0.502)",
            "hsva(240, 100%, 100%, 0.502)",
        ] {
            assert_eq!(format_samples(color.as_bytes(), 1, 0).unwrap(), "#0000FF80");
        }
        let full = ["#011989F1"; MAX_SAMPLES].join("\n");
        assert_eq!(
            format_samples(full.as_bytes(), 8, 3).unwrap().lines().count(),
            8
        );
    }

    #[test]
    fn macos_inspect_colors_reject_stale_counts_invalid_input_and_short_buffers() {
        for text in ["", "red", "#0ff\n#f00", "#fff\0", "hsva(1,0%,0%,NaN)"] {
            assert!(format_samples(text.as_bytes(), 1, 0).is_none());
        }
        assert!(format_samples(&[0xff], 1, 0).is_none());
        assert!(format_samples(&[b' '; 257], 1, 0).is_none());
        assert!(format_samples(b"#fff", 1, 4).is_none());
        for count in [0, 2, 9, usize::MAX] {
            assert!(format_samples(b"#fff", count, 0).is_none());
        }
        let input = b"#abc";
        let mut dest = [0; 8];
        let write = |out: &mut [u8]| unsafe {
            rustshot_inspect_colors(input.as_ptr(), input.len(), 1, 0, out.as_mut_ptr(), out.len())
        };
        assert_eq!(write(&mut dest[..6]), 0);
        assert_eq!(dest, [0; 8]);
        assert_eq!(write(&mut dest[..7]), 7);
        assert_eq!(&dest, b"#AABBCC\0");
    }
}
