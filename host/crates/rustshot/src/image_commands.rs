//! Command groups in the standalone image editor. Both hosts use the same
//! order, breakpoints and label policy. AppKit requests logical rectangles
//! because it doesn't have GPUI's flex layout.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(u32)]
pub(crate) enum Command {
    Open = 1,
    Separator,
    Undo,
    Redo,
    Zoom,
    Fit,
    Actual,
    Pin,
    Save,
    Copy,
}

pub(crate) const HISTORY: [Command; 4] = [
    Command::Open,
    Command::Separator,
    Command::Undo,
    Command::Redo,
];
pub(crate) const SCALE: [Command; 3] = [Command::Zoom, Command::Fit, Command::Actual];
pub(crate) const OUTPUT: [Command; 3] = [Command::Pin, Command::Save, Command::Copy];

#[derive(Copy, Clone)]
pub(crate) struct Header {
    pub wide: bool,
    pub compact: bool,
    pub gap: f32,
}

impl Header {
    pub fn new(width: f32) -> Self {
        let compact = width < 680.;
        Self {
            wide: width >= 824.,
            compact,
            gap: if compact { 2. } else { 4. },
        }
    }
    pub fn shows_text(self, action: Command) -> bool {
        match action {
            Command::Open | Command::Fit | Command::Pin => self.wide,
            Command::Save => !self.compact,
            Command::Actual | Command::Copy => true,
            _ => false,
        }
    }
}

#[cfg(any(target_os = "macos", test))]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Entry {
    kind: u32,
    text: u32,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

#[cfg(any(target_os = "macos", test))]
fn commands(width: f32, english: bool) -> Option<[Entry; 10]> {
    if !width.is_finite() || width < 480. {
        return None;
    }
    let layout = Header::new(width);
    let mut entries = [Entry::default(); 10];
    let mut i = 0;
    let mut widths = [0.; 3];
    for (group, buttons) in [HISTORY.as_slice(), SCALE.as_slice(), OUTPUT.as_slice()]
        .iter()
        .enumerate()
    {
        for &command in *buttons {
            let text = layout.shows_text(command);
            let w = match command {
                Command::Separator => 9.,
                Command::Zoom => 110.,
                Command::Actual => 36.,
                Command::Open | Command::Pin if text => {
                    if english {
                        74.
                    } else {
                        68.
                    }
                }
                Command::Fit if text => {
                    if english {
                        62.
                    } else {
                        96.
                    }
                }
                Command::Save if text => {
                    if english {
                        98.
                    } else {
                        84.
                    }
                }
                Command::Copy if layout.compact => {
                    if english {
                        80.
                    } else {
                        72.
                    }
                }
                Command::Copy => {
                    if english {
                        122.
                    } else {
                        104.
                    }
                }
                _ => 30.,
            };
            entries[i] = Entry {
                kind: command as u32,
                text: u32::from(text),
                x: widths[group],
                y: 10.,
                width: w,
                height: 32.,
            };
            i += 1;
            widths[group] += w + layout.gap;
        }
        widths[group] -= layout.gap;
    }
    let [left, center, right] = widths;
    let end = width - right - 12.;
    let middle = if layout.wide {
        (width - center) * 0.5
    } else {
        (12. + left + end - center) * 0.5
    };
    if 12. + left + center > end {
        return None;
    }
    let middle = middle.clamp(12. + left, end - center);
    for entry in &mut entries[..HISTORY.len()] {
        entry.x += 12.;
    }
    for entry in &mut entries[HISTORY.len()..HISTORY.len() + SCALE.len()] {
        entry.x += middle.floor();
    }
    for entry in &mut entries[HISTORY.len() + SCALE.len()..] {
        entry.x += end;
    }
    Some(entries)
}

/// The caller provides space for ten items. On failure no output is written.
#[cfg(any(target_os = "macos", test))]
#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_image_commands(
    width: f32,
    english: bool,
    out: *mut Entry,
    capacity: usize,
) -> bool {
    if out.is_null() || capacity < 10 {
        return false;
    }
    let Some(entries) = commands(width, english) else {
        return false;
    };
    unsafe {
        std::ptr::copy_nonoverlapping(entries.as_ptr(), out, entries.len());
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_image_header_keeps_groups_labels_and_zoom_in_bounds() {
        for width in [480., 500., 679., 680., 823., 824., 1200.] {
            for en in [false, true] {
                let rows = commands(width, en).unwrap();
                assert_eq!(rows[0].kind, Command::Open as u32);
                assert_eq!(rows[0].text, u32::from(width >= 824.));
                assert_eq!(rows[4].kind, Command::Zoom as u32);
                assert_eq!(rows[4].width, 110.);
                assert_eq!(rows[8].text, u32::from(width >= 680.));
                assert_eq!(rows[9].kind, Command::Copy as u32);
                assert_eq!(rows[9].x + rows[9].width, width - 12.);
                assert!(rows.windows(2).all(|p| p[0].x + p[0].width <= p[1].x));
                assert!(rows.iter().all(|p| p.y == 10. && p.height == 32.));
            }
        }
    }

    #[test]
    fn shared_image_header_rejects_invalid_size_and_short_output() {
        let mut out = [Entry::default(); 10];
        for width in [f32::NAN, f32::INFINITY, 479.] {
            assert!(!unsafe { rustshot_image_commands(width, true, out.as_mut_ptr(), 10) });
        }
        assert!(!unsafe { rustshot_image_commands(824., true, out.as_mut_ptr(), 9) });
        assert!(out.iter().all(|p| p.kind == 0));
        assert!(unsafe { rustshot_image_commands(824., true, out.as_mut_ptr(), 10) });
        assert_eq!(out[0].kind, Command::Open as u32);
    }
}
