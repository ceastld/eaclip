//! Local workspace wallpaper import. A picker may provide the source once.
//! Later draws accept only the application's own content-addressed copy.
use crate::clipboard_sync::MAX_IMAGE_BYTES;
use crate::macos_file_preview::{classify, decode, Kind};
use crate::model::sha256_hex;
use crate::window_background::storage_directory;
use image::ImageFormat;
use std::path::Path;

// Keep the saved still comfortably below the shared 64 MiB decode limit.
// The largest displayed raster in GPUI has a 1536-point edge.
const STILL_EDGE: u32 = 3072;
const GIF_BYTES: usize = 4 * 1024 * 1024;
const GIF_PIXELS: u64 = 2_000_000;

fn eligible(path: &Path) -> bool {
    path.to_str().and_then(classify) == Some(Kind::Image)
}

fn prepare(path: &Path, bytes: Vec<u8>) -> Option<(Vec<u8>, &'static str)> {
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let format = ImageFormat::from_extension(path.extension()?)?;
    if image::guess_format(&bytes).ok()? != format {
        return None;
    }
    if format == ImageFormat::Gif {
        // Bound the first canvas before decoding, then validate every frame.
        // GPUI retains both the animation frames and a texture copy.
        let width = u16::from_le_bytes(bytes.get(6..8)?.try_into().ok()?);
        let height = u16::from_le_bytes(bytes.get(8..10)?.try_into().ok()?);
        if bytes.len() > GIF_BYTES
            || width.max(height) > 16384
            || u64::from(width) * u64::from(height) > GIF_PIXELS
        {
            return None;
        }
        let mut pixels = GIF_PIXELS;
        crate::image_gif::snapshot::validate_animation(&bytes, &mut pixels).ok()?;
        return Some((bytes, "gif"));
    }
    if format == ImageFormat::Jpeg && !bytes.ends_with(&[0xff, 0xd9]) {
        return None;
    }
    // The strict preview decoder rejects animated PNG/WebP, applies EXIF
    // orientation and writes pixels without embedded metadata or other data.
    Some((decode::still_with_max_edge(bytes, path, STILL_EDGE)?, "png"))
}

fn managed_name(root: &Path, path: &Path) -> Option<(String, ImageFormat)> {
    let leaf = path.file_name()?.to_str()?;
    if storage_directory(root).join(leaf).as_os_str() != path.as_os_str() {
        return None;
    }
    let (hash, extension) = leaf.split_once('.')?;
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let format = match extension {
        "png" => ImageFormat::Png,
        "gif" => ImageFormat::Gif,
        _ => return None,
    };
    Some((hash.to_owned(), format))
}

#[cfg(target_os = "macos")]
mod local {
    use super::super::{HostState, NativePickerWindowRequest, PickerSurface};
    use super::*;
    use crate::host::{macos_favorite_clipboard::Asset, macos_local_paths as local};
    use crate::i18n::tr;
    use std::{
        fs::File,
        os::fd::{AsRawFd, FromRawFd},
        sync::Arc,
    };

    fn invalid() -> String {
        tr(
            "请选择完整的本机图片，静态图最多 32 MiB、3200 万像素，GIF 最多 4 MiB、全部帧共 200 万像素。不支持链接或云端文件。",
            "Choose a complete local image. Stills can be up to 32 MiB and 32 MP. GIFs can be up to 4 MiB and 2 MP across all frames. Links and cloud files are unsupported.",
        ).into()
    }

    fn failed() -> String {
        tr(
            "无法保存背景图副本，请检查数据目录后重试。",
            "Could not save the background image. Check the data folder and try again.",
        )
        .into()
    }

    // Reuse the local, no-follow mkdirat helper. Pin both the application
    // root and the child directory instead of following a replacement link.
    fn directory(root: &Path) -> Result<Arc<File>, String> {
        unsafe extern "C" {
            fn eaclip_outbox_child(
                parent: i32,
                leaf: *const std::ffi::c_char,
                exclusive: bool,
            ) -> i32;
        }
        let parent = local::open_image_library(root).ok_or_else(failed)?;
        let fd =
            unsafe { eaclip_outbox_child(parent.as_raw_fd(), c"WindowBackground".as_ptr(), false) };
        if fd < 0 {
            return Err(failed());
        }
        Ok(Arc::new(unsafe { File::from_raw_fd(fd) }))
    }

