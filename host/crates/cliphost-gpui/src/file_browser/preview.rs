//! Selected-file previews. Only the active selection owns a raster, text
//! prefix or pending job. The render pass never probes the filesystem.
use super::*;
use crate::{
    hover::content,
    native_content::{self, ContentImage, ContentImageHolderLease},
    text_preview,
};
use std::{io::Cursor, path::Path, time::Duration};

const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;
const MAX_PIXELS: u64 = 28_000_000;
const PREVIEW_WORKERS: usize = 2;
static PREVIEW_IO: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Image,
    Text,
}

fn kind(entry: &BrowserEntry) -> Option<Kind> {
    if entry.is_dir || entry.kind == "link" {
        return None;
    }
    if content::local_raster_path(&entry.path)
        || matches!(
            Path::new(&entry.path)
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str(),
            "tif" | "tiff" | "ico"
        )
    {
        Some(Kind::Image)
    } else if content::local_text_path(&entry.path) {
        Some(Kind::Text)
    } else {
        None
    }
}

enum Loaded {
    Image {
        image: ContentImage,
        _lease: ContentImageHolderLease,
    },
    Text {
        body: SharedString,
        label: String,
    },
}

#[derive(Default)]
pub(super) struct FilePreview {
    // Indices are stable through sorting, and replaced only on a new epoch.
    key: Option<(u64, usize)>,
    task: Option<Task<()>>,
    result: Option<Result<Loaded, String>>,
    pub expanded: bool,
}

