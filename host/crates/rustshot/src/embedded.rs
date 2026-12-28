//! 单次工作进程入口。外层应用先分派 WORKER_ARG，每次会话使用独立的进程与 GPUI 生命周期。
use crate::Result;
use std::sync::atomic::{AtomicBool, Ordering};

pub const WORKER_ARG: &str = "--raishot-worker";
static RECORD_AFTER_SELECTION: AtomicBool = AtomicBool::new(false);

pub(crate) fn record_intent_pending() -> bool {
    RECORD_AFTER_SELECTION.load(Ordering::Acquire)
}

pub(crate) fn take_record_intent() -> bool {
    RECORD_AFTER_SELECTION.swap(false, Ordering::AcqRel)
}

/// 不初始化窗口、托盘或用户配置，供打包时核验工作进程。
pub fn check() -> Result<()> {
    ocr_recipe().map(|_| ())
}

/// Keep the process MTA alive across the language probe and all background
/// jobs. Between calls, no worker thread necessarily owns a WinRT apartment.
pub struct HistoryOcr(windows::Win32::System::Com::CO_MTA_USAGE_COOKIE);

// SAFETY: this is only a process-wide MTA reference. The opaque cookie is
// never dereferenced or shared with recognition. Any thread may release it.
unsafe impl Send for HistoryOcr {}
unsafe impl Sync for HistoryOcr {}

impl HistoryOcr {
    pub fn start() -> Option<Self> {
        use windows::Win32::System::Com::CoIncrementMTAUsage;
        // SAFETY: Drop balances each successful increment exactly once.
        let session = Self(unsafe { CoIncrementMTAUsage() }.ok()?);
        crate::recognition::windows_ocr_available().then_some(session)
    }

    pub fn recognize(&self, bytes: &[u8]) -> Result<String> {
        recognize_history_image(bytes)
    }
}

impl Drop for HistoryOcr {
    fn drop(&mut self) {
        use windows::Win32::System::Com::CoDecrementMTAUsage;
        // SAFETY: the cookie came from CoIncrementMTAUsage and is still owned.
        let _ = unsafe { CoDecrementMTAUsage(self.0) };
    }
}

/// Local Windows OCR only. An unsupported format or size is a stable negative
/// for this index version. Decoder and engine errors remain retryable.
fn recognize_history_image(bytes: &[u8]) -> Result<String> {
    use image::ImageFormat::{Bmp, Gif, Jpeg, Png, Tiff, WebP};
    let format = image::guess_format(bytes)?;
    if !matches!(format, Png | Jpeg | Gif | Bmp | WebP | Tiff) {
        return Ok(String::new());
    }
    let (w, h) =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), format).into_dimensions()?;
    if !history_image_fits(w, h) {
        return Ok(String::new());
    }
    let mut image = crate::image_decode::decode_bytes_with_budget(bytes, 4_000_000 * 4)?.image;
    // WinRT can return no words at all for a single tightly cropped line.
    // Add a white margin without resampling the original glyphs.
    let width = image.width.max(48);
    let height = image.height.max(48);
    if (width, height) != (image.width, image.height) {
        let mut padded = vec![255; (width * height * 4) as usize];
        let x = (width - image.width) / 2;
        let y = (height - image.height) / 2;
        for (i, row) in image
            .bgra
            .chunks_exact(image.width as usize * 4)
            .enumerate()
        {
            let start = ((y as usize + i) * width as usize + x as usize) * 4;
            padded[start..start + row.len()].copy_from_slice(row);
        }
        image.bgra = padded;
        image.width = width;
        image.height = height;
    }
    Ok(crate::recognition::recognize_windows(image)?.text)
}

fn history_image_fits(width: u32, height: u32) -> bool {
    (1..=4096).contains(&width)
        && (1..=4096).contains(&height)
        && u64::from(width) * u64::from(height) <= 4_000_000
}

pub(crate) fn ocr_recipe() -> Result<u32> {
    let action = crate::quick_action::builtin_action("ocr-copy").ok_or("缺少文字识别动作")?;
    Ok(action.recipe.pack()?)
}

/// 参数不含程序名和 WORKER_ARG。只接受明确的会话任务，未知参数绝不回退为桌面采集。
pub fn run(args: &[String]) -> Result<()> {
    if args == ["--check"] {
        return check();
    }
    crate::install_worker_diagnostics();
    crate::finish_launch_feedback();
    crate::trace_worker_entry();
    if args.len() == 5 && args[0] == "--capture-standby" {
        return crate::run_capture_standby(args);
    }
    if crate::run_file_launch(args)? {
        return Ok(());
    }
    match args {
        [action] => match action.as_str() {
            "--capture" | "--region" => crate::run_gpui(false, false, false),
            "--fullscreen" => crate::run_gpui(true, false, false),
            "--all-screens" => crate::run_gpui(false, true, false),
            "--record" => {
                RECORD_AFTER_SELECTION.store(true, Ordering::Release);
                crate::run_gpui(false, false, false)
            }
            "--ocr" => crate::run_gpui_quick(false, false, false, ocr_recipe()?),
            "--history" => crate::embedded_resident::request_page("gallery").map_err(Into::into),
            "--settings" => crate::embedded_resident::request_page("settings").map_err(Into::into),
            "--pin-workspace" => crate::embedded_resident::request_page("pins").map_err(Into::into),
            "--pin-file" | "--pin-restore" | "--pin-session-restore" => crate::run_pin(action),
            _ => Err("未知截图操作".into()),
        },
        [command, page, name]
            if command == "--settings"
                && page == "--page"
                && matches!(name.as_str(), "pins" | "history" | "settings" | "help") =>
        {
            crate::embedded_resident::request_page(name).map_err(Into::into)
        }
        [command, flag, value]
            if flag == "--quick"
                && matches!(
                    command.as_str(),
                    "--region" | "--fullscreen" | "--all-screens"
                ) =>
        {
            let recipe =
                crate::quick_action::QuickRecipe::parse_code(value)?.ok_or("缺少快捷动作")?;
            crate::run_gpui_quick(
                command == "--fullscreen",
                command == "--all-screens",
                false,
                recipe.pack()?,
            )
        }
        [command, id] if command == "--pin-record" && crate::pin_workspace::valid_pin_id(id) => {
            crate::run_pin_record(id)
        }
        _ => Err("截图参数无效".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_ocr_keeps_strips_and_bounds_both_dimensions_and_area() {
        assert!(history_image_fits(200, 24));
        assert!(history_image_fits(2000, 2000));
        assert!(!history_image_fits(2000, 2001));
        assert!(!history_image_fits(4097, 10));
        assert!(!history_image_fits(0, 32));
        assert!(!history_image_fits(u32::MAX, u32::MAX));
    }

    #[test]
    fn record_only_after_one_completed_selection() {
        assert!(!take_record_intent());
        RECORD_AFTER_SELECTION.store(true, Ordering::Release);
        assert!(take_record_intent());
        assert!(!take_record_intent());
    }

    #[test]
    fn region_ocr_uses_builtin_recipe() {
        let recipe = crate::quick_action::QuickRecipe::unpack(ocr_recipe().unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(recipe.source, crate::quick_action::Source::Region);
        assert_eq!(
            recipe.steps_iter().collect::<Vec<_>>(),
            [crate::quick_action::Step::OcrCopy]
        );
    }
}