    // Keep ownership of a new file until the original field accepts it.
    // A closed window, stale callback or superseded picker drops the plan.
    pub struct MacBackgroundCopy {
        path: String,
        asset: Option<Asset>,
    }

    impl MacBackgroundCopy {
        pub fn accept(mut self) -> String {
            if let Some(mut asset) = self.asset.take() {
                asset.retain();
            }
            self.path
        }
    }

    pub(super) fn stage(
        root: &Path,
        source: &Path,
        verify: &dyn Fn() -> Result<(), String>,
    ) -> Result<MacBackgroundCopy, String> {
        verify()?;
        let pin = local::open_for_reveal(source, true).ok_or_else(invalid)?;
        let stamp = local::Stamp::read(&pin).map_err(|_| invalid())?;
        verify()?;
        let bytes =
            local::read_pinned_preview(source, &pin, MAX_IMAGE_BYTES).ok_or_else(invalid)?;
        verify()?;
        let (bytes, extension) = prepare(source, bytes).ok_or_else(invalid)?;
        stamp.verify(source).map_err(|_| invalid())?;
        let leaf = format!("{}.{extension}", sha256_hex(&bytes));
        let folder = storage_directory(root);
        let path = folder.join(&leaf);
        verify()?;
        let handle = directory(root)?;
        let asset = if let Some(old) = local::read_local_image(&path, bytes.len() as u64) {
            if old != bytes {
                return Err(failed());
            }
            None
        } else {
            verify()?;
            Some(Asset::write_new(handle, &folder, &leaf, &bytes).map_err(|_| failed())?)
        };
        stamp.verify(source).map_err(|_| invalid())?;
        verify()?;
        let path = path.into_os_string().into_string().map_err(|_| failed())?;
        Ok(MacBackgroundCopy { path, asset })
    }

    pub(super) fn read(root: &Path, path: &Path) -> Option<Vec<u8>> {
        let (expected, format) = managed_name(root, path)?;
        let bytes = local::read_local_image(path, MAX_IMAGE_BYTES as u64)?;
        if image::guess_format(&bytes).ok()? != format || sha256_hex(&bytes) != expected {
            return None;
        }
        Some(bytes)
    }

    impl HostState {
        pub fn macos_import_background(
            &self,
            path: &Path,
            request: &NativePickerWindowRequest,
            current: impl Fn() -> bool,
        ) -> Result<MacBackgroundCopy, String> {
            if request.surface != PickerSurface::Main
                || !eligible(path)
                || !self.native_path_dialogs_enabled()
                || crate::NATIVE_ACCEPTANCE_BUILD
                || std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() == Ok("1")
            {
                return Err(invalid());
            }
            self.with_native_picker_window(request, current, |_, verify| {
                let root = self.inner.lock().paths.data_root.clone();
                stage(&root, path, verify)
            })
        }