fn decode_image(bytes: &[u8]) -> Option<ContentImage> {
    use image::{ImageDecoder, ImageFormat};
    let format = image::guess_format(bytes).ok()?;
    if !matches!(
        format,
        ImageFormat::Png
            | ImageFormat::Jpeg
            | ImageFormat::Gif
            | ImageFormat::WebP
            | ImageFormat::Bmp
            | ImageFormat::Tiff
            | ImageFormat::Ico
    ) {
        return None;
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > MAX_PIXELS || decoder.total_bytes() > 96 * 1024 * 1024 {
        return None;
    }
    let orientation = decoder.orientation().ok();
    let mut decoded = image::DynamicImage::from_decoder(decoder).ok()?;
    if let Some(orientation) = orientation {
        decoded.apply_orientation(orientation);
    }
    native_content::display_image(
        &decoded,
        decoded.width() as f32,
        decoded.height() as f32,
        640,
    )
}

// The visual fixture must never open a real path, even when its sample path
// happens to exist on this machine.
fn sample(kind: Kind) -> Vec<u8> {
    match kind {
        Kind::Image => include_bytes!("../../../../../ui-design/assets/clip-main-thumbnail.png").to_vec(),
        Kind::Text => "# 项目资料\n\n## 设计稿\n- 界面参考图\n- 图标与配色\n\n## 交付\n- 核对深色与浅色主题\n- 检查窄窗口布局".as_bytes().to_vec(),
    }
}

fn load(entry: &BrowserEntry, kind: Kind, fixture: bool) -> Result<Loaded, String> {
    let limit = match kind {
        Kind::Image => MAX_IMAGE_BYTES,
        Kind::Text => text_preview::READ_BYTES,
    };
    if kind == Kind::Image && entry.size_bytes.is_some_and(|bytes| bytes > limit as u64) {
        return Err(tr("图片超过 32 MB，无法预览", "Image exceeds 32 MB").into());
    }
    let bytes = if fixture {
        sample(kind)
    } else {
        file_browser::browser_preview_bytes(entry, limit)?
    };
    match kind {
        Kind::Image => {
            let image = decode_image(&bytes).ok_or_else(|| {
                tr(
                    "图片过大、损坏或格式不支持",
                    "Image too large, damaged or unsupported",
                )
                .to_string()
            })?;
            let lease = ContentImageHolderLease::new(vec![image.image.clone()]);
            Ok(Loaded::Image {
                image,
                _lease: lease,
            })
        }
        Kind::Text => {
            let more = !fixture && entry.size_bytes.is_some_and(|n| n > bytes.len() as u64);
            let preview = text_preview::decode_preview(&bytes, more).map_err(|_| {
                tr("无法预览二进制内容", "Cannot preview binary content").to_string()
            })?;
            let body = preview.lines.join("\n");
            let language = text_preview::detect_language(Path::new(&entry.path), &body);
            let label = format!(
                "{} · {}{}",
                language.label(),
                preview.encoding,
                if preview.truncated {
                    tr(" · 仅开头", " · Start only")
                } else {
                    ""
                }
            );
            Ok(Loaded::Text {
                body: if body.is_empty() {
                    tr("空文件", "Empty file").into()
                } else {
                    body.into()
                },
                label,
            })
        }
    }
}

impl FileBrowserWindow {
    fn preview_selection(&self) -> Option<(u64, usize)> {
        if !self.active || !self.workspace.info {
            return None;
        }
        Some((self.epoch, *self.visible.get(self.cursor?)?))
    }

    pub(super) fn sync_preview(&mut self, cx: &mut Context<Self>) {
        let key = self.preview_selection();
        if key == self.preview.key {
            return;
        }
        self.preview = FilePreview {
            key,
            ..Default::default()
        };
        let Some((epoch, index)) = key else {
            return;
        };
        let entry = &self.entries[index];
        let Some(kind) = kind(entry) else {
            return;
        };
        let entry = entry.clone();
        let fixture = self.fixture;
        self.preview.task = Some(cx.spawn(async move |this, cx| {
            // Debounce key repeats and cancel pending jobs on a selection change.
            gpui::Timer::after(Duration::from_millis(90)).await;
            let permit = loop {
                if !this
                    .update(cx, |this, _| {
                        this.current() && this.preview_selection() == Some((epoch, index))
                    })
                    .unwrap_or(false)
                {
                    return;
                }
                if let Some(permit) = BrowserIoPermit::try_acquire(&PREVIEW_IO, PREVIEW_WORKERS) {
                    break permit;
                }
                gpui::Timer::after(Duration::from_millis(60)).await;
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    let _permit = permit;
                    load(&entry, kind, fixture)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.current() && this.preview.key == key && this.preview_selection() == key {
                    this.preview.result = Some(result);
                    this.preview.task = None;
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn preview_label(&self) -> Option<String> {
        match self.preview.result.as_ref()?.as_ref().ok()? {
            Loaded::Image { image, .. } => Some(format!(
                "{} × {} px",
                image.width as u32, image.height as u32
            )),
            Loaded::Text { label, .. } => Some(label.clone()),
        }
    }

    pub(super) fn preview_block(&self, side: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.tokens.theme(self.dark);
        let block = div()
            .min_h_0()
            .min_w_0()
            .rounded(px(7.))
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .bg(color(&t.search_background))
            .border_1()
            .border_color(color(&t.border))
            .when(side, |el| el.w_full().h(px(216.)).max_h(relative(0.54)))
            .when(!side, |el| el.w(relative(0.51)).flex_none().h_full());
        let block = match self.preview.result.as_ref() {
            Some(Ok(Loaded::Image { image, .. })) => block
                .id("file-preview-image")
                .cursor_pointer()
                .child(picture(image))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.preview.expanded = true;
                    this.focus.focus(window);
                    cx.notify();
                }))
                .into_any_element(),
            Some(Ok(Loaded::Text { body, .. })) => block
                .child(
                    div()
                        .id(("file-preview-text", self.preview.key?.1))
                        .size_full()
                        .overflow_y_scroll()
                        .p(px(9.))
                        .font_family("Consolas")
                        .text_size(px(12.))
                        .line_height(relative(1.45))
                        .text_color(color(&t.text))
                        .child(body.clone()),
                )
                .into_any_element(),
            Some(Err(error)) => block
                .p(px(9.))
                .text_center()
                .child(error.clone())
                .into_any_element(),
            None if self.preview.task.is_some() => {
                block.child(tr("正在加载…", "Loading…")).into_any_element()
            }
            None => return None,
        };
        Some(block)
    }

    pub(super) fn enlarged_picture(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.preview.expanded {
            return None;
        }
        let Ok(Loaded::Image { image, .. }) = self.preview.result.as_ref()? else {
            return None;
        };
        let name = self.selected_entry()?.name.clone();
        let t = self.tokens.theme(self.dark);
        Some(
            div()
                .id("file-preview-expanded")
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .flex_col()
                .bg(color(&t.background))
                .p(px(10.))
                .gap(px(8.))
                .cursor_pointer()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .flex_none()
                        .h(px(26.))
                        .text_size(px(12.))
                        .child(div().flex_1().min_w_0().truncate().child(name))
                        .child(
                            div()
                                .text_color(color(&t.text_muted))
                                .child(self.preview_label()?),
                        )
                        .child(self.icon("close", 16.)),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(44.))
                        .bottom(px(10.))
                        .left(px(10.))
                        .right(px(10.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(picture(image)),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.preview.expanded = false;
                    cx.notify();
                }))
                .into_any_element(),
        )
    }
}

fn picture(image: &ContentImage) -> AnyElement {
    native_content::render_content_image(
        image,
        gpui::img(image.source())
            .size_full()
            .min_w_0()
            .min_h_0()
            .object_fit(gpui::ObjectFit::Contain)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry(path: &str) -> BrowserEntry {
        BrowserEntry {
            name: path.into(),
            path: path.into(),
            kind: "file".into(),
            is_dir: false,
            size_bytes: Some(123),
            modified_unix_ms: None,
        }
    }
    #[test]
    fn image_sample_is_a_static_prepared_raster_with_natural_size() {
        let image = decode_image(&sample(Kind::Image)).unwrap();
        assert_eq!((image.width, image.height), (320., 180.));
        assert!(image.render.is_some());
        assert!(decode_image(b"not an image").is_none());
        assert!(decode_image(b"<svg/>").is_none());
    }

    #[test]
    fn real_directory_reads_only_the_selected_image_or_text_prefix() {
        use std::fs;
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.tmp");
        fs::create_dir_all(&base).unwrap();
        let dir = tempfile::tempdir_in(&base).unwrap();
        let path = dir.path();
        let source = image::load_from_memory(&sample(Kind::Image))
            .unwrap()
            .rotate90();
        for name in [
            "photo.jpg",
            "photo.png",
            "photo.bmp",
            "photo.webp",
            "photo.gif",
        ] {
            source.save(path.join(name)).unwrap();
        }
        fs::write(path.join("bad.png"), b"broken").unwrap();
        fs::write(path.join("binary.txt"), b"\0binary").unwrap();
        fs::write(path.join("long.md"), "# Title\n".repeat(10000)).unwrap();
        let directory = file_browser::browser_read_directory(path.to_str().unwrap()).unwrap();
        assert_eq!(directory.entries.len(), 8);
        for entry in directory.entries {
            let result = load(&entry, kind(&entry).unwrap(), false);
            match entry.name.as_str() {
                "bad.png" | "binary.txt" => assert!(result.is_err()),
                "long.md" => {
                    let Ok(Loaded::Text { body, .. }) = result else {
                        panic!("expected text")
                    };
                    assert_eq!(body.lines().count(), text_preview::MAX_LINES);
                }
                _ => {
                    let Ok(Loaded::Image { image, .. }) = result else {
                        panic!("{}", entry.name)
                    };
                    assert_eq!((image.width, image.height), (180., 320.));
                }
            }
        }
    }
    #[test]
    fn selection_does_not_treat_directories_or_shortcuts_as_media() {
        let mut file = entry(r"C:\test\PICTURE.PNG");
        assert_eq!(kind(&file), Some(Kind::Image));
        file.is_dir = true;
        assert_eq!(kind(&file), None);
        file.is_dir = false;
        file.kind = "link".into();
        assert_eq!(kind(&file), None);
        assert_eq!(kind(&entry("test.md")), Some(Kind::Text));
        assert_eq!(kind(&entry("test.pdf")), None);
    }
    #[test]
    fn oversized_images_skip_decode_and_text_uses_the_bounded_reader() {
        let mut file = entry("huge.png");
        file.size_bytes = Some(MAX_IMAGE_BYTES as u64 + 1);
        assert!(load(&file, Kind::Image, true).is_err());
        let Ok(Loaded::Text { body, label }) = load(&entry("note.md"), Kind::Text, true) else {
            panic!()
        };
        assert!(body.contains("设计稿") && label.contains("Markdown"));
    }
}
