//! Physical pixel selection shared by the Windows toolbar and Mac editor.
use crate::geometry::{Rect, ScreenRect};

/// Logical points shared by the GPUI popup and the AppKit editor.
pub(crate) mod popup {
    pub(crate) const POPUP_WIDTH: f32 = 236.;
    pub(crate) const PADDING: f32 = 8.;
    pub(crate) const GAP: f32 = 6.;
    pub(crate) const COLUMN_GAP: f32 = 8.;
    pub(crate) const LABEL: f32 = 14.;
    pub(crate) const FIELD_GAP: f32 = 4.;
    pub(crate) const INPUT: f32 = 24.;
    pub(crate) const FOOTER: f32 = 26.;
    pub(crate) const HINT: f32 = 11.;
    pub(crate) const POPUP_HEIGHT: f32 = 2. * (1. + PADDING + INPUT + GAP) + FOOTER;
}

#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_size_field_layout(out: *mut f32) {
    use popup::*;
    if !out.is_null() {
        let values = [
            POPUP_WIDTH,
            POPUP_HEIGHT,
            PADDING + 1.,
            GAP,
            COLUMN_GAP,
            LABEL,
            FIELD_GAP,
            INPUT,
            FOOTER,
            HINT,
        ];
        // The native form provides space for ten floats.
        unsafe { out.cast::<[f32; 10]>().write_unaligned(values) };
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SelectionSizeDraft {
    pub x: String,
    pub y: String,
    pub width: String,
    pub height: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SizeInputError {
    Integer(&'static str),
    PositiveSize,
    OutsideDesktop,
    InvalidDesktop,
}

impl SelectionSizeDraft {
    #[cfg(any(windows, test))]
    pub(crate) fn from_crop(desktop: ScreenRect, crop: Rect) -> Self {
        Self {
            x: (i64::from(desktop.left) + i64::from(crop.x)).to_string(),
            y: (i64::from(desktop.top) + i64::from(crop.y)).to_string(),
            width: crop.width.to_string(),
            height: crop.height.to_string(),
        }
    }

    pub(crate) fn checked_rect(&self, desktop: ScreenRect) -> Result<Rect, SizeInputError> {
        if desktop.width == 0 || desktop.height == 0 {
            return Err(SizeInputError::InvalidDesktop);
        }
        let integer = |text: &str, field| {
            text.trim()
                .parse::<i64>()
                .map_err(|_| SizeInputError::Integer(field))
        };
        let x = integer(&self.x, "X")?;
        let y = integer(&self.y, "Y")?;
        let width = integer(&self.width, "W")?;
        let height = integer(&self.height, "H")?;
        if width <= 0 || height <= 0 {
            return Err(SizeInputError::PositiveSize);
        }
        let local_x = x
            .checked_sub(i64::from(desktop.left))
            .ok_or(SizeInputError::OutsideDesktop)?;
        let local_y = y
            .checked_sub(i64::from(desktop.top))
            .ok_or(SizeInputError::OutsideDesktop)?;
        let rect = Rect {
            x: u32::try_from(local_x).map_err(|_| SizeInputError::OutsideDesktop)?,
            y: u32::try_from(local_y).map_err(|_| SizeInputError::OutsideDesktop)?,
            width: u32::try_from(width).map_err(|_| SizeInputError::OutsideDesktop)?,
            height: u32::try_from(height).map_err(|_| SizeInputError::OutsideDesktop)?,
        };
        if !rect.valid(desktop.width, desktop.height) {
            return Err(SizeInputError::OutsideDesktop);
        }
        Ok(rect)
    }
}

#[cfg(any(target_os = "macos", test))]
fn image_rect(fields: &str, width: u32, height: u32) -> Result<[u32; 4], u32> {
    let mut values = fields.split('\n');
    let draft = SelectionSizeDraft {
        x: values.next().ok_or(8u32)?.into(),
        y: values.next().ok_or(8u32)?.into(),
        width: values.next().ok_or(8u32)?.into(),
        height: values.next().ok_or(8u32)?.into(),
    };
    if values.next().is_some() {
        return Err(8);
    }
    let rect = draft
        .checked_rect(ScreenRect {
            left: 0,
            top: 0,
            width,
            height,
        })
        .map_err(|error| match error {
            SizeInputError::Integer("X") => 1u32,
            SizeInputError::Integer("Y") => 2,
            SizeInputError::Integer("W") => 3,
            SizeInputError::Integer("H") => 4,
            SizeInputError::PositiveSize => 5,
            SizeInputError::OutsideDesktop => 6,
            SizeInputError::InvalidDesktop => 7,
            SizeInputError::Integer(_) => 8,
        })?;
    Ok([rect.x, rect.y, rect.width, rect.height])
}

// AppKit supplies four lines of UTF-8. Never modify the prior crop on failure.
#[cfg(any(target_os = "macos", test))]
#[no_mangle]
unsafe extern "C" fn rustshot_image_rect(
    data: *const u8,
    len: usize,
    width: u32,
    height: u32,
    out: *mut u32,
) -> bool {
    unsafe { rustshot_image_rect_status(data, len, width, height, out) == 0 }
}

/// Preserve the original boolean ABI for the sheet and older hosts. Report
/// which field failed to new callers without exposing the text to a log.
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_image_rect_status(
    data: *const u8,
    len: usize,
    width: u32,
    height: u32,
    out: *mut u32,
) -> u32 {
    if data.is_null() || out.is_null() || !(3..=512).contains(&len) {
        return 8;
    }
    let Ok(fields) = std::str::from_utf8(unsafe { std::slice::from_raw_parts(data, len) }) else {
        return 8;
    };
    match image_rect(fields, width, height) {
        Ok(rect) => {
            unsafe { out.cast::<[u32; 4]>().write_unaligned(rect) };
            0
        }
        Err(code) => code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_size_input_reports_each_field_without_overwriting_the_crop() {
        let mut out = [10, 20, 128, 96];
        for (text, width, status) in [
            ("\n0\n1\n1", 800, 1),
            ("0\n-\n1\n1", 800, 2),
            ("0\n0\n2.7\n1", 800, 3),
            ("0\n0\n1\n", 800, 4),
            ("0\n0\n0\n1", 800, 5),
            ("-3\n0\n1\n1", 800, 6),
            ("799\n0\n2\n1", 800, 6),
            ("0\n0\n1\n1", 0, 7),
            ("0\n0\n1\n1\n", 800, 8),
        ] {
            let code = unsafe {
                rustshot_image_rect_status(text.as_ptr(), text.len(), width, 480, out.as_mut_ptr())
            };
            assert_eq!(code, status);
            assert_eq!(out, [10, 20, 128, 96]);
        }
        let mut metrics = [0.; 10];
        unsafe { rustshot_size_field_layout(metrics.as_mut_ptr()) };
        assert_eq!(metrics, [236., 104., 9., 6., 8., 14., 4., 24., 26., 11.]);
        assert_eq!(
            metrics[1],
            2. * (metrics[2] + metrics[3] + metrics[7]) + metrics[8]
        );
    }

    #[test]
    fn image_size_fields_preserve_the_last_pixel_and_reject_invalid_input_atomically() {
        let mut out = [0u32; 4];
        let mut submit = |input: &[u8]| {
            let ok = unsafe {
                rustshot_image_rect(input.as_ptr(), input.len(), 1920, 1080, out.as_mut_ptr())
            };
            (ok, out)
        };
        let edge = [1919, 1079, 1, 1];
        assert_eq!(submit(b"1919\n1079\n1\n1"), (true, edge));
        for input in [
            "1919\n1079\n2\n1",
            "2.0\n0\n1\n1",
            "-1\n0\n1\n1",
            "1\n2\n3\n4\n",
            "1\n2\n3",
            "0\n0\n1\n0",
            "0\n0\n1\n3\0",
        ] {
            assert_eq!(submit(input.as_bytes()), (false, edge));
        }
    }

    fn desktop() -> ScreenRect {
        ScreenRect {
            left: -1920,
            top: -240,
            width: 4480,
            height: 1680,
        }
    }

    #[test]
    fn selection_size_input_preserves_negative_physical_origin_and_exact_edges() {
        let crop = Rect {
            x: 220,
            y: 140,
            width: 1720,
            height: 1080,
        };
        let draft = SelectionSizeDraft::from_crop(desktop(), crop);
        assert_eq!(draft.x, "-1700");
        assert_eq!(draft.y, "-100");
        assert_eq!(draft.checked_rect(desktop()), Ok(crop));
        assert_eq!(
            SelectionSizeDraft::from_crop(desktop(), Rect::full(4480, 1680))
                .checked_rect(desktop()),
            Ok(Rect::full(4480, 1680))
        );
        let edge = Rect {
            x: 4479,
            y: 1679,
            width: 1,
            height: 1,
        };
        assert_eq!(
            SelectionSizeDraft::from_crop(desktop(), edge).checked_rect(desktop()),
            Ok(edge)
        );
    }

    #[test]
    fn selection_size_input_rejects_bad_numbers_and_overflow_without_clamping() {
        let base = SelectionSizeDraft::from_crop(desktop(), Rect::full(120, 90));
        for (field, value, error) in [
            (0, "-1921", SizeInputError::OutsideDesktop),
            (1, "-241", SizeInputError::OutsideDesktop),
            (2, "0", SizeInputError::PositiveSize),
            (3, "-2", SizeInputError::PositiveSize),
            (2, "4481", SizeInputError::OutsideDesktop),
            (3, "1681", SizeInputError::OutsideDesktop),
            (0, "9223372036854775807", SizeInputError::OutsideDesktop),
            (1, "-9223372036854775808", SizeInputError::OutsideDesktop),
            (2, "1.5", SizeInputError::Integer("W")),
            (0, "", SizeInputError::Integer("X")),
            (2, "99999999999999999999", SizeInputError::Integer("W")),
        ] {
            let mut draft = base.clone();
            match field {
                0 => draft.x = value.into(),
                1 => draft.y = value.into(),
                2 => draft.width = value.into(),
                _ => draft.height = value.into(),
            }
            assert_eq!(draft.checked_rect(desktop()), Err(error));
        }
        assert_eq!(
            base.checked_rect(ScreenRect {
                width: 0,
                ..desktop()
            }),
            Err(SizeInputError::InvalidDesktop)
        );
    }
}
