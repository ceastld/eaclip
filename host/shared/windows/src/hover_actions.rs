//! Floating image commands. The pin stays on the edge facing the list.
use super::style::blend_capsule;
use crate::windows_api::Win32::Foundation::{POINT, RECT};

pub(crate) type IconMask = fn(&str, u32) -> Option<Vec<u8>>;

#[derive(Clone)]
pub(crate) struct ImageActions {
    pub pin: bool,
    pub edit: bool,
    pub reply: tokio::sync::mpsc::Sender<&'static str>,
    pub icon: IconMask,
}

struct Button {
    key: &'static str,
    mask: Vec<u8>,
    rect: RECT,
}

impl Button {
    fn contains(&self, point: POINT) -> bool {
        let r = self.rect;
        if !(r.left..r.right).contains(&point.x) || !(r.top..r.bottom).contains(&point.y) {
            return false;
        }
        let dx = (point.x - r.left) * 2 + 1 - (r.right - r.left);
        let dy = (point.y - r.top) * 2 + 1 - (r.bottom - r.top);
        dx * dx + dy * dy <= (r.right - r.left).pow(2)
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
        let (size, gap, icon_size) = (dip(34.), dip(6.), dip(20.));
        let width = size + dip(16.);
        if available.0 < width + dip(64.) || !(1..=160).contains(&icon_size) {
            return None;
        }
        let mut buttons = Vec::with_capacity(3);
        for (enabled, key) in [
            (actions.pin, "raishot-pin"),
            (true, "copy-only"),
            (actions.edit, "raishot-edit"),
        ] {
            if !enabled { continue; }
            let top = buttons.len() as i32 * (size + gap);
            let mask = (actions.icon)(key, icon_size as u32)?;
            if mask.len() != (icon_size * icon_size) as usize { return None; }
            buttons.push(Button {
                key, mask,
                rect: RECT { left: 0, top, right: size, bottom: top + size },
            });
        }
        let height = buttons.last()?.rect.bottom;
        (height <= available.1).then_some(Self {
            buttons, icon_size: icon_size as usize, scale, width, height,
            image: RECT::default(), expanded: false, hot: None, pressed: None,
        })
    }

    /// Reserve the expanded height once. Revealing the other commands must
    /// never move the first target, resize the image, or cover its pixels.
    pub fn position(&mut self, right: bool, bounds: RECT, image_height: i32, aim_y: i32) {
        let size = self.buttons[0].rect.right;
        let left = if right { bounds.left } else { bounds.right - size };
        let top = (aim_y - size / 2).clamp(bounds.top, bounds.bottom - self.height);
        for button in &mut self.buttons {
            button.rect.left += left;
            button.rect.right += left;
            button.rect.top += top;
            button.rect.bottom += top;
        }
        self.image = RECT {
            left: if right { bounds.left + self.width } else { bounds.left },
            right: if right { bounds.right } else { bounds.right - self.width },
            top: bounds.top,
            bottom: bounds.top + image_height,
        };
    }

    fn visible(&self) -> &[Button] {
        if self.expanded { &self.buttons } else { &self.buttons[..1] }
    }

    pub fn hit(&self, point: POINT) -> Option<&'static str> {
        self.visible().iter().find(|b| b.contains(point)).map(|b| b.key)
    }

    /// Fully transparent pixels pass through to the desktop. Keep the
    /// preview alive over the gaps without making them clickable.
    pub fn in_gap(&self, point: POINT) -> bool {
        let first = self.buttons[0].rect;
        let last = self.visible().last().unwrap().rect;
        let (left, right) = if first.left < self.image.left {
            (first.left, self.image.left)
        } else {
            (self.image.right, first.right)
        };
        (left..right).contains(&point.x) && (first.top..last.bottom).contains(&point.y)
    }

    pub fn draw(&self, pixels: &mut [[u8; 4]], stride: usize, dark: bool) {
        let rows = pixels.len() / stride;
        for button in self.visible() {
            let hot = self.hot == Some(button.key);
            let pressed = hot && self.pressed == self.hot;
            let fill = match (pressed, hot, dark) {
                (true, _, _) => [28, 82, 167],
                (_, true, _) => [42, 107, 215],
                (_, _, true) => [39, 41, 46],
                _ => [255, 255, 255],
            };
            let ink: [u8; 3] = match (hot, button.key == "raishot-pin", dark) {
                (true, _, _) => [255, 255, 255],
                (_, true, true) => [147, 197, 255],
                (_, true, false) => [32, 98, 202],
                (_, _, true) => [231, 234, 240],
                _ => [46, 51, 61],
            };
            let r = button.rect;
            let disc = |inset: f64, dy: f64| {
                let d = inset * self.scale;
                (r.left as f64 + d, r.top as f64 + d + dy * self.scale,
                 r.right as f64 - d, r.bottom as f64 - d + dy * self.scale)
            };
            blend_capsule(pixels, stride, rows, disc(-2., 1.), [0; 3], 0.045);
            blend_capsule(pixels, stride, rows, disc(-1., 0.5), [0; 3], 0.08);
            let rim = if dark { [85, 89, 97] } else { [209, 215, 224] };
            blend_capsule(pixels, stride, rows, disc(0., 0.), if hot { fill } else { rim }, 1.);
            blend_capsule(pixels, stride, rows, disc(0.85, 0.), fill, 1.);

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
    fn hover_controls_fit_tiny_images_without_extending_the_image_frame() {
        let (reply, _receiver) = tokio::sync::mpsc::channel(1);
        let actions = ImageActions {
            pin: false, edit: true, reply,
            icon: |_, size| Some(vec![255; (size * size) as usize]),
        };
        for scale in [1., 1.25, 1.5, 2.] {
            let mut strip = ActionStrip::new(&actions, scale, (800, 500)).unwrap();
            let bounds = RECT { left: 24, top: 24, right: 24 + strip.width + 8, bottom: 24 + strip.height };
            strip.position(true, bounds, 6, 500);
            let frame = strip.image;
            assert_eq!((frame.right - frame.left, frame.bottom - frame.top), (8, 6));
            let center = |r: RECT| POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
            let first = center(strip.buttons[0].rect);
            let second = center(strip.buttons[1].rect);
            assert_eq!(strip.hit(first), Some("copy-only"));
            assert_eq!(strip.hit(second), None);
            assert!(!strip.in_gap(second));
            strip.expanded = true;
            assert_eq!(strip.hit(second), Some("raishot-edit"));
            let gap = POINT { x: first.x, y: (first.y + second.y) / 2 };
            assert!(strip.in_gap(gap) && strip.hit(gap).is_none());
            let mut pixels = vec![[0; 4]; 320 * 240];
            super::super::style::draw_frame(320, 240, scale, false,
                Some([frame.left, frame.top, frame.right, frame.bottom]), &mut pixels);
            strip.draw(&mut pixels, 320, false);
            assert_eq!(pixels[(second.y * 320 + frame.left) as usize], [0; 4]);
            assert_eq!(pixels[(first.y * 320 + first.x) as usize][3], 255);
        }
    }
}
