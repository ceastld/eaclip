//! AppKit bridge for the shared, straight-alpha screenshot finish compositor.
//! Input and output at the FFI boundary are top-left premultiplied sRGB BGRA.
use crate::{
    capture::Image,
    selection_finish::{
        FinishLooks, FinishPreset, SelectionFinishStyle, MAX_BORDER_THICKNESS, MAX_CORNER_RADIUS,
        MAX_SHADOW_BLUR,
    },
};
use std::ffi::c_void;

// Keep in sync with RSFStyle. Radius, thickness and blur are in source pixels.
// Zero turns the corresponding effect off. Colours are opaque 0xAARRGGBB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
struct Style {
    radius: u32,
    thickness: u32,
    inside: u32,
    blur: u32,
    opacity: u32,
    border: u32,
    shadow: u32,
}

impl Style {
    fn model(self) -> Option<SelectionFinishStyle> {
        if self.radius > MAX_CORNER_RADIUS as u32
            || self.thickness > MAX_BORDER_THICKNESS as u32
            || self.inside > 1
            || self.blur > MAX_SHADOW_BLUR as u32
            || self.opacity > 100
        {
            return None;
        }
        Some(SelectionFinishStyle {
            corner_enabled: self.radius > 0,
            corner_radius: self.radius as f32,
            border_enabled: self.thickness > 0,
            border_thickness: self.thickness as f32,
            border_inside: self.inside == 1,
            border_color: self.border | 0xff00_0000,
            shadow_enabled: self.blur > 0 && self.opacity > 0,
            shadow_blur: self.blur as f32,
            shadow_opacity: self.opacity as f32 / 100.,
            shadow_color: self.shadow | 0xff00_0000,
            remember_enabled: false,
        })
    }
}

#[no_mangle]
extern "C" fn rustshot_finish_preset(index: u32) -> Style {
    let s = FinishPreset::ALL
        .get(index as usize)
        .copied()
        .unwrap_or_default()
        .defaults();
    style_fields(s)
}

#[no_mangle]
extern "C" fn rustshot_finish_thumbnail(style: Style) -> crate::finish_picker::Thumbnail {
    crate::finish_picker::thumbnail(style.model().unwrap_or_default(), false)
}

fn style_fields(s: SelectionFinishStyle) -> Style {
    Style {
        radius: if s.corner_enabled {
            s.corner_radius as u32
        } else {
            0
        },
        thickness: if s.border_enabled {
            s.border_thickness as u32
        } else {
            0
        },
        inside: u32::from(s.border_inside),
        blur: if s.shadow_enabled {
            s.shadow_blur as u32
        } else {
            0
        },
        opacity: (s.shadow_opacity * 100.).round() as u32,
        border: s.border_color,
        shadow: s.shadow_color,
    }
}

// Plain never takes a snapshot. Editing it chooses a slot by the enabled
// effects. Once a slot is selected, even turning off every effect stays there.
#[no_mangle]
extern "C" fn rustshot_finish_slot(selected: u32, style: Style) -> u32 {
    let Some(preset) = FinishPreset::ALL.get(selected as usize) else {
        return u32::MAX;
    };
    match style.model() {
        Some(style) => preset.settle(style) as u32,
        None => u32::MAX,
    }
}

const LOOK_LIMIT: usize = 4096;
type Slots = [Style; FinishPreset::ALL.len()];

