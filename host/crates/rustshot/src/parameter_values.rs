//! Shared numeric editor rules, independent of either windowing toolkit.
use crate::{annotation_tool::Tool, interaction::Parameter};
pub(crate) const POPUP_SIZE: (f32, f32) = (300., 232.);
pub(crate) fn parse(text: &str, min: f32, max: f32, integer: bool) -> Option<f32> {
    let value = text.trim().parse::<f32>().ok()?;
    (value.is_finite() && (min..=max).contains(&value) && (!integer || value.fract() == 0.))
        .then_some(value)
}
pub(crate) fn slider_value(fraction: f32, min: f32, max: f32, integer: bool) -> f32 {
    let fraction = if fraction.is_finite() {
        fraction.clamp(0., 1.)
    } else {
        0.
    };
    if fraction == 0. {
        return min;
    }
    if fraction == 1. {
        return max;
    }
    let value = f64::from(min) + f64::from(fraction) * (f64::from(max) - f64::from(min));
    let units = if integer { 1. } else { 10. };
    ((value * units).round() / units) as f32
}
pub(crate) fn presets(
    parameter: Parameter,
    tool: Tool,
) -> &'static [(&'static str, &'static str, f32)] {
    match parameter {
        Parameter::Width if tool == Tool::LocalFill => &[
            ("fill1", "1", 1.),
            ("fill5", "5", 5.),
            ("fill10", "10", 10.),
            ("fill25", "25", 25.),
            ("fill50", "50", 50.),
        ],
        Parameter::Width if tool == Tool::PixelEraser => &[
            ("erase4", "4", 4.),
            ("erase8", "8", 8.),
            ("erase16", "16", 16.),
            ("erase32", "32", 32.),
            ("erase64", "64", 64.),
        ],
        Parameter::Width => &[
            ("thin", "2", 2.),
            ("medium", "4", 4.),
            ("thick", "8", 8.),
            ("brush", "24", 24.),
            ("largebrush", "48", 48.),
        ],
        Parameter::Font => &[
            ("font18", "18", 18.),
            ("font28", "28", 28.),
            ("font40", "40", 40.),
            ("font56", "56", 56.),
        ],
        Parameter::Block => &[
            ("block8", "8", 8.),
            ("block16", "16", 16.),
            ("block32", "32", 32.),
        ],
        Parameter::Opacity => &[
            ("alpha35", "35%", 35.),
            ("alpha65", "65%", 65.),
            ("alpha100", "100%", 100.),
        ],
        _ => &[],
    }
}
