//! Snapshot ownership before potentially slow file I/O. Only owned Rust bytes
//! and the change count travel from preparation to the host's commit thread.
use super::{clipboard, require_output_projection, ClipKind, ClipRecord, PreparedClipboard};
use crate::{clipboard_sync, storage_core::resources};
use std::path::Path;

pub(super) const UNSUPPORTED: &str = "macOS 目前只支持复制纯文本和静态 PNG 图片。";

unsafe extern "C" {
    fn eaclip_write_version(scope: u64) -> i64;
    fn eaclip_write_data(scope: u64, expected: i64, png: bool, bytes: *const u8, len: usize)
        -> i64;
    #[cfg(test)]
    fn eaclip_write_test_matches(scope: u64, png: bool, bytes: *const u8, len: usize) -> bool;
    #[cfg(test)]
    fn eaclip_write_test_release(scope: u64);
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
        (version >= 0)
            .then_some(version)
            .ok_or_else(|| "无法连接到 macOS 剪贴板服务。".into())
    }
}

#[cfg(test)]
impl Drop for Board {
    fn drop(&mut self) {
        unsafe { eaclip_write_test_release(self.0) };
    }
}

enum Data {
    Text(String),
    Png(Vec<u8>),
}

pub(super) struct Prepared {
    board: Board,
    version: i64,
    data: Data,
}

fn prepare(build: impl FnOnce() -> Result<Data, String>) -> Result<PreparedClipboard, String> {
    if clipboard::is_headless() {
        return Ok(PreparedClipboard::default());
    }
    let board = Board::new();
    let version = board.version()?;
    let data = build()?;
    if matches!(&data, Data::Text(text) if text.is_empty()) {
        return Err("没有可复制的文字。".into());
    }
    Ok(PreparedClipboard {
        macos: Some(Prepared {
            board,
            version,
            data,
        }),
    })
}

pub(super) fn prepare_text(text: &str) -> Result<PreparedClipboard, String> {
    prepare(|| Ok(Data::Text(text.to_owned())))
}

fn read_png(path: &Path) -> Result<Data, String> {
    let bytes = resources::read_local_file_bounded(path, clipboard_sync::MAX_IMAGE_BYTES as u64)?;
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") || !bytes.ends_with(b"\0\0\0\0IEND\xae\x42\x60\x82")
    {
        return Err(UNSUPPORTED.into());
    }
    // Reject animated, truncated, oversized and undecodable PNGs before
    // claiming the pasteboard. Preserve the original encoded image.
    clipboard_sync::validate_image(&bytes)?;
    Ok(Data::Png(bytes))
}

pub(super) fn prepare_record(
    item: &ClipRecord,
    plain_only: bool,
    new_line: bool,
    standard: bool,
) -> Result<PreparedClipboard, String> {
    require_output_projection(item)?;
    let text = || {
        clipboard::set_to_data_object_unicode(item, new_line, standard)
            .map(Data::Text)
            .ok_or_else(|| UNSUPPORTED.into())
    };
    match item.kind {
        ClipKind::ImageClipItem => {
            let path = item.image_path.as_deref().ok_or("找不到图片。")?;
            prepare(|| read_png(Path::new(path)))
        }
        ClipKind::TextClipItem | ClipKind::LinkClipItem => prepare(text),
        ClipKind::HtmlClipItem | ClipKind::QQRichTextItem if plain_only => prepare(text),
        _ => Err(UNSUPPORTED.into()),
    }
}

impl Prepared {
    pub(super) fn write(
        &self,
        expected_sequence: Option<u32>,
        verify: impl Fn() -> Result<(), String>,
    ) -> Result<(), String> {
        if expected_sequence.is_some_and(|value| value == 0 || value != self.version as u32) {
            return Err("选区复制后剪贴板已变化，已取消本次文本回贴。".into());
        }
        let (png, bytes) = match &self.data {
            Data::Text(text) => (false, text.as_bytes()),
            Data::Png(bytes) => (true, bytes.as_slice()),
        };
        verify()?;
        if self.board.0 == 0 && clipboard::is_headless() {
            return Err("无界面模式不写入系统剪贴板。".into());
        }
        // The native call copies the bytes and compares the full 64-bit
        // version immediately before taking ownership. Never retry on change.
        let version = unsafe {
            eaclip_write_data(self.board.0, self.version, png, bytes.as_ptr(), bytes.len())
        };
        match version {
            -2 => Err("剪贴板已更新，已取消复制。".into()),
            ..=-1 => Err("无法写入 macOS 剪贴板。".into()),
            _ => {
                #[cfg(not(test))]
                clipboard::mark_macos_self_write(version);
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn isolated(data: Data) -> Prepared {
        let board = Board::new();
        let version = board
            .version()
            .expect("独立剪贴板测试需要 macOS 剪贴板服务");
        Prepared {
            board,
            version,
            data,
        }
    }

    #[test]
    fn private_text_preserves_unicode_and_refuses_cancelled_or_stale_writes() {
        let text = "  测试 🦀\r\n";
        let mut prepared = isolated(Data::Text(text.into()));
        assert!(prepared.write(None, || Err("cancelled".into())).is_err());
        assert!(prepared.write(Some(0), || Ok(())).is_err());
        assert_eq!(prepared.board.version().unwrap(), prepared.version);
        prepared.write(None, || Ok(())).unwrap();
        let written = prepared.board.version().unwrap();
        prepared.data = Data::Text("stale".into());
        assert!(prepared.write(None, || Ok(())).is_err());
        assert_eq!(prepared.board.version().unwrap(), written);
        assert!(unsafe {
            eaclip_write_test_matches(prepared.board.0, false, text.as_ptr(), text.len())
        });
    }

    #[test]
    fn private_png_is_byte_exact_and_invalid_records_are_refused() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap().join("image.png");
        std::fs::write(&path, b"\x89PNG\r\n\x1a\n").unwrap();
        assert!(read_png(&path).is_err());
        image::RgbaImage::new(1, 1).save(&path).unwrap();
        let prepared = isolated(read_png(&path).unwrap());
        let png = std::fs::read(&path).unwrap();
        prepared.write(None, || Ok(())).unwrap();
        assert!(unsafe {
            eaclip_write_test_matches(prepared.board.0, true, png.as_ptr(), png.len())
        });
        let mut file = ClipRecord::new_text("unused", "fixture");
        file.kind = ClipKind::FileClipItem;
        assert!(prepare_record(&file, true, false, false).is_err());
    }
}