// Only the four adjustable slots go on disk. There is no active preset,
// geometry, image or capture reference. Do not silently replace a newer
// schema or a damaged file with defaults.
fn decode_looks(bytes: &[u8]) -> Option<Slots> {
    let mut looks = FinishLooks::default();
    if !bytes.is_empty() {
        let file: serde_json::Value = serde_json::from_slice(bytes).ok()?;
        let entries = file.get("looks")?.as_object()?;
        if file.as_object()?.len() != 2
            || file.get("version")?.as_u64()? != 1
            || entries.len() != FinishPreset::ALL.len() - 1
        {
            return None;
        }
        for preset in FinishPreset::ALL.into_iter().skip(1) {
            let [radius, thickness, inside, blur, opacity, border, shadow]: [u32; 7] =
                serde_json::from_value(entries.get(preset.key())?.clone()).ok()?;
            let fields = Style {
                radius,
                thickness,
                inside,
                blur,
                opacity,
                border,
                shadow,
            };
            if border >> 24 != 255 || shadow >> 24 != 255 {
                return None;
            }
            // Keep the blur slider's value when opacity is zero. The
            // compositor still disables the shadow in Style::model.
            let mut style = fields.model()?;
            style.shadow_enabled = blur > 0;
            looks.set(preset, style);
        }
    }
    Some(FinishPreset::ALL.map(|p| style_fields(looks.get(p))))
}

fn encode_looks(slots: &Slots) -> Option<Vec<u8>> {
    let mut entries = serde_json::Map::new();
    for (p, s) in FinishPreset::ALL.into_iter().zip(slots).skip(1) {
        let values = [
            s.radius, s.thickness, s.inside, s.blur, s.opacity, s.border, s.shadow,
        ];
        entries.insert(p.key().into(), serde_json::json!(values));
    }
    let bytes = serde_json::to_vec(&serde_json::json!({"version": 1, "looks": entries})).ok()?;
    (decode_looks(&bytes)? == *slots).then_some(bytes)
}

// AppKit supplies five consecutive styles. A zero-length read is used
// exclusively for a new profile. No caller output is touched on failure.
#[no_mangle]
unsafe extern "C" fn rustshot_finish_read_looks(
    input: *const u8,
    len: usize,
    out: *mut Slots,
) -> bool {
    if out.is_null() || len > LOOK_LIMIT || (len > 0 && input.is_null()) {
        return false;
    }
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(input, len) }
    };
    let Some(slots) = decode_looks(bytes) else {
        return false;
    };
    unsafe { out.write(slots) };
    true
}

#[no_mangle]
unsafe extern "C" fn rustshot_finish_write_looks(
    slots: *const Slots,
    out: *mut u8,
    capacity: usize,
) -> usize {
    if slots.is_null() || out.is_null() {
        return 0;
    }
    let Some(bytes) = encode_looks(unsafe { &*slots }) else {
        return 0;
    };
    if bytes.len() > capacity.min(LOOK_LIMIT) {
        return 0;
    }
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len()) };
    bytes.len()
}

fn bounded(width: u32, height: u32) -> bool {
    width > 0 && height > 0 && width <= 32_768 && height <= 32_768 && width * height <= 40_000_000
}

// Edge tiles are independent of source pixels, crop position and zoom. The
// host supplies only the style and dimensions. It paints its own rounded
// selection shade before displaying the transparent shadow and border.
fn render_edges(
    style: Style,
    width: u32,
    height: u32,
    mut emit: impl FnMut(i32, i32, &Image) -> bool,
) -> Option<()> {
    let style = style.model()?;
    if !bounded(width, height) {
        return None;
    }
    let layout = style.layout(width, height).ok()?;
    if !bounded(layout.output_width, layout.output_height) {
        return None;
    }
    if !style.has_border() && !style.has_shadow() {
        return Some(());
    }
    let mut remaining = 40 * 1024 * 1024usize;
    for rect in layout.preview_edges(style) {
        remaining = remaining.checked_sub(rect.width as usize * rect.height as usize * 4)?;
        let mut tile = style.preview_edge(width, height, rect).ok()?;
        if !tile.bgra.chunks_exact(4).any(|pixel| pixel[3] != 0) {
            continue;
        }
        premultiply(&mut tile.bgra);
        if !emit(
            rect.x as i32 - layout.content_rect.x as i32,
            rect.y as i32 - layout.content_rect.y as i32,
            &tile,
        ) {
            return None;
        }
    }
    Some(())
}

type EdgeSink = unsafe extern "C" fn(*mut c_void, i32, i32, u32, u32, *const u8, usize) -> bool;