        /// Never probe a source path from settings or a migrated profile.
        pub fn macos_background_snapshot(&self) -> crate::WindowBackgroundSnapshot {
            let (path, root) = {
                let inner = self.inner.lock();
                // config_get projects the global appearance settings onto the
                // clipboard, even with a missing or stale legacy clip config.
                let path = &inner.extras.global.window_background_image_path;
                (
                    (!path.is_empty()).then(|| path.clone()),
                    inner.paths.data_root.clone(),
                )
            };
            let content = path.as_deref().and_then(|value| {
                let file = Path::new(value);
                let bytes = read(&root, file)?;
                Some((
                    bytes,
                    crate::window_background::resolve_content_type(file).into(),
                ))
            });
            crate::WindowBackgroundSnapshot {
                captured_path: path,
                captured_data_root: root,
                content,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppPaths, HostState};
    use image::{DynamicImage, RgbaImage};
    use serde_json::json;
    use std::io::Cursor;

    fn fixture() -> tempfile::TempDir {
        crate::clipboard::force_headless(true);
        let parent = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .unwrap()
            .join(".tmp");
        std::fs::create_dir_all(&parent).unwrap();
        tempfile::Builder::new()
            .prefix("macos-background-")
            .tempdir_in(parent)
            .unwrap()
    }

    fn encoded(format: ImageFormat) -> Vec<u8> {
        let mut output = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(23, 17)
            .write_to(&mut output, format)
            .unwrap();
        output.into_inner()
    }

    #[test]
    fn macos_background_accepts_only_declared_local_rasters_and_normalizes_stills() {
        for name in [
            "p.png",
            "https://example.invalid/p.jpg",
            "/Users/me/OneDrive/a.png",
            "/Users/me/iCloud/x.png",
            "/Users/me/Library/Mobile Documents/p.jpg",
            "/Users/me/.secrets/p.png",
            "/Users/me/../a.png",
            "/Users/me/file.svg",
            "/Users/me/p.png.exe",
            "/Users/me/Dropbox/f.gif",
            "/Users/me/a\u{202e}.jpg",
        ] {
            assert!(!eligible(Path::new(name)), "{name}");
        }
        for (format, name) in [
            (ImageFormat::Png, "图 片.PNG"),
            (ImageFormat::Jpeg, "b.jpeg"),
            (ImageFormat::WebP, "c.webp"),
            (ImageFormat::Bmp, "d.bmp"),
        ] {
            // Keep the macOS separators even when running this test on Windows.
            let path = format!("/Users/test/Pictures/{name}");
            let file = Path::new(&path);
            assert!(eligible(file), "{path}");
            let (png, ext) = prepare(file, encoded(format)).unwrap();
            assert_eq!(ext, "png");
            assert_eq!(
                image::load_from_memory(&png)
                    .unwrap()
                    .into_rgba8()
                    .dimensions(),
                (23, 17)
            );
        }
        let mut output = Cursor::new(Vec::new());
        DynamicImage::new_rgba8(STILL_EDGE + 2, 10)
            .write_to(&mut output, ImageFormat::Png)
            .unwrap();
        let (png, _) = prepare(Path::new("wide.png"), output.into_inner()).unwrap();
        let decoded = image::load_from_memory(&png).unwrap().into_rgba8();
        assert_eq!(decoded.width(), STILL_EDGE);
        assert_eq!(decoded.get_pixel(0, 0)[3], 0);
        assert!(prepare(Path::new("x.jpg"), encoded(ImageFormat::Png)).is_none());
        assert!(prepare(Path::new("x.png"), b"not an image".to_vec()).is_none());
        let mut broken = encoded(ImageFormat::Jpeg);
        broken.pop();
        assert!(prepare(Path::new("x.jpg"), broken).is_none());
        let mut too_large = encoded(ImageFormat::Png);
        too_large.resize(MAX_IMAGE_BYTES + 1, 0);
        assert!(prepare(Path::new("x.png"), too_large).is_none());
    }

    #[test]
    fn macos_background_gif_keeps_all_frames_and_checks_animation_limits() {
        let mut gif = vec![];
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut gif);
            for red in [0, 200] {
                let buffer = RgbaImage::from_pixel(4, 3, image::Rgba([red, 80, 90, 255]));
                encoder.encode_frame(image::Frame::new(buffer)).unwrap();
            }
        }
        let path = Path::new("demo.gif");
        let (out, ext) = prepare(path, gif.clone()).unwrap();
        assert_eq!((out, ext), (gif.clone(), "gif"));
        let mut oversized = gif.clone();
        oversized[6..10].copy_from_slice(&[0xff; 4]);
        assert!(prepare(path, oversized).is_none());
        let mut excessive = gif.clone();
        excessive.resize(GIF_BYTES + 1, 0x3b);
        assert!(prepare(path, excessive).is_none());
        gif.pop();
        assert!(prepare(path, gif).is_none());
    }

    #[test]
    fn macos_background_config_paths_are_confined_to_the_managed_folder() {
        let root = Path::new("fixture");
        let folder = storage_directory(root);
        let hash = sha256_hex(b"pixels");
        let name = format!("{hash}.png");
        assert_eq!(
            managed_name(root, &folder.join(&name)),
            Some((hash.clone(), ImageFormat::Png))
        );
        for path in [
            root.join(&name),
            folder.join("..").join(&name),
            folder.join("other").join(&name),
            folder.join(format!("{hash}.png.gif")),
            folder.join("photo.png"),
            folder.join(format!("{hash}.svg")),
        ] {
            assert!(managed_name(root, &path).is_none());
        }
    }

