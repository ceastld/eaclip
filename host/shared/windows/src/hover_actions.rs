//! Floating commands at the image corner nearest the pointer in the list.
use super::style::{blend_rounded_rect, rounded_distance};
use crate::windows_api::Win32::Foundation::{POINT, RECT};

// Retain the clipboard toolbar's button size and corner radius.
const BUTTON_DIP: f64 = 28.;
const ICON_DIP: f64 = 20.;
const RADIUS_DIP: f64 = 6.;
const INSET_DIP: f64 = 3.;

pub(crate) type IconMask = fn(&str, u32) -> Option<Vec<u8>>;

/// The displayed bitmap's screen rectangle, in physical pixels (x, y, width, height).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ImageCommand {
    pub key: &'static str,
    pub bounds: [i32; 4],
}

#[derive(Clone)]
pub(crate) struct ImageActions {
    pub pin: bool,
    pub edit: bool,
    pub reply: tokio::sync::mpsc::Sender<ImageCommand>,
    pub icon: IconMask,
}

struct Button {
    key: &'static str,
    mask: Vec<u8>,
    rect: RECT,
}

impl Button {
    fn contains(&self, point: POINT, radius: f64) -> bool {
        let r = self.rect;
        if !(r.left..r.right).contains(&point.x) || !(r.top..r.bottom).contains(&point.y) {
            return false;
        }
        let half = f64::from(r.right - r.left) / 2.;
        rounded_distance(f64::from(point.x - r.left) + 0.5, f64::from(point.y - r.top) + 0.5,
            half, half, half, half, radius) <= 0.
    }
}

pub(super) struct ActionStrip {
    buttons: Vec<Button>,
    icon_size: usize,
    scale: f64,
    pub width: i32,
    pub height: i32,
    pub image: RECT,
    pub expanded: bool,
    pub hot: Option<&'static str>,
    pub pressed: Option<&'static str>,
}

impl ActionStrip {
    pub fn new(actions: &ImageActions, scale: f64, available: (i32, i32)) -> Option<Self> {
        let dip = |value: f64| (value * scale).round() as i32;
        let (size, gap, icon_size) = (dip(BUTTON_DIP), dip(2.), dip(ICON_DIP));
        let width = size + (actions.pin as i32 + actions.edit as i32) * (size + gap);
        // The toolbar and the image frame extend 3 DIP beyond their content.
        let height = size + dip(INSET_DIP) + dip(8.) + dip(3.);
        if width > available.0 || height >= available.1 || !(1..=160).contains(&icon_size) {
            return None;
        }
        let mut buttons = Vec::with_capacity(3);
        for (enabled, key) in [
            (actions.pin, "raishot-pin"),
            (true, "copy-only"),
            (actions.edit, "raishot-edit"),
        ] {
            if !enabled { continue; }
            let left = buttons.len() as i32 * (size + gap);
            let mask = (actions.icon)(key, icon_size as u32)?;
            if mask.len() != (icon_size * icon_size) as usize { return None; }
            buttons.push(Button {
                key, mask,
                rect: RECT { left, top: 0, right: left + size, bottom: size },
            });
        }
        Some(Self {
            buttons, icon_size: icon_size as usize, scale, width, height,
            image: RECT::default(), expanded: false, hot: None, pressed: None,
        })
    }

    /// Align the first button to the trigger once, before the window appears.
    /// Prefer the upper edge unless putting the image above the pointer saves
    /// more than half a button of travel. Never move targets during expansion.
    pub fn position(&mut self, right: bool, bounds: RECT, image_width: i32,
                    aim_y: i32, work: RECT) -> i32 {
        let size = self.buttons[0].rect.bottom;
        let height = bounds.bottom + bounds.top; // symmetric popup padding
        let fit = |center: i32| (aim_y - center).clamp(work.top, (work.bottom - height).max(work.top));
        let upper = bounds.top + size / 2;
        let lower = bounds.bottom - size + size / 2;
        let miss = |center| (fit(center) + center - aim_y).abs();
        let below = miss(lower) + size / 2 < miss(upper);
        let row_top = if below { bounds.bottom - size } else { bounds.top };
        for button in &mut self.buttons {
            let r = button.rect;
            button.rect = RECT {
                left: if right { bounds.left + r.left } else { bounds.right - r.right },
                right: if right { bounds.left + r.right } else { bounds.right - r.left },
                top: row_top,
                bottom: row_top + size,
            };
        }
        self.image = RECT {
            left: if right { bounds.left } else { bounds.right - image_width },
            right: if right { bounds.left + image_width } else { bounds.right },
            top: if below { bounds.top } else { bounds.top + self.height },
            bottom: if below { bounds.bottom - self.height } else { bounds.bottom },
        };
        fit(if below { lower } else { upper })
    }

