//! A pure POSIX path classifier for the Mac row menus and the core reader.
//! An eligible name is not a capability: the host also verifies the stored
//! row, its window ticket, and the opened local file before returning data.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Image,
    Video,
}

/// The menu asks only about a name. The worker also checks the pinned
/// local file, its permissions and its header immediately before opening it.
pub fn can_open_document(path: &str) -> bool {
    can_reveal_member(path) && path.rsplit_once('.')
        .is_some_and(|(_, suffix)| document_kind(&suffix.to_ascii_lowercase()).is_some())
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) enum Document<'a> {
    Text,
    Pdf,
    Rtf,
    Office,
    Image(&'a str),
    Heif,
    Video(&'a str),
}

pub(crate) fn document_kind(suffix: &str) -> Option<Document<'_>> {
    Some(match suffix {
        "txt" | "text" | "log" | "csv" | "tsv" | "md" | "markdown" | "srt" | "json" => Document::Text,
        "pdf" => Document::Pdf,
        "rtf" => Document::Rtf,
        "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "pages" | "numbers" => Document::Office,
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "tif" | "tiff" => Document::Image(suffix),
        "heic" | "heif" | "avif" => Document::Heif,
        "mp4" | "m4v" | "mov" => Document::Video(suffix),
        _ => return None,
    })
}

/// Limit the amount of list metadata and the size of the native chooser.
pub const MAX_GROUP_FILES: usize = 128;

#[cfg(target_os = "macos")]
pub(crate) enum FileOrigin {
    Menu(u64),
    Hover {
        masked: bool,
        mask_epoch: u64,
        retired: std::sync::atomic::AtomicBool,
    },
}

#[cfg(target_os = "macos")]
pub struct FileGroup {
    pub(crate) id: String,
    pub(crate) favorite: bool,
    pub(crate) origin: FileOrigin,
    pub(crate) request: crate::host::MacHoverRequest,
    pub(crate) files: Vec<String>,
    pub(crate) updated: chrono::DateTime<chrono::Utc>,
    pub(crate) revision: Option<String>,
}

#[cfg(target_os = "macos")]
impl FileGroup {
    pub fn paths(&self) -> &[String] {
        &self.files
    }

    /// Drop the card's read permission even if a worker still owns the group.
    pub fn retire_hover(&self) {
        if let FileOrigin::Hover { retired, .. } = &self.origin {
            retired.store(true, std::sync::atomic::Ordering::Release);
        }
    }
}

#[cfg(target_os = "macos")]
pub enum FileContents {
    Text(String),
    Image(Vec<u8>),
    Video(std::fs::File),
}

/// Never probe the file system while constructing a menu. Parse '/' even
/// on Windows, where the menu and classification tests also run.
pub fn classify(path: &str) -> Option<Kind> {
    let name = checked_name(path)?;
    classify_name(&name)
}

/// Finder can select a local document or directory without reading its
/// contents. Apply the same private-name rules even for unsupported formats.
pub fn can_reveal_member(path: &str) -> bool {
    !path.chars().any(|c| matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' |
        '\u{2028}' | '\u{2029}' | '\u{feff}')) && checked_name(path).is_some()
}

