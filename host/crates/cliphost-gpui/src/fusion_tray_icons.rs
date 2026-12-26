//! A popup borrows these bitmaps until its root HMENU (and all submenus) is destroyed.
use crate::{tray_theme::ThemeMode, DesignAssets};
use gpui::AssetSource;
use resvg::{tiny_skia, usvg};
use std::{collections::HashMap, mem::size_of};
use windows::Win32::{
    Foundation::POINT,
    Graphics::Gdi::{
        CreateDIBSection, DeleteObject, GetSysColor, BITMAPINFO, BITMAPINFOHEADER, COLOR_MENUTEXT,
        DIB_RGB_COLORS, HBITMAP,
    },
    UI::WindowsAndMessaging::{
        GetMenuItemCount, SetMenuItemInfoW, SystemParametersInfoW, HMENU, MENUITEMINFOW,
        MIIM_BITMAP, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    },
};
use windows_compat::{
    core::w,
    Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD},
        UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
    },
};

struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}

pub(crate) struct MenuIcons {
    size: u32,
    rgb: [u8; 3],
    cache: HashMap<&'static str, Bitmap>,
}

impl MenuIcons {
    pub(crate) fn new(point: POINT, mode: ThemeMode) -> Self {
        let scale = cliphost_core::screen_edge::screen_edge_from_point(point.x, point.y)
            .map_or(1., |monitor| monitor.dpi_scale);
        Self {
            size: (16. * scale).round().clamp(12., 96.) as u32,
            rgb: menu_ink(mode),
            cache: HashMap::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test(size: u32, dark: bool) -> Self {
        Self {
            size,
            rgb: ink(dark),
            cache: HashMap::new(),
        }
    }

    /// The caller owns the popup and destroys it before dropping this cache.
    /// An unavailable asset or bitmap leaves a functional text-only item.
    pub(crate) unsafe fn apply_last(&mut self, menu: HMENU, name: &'static str) -> bool {
        let count = unsafe { GetMenuItemCount(Some(menu)) };
        if count <= 0 {
            return false;
        }
        let bitmap = match self.cache.entry(name) {
            std::collections::hash_map::Entry::Occupied(e) => e.get().0,
            std::collections::hash_map::Entry::Vacant(e) => {
                let Some(bitmap) = bitmap(name, self.size, self.rgb) else {
                    return false;
                };
                e.insert(bitmap).0
            }
        };
        let item = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_BITMAP,
            hbmpItem: bitmap,
            ..Default::default()
        };
        unsafe { SetMenuItemInfoW(menu, (count - 1) as u32, true, &item) }.is_ok()
    }
}

fn ink(dark: bool) -> [u8; 3] {
    if dark {
        [0xd4; 3]
    } else {
        [0x40; 3]
    }
}

fn menu_ink(mode: ThemeMode) -> [u8; 3] {
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let queried = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            Some((&mut contrast as *mut HIGHCONTRASTW).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if queried.is_ok() && contrast.dwFlags.contains(HCF_HIGHCONTRASTON) {
        let [r, g, b, _] = unsafe { GetSysColor(COLOR_MENUTEXT) }.to_le_bytes();
        return [r, g, b];
    }
    ink(match mode {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::System => {
            let mut light = 1u32;
            let mut bytes = size_of::<u32>() as u32;
            let status = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                    w!("AppsUseLightTheme"),
                    RRF_RT_REG_DWORD,
                    None,
                    Some((&mut light as *mut u32).cast()),
                    Some(&mut bytes),
                )
            };
            status == ERROR_SUCCESS && light == 0
        }
    })
}

fn bitmap(name: &str, size: u32, rgb: [u8; 3]) -> Option<Bitmap> {
    if !(1..=96).contains(&size) {
        return None;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size as i32,
            biHeight: -(size as i32),
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let owned =
        Bitmap(unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?);
    if bits.is_null() {
        return None;
    }
    // Square 32-bit top-down DIBs have no scanline padding. Render directly
    // into the DIB before publishing the handle to Win32.
    let len = (size * size * 4) as usize;
    let pixels = unsafe {
        let ptr = bits.cast::<u8>();
        ptr.write_bytes(0, len);
        std::slice::from_raw_parts_mut(ptr, len)
    };
    rasterize(name, size, rgb, pixels)?;
    Some(owned)
}

fn rasterize(name: &str, size: u32, [r, g, b]: [u8; 3], pixels: &mut [u8]) -> Option<()> {
    let svg = DesignAssets.load(&format!("icons/{name}.svg")).ok()??;
    let options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            resolve_data: Box::new(|_, _, _| None),
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(&svg, &options).ok()?;
    let mut target = tiny_skia::PixmapMut::from_bytes(pixels, size, size)?;
    let side = size as f32;
    let source = tree.size();
    let scale = side / source.width().max(source.height());
    let transform = tiny_skia::Transform::from_row(
        scale,
        0.,
        0.,
        scale,
        (side - source.width() * scale) * 0.5,
        (side - source.height() * scale) * 0.5,
    );
    resvg::render(&tree, transform, &mut target);
    // Treat each glyph as an alpha mask. Win32 uses premultiplied BGRA,
    // including the antialiased edges and custom high-contrast menu colors.
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = u16::from(pixel[3]);
        let premul = |channel: u8| ((u16::from(channel) * alpha + 127) / 255) as u8;
        pixel[..3].copy_from_slice(&[premul(b), premul(g), premul(r)]);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fusion_tray_glyphs_render_on_both_backgrounds() {
        for (size, dark) in [(16u32, false), (20, true), (32, false)] {
            let icons = MenuIcons::for_test(size, dark);
            for name in [
                "region-rect",
                "monitor",
                "monitors",
                "record",
                "ocr",
                "copy",
                "sparkle",
                "pin",
                "images",
                "apps",
                "keyboard",
                "settings",
                "power",
                "layers",
                "play",
                "table",
                "translate",
                "qr",
                "save",
                "history",
            ] {
                let mut pixels = vec![0; (size * size * 4) as usize];
                rasterize(name, size, icons.rgb, &mut pixels).unwrap();
                assert!(pixels.chunks_exact(4).any(|p| p[3] > 64), "{name}");
                assert!(
                    pixels.chunks_exact(4).all(|p| p[0] == p[1]
                        && p[1] == p[2]
                        && p[0] <= p[3]
                        && p[0] <= icons.rgb[0]),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn fusion_tray_dib_uses_premultiplied_bgra_and_skips_missing_assets() {
        let mut pixels = [0; 16 * 16 * 4];
        assert!(rasterize("not-a-tray-glyph", 16, [0; 3], &mut pixels).is_none());
        rasterize("pin", 16, [255, 0, 0], &mut pixels).unwrap();
        assert!(pixels.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 255));
        assert!(pixels
            .chunks_exact(4)
            .all(|p| p[0] == 0 && p[1] == 0 && p[2] == p[3]));
    }
}