    pub fn command(&self, key: &'static str, popup: RECT, size: (i32, i32)) -> ImageCommand {
        let left = (self.image.left + self.image.right - size.0) / 2;
        ImageCommand { key, bounds: [popup.left + left, popup.top + self.image.top, size.0, size.1] }
    }

    fn visible(&self) -> &[Button] {
        if self.expanded { &self.buttons } else { &self.buttons[..1] }
    }

    pub fn hit(&self, point: POINT) -> Option<&'static str> {
        self.visible().iter().find(|b| b.contains(point, RADIUS_DIP * self.scale)).map(|b| b.key)
    }

    fn visible_bounds(&self) -> RECT {
        let first = self.buttons[0].rect;
        let last = self.visible().last().unwrap().rect;
        RECT { left: first.left.min(last.left), right: first.right.max(last.right), ..first }
    }

    /// Keep the preview alive when crossing the transparent gap to the image.
    pub fn in_gap(&self, point: POINT) -> bool {
        let row = self.visible_bounds();
        (row.left..row.right).contains(&point.x)
            && (row.top.min(self.image.bottom)..row.bottom.max(self.image.top)).contains(&point.y)
    }

    pub fn draw(&self, pixels: &mut [[u8; 4]], stride: usize, dark: bool) {
        let rows = pixels.len() / stride;
        // A single surface grows away from the pin. Its outer edge lines up
        // with the image frame on the side facing the clipboard.
        let row = self.visible_bounds();
        let inset = (INSET_DIP * self.scale).round();
        let mut layer = |spread: f64, dy: f64, color, alpha| {
            let d = inset + spread * self.scale;
            let rect = (row.left as f64 - d, row.top as f64 - d + dy * self.scale,
                row.right as f64 + d, row.bottom as f64 + d + dy * self.scale);
            blend_rounded_rect(pixels, stride, rows, rect, RADIUS_DIP * self.scale + d, color, alpha);
        };
        layer(2., 1., [0; 3], 0.04);
        layer(1., 0.5, [0; 3], 0.07);
        layer(0., 0., if dark { [65, 68, 74] } else { [215, 222, 235] }, 1.);
        layer(-0.85, 0., if dark { [37, 39, 43] } else { [255, 255, 255] }, 1.);

        for button in self.visible() {
            let hot = self.hot == Some(button.key);
            let pressed = hot && self.pressed == self.hot;
            let r = button.rect;
            if hot {
                let fill = match (pressed, dark) {
                    (true, _) => [37, 94, 191],
                    (_, true) => [48, 67, 95],
                    _ => [228, 239, 255],
                };
                let rect = (r.left as f64, r.top as f64, r.right as f64, r.bottom as f64);
                blend_rounded_rect(pixels, stride, rows, rect, RADIUS_DIP * self.scale, fill, 1.);
            }
            let ink: [u8; 3] = match (pressed, hot || button.key == "raishot-pin", dark) {
                (true, _, _) => [255, 255, 255],
                (_, true, true) => [155, 201, 255],
                (_, true, false) => [29, 90, 195],
                (_, _, true) => [225, 229, 237],
                _ => [58, 67, 88],
            };

            let size = self.icon_size;
            let x = (r.left + r.right - size as i32) as usize / 2;
            let y = (r.top + r.bottom - size as i32) as usize / 2;
            if x + size > stride || y + size > rows { continue; }
            for (dy, mask) in button.mask.chunks_exact(size).enumerate() {
                let start = (y + dy) * stride + x;
                for (pixel, &alpha) in pixels[start..start + size].iter_mut().zip(mask) {
                    let a = u16::from(alpha);
                    for (channel, value) in pixel[..3].iter_mut().zip(ink.iter().rev()) {
                        *channel = ((u16::from(*value) * a + u16::from(*channel) * (255 - a) + 127) / 255) as u8;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_toolbar_meets_pointer_and_flips_at_bottom_without_moving_the_pin_on_expand() {
        let (reply, _rx) = tokio::sync::mpsc::channel(1);
        let actions = ImageActions {
            pin: true, edit: true, reply, icon: |_, s| Some(vec![0; (s * s) as usize]),
        };
        let work = RECT { left: -1600, top: -120, right: 0, bottom: 780 };
        for (aim, below) in [(10, false), (330, false), (728, true)] {
            for right in [true, false] {
                let mut strip = ActionStrip::new(&actions, 1.25, (900, 800)).unwrap();
                let bounds = RECT { left: 14, top: 14, right: 414, bottom: 314 + strip.height };
                let y = strip.position(right, bounds, 400, aim, work);
                assert!(y >= work.top && y + bounds.bottom + 14 <= work.bottom);
                let r = strip.buttons[0].rect;
                assert_eq!(y + (r.top + r.bottom) / 2, aim);
                assert_eq!(r.top >= strip.image.bottom, below);
                assert_eq!(strip.image.bottom - strip.image.top, 300);
                let gap_y = if below { r.top - 6 } else { r.bottom + 6 };
                let point = POINT { x: (r.left + r.right) / 2, y: gap_y };
                assert!(strip.in_gap(point) && strip.hit(point).is_none());
                strip.expanded = true;
                assert_eq!(strip.buttons[0].rect, r);
                let popup = RECT { left: -640, top: y, ..Default::default() };
                let command = strip.command("raishot-edit", popup, (320, 260));
                assert_eq!(command.bounds, [-586, y + strip.image.top, 320, 260]);
            }
        }
    }

    #[test]
    fn hover_controls_fit_tiny_images_without_extending_the_image_frame() {
        let (reply, _receiver) = tokio::sync::mpsc::channel(1);
        let actions = ImageActions {
            pin: false, edit: true, reply,
            icon: |_, size| Some(vec![255; (size * size) as usize]),
        };
        for (scale, right) in [(1., true), (1.25, false), (1.5, true), (2., false)] {
            let mut strip = ActionStrip::new(&actions, scale, (800, 500)).unwrap();
            let bounds = RECT { left: 24, top: 24, right: 24 + strip.width, bottom: 24 + strip.height + 6 };
            strip.position(right, bounds, 8, 60, RECT { bottom: 800, ..Default::default() });
            let frame = strip.image;
            assert_eq!((frame.right - frame.left, frame.bottom - frame.top), (8, 6));
            assert!(if right { frame.left == bounds.left } else { frame.right == bounds.right });
            let center = |r: RECT| POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
            let button = strip.buttons[0].rect;
            assert_eq!(button.right - button.left, button.bottom - button.top);
            let first = center(button);
            let second = center(strip.buttons[1].rect);
            assert_eq!(first.y, second.y);
            assert_eq!(first.x < second.x, right);
            assert!(button.bottom < frame.top);
            assert_eq!(strip.hit(POINT { x: button.left, y: button.top }), None);
            // Inside the rounded square but outside a circle of the same size.
            let inset = (3. * scale).round() as i32;
            let corner = POINT { x: button.left + inset, y: button.top + inset };
            assert_eq!(strip.hit(corner), Some("copy-only"));
            assert_eq!(strip.hit(first), Some("copy-only"));
            assert_eq!(strip.hit(second), None);
            assert!(!strip.in_gap(second));
            strip.expanded = true;
            assert_eq!(strip.hit(second), Some("raishot-edit"));
            let gap = POINT { x: (first.x + second.x) / 2, y: first.y };
            assert!(strip.in_gap(gap) && strip.hit(gap).is_none());
            let mut pixels = vec![[0; 4]; 320 * 240];
            super::super::style::draw_frame(320, 240, scale, false,
                Some([frame.left, frame.top, frame.right, frame.bottom]), &mut pixels);
            strip.draw(&mut pixels, 320, false);
            assert_eq!(pixels[(frame.top * 320 + second.x) as usize], [0; 4]);
            assert_eq!(pixels[(corner.y * 320 + corner.x) as usize][3], 255);
            assert_eq!(pixels[(first.y * 320 + first.x) as usize][3], 255);
            assert!(ActionStrip::new(&actions, scale, (strip.width - 1, 500)).is_none());
            assert!(ActionStrip::new(&actions, scale, (800, strip.height)).is_none());
        }
    }
}