fn checked_name(path: &str) -> Option<String> {
    if path.len() > 16 * 1024
        || !path.starts_with('/')
        || path.contains('\\')
        || path.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return None;
    }
    let mut parts = path[1..].split('/').peekable();
    let mut root = true;
    while let Some(part) = parts.next() {
        if part.is_empty() || part.starts_with('.') || part.trim() != part {
            return None;
        }
        let name = part.to_ascii_lowercase();
        if root
            && matches!(
                name.as_str(),
                "system"
                    | "library"
                    | "applications"
                    | "bin"
                    | "cores"
                    | "dev"
                    | "etc"
                    | "net"
                    | "network"
                    | "private"
                    | "root"
                    | "sbin"
                    | "tmp"
                    | "usr"
                    | "var"
            )
        {
            return None;
        }
        root = false;
        if matches!(
            name.as_str(),
            "library"
                | "application support"
                | "keychains"
                | "keychain"
                | "cloudstorage"
                | "mobile documents"
                | "group containers"
                | "passwords"
                | "provisioning profiles"
                | "private keys"
                | "secrets"
                | "credentials"
        ) || name.starts_with("onedrive")
            || name.starts_with("icloud")
            || name.starts_with("dropbox")
            || [
                ".icloud",
                ".app",
                ".bundle",
                ".framework",
                ".appex",
                ".xpc",
                ".photoslibrary",
                ".photolibrary",
                ".keychain-db",
                ".sparsebundle",
            ]
            .iter()
            .any(|&suffix| name.ends_with(suffix))
        {
            return None;
        }
        if parts.peek().is_none() {
            return allowed_name(&name).then_some(name);
        }
    }
    None
}

fn allowed_name(name: &str) -> bool {
    // Exclude compound/backup names such as client-secret.json and id_rsa.txt,
    // including cases where the last suffix alone would look innocuous.
    if name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| {
            matches!(
                part,
                "env"
                    | "key"
                    | "keys"
                    | "keychain"
                    | "keychainitem"
                    | "keystore"
                    | "pem"
                    | "p12"
                    | "pfx"
                    | "pkcs12"
                    | "pkcs8"
                    | "jks"
                    | "kdbx"
                    | "ppk"
                    | "password"
                    | "passwords"
                    | "passwd"
                    | "htpasswd"
                    | "secret"
                    | "secrets"
                    | "token"
                    | "tokens"
                    | "auth"
                    | "oauth"
                    | "credentials"
                    | "credential"
                    | "cookies"
                    | "shadow"
                    | "netrc"
                    | "kubeconfig"
            )
        })
        || [
            "privatekey",
            "apikey",
            "accesskey",
            "clientsecret",
            "accesstoken",
            "id_rsa",
            "id_dsa",
            "id_ecdsa",
            "id_ed25519",
            "service-account",
            "serviceaccount",
            "google-services",
            "密码",
            "密钥",
            "凭据",
        ]
        .iter()
        .any(|&part| name.contains(part))
    {
        return false;
    }
    true
}

fn classify_name(name: &str) -> Option<Kind> {
    if matches!(name, "readme" | "license" | "makefile" | "dockerfile") {
        return Some(Kind::Text);
    }
    // Common document and source extensions from GPUI's text_preview.
    Some(match name.rsplit_once('.')?.1 {
        "mp4" | "mov" | "m4v" => Kind::Video,
        "png" | "jpg" | "jpeg" | "bmp" | "webp" | "gif" => Kind::Image,
        "txt" | "text" | "log" | "csv" | "tsv" | "nfo" | "srt" | "lrc" | "c" | "h" | "cc"
        | "cpp" | "cxx" | "hpp" | "hh" | "cs" | "java" | "js" | "mjs" | "cjs" | "jsx" | "ts"
        | "tsx" | "go" | "kt" | "kts" | "swift" | "dart" | "scala" | "groovy" | "gradle"
        | "php" | "m" | "mm" | "vue" | "svelte" | "proto" | "glsl" | "hlsl" | "wgsl" | "zig"
        | "rs" | "py" | "pyw" | "pyi" | "sh" | "bash" | "zsh" | "fish" | "bat" | "cmd" | "ps1"
        | "psm1" | "psd1" | "json" | "jsonc" | "json5" | "jsonl" | "ini" | "cfg" | "conf"
        | "toml" | "properties" | "yml" | "yaml" | "md" | "markdown" | "mdx" | "xml" | "html"
        | "htm" | "xhtml" | "xaml" | "csproj" | "vbproj" | "props" | "targets" | "resx"
        | "config" | "nuspec" | "sql" | "css" | "scss" | "sass" | "less" | "lua" => Kind::Text,
        _ => return None,
    })
}

