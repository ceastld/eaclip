//! Prepare owned data on the caller. AppKit items live only on the commit
//! thread, and no pasteboard contents are read to publish a copy.
use super::{clipboard, require_output_projection, ClipKind, ClipRecord, PreparedClipboard};
use crate::i18n::tr;
use crate::{clipboard_sync, storage_core::resources};
use std::{
    collections::HashSet,
    ffi::{c_char, c_void, CStr},
    io::Cursor,
    path::Path,
};

#[path = "macos_clipboard_mixed.rs"]
mod mixed;

pub(super) const UNSUPPORTED: crate::i18n::Text = crate::i18n::Text(
    "macOS 暂不支持复制这种内容。",
    "Copying this content is unavailable on macOS.",
);
const TEXT: &CStr = c"public.utf8-plain-text";
const HTML: &CStr = c"public.html";
const RTF: &CStr = c"public.rtf";
const FILE: &CStr = c"public.file-url";
const PNG: &CStr = c"public.png";
const GIF: &CStr = c"com.compuserve.gif";

// Distinct files and images are separate pasteboard items. For a mixed
// selection the first item also offers HTML representing the entire batch.
type Item = Vec<(&'static CStr, Vec<u8>)>;

#[repr(C)]
struct WritePart {
    index: usize,
    kind: *const c_char,
    bytes: *const u8,
    length: usize,
}

impl WritePart {
    fn new(index: usize, kind: &CStr, bytes: &[u8]) -> Self {
        Self {
            index,
            kind: kind.as_ptr(),
            bytes: bytes.as_ptr(),
            length: bytes.len(),
        }
    }
}

unsafe extern "C" {
    fn eaclip_write_version(scope: u64) -> i64;
    fn eaclip_write_build(parts: *const WritePart, count: usize) -> *mut c_void;
    fn eaclip_write_free(handle: *mut c_void);
    fn eaclip_write_commit(scope: u64, expected: i64, handle: *mut c_void) -> i64;
    #[cfg(test)]
    fn eaclip_write_test_matches(scope: u64, count: usize, part: *const WritePart) -> bool;
    #[cfg(test)]
    fn eaclip_write_test_release(scope: u64);
}

struct NativeBatch(*mut c_void);

impl Drop for NativeBatch {
    fn drop(&mut self) {
        // Balances the retained array returned by eaclip_write_build.
        unsafe { eaclip_write_free(self.0) };
    }
}

// Zero is the general pasteboard. Unit tests always create a private name.
struct Board(u64);

impl Board {
    fn new() -> Self {
        #[cfg(test)]
        return Self(rand::random::<u64>().max(1));
        #[cfg(not(test))]
        Self(0)
    }

    fn version(&self) -> Result<i64, String> {
        let version = unsafe { eaclip_write_version(self.0) };
        (version >= 0).then_some(version).ok_or_else(|| {
            tr(
                "无法连接到 macOS 剪贴板服务。",
                "Could not connect to the macOS clipboard service.",
            )
            .into()
        })
    }
}

#[cfg(test)]
impl Drop for Board {
    fn drop(&mut self) {
        unsafe { eaclip_write_test_release(self.0) };
    }
}

pub(super) struct Prepared {
    board: Board,
    version: i64,
    items: Vec<Item>,
    #[cfg(test)]
    expected_files: Vec<String>,
}

#[cfg(test)]
impl PreparedClipboard {
    // The normal write consumes the prepared payload and drops its private
    // board. Check the actual AppKit items before that board is released.
    pub(crate) fn expect_private_file_order(&mut self, paths: &[String]) {
        let prepared = self.macos.as_mut().unwrap();
        assert_ne!(prepared.board.0, 0);
        assert!(!paths.is_empty());
        prepared.expected_files = paths.to_vec();
    }
}

fn prepare(build: impl FnOnce() -> Result<Vec<Item>, String>) -> Result<PreparedClipboard, String> {
    if clipboard::is_headless() {
        return Ok(PreparedClipboard::default());
    }
    prepare_on_board(Board::new(), build)
}

/// Search and queue actions check only changeCount, even when history capture
/// is paused. No pasteboard items are read and no monitor session is started.
pub(crate) fn pasteboard_version() -> Option<i64> {
    if cfg!(test) || clipboard::is_headless() || crate::NATIVE_ACCEPTANCE_BUILD ||
        std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() == Ok("1") {
        return None;
    }
    Board::new().version().ok()
}

pub(crate) fn prepare_managed_image(bytes: Vec<u8>) -> Result<PreparedClipboard,String> {
    prepare(|| Ok(vec![image_bytes_item(bytes,false)?]))
}

fn prepare_on_board(
    board: Board,
    build: impl FnOnce() -> Result<Vec<Item>, String>,
) -> Result<PreparedClipboard, String> {
    // Take the version before any file I/O or decoding.
    let version = board.version()?;
    let items = build()?;
    if items.is_empty() {
        return Err(tr("没有可复制的内容。", "There is nothing to copy.").into());
    }
    Ok(PreparedClipboard {
        macos: Some(Prepared {
            board,
            version,
            items,
            #[cfg(test)]
            expected_files: Vec::new(),
        }),
    })
}

pub(super) fn prepare_text(text: &str) -> Result<PreparedClipboard, String> {
    prepare_text_and_files(text, &[])
}

/// A reviewed result is already final, including spacing and line endings.
/// Only this one plain representation belongs on the board.
pub(crate) fn prepare_reviewed_text(text: &str) -> Result<(PreparedClipboard, i64), String> {
    prepare_exact_text(text, crate::text_actions::macos::LIMIT)
}

/// The list worker has already bounded and joined all visible text. Do not
/// apply single-record formatting even if just one text body survived.
pub(crate) fn prepare_history_text(text: &str) -> Result<(PreparedClipboard, i64), String> {
    prepare_exact_text(text, super::MAX_LIST_TEXT_BYTES)
}

fn prepare_exact_text(text: &str, limit: usize) -> Result<(PreparedClipboard, i64), String> {
    if text.is_empty() || text.len() > limit || text.contains('\0') {
        return Err(UNSUPPORTED.get().into());
    }
    #[cfg(not(test))]
    if pasteboard_version().is_none() {
        return Err(UNSUPPORTED.get().into());
    }
    let payload = prepare_on_board(Board::new(), || {
        Ok(vec![vec![(TEXT, text.as_bytes().to_vec())]])
    })?;
    let version = payload.macos.as_ref().ok_or(UNSUPPORTED.get())?.version;
    Ok((payload, version))
}

fn append_files(
    items: &mut Vec<Item>,
    paths: &[String],
    seen: &mut HashSet<String>,
) -> Result<(), String> {
    // Match the existing missing-file policy. A file item is a URL only,
    // including when the selected path happens to be an image.
    let existing = clipboard::copy_files_existing(paths);
    if existing.is_empty() {
        return Err(tr("找不到可复制的文件。", "No files are available to copy.").into());
    }
    append_urls(items, &existing, seen)
}

fn append_urls(
    items: &mut Vec<Item>,
    paths: &[String],
    seen: &mut HashSet<String>,
) -> Result<(), String> {
    for path in paths {
        let url = url::Url::from_file_path(path).map_err(|_| {
            tr(
                "需要本地文件的绝对路径。",
                "An absolute path to a local file is required.",
            )
        })?;
        if seen.insert(path.clone()) {
            items.push(vec![(FILE, url.to_string().into_bytes())]);
        }
    }
    Ok(())
}

pub(super) fn prepare_text_and_files(
    text: &str,
    paths: &[String],
) -> Result<PreparedClipboard, String> {
    prepare(|| {
        let mut items = Vec::new();
        if !text.is_empty() {
            items.push(vec![(TEXT, text.as_bytes().to_vec())]);
        }
        if !paths.is_empty() {
            append_files(&mut items, paths, &mut HashSet::new())?;
        }
        Ok(items)
    })
}

fn image_item(path: &Path, gif_only: bool) -> Result<Item, String> {
    let bytes = resources::read_local_file_bounded(path, clipboard_sync::MAX_IMAGE_BYTES as u64)?;
    image_bytes_item(bytes, gif_only)
}

fn image_bytes_item(bytes: Vec<u8>, gif_only: bool) -> Result<Item, String> {
    use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
    if bytes.len() > clipboard_sync::MAX_IMAGE_BYTES {
        return Err(tr(
            "图片超过剪贴板限制。",
            "The image exceeds the clipboard size limit.",
        )
        .into());
    }
    let format = image::guess_format(&bytes).map_err(|_| UNSUPPORTED.get())?;
    if gif_only && format != ImageFormat::Gif {
        return Err(tr("所选文件不是 GIF。", "The selected file is not a GIF.").into());
    }
    if format == ImageFormat::Png {
        if !bytes.ends_with(b"\0\0\0\0IEND\xae\x42\x60\x82") {
            return Err(tr("PNG 数据不完整。", "The PNG data is incomplete.").into());
        }
        clipboard_sync::validate_image(&bytes)?;
        return Ok(vec![(PNG, bytes)]);
    }
    let native = match format {
        ImageFormat::Jpeg => c"public.jpeg",
        ImageFormat::Bmp => c"com.microsoft.bmp",
        ImageFormat::Tiff => c"public.tiff",
        ImageFormat::WebP => c"org.webmproject.webp",
        ImageFormat::Gif if bytes.last() == Some(&0x3b) => GIF,
        _ => return Err(UNSUPPORTED.get().into()),
    };
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(clipboard_sync::MAX_IMAGE_PIXELS * 8);
    let mut reader = ImageReader::with_format(Cursor::new(bytes.as_slice()), format);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > clipboard_sync::MAX_IMAGE_PIXELS {
        return Err(tr(
            "图片尺寸超出剪贴板限制。",
            "The image dimensions exceed the clipboard limit.",
        )
        .into());
    }
    let orientation = decoder.orientation().map_err(|e| e.to_string())?;
    let mut decoded = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    // Never offer a flattened first frame in preference to an animation.
    if format == ImageFormat::Gif
        || (format == ImageFormat::WebP
            && image::codecs::webp::WebPDecoder::new(Cursor::new(&bytes))
                .map_err(|e| e.to_string())?
                .has_animation())
    {
        return Ok(vec![(native, bytes)]);
    }
    decoded.apply_orientation(orientation);
    let mut png = Cursor::new(Vec::new());
    decoded
        .write_to(&mut png, ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(vec![(native, bytes), (PNG, png.into_inner())])
}

pub(crate) fn prepare_gif_file(path: &str) -> Result<PreparedClipboard, String> {
    prepare(|| Ok(vec![image_item(Path::new(path), true)?]))
}

fn hover_items(bytes: Vec<u8>, image: bool, digest: blake3::Hash) -> Result<Vec<Item>, String> {
    if bytes.is_empty() || blake3::hash(&bytes) != digest {
        return Err(tr("预览内容已更改。", "The preview changed.").into());
    }
    let item = if image {
        image_bytes_item(bytes, false)?
    } else {
        // The card shows a plain-text projection, never the hidden HTML,
        // RTF links or attachments of a rich message.
        std::str::from_utf8(&bytes).map_err(|_| UNSUPPORTED.get())?;
        vec![(TEXT, bytes)]
    };
    Ok(vec![item])
}

pub(crate) fn prepare_hover_snapshot(
    read: impl FnOnce() -> Result<Vec<u8>, String>,
    image: bool,
    digest: blake3::Hash,
) -> Result<PreparedClipboard, String> {
    prepare(|| hover_items(read()?, image, digest))
}

pub(crate) fn prepare_gif_snapshot(
    read: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<PreparedClipboard, String> {
    // Record changeCount before opening the image or quantizing the palette.
    prepare(|| gif_snapshot_items(read()?))
}

fn gif_snapshot_items(input: Vec<u8>) -> Result<Vec<Item>, String> {
    let bytes = crate::image_gif::snapshot::encode(input)?;
    Ok(vec![vec![(GIF, bytes)]])
}

fn text_item(parts: Vec<(String, Option<String>)>) -> Item {
    let mut item = Vec::new();
    if parts.iter().any(|(_, html)| html.is_some()) {
        let html = parts
            .iter()
            .map(|(text, html)| {
                html.clone().unwrap_or_else(|| {
                    let escaped = text
                        .replace('&', "&amp;")
                        .replace('<', "&lt;")
                        .replace('>', "&gt;");
                    format!("<span style=\"white-space:pre-wrap\">{escaped}</span>")
                })
            })
            .collect::<Vec<_>>()
            .join("<br>");
        let rtf = clipboard::macos_rich::to_rtf(&html);
        item.push((HTML, html.into_bytes()));
        if let Some(bytes) = rtf {
            item.push((RTF, bytes));
        }
    }
    let plain = parts
        .into_iter()
        .map(|(text, _)| text)
        .collect::<Vec<_>>()
        .join("\r\n");
    item.push((TEXT, plain.into_bytes()));
    item
}

fn records(
    records: &[ClipRecord],
    plain_only: bool,
    new_line: bool,
    standard: bool,
) -> Result<Vec<Item>, String> {
    record_items(records, plain_only, new_line, standard, None)
}

type PinnedImage<'a> = dyn Fn(&ClipRecord) -> Result<Vec<u8>, String> + 'a;

fn record_items(
    records: &[ClipRecord],
    plain_only: bool,
    new_line: bool,
    standard: bool,
    pinned: Option<&PinnedImage<'_>>,
) -> Result<Vec<Item>, String> {
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    let mut texts = Vec::new();
    let mut text_index = None;
    let mut image_bytes = 0u64;
    // Only image records may supply inline pixels. Keep file selections on
    // the URL path, even if a file happens to be an image.
    let inline_images = !plain_only
        && records.iter().any(|row| row.kind == ClipKind::ImageClipItem)
        && !records.iter().any(|row| row.kind == ClipKind::FileClipItem);
    for record in records {
        match record.kind {
            ClipKind::ImageClipItem => {
                let item = if let Some(read) = pinned {
                    image_bytes_item(read(record)?, false)?
                } else {
                    let path = record
                        .image_path
                        .as_deref()
                        .ok_or(tr("找不到图片。", "The image could not be found."))?;
                    image_item(Path::new(path), false)?
                };
                image_bytes += item.iter().map(|(_, data)| data.len() as u64).sum::<u64>();
                if image_bytes > clipboard_sync::MAX_IMAGE_PIXELS * 4 {
                    return Err(tr(
                        "所选图片过大，请分批复制。",
                        "The selected images are too large. Copy them in smaller batches.",
                    )
                    .into());
                }
                items.push(item);
            }
            // A pinned batch was checked as a whole. Do not probe linked
            // paths again or silently omit a changed URL during preparation.
            ClipKind::FileClipItem if pinned.is_some() => {
                append_urls(&mut items, &record.file_paths, &mut seen)?
            }
            ClipKind::FileClipItem => append_files(&mut items, &record.file_paths, &mut seen)?,
            ClipKind::TextClipItem
            | ClipKind::LinkClipItem
            | ClipKind::HtmlClipItem
            | ClipKind::QQRichTextItem => {
                let text = if matches!(
                    record.kind,
                    ClipKind::HtmlClipItem | ClipKind::QQRichTextItem
                ) && record.body_text.as_deref().is_none_or(str::is_empty)
                {
                    record
                        .html_data
                        .as_deref()
                        .and_then(clipboard::macos_rich::html_text)
                        .map(|value| crate::paste::transform_text(&value, new_line, standard))
                } else {
                    clipboard::set_to_data_object_unicode(record, new_line, standard)
                }
                .filter(|value| !value.is_empty())
                .ok_or(tr("没有可复制的文字。", "There is no text to copy."))?;
                // A mixed selection uses the visible projection only. Never
                // reintroduce hidden links if the optional HTML exceeds its limit.
                let html = if plain_only || inline_images {
                    None
                } else {
                    record.html_data.as_deref().and_then(clipboard::macos_rich::output_fragment)
                };
                text_index.get_or_insert(items.len());
                texts.push((text, html));
            }
            _ => return Err(UNSUPPORTED.get().into()),
        }
    }
    if let Some(index) = text_index {
        let ordered = inline_images.then(|| mixed::html(records, &texts, &items)).flatten();
        items.insert(index, text_item(texts));
        if let Some(html) = ordered {
            // Keep all native items at their original indices. A leading
            // photo remains the preferred representation for image clients.
            if index == 0 {
                items[0].insert(0, (HTML, html));
            } else {
                items[0].push((HTML, html));
            }
        }
    }
    Ok(items)
}

pub(super) fn prepare_records(
    items: &[ClipRecord],
    plain_only: bool,
    new_line: bool,
    standard: bool,
) -> Result<PreparedClipboard, String> {
    for item in items {
        require_output_projection(item)?;
    }
    prepare(|| records(items, plain_only, new_line, standard))
}

/// Reuse the representations of a checked clipboard batch for an outgoing
/// NSDraggingSession. This path never opens or writes the general pasteboard.
pub(crate) fn pinned_items(
    items: &[ClipRecord],
    options: &crate::paste::PasteOptions,
    read: &PinnedImage<'_>,
) -> Result<Vec<Item>, String> {
    // Callers already validated every selected record before any file I/O.
    let single = items.len() == 1;
    record_items(
        items,
        options.plain_text,
        single && options.paste_with_new_line,
        single && options.standard_paste,
        Some(read),
    )
}

/// Preserve ordinary single/multi copy formatting while taking every image
/// from a checked descriptor. Under test Board::new is always private.
pub(crate) fn prepare_pinned_records(
    items: &[ClipRecord],
    options: &crate::paste::PasteOptions,
    read: &PinnedImage<'_>,
) -> Result<(PreparedClipboard, i64), String> {
    for item in items {
        require_output_projection(item)?;
    }
    #[cfg(not(test))]
    if pasteboard_version().is_none() {
        return Err(UNSUPPORTED.get().into());
    }
    let payload = prepare_on_board(Board::new(), || pinned_items(items, options, read))?;
    let version = payload.macos.as_ref().ok_or(UNSUPPORTED.get())?.version;
    Ok((payload, version))
}

impl Prepared {
    pub(super) fn write_queue(&self, expected: i64, verify: impl Fn() -> Result<(),String>) -> Result<i64,String> {
        if self.version != expected {
            return Err(tr(
                "剪贴板已更新，本次操作已取消。",
                "The clipboard changed. The operation was cancelled.",
            )
            .into());
        }
        self.publish(verify)
    }

    pub(super) fn write(
        &self,
        expected_sequence: Option<u32>,
        verify: impl Fn() -> Result<(), String>,
    ) -> Result<(), String> {
        if expected_sequence.is_some_and(|value| value == 0 || value != self.version as u32) {
            return Err(tr(
                "选区复制后剪贴板已变化，已取消本次文本回贴。",
                "The clipboard changed after copying the selection. Paste back was cancelled.",
            )
            .into());
        }
        self.publish(verify).map(|_| ())
    }

    fn publish(&self, verify: impl Fn() -> Result<(),String>) -> Result<i64,String> {
        let parts: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .flat_map(|(index, item)| {
                item.iter()
                    .map(move |(kind, bytes)| WritePart::new(index, kind, bytes))
            })
            .collect();
        // The native array takes copies; its lifetime is restricted to this
        // thread. The guard runs after even a large image has been transferred.
        let batch = NativeBatch(unsafe { eaclip_write_build(parts.as_ptr(), parts.len()) });
        if batch.0.is_null() {
            return Err(tr(
                "无法准备 macOS 剪贴板数据。",
                "Could not prepare data for the macOS clipboard.",
            )
            .into());
        }
        verify()?;
        if self.board.0 == 0 && clipboard::is_headless() {
            return Err(tr(
                "无界面模式不写入系统剪贴板。",
                "Writing to the system clipboard is disabled in headless mode.",
            )
            .into());
        }
        let version = unsafe { eaclip_write_commit(self.board.0, self.version, batch.0) };
        match version {
            -2 => Err(tr(
                "剪贴板已更新，已取消复制。",
                "The clipboard changed. Copy was cancelled.",
            )
            .into()),
            ..=-1 => Err(tr(
                "无法写入 macOS 剪贴板。",
                "Could not write to the macOS clipboard.",
            )
            .into()),
            _ => {
                #[cfg(test)]
                for (index, path) in self.expected_files.iter().enumerate() {
                    let part = WritePart::new(index, FILE, path.as_bytes());
                    assert!(
                        unsafe { eaclip_write_test_matches(self.board.0, self.expected_files.len(), &part) },
                        "unexpected file URL at pasteboard position {index}"
                    );
                }
                #[cfg(not(test))]
                clipboard::mark_macos_self_write(version);
                Ok(version)
            }
        }
    }
}

/// Test the search commit guard without enabling the general pasteboard.
#[cfg(test)]
pub(crate) fn private_search_record(item: &ClipRecord) -> Result<(PreparedClipboard, i64), String> {
    require_output_projection(item)?;
    let board = Board::new();
    assert_ne!(board.0, 0);
    let version = board.version()?;
    let prepared = prepare_on_board(board, || records(std::slice::from_ref(item), false, false, false))?;
    Ok((prepared, version))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cf_html;

    include!("macos_clipboard_mixed_tests.rs");
    include!("macos_clipboard_peer_tests.rs");

    fn isolated(items: Vec<Item>) -> Prepared {
        let board = Board::new();
        let version = board
            .version()
            .expect("独立剪贴板测试需要 macOS 剪贴板服务");
        Prepared {
            board,
            version,
            items,
            expected_files: Vec::new(),
        }
    }

    fn expect(prepared: &Prepared, index: usize, kind: &CStr, bytes: &[u8]) {
        let part = WritePart::new(index, kind, bytes);
        assert!(
            unsafe { eaclip_write_test_matches(prepared.board.0, prepared.items.len(), &part) },
            "item {index}, type {kind:?}"
        );
    }

    fn record(kind: ClipKind, text: &str) -> ClipRecord {
        let mut record = ClipRecord::new_text(text, "fixture");
        record.kind = kind;
        record
    }

    #[test]
    fn macos_device_sync_private_board_rechecks_versions_revocation_and_feedback_marker() {
        let body = "  另一台电脑复制的文字\r\n";
        let mut board = isolated(vec![vec![(TEXT, body.as_bytes().to_vec())]]);
        let version = board.write_queue(board.version, || Ok(())).unwrap();
        expect(&board, 0, TEXT, body.as_bytes());
        expect(&board, 0, c"cc.alinko.eaclip.internal", b"1");
        board.version = version;
        let mut bytes = Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(4, 3).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let png = bytes.into_inner();
        board.items = vec![image_bytes_item(png.clone(), false).unwrap()];
        assert!(board.write_queue(version + (1_i64 << 32), || panic!()).is_err());
        assert!(board.write_queue(version, || Err("revoked".into())).is_err());
        expect(&board, 0, TEXT, body.as_bytes());
        board.write_queue(version, || Ok(())).unwrap();
        expect(&board, 0, PNG, &png);
        expect(&board, 0, c"cc.alinko.eaclip.internal", b"1");
        assert!(board.write_queue(version, || Ok(())).is_err());
        expect(&board, 0, PNG, &png);
    }

    #[test]
    fn macos_text_action_paste_private_board_keeps_exact_plain_result() {
        let result = "  <b>原文</b>\n🧭\r\n end  ";
        let (payload, version) = prepare_reviewed_text(result).unwrap();
        let prepared = payload.macos.unwrap();
        assert_eq!(prepared.items.len(), 1);
        assert_eq!(prepared.items[0].len(), 1);
        assert!(prepared.write_queue(version + (1_i64 << 32), || panic!()).is_err());
        prepared.write_queue(version, || Ok(())).unwrap();
        expect(&prepared, 0, TEXT, result.as_bytes());
        expect(&prepared, 0, HTML, b"");
        expect(&prepared, 0, RTF, b"");
        assert!(prepare_reviewed_text("").is_err());
        assert!(prepare_reviewed_text("x\0y").is_err());
    }

    #[test]
    fn macos_history_text_private_board_writes_only_plain_unchanged_text() {
        let body = " 甲\r\n乙\n <>&🦀  ";
        let (payload, version) = prepare_history_text(body).unwrap();
        let prepared = payload.macos.unwrap();
        assert_eq!(prepared.items.len(), 1);
        assert_eq!(prepared.items[0].len(), 1);
        prepared.write_queue(version, || Ok(())).unwrap();
        expect(&prepared, 0, TEXT, body.as_bytes());
        for kind in [HTML, RTF, FILE, PNG, GIF] {
            expect(&prepared, 0, kind, &[]);
        }
        assert!(prepare_history_text("").is_err());
        assert!(prepare_history_text("a\0b").is_err());
        let long = "z".repeat(crate::text_actions::macos::LIMIT + 1);
        assert!(prepare_reviewed_text(&long).is_err());
        assert!(prepare_history_text(&long).is_ok());
    }

    #[test]
    fn macos_history_order_private_board_publishes_the_chosen_chronology() {
        use crate::host::MacHistoryOrder::*;
        let early = record(ClipKind::TextClipItem, "early");
        let mut later = record(ClipKind::HtmlClipItem, "later");
        later.create_time = early.create_time + chrono::Duration::seconds(30);
        later.html_data = Some("<b>later</b>".into());
        later.is_top = true;
        for (order, text) in [(OldestFirst, b"early\r\nlater"), (NewestFirst, b"later\r\nearly")] {
            let rows = order.arrange(vec![later.clone(), early.clone()]).unwrap();
            let (payload, version) = prepare_pinned_records(
                &rows, &Default::default(), &|_| panic!("no images expected")
            ).unwrap();
            let prepared = payload.macos.unwrap();
            prepared.write_queue(version, || Ok(())).unwrap();
            expect(&prepared, 0, TEXT, text);
        }
    }

    #[test]
    fn macos_list_paste_private_board_respects_plain_and_multi_copy_formats() {
        let mut html = record(ClipKind::HtmlClipItem, "one");
        html.html_data = Some("<b>one</b>".into());
        let rows = [html, record(ClipKind::TextClipItem, "two")];
        for count in 1..=2 {
            let opts = crate::paste::PasteOptions {
                plain_text: count == 1,
                paste_with_new_line: true,
                ..Default::default()
            };
            let (payload, version) =
                prepare_pinned_records(&rows[..count], &opts, &|_| panic!("no image expected"))
                    .unwrap();
            let prepared = payload.macos.unwrap();
            prepared.write_queue(version, || Ok(())).unwrap();
            if count == 1 {
                expect(&prepared, 0, TEXT, b"one\r\n");
                expect(&prepared, 0, HTML, &[]);
                expect(&prepared, 0, RTF, &[]);
            } else {
                expect(&prepared, 0, TEXT, b"one\r\ntwo");
                expect(
                    &prepared,
                    0,
                    HTML,
                    b"<b>one</b><br><span style=\"white-space:pre-wrap\">two</span>",
                );
            }
        }
    }

    #[test]
    fn macos_fifo_private_board_follows_own_write_but_never_overwrites_a_new_copy() {
        let mut prepared = isolated(vec![vec![(TEXT, b"first".to_vec())]]);
        assert!(prepared.write_queue(prepared.version + (1i64 << 32), || Ok(())).is_err());
        assert!(prepared.write_queue(prepared.version, || Err("cancelled".into())).is_err());
        assert_eq!(prepared.board.version().unwrap(), prepared.version);
        let first = prepared.write_queue(prepared.version, || Ok(())).unwrap();
        assert_eq!(prepared.board.version().unwrap(), first);
        expect(&prepared,0,TEXT,b"first");
        prepared.version = first;
        prepared.items[0][0].1 = b"external".to_vec();
        prepared.write(None, || Ok(())).unwrap();
        prepared.items[0][0].1 = b"second".to_vec();
        assert!(prepared.write_queue(first, || Ok(())).is_err());
        expect(&prepared,0,TEXT,b"external");
    }

    #[test]
    fn private_text_preserves_unicode_and_refuses_cancelled_or_stale_writes() {
        let text = "  测试 🦀\r\n";
        let mut prepared = isolated(vec![vec![(TEXT, text.as_bytes().to_vec())]]);
        assert!(prepared.write(None, || Err("cancelled".into())).is_err());
        assert!(prepared.write(Some(0), || Ok(())).is_err());
        assert_eq!(prepared.board.version().unwrap(), prepared.version);
        prepared.write(None, || Ok(())).unwrap();
        let written = prepared.board.version().unwrap();
        prepared.items[0][0].1 = b"stale".to_vec();
        assert!(prepared.write(None, || Ok(())).is_err());
        assert_eq!(prepared.board.version().unwrap(), written);
        expect(&prepared, 0, TEXT, text.as_bytes());
        expect(&prepared, 0, c"cc.alinko.eaclip.internal", b"1");
    }

    #[test]
    fn html_is_a_fragment_and_plain_mode_removes_it() {
        let mut html = record(ClipKind::HtmlClipItem, "绿色");
        let fragment = "<b>绿色</b>";
        let rtf = clipboard::macos_rich::to_rtf(fragment).unwrap();
        html.html_data = Some(cf_html::build_clipboard_html(
            fragment,
            Some("https://example.org/"),
        ));
        for plain in [false, true] {
            let prepared =
                isolated(records(std::slice::from_ref(&html), plain, false, false).unwrap());
            prepared.write(None, || Ok(())).unwrap();
            expect(&prepared, 0, TEXT, "绿色".as_bytes());
            expect(&prepared, 0, RTF, if plain { &[] } else { rtf.as_slice() });
            expect(
                &prepared,
                0,
                HTML,
                if plain { b"" } else { fragment.as_bytes() },
            );
        }
    }

    #[test]
    fn macos_table_css_private_pasteboard_writes_selected_html_and_rtf_only() {
        let mut row = record(ClipKind::HtmlClipItem, "甲\t123");
        row.html_data = Some(cf_html::build_clipboard_html(
            concat!(
                "<html><head><style>.xl1{color:red;background:#fed;font-weight:bold;",
                "background-image:url(https://resource.invalid/a)}</style></head>",
                "<body>secret<!--StartFragment--><table><tr><td class=xl1>甲</td>",
                "<td class=xl1 style='font-weight:normal'>123</td></tr></table>",
                "<!--EndFragment-->private</body></html>"
            ),
            Some("https://source.invalid/private"),
        ));
        let selected = concat!(
            "<table><tr><td style=\"background-color:#ffeedd;color:#ff0000;font-weight:bold;\">甲</td>",
            "<td style=\"background-color:#ffeedd;color:#ff0000;font-weight:normal;\">123</td></tr></table>"
        );
        let rtf = clipboard::macos_rich::to_rtf(selected).unwrap();
        let (body, styles) = clipboard::macos_rich::from_rtf(&rtf).unwrap();
        assert_eq!(body, "甲\t123");
        assert!(styles.contains("<b>甲</b>") && styles.contains("background-color:#ffeedd"));
        for plain in [false,true] {
            let prepared = isolated(records(std::slice::from_ref(&row),plain,false,false).unwrap());
            prepared.write_queue(prepared.version, || Ok(())).unwrap();
            expect(&prepared,0,TEXT,body.as_bytes());
            expect(&prepared,0,HTML,if plain { &[] } else { selected.as_bytes() });
            expect(&prepared,0,RTF,if plain { &[] } else { rtf.as_slice() });
        }
    }

    #[test]
    fn macos_rich_wrapper_private_pasteboard_suppresses_hidden_content_in_every_representation() {
        let mut row = record(ClipKind::HtmlClipItem, "");
        let document = |css: &str| cf_html::build_clipboard_html(
            &format!("<html><head><style>{css}</style></head><body>outside<!--StartFragment-->\
                <div><span class=shown>公开</span><span class=hidden>内部</span></div>\
                <!--EndFragment-->outside</body></html>"), None,
        );
        row.html_data = Some(document(".shown{color:#08c}.hidden{display:none}"));
        let html = clipboard::macos_rich::output_fragment(row.html_data.as_deref().unwrap()).unwrap();
        assert!(html.contains("#0088cc") && !html.contains("内部") && !html.contains("outside"));
        let rtf = clipboard::macos_rich::to_rtf(&html).unwrap();
        assert_eq!(clipboard::macos_rich::from_rtf(&rtf).unwrap().0, "公开");
        for body in [None, Some("公开".to_owned())] {
            row.body_text = body;
            let board = isolated(records(std::slice::from_ref(&row), false, false, false).unwrap());
            board.write_queue(board.version, || Ok(())).unwrap();
            expect(&board, 0, TEXT, "公开".as_bytes());
            expect(&board, 0, HTML, html.as_bytes());
            expect(&board, 0, RTF, &rtf);
        }

        row.html_data = Some(document("div .hidden{display:none}"));
        let board = isolated(records(std::slice::from_ref(&row), false, false, false).unwrap());
        board.write_queue(board.version, || Ok(())).unwrap();
        expect(&board, 0, TEXT, "公开".as_bytes());
        expect(&board, 0, HTML, b"");
        expect(&board, 0, RTF, b"");
        row.body_text = None;
        assert!(records(&[row], false, false, false).is_err());
    }

    #[test]
    fn macos_rich_cells_private_pasteboard_keeps_column_positions_with_or_without_plain_text() {
        let table = "<table><tr><td></td><td>甲</td><td></td><td>乙</td><td></td></tr></table>";
        let expected = "\t甲\t\t乙\t";
        let rtf = clipboard::macos_rich::to_rtf(table).unwrap();
        assert_eq!(clipboard::macos_rich::from_rtf(&rtf).unwrap().0, expected);
        for plain in [false, true] {
            for body in [None, Some(expected.to_owned())] {
                let mut row = record(ClipKind::HtmlClipItem, "");
                row.body_text = body;
                row.html_data = Some(cf_html::build_clipboard_html(table, None));
                let prepared = isolated(records(&[row], plain, false, false).unwrap());
                prepared.write_queue(prepared.version, || Ok(())).unwrap();
                expect(&prepared, 0, TEXT, expected.as_bytes());
                expect(&prepared, 0, HTML, if plain { &[] } else { table.as_bytes() });
                expect(&prepared, 0, RTF, if plain { &[] } else { rtf.as_slice() });
            }
        }
    }

    #[test]
    fn macos_table_css_private_pasteboard_hidden_cells_never_supply_missing_body() {
        let mut row = record(ClipKind::HtmlClipItem, "");
        row.body_text = None;
        let document = |class: &str| cf_html::build_clipboard_html(
            &format!("<html><head><style>.off{{display:none}}</style></head><body>\
                <table class='{class}'><tr><td>visible</td><td class=off>secret</td></tr></table>\
                </body></html>"),None);
        row.html_data = Some(document(""));
        for plain in [true,false] {
            let prepared = isolated(records(std::slice::from_ref(&row),plain,false,false).unwrap());
            prepared.write_queue(prepared.version, || Ok(())).unwrap();
            expect(&prepared,0,TEXT,b"visible");
            let table = "<table><tr><td>visible</td></tr></table>";
            let rtf = clipboard::macos_rich::to_rtf(table).unwrap();
            expect(&prepared,0,HTML,if plain { &[] } else { table.as_bytes() });
            expect(&prepared,0,RTF,if plain { &[] } else { rtf.as_slice() });
        }
        row.html_data = Some(document("off"));
        for plain in [true,false] {
            assert!(records(std::slice::from_ref(&row),plain,false,false).is_err());
        }
        row.body_text = Some("explicit".into());
        let prepared = isolated(records(&[row],false,false,false).unwrap());
        prepared.write_queue(prepared.version, || Ok(())).unwrap();
        expect(&prepared,0,TEXT,b"explicit");
        expect(&prepared,0,HTML,b"");
        expect(&prepared,0,RTF,b"");
    }

    #[test]
    fn macos_private_pasteboard_rtf_and_legacy_html_without_body() {
        let source = br"{\rtf1\ansi{\b bold}\line \u20013?\u25991?{\*\hidden secret}}";
        let (text, fragment) = clipboard::macos_rich::from_rtf(source).unwrap();
        assert_eq!(text, "bold\n中文");
        let mut item = record(ClipKind::HtmlClipItem, "");
        item.html_data = Some(cf_html::build_clipboard_html(&fragment, None));
        item.body_text = None;
        let prepared = isolated(records(std::slice::from_ref(&item), false, false, false).unwrap());
        prepared.write(None, || Ok(())).unwrap();
        expect(&prepared, 0, TEXT, text.as_bytes());
        expect(&prepared, 0, HTML, fragment.as_bytes());
        let rtf = clipboard::macos_rich::to_rtf(&fragment).unwrap();
        expect(&prepared, 0, RTF, &rtf);
        assert_eq!(
            clipboard::macos_rich::from_rtf(&rtf).unwrap(),
            (text, fragment)
        );

        let plain = isolated(records(&[item], true, true, false).unwrap());
        plain.write(None, || Ok(())).unwrap();
        expect(&plain, 0, TEXT, "bold\n中文\r\n".as_bytes());
        expect(&plain, 0, HTML, &[]);
        expect(&plain, 0, RTF, &[]);
    }

    #[test]
    fn files_use_individual_urls_and_mixed_items_remain_available() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().canonicalize().unwrap();
        let file = folder.join("附件 #1%.txt");
        let image = folder.join("test.png");
        std::fs::write(&file, b"local").unwrap();
        image::RgbaImage::new(1, 1).save(&image).unwrap();
        let mut files = record(ClipKind::FileClipItem, "");
        files.file_paths = vec![
            file.display().to_string(),
            folder.display().to_string(),
            file.display().to_string(),
        ];
        let mut picture = record(ClipKind::ImageClipItem, "");
        picture.image_path = Some(image.display().to_string());
        let mut html = record(ClipKind::QQRichTextItem, "rich");
        html.html_data = Some("<b>rich</b>".into());
        let items = [
            files,
            record(ClipKind::TextClipItem, "a < b"),
            picture,
            html,
        ];
        let prepared = isolated(records(&items, false, false, false).unwrap());
        prepared.write(None, || Ok(())).unwrap();
        expect(&prepared, 0, FILE, file.to_str().unwrap().as_bytes());
        expect(&prepared, 1, FILE, folder.to_str().unwrap().as_bytes());
        expect(&prepared, 2, TEXT, b"a < b\r\nrich");
        expect(
            &prepared,
            2,
            HTML,
            b"<span style=\"white-space:pre-wrap\">a &lt; b</span><br><b>rich</b>",
        );
        expect(&prepared, 3, PNG, &std::fs::read(image).unwrap());
    }

    #[test]
    fn jpeg_and_bmp_keep_original_bytes_and_offer_png() {
        let root = tempfile::tempdir().unwrap();
        for (name, kind) in [
            ("test.jpg", c"public.jpeg"),
            ("test.bmp", c"com.microsoft.bmp"),
        ] {
            let path = root.path().canonicalize().unwrap().join(name);
            image::RgbImage::new(3, 2).save(&path).unwrap();
            let prepared = isolated(vec![image_item(&path, false).unwrap()]);
            prepared.write(None, || Ok(())).unwrap();
            expect(&prepared, 0, kind, &std::fs::read(&path).unwrap());
            let png = &prepared.items[0][1].1;
            expect(&prepared, 0, PNG, png);
            let image = clipboard_sync::validate_image(png).unwrap();
            assert_eq!((image.width, image.height), (3, 2));
        }
    }

    #[test]
    fn macos_hover_copy_uses_only_verified_original_bytes_and_refuses_board_changes() {
        let full = "示例🦀\n".repeat(1200).into_bytes();
        let digest = blake3::hash(&full);
        assert!(hover_items(b"edited".to_vec(),false,digest).is_err());
        let prepared = isolated(hover_items(full.clone(),false,digest).unwrap());
        assert_eq!(prepared.items[0].len(),1);
        prepared.write(None, || Ok(())).unwrap();
        expect(&prepared,0,TEXT,&full);
        expect(&prepared,0,HTML,&[]);
        assert!(prepared.write(None, || Ok(())).is_err());

        let mut png = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(3,2,image::Rgba([12,34,56,200]))
            .write_to(&mut png,image::ImageFormat::Png).unwrap();
        let png = png.into_inner();
        let digest = blake3::hash(&png);
        let copy = isolated(hover_items(png.clone(),true,digest).unwrap());
        assert!(hover_items(full,true,digest).is_err());
        copy.write(None, || Ok(())).unwrap();
        expect(&copy,0,PNG,&png);
    }

    #[test]
    fn macos_copy_as_gif_only_writes_a_complete_image_to_the_original_board() {
        let mut input = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(3, 2, image::Rgba([30, 60, 90, 255]))
            .write_to(&mut input, image::ImageFormat::Png)
            .unwrap();
        let input = input.into_inner();
        let prepared = prepare_on_board(Board::new(), || gif_snapshot_items(input.clone()))
            .unwrap()
            .macos
            .unwrap();
        let gif = prepared.items[0][0].1.clone();
        assert_eq!(image::guess_format(&gif).unwrap(), image::ImageFormat::Gif);
        prepared.write(None, || Ok(())).unwrap();
        expect(&prepared, 0, GIF, &gif);
        expect(&prepared, 0, PNG, &[]);
        expect(&prepared, 0, FILE, &[]);
        assert!(prepared.write(None, || Ok(())).is_err());
        expect(&prepared, 0, GIF, &gif);
        let scope = prepared.board.0;
        let current = prepared.board.version().unwrap();
        let delayed = prepare_on_board(prepared.board, || {
            // Simulate another copy while the image is loading.
            let text = WritePart::new(0, TEXT, b"newer");
            let batch = NativeBatch(unsafe { eaclip_write_build(&text, 1) });
            assert!(!batch.0.is_null());
            assert!(unsafe { eaclip_write_commit(scope, current, batch.0) } >= 0);
            gif_snapshot_items(input)
        })
        .unwrap()
        .macos
        .unwrap();
        assert!(delayed.write(None, || Ok(())).is_err());
        expect(&delayed, 0, TEXT, b"newer");
    }

    #[test]
    fn gif_keeps_all_frames_without_a_flattened_alternative() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap().join("animation.gif");
        let mut bytes = Vec::new();
        {
            let mut gif = image::codecs::gif::GifEncoder::new(&mut bytes);
            for red in [0, 255] {
                let frame = image::RgbaImage::from_pixel(2, 2, image::Rgba([red, 0, 0, 255]));
                gif.encode_frame(image::Frame::new(frame)).unwrap();
            }
        }
        std::fs::write(&path, &bytes).unwrap();
        let prepared = isolated(vec![image_item(&path, true).unwrap()]);
        prepared.write(None, || Ok(())).unwrap();
        expect(&prepared, 0, GIF, &bytes);
        expect(&prepared, 0, PNG, &[]);
    }

    #[test]
    fn malformed_missing_or_unsupported_items_cannot_replace_prior_data() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap().join("bad.png");
        std::fs::write(&path, b"\x89PNG\r\n\x1a\n").unwrap();
        assert!(image_item(&path, false).is_err());
        assert!(records(&[record(ClipKind::FileClipItem, "")], true, false, false).is_err());
        assert!(records(
            &[record(ClipKind::StepClipItem, "private")],
            false,
            false,
            false
        )
        .is_err());
        let mut prepared = isolated(vec![vec![(TEXT, b"kept".to_vec())]]);
        prepared.write(None, || Ok(())).unwrap();
        prepared.version = prepared.board.version().unwrap();
        prepared.items.push(vec![(PNG, Vec::new())]);
        assert!(prepared.write(None, || Ok(())).is_err());
        assert_eq!(prepared.board.version().unwrap(), prepared.version);
        prepared.items.pop();
        expect(&prepared, 0, TEXT, b"kept");
    }
}