    #[test]
    fn macos_background_global_controls_survive_restart_clear_and_undo() {
        let root = fixture();
        let open = || {
            HostState::open_isolated_visual(AppPaths::from_data_root(root.path().to_owned()), 29065)
                .unwrap()
        };
        let path = storage_directory(root.path()).join(format!("{}.png", sha256_hex(b"test")));
        {
            let host = open();
            host.settings_form_update(&json!({"configId":"global", "values":{
                "WindowBackgroundImagePath":path, "WindowBackgroundBlend":39, "WindowBackgroundFrostedGlass":false,
            }})).unwrap();
        }
        let host = open();
        let cfg = host.config_get();
        assert_eq!(cfg["windowBackgroundImage"], json!(path));
        assert_eq!(cfg["windowBackgroundBlend"], 39);
        assert_eq!(cfg["windowBackgroundFrostedGlass"], false);
        host.settings_form_update(
            &json!({"configId":"global","values":{"WindowBackgroundImagePath":""}}),
        )
        .unwrap();
        assert!(host.config_get()["windowBackgroundImage"].is_null());
        assert_eq!(host.config_get()["windowBackgroundBlend"], 39);
        host.settings_form_update(
            &json!({"configId":"global","values":{"WindowBackgroundImagePath":path}}),
        )
        .unwrap();
        assert_eq!(host.config_get()["windowBackgroundImage"], json!(path));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_background_private_copy_survives_source_move_and_rejects_replacement() {
        let root = fixture();
        let host = HostState::open_isolated_visual(
            AppPaths::from_data_root(root.path().to_owned()),
            29065,
        )
        .unwrap();
        let source = root.path().join("photo.jpg");
        std::fs::write(&source, encoded(ImageFormat::Jpeg)).unwrap();
        let choose = || local::stage(root.path(), &source, &|| Ok(()));
        let approved = choose().unwrap().accept();
        assert_eq!(choose().unwrap().accept(), approved);
        let save = |value: &str| {
            host.settings_form_update(&json!({
                "configId":"global", "values":{"WindowBackgroundImagePath":value}
            }))
            .unwrap()
        };
        save(&approved);
        std::fs::rename(&source, root.path().join("moved.jpg")).unwrap();
        let (bytes, mime) = host.macos_background_snapshot().content.unwrap();
        assert_eq!(mime, "image/png");
        assert_eq!(image::guess_format(&bytes).unwrap(), ImageFormat::Png);
        std::fs::write(&approved, b"replacement").unwrap();
        assert!(host.macos_background_snapshot().content.is_none());
        std::fs::write(&source, encoded(ImageFormat::Jpeg)).unwrap();
        assert!(choose().is_err());
        assert_eq!(std::fs::read(&approved).unwrap(), b"replacement");
        save(source.to_str().unwrap());
        assert!(host.macos_background_snapshot().content.is_none());
        save("");
        assert!(host.macos_background_snapshot().content.is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_background_rejects_links_and_rolls_back_stale_imports() {
        let root = fixture();
        let source = root.path().join("photo.png");
        let alias = root.path().join("alias.png");
        let folder = storage_directory(root.path());
        let bytes = encoded(ImageFormat::Png);
        std::fs::write(&source, &bytes).unwrap();
        std::os::unix::fs::symlink(&source, &alias).unwrap();
        assert!(local::stage(root.path(), &alias, &|| Ok(())).is_err());
        assert!(local::stage(root.path(), &source, &|| Err("closed".into())).is_err());
        assert!(!folder.exists());
        let interrupted = local::stage(root.path(), &source, &|| {
            if folder.is_dir() && std::fs::read_dir(&folder).unwrap().next().is_some() {
                return Err("retired".into());
            }
            Ok(())
        });
        assert!(interrupted.is_err());
        assert!(std::fs::read_dir(&folder).unwrap().next().is_none());
        drop(local::stage(root.path(), &source, &|| Ok(())).unwrap());
        assert!(std::fs::read_dir(&folder).unwrap().next().is_none());
        std::fs::remove_dir(&folder).unwrap();
        std::os::unix::fs::symlink(root.path(), &folder).unwrap();
        assert!(local::stage(root.path(), &source, &|| Ok(())).is_err());
    }
}