#[cfg(any(target_os = "macos", test))]
pub(crate) mod decode {
    use crate::clipboard_sync::{MAX_IMAGE_BYTES, MAX_IMAGE_PIXELS};
    use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageEncoder, ImageFormat};
    use std::io::{self, Cursor, Write};

    pub(crate) const TEXT_LIMIT: usize = 1024 * 1024;

    /// Strict encodings only. No markup, links, embedded media or escapes
    /// are interpreted. Both the file and the UTF-8 handoff are bounded.
    pub(crate) fn text(bytes: Vec<u8>) -> Option<String> {
        if bytes.is_empty() || bytes.len() > TEXT_LIMIT {
            return None;
        }
        let result = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
            if bytes.len() % 2 != 0 {
                return None;
            }
            let unit = if bytes[0] == 0xff {
                u16::from_le_bytes
            } else {
                u16::from_be_bytes
            };
            char::decode_utf16(bytes[2..].chunks_exact(2).map(|v| unit([v[0], v[1]])))
                .collect::<Result<String, _>>()
                .ok()?
        } else {
            let mut value = String::from_utf8(bytes).ok()?;
            if value.starts_with('\u{feff}') {
                value.remove(0);
            }
            value
        };
        if result.is_empty()
            || result.len() > TEXT_LIMIT
            || result
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
            || result
                .lines()
                .any(|line| line.contains("-----BEGIN ") && line.contains("PRIVATE KEY-----"))
        {
            return None;
        }
        Some(result)
    }

    #[derive(Default)]
    struct Png(Vec<u8>);

    impl Write for Png {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if buf.len() > MAX_IMAGE_BYTES - self.0.len() {
                return Err(io::Error::other("preview output limit"));
            }
            self.0.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn dimensions(decoder: &dyn ImageDecoder) -> bool {
        let (w, h) = decoder.dimensions();
        w > 0
            && h > 0
            && w.max(h) <= 32768
            && u64::from(w) * u64::from(h) <= MAX_IMAGE_PIXELS.min(32_000_000)
            && decoder.total_bytes() <= 192 * 1024 * 1024
    }

    /// Decode only the declared raster format. Re-encoding the pixels means
    /// the viewer never receives original EXIF, trailing data or linked media.
    pub(crate) fn still(bytes: Vec<u8>, path: &std::path::Path) -> Option<Vec<u8>> {
        still_with_max_edge(bytes, path, u32::MAX)
    }

    pub(crate) fn still_with_max_edge(
        bytes: Vec<u8>,
        path: &std::path::Path,
        edge: u32,
    ) -> Option<Vec<u8>> {
        let raster = still_pixels(bytes, path, edge)?;
        let mut output = Png::default();
        image::codecs::png::PngEncoder::new(&mut output)
            .write_image(
                raster.as_raw(),
                raster.width(),
                raster.height(),
                image::ExtendedColorType::Rgba8,
            )
            .ok()?;
        Some(output.0)
    }

    /// The quick chooser already consumes RGBA. Avoid a second codec job
    /// between the last identity check and display of a local file.
    pub(crate) fn still_pixels(
        bytes: Vec<u8>,
        path: &std::path::Path,
        edge: u32,
    ) -> Option<image::RgbaImage> {
        if edge == 0 || bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
            return None;
        }
        let format = ImageFormat::from_extension(path.extension()?)?;
        if image::guess_format(&bytes).ok()? != format {
            return None;
        }
        let input = Cursor::new(bytes.as_slice());
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(32768);
        limits.max_image_height = Some(32768);
        limits.max_alloc = Some(192 * 1024 * 1024);
        let raster = if format == ImageFormat::Gif {
            let mut gif = image::codecs::gif::GifDecoder::new(input).ok()?;
            if !dimensions(&gif) || bytes.last() != Some(&0x3b) {
                return None;
            }
            gif.set_limits(limits).ok()?;
            let mut frames = gif.into_frames();
            let frame = frames.next()?.ok()?;
            if frames.next().is_some() {
                return None;
            }
            frame.into_buffer()
        } else {
            let mut decoder: Box<dyn ImageDecoder + '_> = match format {
                ImageFormat::Png => {
                    if !bytes.ends_with(b"\x00\x00\x00\x00IEND\xae\x42\x60\x82") {
                        return None;
                    }
                    let png =
                        image::codecs::png::PngDecoder::with_limits(input, limits.clone()).ok()?;
                    if png.is_apng().ok()? {
                        return None;
                    }
                    Box::new(png)
                }
                ImageFormat::WebP => {
                    let webp = image::codecs::webp::WebPDecoder::new(input).ok()?;
                    if webp.has_animation() {
                        return None;
                    }
                    Box::new(webp)
                }
                ImageFormat::Jpeg | ImageFormat::Bmp => {
                    let mut reader = image::ImageReader::with_format(input, format);
                    reader.limits(limits.clone());
                    Box::new(reader.into_decoder().ok()?)
                }
                _ => return None,
            };
            if !dimensions(&*decoder) {
                return None;
            }
            decoder.set_limits(limits).ok()?;
            let orientation = decoder.orientation().ok()?;
            let mut image = DynamicImage::from_decoder(decoder).ok()?;
            image.apply_orientation(orientation);
            image.into_rgba8()
        };
        drop(bytes);
        let raster = if raster.width().max(raster.height()) > edge {
            DynamicImage::ImageRgba8(raster)
                .thumbnail(edge, edge)
                .into_rgba8()
        } else {
            raster
        };
        Some(raster)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat};
    use std::{io::Cursor, path::Path};

    #[test]
    fn macos_inline_file_menu_name_check_matches_the_document_reader() {
        for name in ["a.txt", "A.PDF", "文,件.docx", "a.JPEG", "a.heic", "a.mov", "a.ods", "a.srt"] {
            assert!(can_open_document(&format!("/Users/test/{name}")), "{name}");
        }
        for path in [
            "https://example.com/a.pdf", "../a.md", "/Users/test/no-suffix",
            "/Users/test/duplicate.txt ", "/Users/test/OneDrive/a.pdf",
            "/Users/test/secret.json", "/Users/test/a.command",
            "/Users/test/a.app/preview.png", "/Users/test/folder.txt/",
        ] {
            assert!(!can_open_document(path), "{path}");
        }
    }

    #[test]
    fn macos_file_preview_classifies_documents_without_resolving_paths() {
        for name in [
            "README",
            "Makefile",
            "Dockerfile",
            "note.TXT",
            "index.html",
            "示例.rs",
            "app.swift",
            "main.ts",
            "a.json",
            "demo.py",
            "a.MD",
            "test.toml",
        ] {
            assert_eq!(
                classify(&format!("/Users/example/generic folder/{name}")),
                Some(Kind::Text)
            );
        }
        for ext in ["png", "JPG", "jpeg", "webp", "bmp", "GIF"] {
            assert_eq!(
                classify(&format!("/Volumes/Work/photo.{ext}")),
                Some(Kind::Image)
            );
        }
        for ext in ["mp4", "m4v", "MoV"] {
            assert_eq!(
                classify(&format!("/Users/示例/Downloads/🎥.{ext}")),
                Some(Kind::Video)
            );
        }
        for path in [
            "",
            "relative.md",
            "C:\\temp\\readme.txt",
            "https://example.invalid/a.jpg",
            "file:///Users/example/a.mov",
            "//external/foo.md",
            "/home/../file.md",
            "/x//file.txt",
            "/etc/hosts.txt",
            "/System/Library/example.txt",
            "/private/var/app.json",
            "/Users/example/Library/Preferences/x.json",
            "/Applications/Example.app/example.txt",
            "/Users/example/Tool.app/Contents/file.json",
            "/work/OneDrive - Work/file.txt",
            "/work/mobile documents/a.md",
            "/work/iCloud Drive/notes.txt",
            "/Users/test/.ssh/id_rsa.txt",
            "/Users/example/.git/logs/today.log",
            "/work/.private.png",
            "/work/.env",
            "/work/test.env.json",
            "/work/secret.json",
            "/work/client-secret-backup.json",
            "/work/credentials.toml",
            "/work/id_ed25519.txt",
            "/work/signing.pem.txt",
            "/work/passwords.csv",
            "/work/server.key.txt",
            "/work/photo.svg",
            "/work/x.txt\n",
            "/work/file.txt\0",
            "/work/readme.txt/",
        ] {
            assert_eq!(classify(path), None, "{path:?}");
        }
    }

    #[test]
    fn macos_file_preview_text_accepts_strict_utf8_and_bom_utf16_only() {
        let content = "示例 🗒️\r\n\t<img src='about:blank'>";
        for value in [content.to_owned(), format!("\u{feff}{content}")] {
            assert_eq!(decode::text(value.into_bytes()).as_deref(), Some(content));
        }
        for little in [true, false] {
            let bytes: Vec<_> = format!("\u{feff}{content}")
                .encode_utf16()
                .flat_map(|u| {
                    if little {
                        u.to_le_bytes()
                    } else {
                        u.to_be_bytes()
                    }
                })
                .collect();
            assert_eq!(decode::text(bytes).as_deref(), Some(content));
        }
        for bad in [
            vec![],
            vec![0x80],
            vec![0xff, 0xfe, 0x7e],
            vec![0xfe, 0xff, 0xd8, 0],
            vec![0xff, 0xfe, 0, 0, 65, 0],
            b"a\0b".to_vec(),
            b"\x1b[1m".to_vec(),
            b"-----BEGIN OPENSSH PRIVATE KEY-----".to_vec(),
            vec![b'x'; decode::TEXT_LIMIT + 1],
        ] {
            assert!(decode::text(bad).is_none());
        }
        assert_eq!(
            decode::text(vec![b'x'; decode::TEXT_LIMIT]).unwrap().len(),
            decode::TEXT_LIMIT
        );
    }

    #[test]
    fn macos_file_preview_only_returns_bounded_single_frame_png_pixels() {
        for (format, name) in [
            (ImageFormat::Png, "image.PNG"),
            (ImageFormat::Jpeg, "image.jpg"),
            (ImageFormat::Bmp, "image.bmp"),
            (ImageFormat::WebP, "image.webp"),
            (ImageFormat::Gif, "image.gif"),
        ] {
            let mut data = Cursor::new(Vec::new());
            DynamicImage::new_rgb8(6, 3)
                .write_to(&mut data, format)
                .unwrap();
            let result = decode::still(data.into_inner(), Path::new(name)).unwrap();
            assert_eq!(image::guess_format(&result).unwrap(), ImageFormat::Png);
            let image = image::load_from_memory(&result).unwrap();
            assert_eq!((image.width(), image.height()), (6, 3));
        }
        let mut bytes = Vec::new();
        {
            let mut writer = image::codecs::gif::GifEncoder::new(&mut bytes);
            for _ in 0..2 {
                writer
                    .encode_frame(image::Frame::new(image::RgbaImage::new(2, 2)))
                    .unwrap();
            }
        }
        let path = Path::new("image.gif");
        assert!(decode::still(bytes.clone(), path).is_none());
        assert!(decode::still(bytes.clone(), Path::new("wrong.png")).is_none());
        bytes[6..10].copy_from_slice(&[0xff; 4]);
        assert!(decode::still(bytes, path).is_none());
        assert!(decode::still(b"GIF89a;".to_vec(), path).is_none());
    }
}
