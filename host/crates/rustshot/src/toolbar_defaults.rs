//! One factory layout for the GPUI and AppKit capture bars. These stable
//! menu keys are independent of the Windows preference file and AppKit tags.
pub(crate) const GROUPED: bool = true;

macro_rules! defaults {
    ($($tool:ident => $key:literal),+ $(,)?) => {
        #[cfg(windows)]
        pub(crate) const DEFAULT_TOOLS: [crate::annotation::Tool; 7] =
            [$(crate::annotation::Tool::$tool),+];
        #[cfg(any(target_os = "macos", test))]
        const KEYS: [&std::ffi::CStr; 7] = [$($key),+];
    };
}

defaults! {
    Rectangle => c"rectangle",
    Arrow => c"arrow",
    Pen => c"pen",
    Text => c"text",
    Ellipse => c"ellipse",
    Mosaic => c"mosaic",
    PixelEraser => c"pixel-eraser",
}

#[cfg(target_os = "macos")]
#[no_mangle]
extern "C" fn rustshot_toolbar_default(index: usize) -> *const std::ffi::c_char {
    KEYS.get(index).map_or(std::ptr::null(), |k| k.as_ptr())
}

#[cfg(target_os = "macos")]
#[no_mangle]
extern "C" fn rustshot_toolbar_grouped() -> bool {
    GROUPED
}

// Produce a monochrome template at Retina resolution. No path lookup or
// user-provided SVG is involved. The host supplies exactly one RGBA bitmap.
#[cfg(any(target_os = "macos", test))]
fn pixels(name: &str) -> Option<resvg::tiny_skia::Pixmap> {
    use resvg::{tiny_skia, usvg};
    let bytes = crate::toolbar_icons::embedded_svg(name)?;
    let tree = usvg::Tree::from_data(bytes, &usvg::Options::default()).ok()?;
    let mut canvas = tiny_skia::Pixmap::new(40, 40)?;
    let scale = 40. / tree.size().width().max(tree.size().height());
    let transform = tiny_skia::Transform::from_row(
        scale,
        0.,
        0.,
        scale,
        (40. - scale * tree.size().width()) / 2.,
        (40. - scale * tree.size().height()) / 2.,
    );
    resvg::render(&tree, transform, &mut canvas.as_mut());
    Some(canvas)
}

#[cfg(target_os = "macos")]
#[no_mangle]
unsafe extern "C" fn rustshot_toolbar_rgba(
    name: *const u8,
    length: usize,
    rgba: *mut u8,
    capacity: usize,
) -> bool {
    if name.is_null() || !(1..=64).contains(&length) || rgba.is_null() || capacity != 40 * 40 * 4 {
        return false;
    }
    // The editor passes a static icon name and its own NSBitmapImageRep.
    let key = unsafe { std::slice::from_raw_parts(name, length) };
    let Some(canvas) = std::str::from_utf8(key).ok().and_then(pixels) else {
        return false;
    };
    unsafe {
        std::ptr::copy_nonoverlapping(canvas.data().as_ptr(), rgba, capacity);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_capture_toolbar_defaults_and_retina_templates() {
        assert_eq!(KEYS.len(), 7);
        #[cfg(windows)]
        for (key, tool) in KEYS.iter().zip(DEFAULT_TOOLS) {
            let native = crate::toolbar_config::tool_id(tool).unwrap();
            assert_eq!(
                key.to_str().unwrap().replace('-', ""),
                native.to_ascii_lowercase()
            );
        }
        for name in [
            "rectangle",
            "arrow",
            "pen",
            "text",
            "ellipse",
            "mosaic",
            "eraser",
            "copy",
            "save",
            "long-capture",
            "confirm",
            "close",
            "pin",
            "ocr",
            "redo",
        ] {
            let result = pixels(name).unwrap();
            let active = result.pixels().iter().filter(|p| p.alpha() != 0).count();
            assert!((20..1600).contains(&active), "{name}");
        }
        assert!(pixels("missing").is_none());
        assert!(pixels("../app").is_none());
    }
}
