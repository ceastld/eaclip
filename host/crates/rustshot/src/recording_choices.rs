//! Choices shared by the GPUI recording controls and the AppKit save panel.
pub(crate) const FPS_CHOICES: [u32; 5] = [5, 16, 24, 30, 60];
pub(crate) const DEFAULT_FPS: u32 = 30;
pub const DELAY_CHOICES: [u32; 6] = [0, 1, 2, 3, 5, 10];

/// Zero selects the factory rate. Ties between supported rates go upwards.
pub(crate) fn nearest_fps(fps: u32, choices: &[u32]) -> u32 {
    if fps == 0 {
        return DEFAULT_FPS;
    }
    choices
        .iter()
        .copied()
        .min_by_key(|choice| (choice.abs_diff(fps), u32::MAX - *choice))
        .unwrap_or(DEFAULT_FPS)
}