// The borrowed bytes and context are valid only for the synchronous
// callback. The recipient publishes its cache only after the entire pass.
#[no_mangle]
unsafe extern "C" fn rustshot_finish_edges(
    style: Style,
    width: u32,
    height: u32,
    context: *mut c_void,
    sink: Option<EdgeSink>,
) -> bool {
    let Some(sink) = sink else { return false };
    if context.is_null() {
        return false;
    }
    std::panic::catch_unwind(|| {
        render_edges(style, width, height, |x, y, tile| unsafe {
            sink(
                context,
                x,
                y,
                tile.width,
                tile.height,
                tile.bgra.as_ptr(),
                tile.bgra.len(),
            )
        })
        .is_some()
    })
    .unwrap_or(false)
}

fn decorate(
    style: Style,
    width: u32,
    height: u32,
    draw: impl FnOnce(&mut [u8]) -> bool,
) -> Option<Image> {
    let style = style.model()?;
    if !bounded(width, height) {
        return None;
    }
    let layout = style.layout(width, height).ok()?;
    if !bounded(layout.output_width, layout.output_height) {
        return None;
    }
    let count = (width * height) as usize;
    let mut bgra = Vec::new();
    bgra.try_reserve_exact(count * 4).ok()?;
    bgra.resize(count * 4, 0);
    if !draw(&mut bgra) {
        return None;
    }
    // The frame is rectangular even for a lasso or a packed selection. Keep
    // original transparent cutouts empty if an inner border crosses them.
    let mut holes = Vec::new();
    for (index, pixel) in bgra.chunks_exact_mut(4).enumerate() {
        let a = u32::from(pixel[3]);
        if a == 0 {
            if holes.is_empty() {
                let bytes = count.div_ceil(8);
                holes.try_reserve_exact(bytes).ok()?;
                holes.resize(bytes, 0_u8);
            }
            holes[index / 8] |= 1 << (index % 8);
            pixel.fill(0);
        } else if a != 255 {
            for c in &mut pixel[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    let mut output = style
        .compose(Image {
            width,
            height,
            bgra,
            readback_ms: 0.,
        })
        .ok()?;
    if !holes.is_empty() {
        let (x, y) = (layout.content_rect.x, layout.content_rect.y);
        for (i, bits) in holes.into_iter().enumerate() {
            let mut bits = bits;
            while bits != 0 {
                let j = (i * 8) as u32 + bits.trailing_zeros();
                let off = ((y + j / width) * output.width + x + j % width) as usize * 4;
                output.bgra[off..off + 4].fill(0);
                bits &= bits - 1;
            }
        }
    }
    premultiply(&mut output.bgra);
    Some(output)
}

fn premultiply(bgra: &mut [u8]) {
    for pixel in bgra.chunks_exact_mut(4) {
        let a = u32::from(pixel[3]);
        if a != 255 {
            for c in &mut pixel[..3] {
                *c = ((u32::from(*c) * a + 127) / 255) as u8;
            }
        }
    }
}

#[repr(C)]
struct Output {
    width: u32,
    height: u32,
    bytes: *mut u8,
    len: usize,
}

// Draw synchronously into a Rust allocation. No foreign allocation is ever
// adopted by Vec, and no image reference or callback escapes this invocation.
#[no_mangle]
unsafe extern "C" fn rustshot_finish_render(
    style: Style,
    width: u32,
    height: u32,
    source: *const c_void,
    draw: unsafe extern "C" fn(*const c_void, *mut u8, usize) -> bool,
    out: *mut Output,
) -> bool {
    if source.is_null() || out.is_null() {
        return false;
    }
    std::panic::catch_unwind(|| {
        let Some(image) = decorate(style, width, height, |pixels| unsafe {
            draw(source, pixels.as_mut_ptr(), pixels.len())
        }) else {
            return false;
        };
        // Same boxed-slice ownership as rustshot_shape_render. Its data
        // provider callback rustshot_shape_release may run on any thread.
        let data = image.bgra.into_boxed_slice();
        unsafe {
            out.write(Output {
                width: image.width,
                height: image.height,
                len: data.len(),
                bytes: Box::into_raw(data).cast(),
            });
        }
        true
    })
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_finish_edges_match_shared_layers_and_skip_the_center() {
        for (width, height) in [(1, 1), (9, 3), (191, 125), (4201, 101), (101, 4201)] {
            for inside in [0, 1] {
                let mut raw = rustshot_finish_preset(4);
                raw.inside = inside;
                raw.shadow = 0xff27_77ee;
                let style = raw.model().unwrap();
                let layout = style.layout(width, height).unwrap();
                let full = style.overlay(width, height).unwrap();
                let mut actual = vec![0; full.bgra.len()];
                let mut visited = vec![false; actual.len() / 4];
                render_edges(raw, width, height, |x, y, tile| {
                    let left = (x + layout.padding.left as i32) as usize;
                    let top = (y + layout.padding.top as i32) as usize;
                    assert!(tile.width <= 4096 && tile.height <= 4096);
                    for (index, pixel) in tile.bgra.chunks_exact(4).enumerate() {
                        let x = left + index % tile.width as usize;
                        let y = top + index / tile.width as usize;
                        assert!(x < full.width as usize && y < full.height as usize);
                        let i = y * full.width as usize + x;
                        assert!(!visited[i]);
                        visited[i] = true;
                        actual[4 * i..4 * i + 4].copy_from_slice(pixel);
                    }
                    true
                })
                .unwrap();
                if width > 100 && height > 100 {
                    assert!(!visited[(full.height / 2 * full.width + full.width / 2) as usize]);
                }
                for (src, got) in full.bgra.chunks_exact(4).zip(actual.chunks_exact(4)) {
                    assert_eq!(src[3], got[3]);
                    for channel in 0..3 {
                        assert_eq!(
                            (u32::from(src[channel]) * u32::from(src[3]) + 127) / 255,
                            u32::from(got[channel])
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn macos_finish_edges_reject_bad_frames_and_stop_at_failed_tiles() {
        for idx in [0, 1] {
            assert_eq!(
                render_edges(rustshot_finish_preset(idx), 80, 40, |_, _, _| panic!()),
                Some(())
            );
        }
        let mut style = rustshot_finish_preset(4);
        for (w, h) in [(0, 20), (32_768, 12), (8000, 5000), (20, u32::MAX)] {
            assert!(render_edges(style, w, h, |_, _, _| panic!()).is_none());
        }
        let mut calls = 0;
        assert!(render_edges(style, 250, 180, |_, _, _| {
            calls += 1;
            false
        })
        .is_none());
        assert_eq!(calls, 1);
        style.blur = 49;
        assert!(render_edges(style, 80, 40, |_, _, _| panic!()).is_none());
    }

    #[test]
    fn macos_finish_looks_keep_separate_slots_and_plain_start() {
        let mut slots = decode_looks(&[]).unwrap();
        for (i, s) in slots.iter().enumerate() {
            assert_eq!(*s, rustshot_finish_preset(i as u32));
            assert_eq!(rustshot_finish_slot(0, *s), i as u32);
        }
        slots[1].radius = 31;
        slots[2].opacity = 0;
        slots[3].thickness = 5;
        slots[4].shadow = 0xff27_77ee;
        // A card that no longer has a visible shadow still belongs to Card.
        assert_eq!(rustshot_finish_slot(2, slots[2]), 2);
        assert_eq!(rustshot_finish_slot(0, slots[2]), 1);
        assert_eq!(rustshot_finish_slot(5, slots[2]), u32::MAX);
        let mut restored = decode_looks(&[]).unwrap();
        let mut buf = [0u8; LOOK_LIMIT];
        unsafe {
            assert_eq!(rustshot_finish_write_looks(&slots, buf.as_mut_ptr(), 1), 0);
            assert_eq!(buf[0], 0);
            let len = rustshot_finish_write_looks(&slots, buf.as_mut_ptr(), buf.len());
            assert!(len > 0 && len < buf.len());
            assert!(rustshot_finish_read_looks(buf.as_ptr(), len, &mut restored));
        }
        assert_eq!(restored, slots);
        assert_eq!(restored[0], rustshot_finish_preset(0));
    }

    #[test]
    fn macos_finish_looks_reject_invalid_profiles_without_partial_updates() {
        let mut slots = decode_looks(&[]).unwrap();
        let original = slots;
        let bytes = encode_looks(&slots).unwrap();
        let mut profile: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        for bad in [serde_json::json!(-1), serde_json::json!(61), serde_json::json!(true)] {
            profile["looks"]["window"][0] = bad;
            let invalid = serde_json::to_vec(&profile).unwrap();
            assert!(!unsafe {
                rustshot_finish_read_looks(invalid.as_ptr(), invalid.len(), &mut slots)
            });
            assert_eq!(slots, original);
        }
        profile["looks"]["window"][0] = 10.into();
        profile["version"] = 2.into();
        assert!(decode_looks(&serde_json::to_vec(&profile).unwrap()).is_none());
        profile["version"] = 1.into();
        profile["looks"]["raw"] = serde_json::json!([]);
        assert!(decode_looks(&serde_json::to_vec(&profile).unwrap()).is_none());
        assert!(!unsafe { rustshot_finish_read_looks(std::ptr::null(), 10, &mut slots) });
        assert!(!unsafe {
            rustshot_finish_read_looks(bytes.as_ptr(), LOOK_LIMIT + 1, &mut slots)
        });
        slots[3].border = 0;
        assert!(encode_looks(&slots).is_none());
        slots[3] = original[3];
        slots[3].opacity = 101;
        assert_eq!(rustshot_finish_slot(3, slots[3]), u32::MAX);
        assert!(encode_looks(&slots).is_none());
    }

    #[test]
    fn macos_finish_presets_match_shared_output_and_preserve_holes() {
        for (i, preset) in FinishPreset::ALL.iter().enumerate() {
            let style = rustshot_finish_preset(i as u32);
            let expected = preset
                .defaults()
                .compose(Image {
                    width: 48,
                    height: 40,
                    bgra: [120, 50, 14, 255].repeat(48 * 40),
                    readback_ms: 0.,
                })
                .unwrap();
            let result = decorate(style, 48, 40, |pixels| {
                pixels.copy_from_slice(&[120, 50, 14, 255].repeat(48 * 40));
                true
            })
            .unwrap();
            assert_eq!(
                (result.width, result.height),
                (expected.width, expected.height)
            );
            for (a, b) in result.bgra.chunks_exact(4).zip(expected.bgra.chunks_exact(4)) {
                assert_eq!(a[3], b[3]);
                for c in 0..3 {
                    assert_eq!(a[c] as u32, (b[c] as u32 * b[3] as u32 + 127) / 255);
                }
            }
        }
        let mut style = rustshot_finish_preset(4);
        style.inside = 1;
        let result = decorate(style, 48, 40, |pixels| {
            pixels.fill(255);
            pixels[24 * 4..25 * 4].fill(0);
            pixels[4000..4004].copy_from_slice(&[3, 19, 84, 127]);
            true
        })
        .unwrap();
        let pad = ((result.width - 48) / 2) as usize;
        let off = (pad * result.width as usize + pad) * 4;
        assert_eq!(result.bgra[off + 96..off + 100], [0; 4]);
        let at = off + 4 * (1000 / 48 * result.width as usize + 1000 % 48);
        assert_eq!(result.bgra[at..at + 4], [3, 19, 84, 127]);
    }

    #[test]
    fn macos_finish_validates_growth_before_reading_pixels() {
        let mut style = rustshot_finish_preset(4);
        for (w, h) in [(0, 1), (32768, 30), (8000, 5000), (u32::MAX, u32::MAX)] {
            assert!(decorate(style, w, h, |_| panic!("unexpected draw")).is_none());
        }
        style.radius = 61;
        assert!(decorate(style, 8, 8, |_| panic!("invalid radius")).is_none());
        assert!(decorate(rustshot_finish_preset(1), 8, 8, |_| false).is_none());
    }
}
