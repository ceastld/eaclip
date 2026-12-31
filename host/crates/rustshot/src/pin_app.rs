//! 从托盘按需启动图片、剪贴板和关闭恢复，待机进程不加载 GPUI。
use crate::{
    capture::Image,
    geometry::ScreenRect,
    pin_view::{initial_pin_geometry, PinView},
    Result,
};
use gpui::{App, Application};
use std::{cell::RefCell, path::PathBuf, rc::Rc};
#[cfg(test)]
#[path = "pin_initial_position_tests.rs"]
mod initial_position_tests;

/// A single-pin worker reports errors only after GPUI returns. Keep the same
/// error slot alive through asynchronous native first-show so a failed worker
/// cannot silently exit successfully merely because the HWND was constructed.
pub(crate) struct PinStartupErrors(pub(crate) Rc<RefCell<Option<String>>>);
impl gpui::Global for PinStartupErrors {}

fn decode(bytes: &[u8]) -> Result<Image> {
    let fail = |error: &dyn std::fmt::Display| -> Box<dyn std::error::Error> {
        trf!(
            "无法解码剪贴板图片：{error}",
            "Can't decode the clipboard image: {error}"
        )
        .into()
    };
    crate::image_decode::decode_bytes(bytes)
        .map(|decoded| decoded.image)
        .map_err(|error| fail(&error))
}
enum ClipboardPin {
    Image(Image, Option<crate::export::ClipboardPlacement>),
    Text(crate::pin_text_source::TextSource),
}

/// GPUI 的文件剪贴板会把路径拼成文字；先识别真实 CF_HDROP，避免误建路径文字贴图。
fn clipboard_image_file() -> Result<Option<std::path::PathBuf>> {
    use windows::Win32::{
        System::{DataExchange::*, Ole::CF_HDROP},
        UI::Shell::{DragQueryFileW, HDROP},
    };
    if unsafe { IsClipboardFormatAvailable(u32::from(CF_HDROP.0)) }.is_err() {
        return Ok(None);
    }
    unsafe { OpenClipboard(None) }.map_err(|_| {
        tr!(
            "剪贴板正被其他程序占用，请重试",
            "Clipboard is busy; try again"
        )
    })?;
    struct ClipboardFiles;
    impl Drop for ClipboardFiles {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }
    let _clipboard = ClipboardFiles;
    let handle = HDROP(unsafe { GetClipboardData(u32::from(CF_HDROP.0)) }?.0);
    let count = unsafe { DragQueryFileW(handle, u32::MAX, None) };
    for index in 0..count {
        let length = unsafe { DragQueryFileW(handle, index, None) };
        if length == 0 || length > 32_767 {
            continue;
        }
        let mut name = vec![0_u16; length as usize + 1];
        if unsafe { DragQueryFileW(handle, index, Some(&mut name)) } != length {
            continue;
        }
        let path = std::path::PathBuf::from(String::from_utf16_lossy(&name[..length as usize]));
        if image::ImageFormat::from_path(&path).is_ok() {
            if let Some(path) = local_image_file(&path) {
                return Ok(Some(path));
            }
        }
    }
    Err(tr!(
        "剪贴板文件中没有可直接读取的本地图片",
        "Clipboard files contain no available local image"
    )
    .into())
}

/// 仅读取路径和属性；先跳过云端占位，再解析链接并检查真实目标，不能为贴图触发下载。
fn local_image_file(path: &std::path::Path) -> Option<std::path::PathBuf> {
    use windows::Win32::Storage::FileSystem::{
        GetFileAttributesW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_OFFLINE,
        FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    };
    let ready = |path: &std::path::Path| {
        let attributes =
            unsafe { GetFileAttributesW(&windows::core::HSTRING::from(path.as_os_str())) };
        attributes != u32::MAX
            && attributes
                & (FILE_ATTRIBUTE_DIRECTORY
                    | FILE_ATTRIBUTE_OFFLINE
                    | FILE_ATTRIBUTE_RECALL_ON_OPEN
                    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
                    .0
                == 0
    };
    if !ready(path) {
        return None;
    }
    let resolved = std::fs::canonicalize(path).ok()?;
    ready(&resolved).then_some(resolved)
}

/// 指针只选择显示器，不作为新贴图的左上角。这里和窗口首帧都用物理像素。
pub(crate) fn fresh_origin(
    image: (u32, u32),
    work: crate::pin_model::Placement,
    requested: Option<(i32, i32)>,
) -> (i32, i32) {
    fitted_placement(image, 1., work, requested).0
}

fn fitted_placement(
    image: (u32, u32),
    scale: f32,
    work: crate::pin_model::Placement,
    requested: Option<(i32, i32)>,
) -> ((i32, i32), f32) {
    let scale = scale.min(crate::pin_model::fit(image, work));
    let (_, zoom, (width, height)) = initial_pin_geometry(image, scale, work, false, None);
    let axis = |start: i32, span: u32, extent: u32, position: Option<i32>| {
        let room = span.saturating_sub(extent).min(i32::MAX as u32) as i32;
        position.map_or_else(
            || start.saturating_add(room / 2),
            |p| p.clamp(start, start.saturating_add(room)),
        )
    };
    let origin = (
        axis(work.x, work.width, width, requested.map(|p| p.0)),
        axis(work.y, work.height, height, requested.map(|p| p.1)),
    );
    (origin, zoom)
}

/// 允许记录跨屏；只有与所有现有显示器都无交集时才放弃原位置。
fn on_desktop((x, y): (i32, i32), (width, height): (u32, u32)) -> bool {
    use windows::Win32::{
        Foundation::RECT,
        Graphics::Gdi::{MonitorFromRect, MONITOR_DEFAULTTONULL},
    };
    let bounds = RECT {
        left: x,
        top: y,
        right: x.saturating_add(width.min(i32::MAX as u32) as i32),
        bottom: y.saturating_add(height.min(i32::MAX as u32) as i32),
    };
    !unsafe { MonitorFromRect(&bounds, MONITOR_DEFAULTTONULL) }.is_invalid()
}

/// 按首帧尺寸判断落点是否仍在屏幕上。原位截图尽量保持自然尺寸，缩小的贴图
/// 沿用复制时的倍率，长截图与直接贴图共用落点规则。
fn open_placed(
    image: Image,
    placement: crate::export::ClipboardPlacement,
    anchor: (i32, i32),
    cx: &mut App,
) -> Result<()> {
    use crate::export::ClipboardPlacement;
    let dimensions = (image.width, image.height);
    match placement {
        ClipboardPlacement::Exact { origin, scale } => {
            let exact = scale >= 0.999;
            let work = crate::pin_native::work_area(origin);
            let (_, _, displayed) = initial_pin_geometry(dimensions, scale, work, exact, None);
            let (origin, zoom) = if !on_desktop(origin, displayed) {
                let target = crate::pin_native::work_area(anchor);
                fitted_placement(dimensions, scale, target, None)
            } else if exact {
                return PinView::open_copied_capture(image, origin, cx).map(|_| ());
            } else {
                (origin, scale)
            };
            let state = crate::pin_model::PinState {
                zoom,
                shadow_enabled: false,
                ..Default::default()
            };
            PinView::open_state(image, origin, state, cx).map(|_| ())
        }
        ClipboardPlacement::Scroll { region, .. } => {
            let origin = if on_desktop((region.left, region.top), (region.width, region.height)) {
                crate::long_output::pin_origin(dimensions, Some(placement))
            } else {
                fresh_origin(dimensions, crate::pin_native::work_area(anchor), None)
            };
            PinView::open(image, origin, cx)
        }
    }
}

fn clipboard(cx: &mut App) -> Result<ClipboardPin> {
    if let Some((png, placement)) = crate::export::clipboard_png()? {
        return decode(&png).map(|image| ClipboardPin::Image(image, placement));
    }
    let item = cx.read_from_clipboard();
    if let Some(image) = item.as_ref().and_then(|item| {
        item.entries().iter().find_map(|e| {
            if let gpui::ClipboardEntry::Image(i) = e {
                Some(i)
            } else {
                None
            }
        })
    }) {
        return decode(image.bytes()).map(|image| ClipboardPin::Image(image, None));
    }
    if let Some(path) = clipboard_image_file()? {
        return crate::export::read_image(&path).map(|image| ClipboardPin::Image(image, None));
    }
    let item = item.ok_or(tr!(
        "剪贴板没有图片或文本",
        "Clipboard has no image or text"
    ))?;
    let text = item.text().filter(|t| !t.trim().is_empty()).ok_or(tr!(
        "剪贴板没有图片或文本",
        "Clipboard has no image or text"
    ))?;
    crate::pin_text_source::prepare(text).map(ClipboardPin::Text)
}
pub fn run(mode: &str) -> Result<()> {
    run_with(mode, Vec::new(), None, None)
}

enum PinPosition {
    At((i32, i32)),
    Preview(ScreenRect),
}

pub(crate) fn run_file(path: PathBuf, origin: Option<(i32, i32)>) -> Result<()> {
    run_with("--pin-file", vec![path], origin.map(PinPosition::At), None)
}

pub(crate) const PIN_SET_SIZE: std::ops::RangeInclusive<usize> = 2..=8;

pub(crate) fn run_files(paths: Vec<PathBuf>) -> Result<()> {
    run_with("--pin-files", paths, None, None)
}

/// 先整组读取，任何来源损坏或超出总预算都不打开部分贴图。
fn read_pin_set(paths: &[PathBuf], mut remaining: u64) -> Result<Vec<Image>> {
    use crate::image_decode::decode_path_with_foreground_budget_cancellable;
    if !PIN_SET_SIZE.contains(&paths.len()) {
        return Err(tr!("请选择 2 至 8 张图片", "Select 2 to 8 images").into());
    }
    let mut images = Vec::with_capacity(paths.len());
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let mut resident = 0;
    for path in paths {
        if remaining == 0 {
            return Err(tr!("贴图总像素超出限制", "Too many pixels for these pins").into());
        }
        crate::image_collection::ensure_local_file(path)?;
        let image =
            decode_path_with_foreground_budget_cancellable(path, remaining * 4, resident, &cancel)?
                .image;
        remaining = remaining
            .checked_sub(u64::from(image.width) * u64::from(image.height))
            .ok_or(tr!("贴图总像素超出限制", "Too many pixels for these pins"))?;
        resident += image.bgra.capacity() as u64;
        images.push(image);
    }
    Ok(images)
}

/// 横屏按行从左到右，竖屏优先向下展开。工作区和首帧坐标均为物理像素。
fn pin_cell(
    work: crate::pin_model::Placement,
    count: usize,
    index: usize,
) -> crate::pin_model::Placement {
    let wide = (count as f32).sqrt().ceil() as usize;
    let cols = if work.width >= work.height {
        wide
    } else {
        count.div_ceil(wide)
    };
    let rows = count.div_ceil(cols);
    let width = work.width / cols as u32;
    let height = work.height / rows as u32;
    crate::pin_model::Placement {
        x: work.x + (index % cols) as i32 * width as i32,
        y: work.y + (index / cols) as i32 * height as i32,
        width,
        height,
    }
}

fn open_pin_set(images: Vec<Image>, anchor: (i32, i32), cx: &mut App) -> Result<()> {
    let work = crate::pin_native::work_area(anchor);
    let count = images.len();
    for (index, image) in images.into_iter().enumerate() {
        let cell = pin_cell(work, count, index);
        let (origin, zoom) = fitted_placement((image.width, image.height), 1., cell, None);
        let state = crate::pin_model::PinState {
            zoom,
            ..Default::default()
        };
        PinView::open_state(image, origin, state, cx)?;
    }
    Ok(())
}

/// 图库沿用鼠标位置，悬停预览沿用点击时的图片矩形。
pub(crate) fn run_edit_file(path: PathBuf, preview: Option<ScreenRect>) -> Result<()> {
    run_with(
        "--pin-edit-file",
        vec![path],
        preview.map(PinPosition::Preview),
        None,
    )
}

fn preview_placement(
    image: (u32, u32),
    bounds: ScreenRect,
    work: crate::pin_model::Placement,
) -> ((i32, i32), crate::pin_model::PinState) {
    // 两轴在预览时分别取整。优先用长边还原倍率，避免极长图因短边取整而骤缩。
    let (w, h) = (image.0.max(1) as f32, image.1.max(1) as f32);
    let sx = bounds.width as f32 / w;
    let sy = bounds.height as f32 / h;
    let scale = if w >= h && (h * sx).round() as u32 == bounds.height {
        sx
    } else if h > w && (w * sy).round() as u32 == bounds.width {
        sy
    } else {
        sx.min(sy)
    };
    let (origin, zoom) = fitted_placement(image, scale, work, Some((bounds.left, bounds.top)));
    let state = crate::pin_model::PinState {
        zoom,
        topmost: true,
        ..Default::default()
    };
    (origin, state)
}

fn open_preview_editing(image: Image, bounds: ScreenRect, cx: &mut App) -> Result<()> {
    let work = crate::pin_native::work_area((bounds.left, bounds.top));
    let (origin, state) = preview_placement((image.width, image.height), bounds, work);
    let window = PinView::open_state(image, origin, state, cx)?;
    // 工具栏依赖实际窗口位置。首次呈现后立即展开，关闭或被工作区隐藏时不单独显示。
    cx.spawn(async move |cx| loop {
        let waiting = window.update(cx, |view, window, cx| {
            let probe = crate::pin_native::first_show_probe(crate::gpui_capture::hwnd(window));
            if probe.starting && !probe.aborted {
                return true;
            }
            if probe.first_show_ready && probe.visible && !view.chrome {
                view.perform(crate::pin_view::PinAction::Chrome, window, cx);
            }
            false
        });
        if !waiting.unwrap_or(false) {
            break;
        }
        cx.background_executor()
            .timer(std::time::Duration::from_millis(16))
            .await;
    })
    .detach();
    Ok(())
}

/// 编辑即贴出后展开工具栏，在贴图上原位标注；不另开编辑窗口。
pub(crate) fn open_editing(image: Image, origin: (i32, i32), cx: &mut App) -> Result<()> {
    let state = crate::pin_model::PinState {
        zoom: crate::pin_model::fit(
            (image.width, image.height),
            crate::pin_native::work_area(origin),
        ),
        ..Default::default()
    };
    let window = PinView::open_state(image, origin, state, cx)?;
    cx.spawn(async move |cx| {
        // 工具栏子窗按宿主的原生矩形定位，等贴图首次显示后再展开。
        cx.background_executor()
            .timer(std::time::Duration::from_millis(120))
            .await;
        let _ = window.update(cx, |view, window, cx| {
            if !view.chrome {
                view.perform(crate::pin_view::PinAction::Chrome, window, cx);
            }
        });
    })
    .detach();
    Ok(())
}

/// 编辑器仍以鼠标位置为窗口原点。
pub(crate) fn open_editing_at_cursor(image: Image, cx: &mut App) -> Result<()> {
    let mut cursor = windows::Win32::Foundation::POINT::default();
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut cursor) }?;
    open_editing(image, (cursor.x, cursor.y), cx)
}

pub(crate) fn run_clipboard(origin: Option<(i32, i32)>) -> Result<()> {
    run_with(
        "--pin-clipboard",
        Vec::new(),
        origin.map(PinPosition::At),
        None,
    )
}

/// 按工作区记录恢复指定贴图（主界面历史页“恢复贴图”）。
pub(crate) fn run_record(id: String) -> Result<()> {
    if !crate::pin_workspace::valid_pin_id(&id) {
        return Err("贴图记录标识无效".into());
    }
    run_with("--pin-record", Vec::new(), None, Some(id))
}

type DecodedPin = std::result::Result<Image, String>;

fn decode_pin_file(path: &std::path::Path) -> DecodedPin {
    crate::export::read_image(path).map_err(|e| e.to_string())
}

/// The clipboard worker already has a file when it starts. Decode it in
/// parallel with GPUI initialization, without blocking the UI on a join.
/// Keep the picker, live clipboard and multi-file budget on their own paths.
fn start_pin_decode(
    mode: &str,
    paths: &[PathBuf],
) -> Option<futures::channel::oneshot::Receiver<DecodedPin>> {
    let [path] = paths else { return None };
    if !matches!(mode, "--pin-file" | "--pin-edit-file") {
        return None;
    }
    let path = path.clone();
    let (sender, receiver) = futures::channel::oneshot::channel();
    std::thread::Builder::new()
        .name("pin-decode".into())
        .spawn(move || {
            let _ = sender.send(decode_pin_file(&path));
        })
        .ok()?;
    Some(receiver)
}

fn run_with(
    mode: &str,
    initial_paths: Vec<PathBuf>,
    position: Option<PinPosition>,
    record: Option<String>,
) -> Result<()> {
    let (requested_origin, preview) = match position {
        Some(PinPosition::At(origin)) => (Some(origin), None),
        Some(PinPosition::Preview(bounds)) => (None, Some(bounds)),
        None => (None, None),
    };
    if crate::smoke_tests::ENABLED && mode == "--pin-smoke" {
        if std::env::var("RUSTSHOT_PIN_SMOKE_CASE").as_deref() == Ok("menu") {
            std::env::set_var(
                "RUSTSHOT_DATA_DIR",
                crate::pin_menu_smoke::isolate_data_dir()?,
            );
        } else {
            std::env::set_var(
                "RUSTSHOT_DATA_DIR",
                std::env::current_dir()?.join(
                    match std::env::var("RUSTSHOT_PIN_SMOKE_CASE").as_deref() {
                        Ok("details") => "target/qa/pin-details/settings",
                        Ok("toolbar") => "target/qa/pin-toolbar/settings",
                        Ok("zoom") => "target/qa/pin-zoom/settings",
                        Ok("zoom_preferences") => "target/qa/pin-zoom-preferences/settings",
                        Ok("enlarged_export") => "target/qa/pin-enlarged-export/settings",
                        Ok("export_details") => "target/qa/pin-export-details/settings",
                        Ok("local_fill") => "target/qa/local-fill/settings",
                        Ok("text_contract") => "target/qa/text-contract/settings",
                        Ok("spotlight") => "target/qa/spotlight/pin-settings",
                        Ok("radius") => "target/qa/radius-handle/pin-settings",
                        Ok("parameter") => "target/qa/parameter/pin-settings",
                        Ok("highlight_parameter") => "target/qa/highlight-radius/pin-settings",
                        Ok("finish_text_parameter") => {
                            "target/qa/finish-text-parameter/pin-settings"
                        }
                        Ok("radius_bulk_parameter") => "target/qa/radius-bulk/pin-settings",
                        _ => "target/qa/pin/settings",
                    },
                ),
            );
        }
    }
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let pending_image = start_pin_decode(mode, &initial_paths);
    // “始终”档位让贴图宿主也预热 OCR；Owner 活到本进程 GPUI 退出，先让出首显。
    let preferences = crate::preferences::Preferences::load();
    let _ocr_warmup = (mode != "--pin-smoke"
        && preferences.ocr_warmup == crate::ppocr::WarmupMode::Always)
        .then(|| {
            crate::ppocr::start_cached_profile_warmup(
                preferences.ocr_profile,
                std::time::Duration::from_secs(1),
            )
        })
        .flatten();
    let errors = Rc::new(RefCell::new(None::<String>));
    let final_errors = errors.clone();
    let mode = mode.to_owned();
    Application::new()
        .with_assets(crate::toolbar_icons::IconAssets)
        .run(move |cx: &mut App| {
            crate::theme::install_with_preferences(cx, &preferences);
            if matches!(mode.as_str(), "--pin-file" | "--pin-edit-file" | "--pin-clipboard") {
                cx.set_global(PinStartupErrors(errors.clone()));
            }
            let mut cursor = windows::Win32::Foundation::POINT::default();
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut cursor);
            }
            let anchor = requested_origin.unwrap_or((cursor.x, cursor.y));
            let place_new = move |size| {
                fresh_origin(size, crate::pin_native::work_area(anchor), requested_origin)
            };
            if crate::smoke_tests::ENABLED && mode == "--pin-smoke" {
                *errors.borrow_mut() = Some("贴图专项未完成全部步骤".into());
                if matches!(
                    std::env::var("RUSTSHOT_PIN_SMOKE_CASE").as_deref(),
                    Ok("spotlight"
                        | "radius"
                        | "parameter"
                        | "highlight_parameter"
                        | "finish_text_parameter"
                        | "radius_bulk_parameter")
                ) {
                    crate::spotlight_smoke::schedule_pin(cx, errors);
                } else if std::env::var("RUSTSHOT_PIN_SMOKE_CASE").as_deref() == Ok("details") {
                    crate::pin_detail_smoke::schedule(cx, errors);
                } else if std::env::var("RUSTSHOT_PIN_SMOKE_CASE").as_deref() == Ok("toolbar") {
                    crate::pin_toolbar_smoke::schedule(cx, errors);
                } else if std::env::var("RUSTSHOT_PIN_SMOKE_CASE").as_deref() == Ok("interaction") {
                    crate::pin_interaction_smoke::schedule(cx, errors);
                } else if std::env::var("RUSTSHOT_PIN_SMOKE_CASE").as_deref() == Ok("menu") {
                    crate::pin_menu_smoke::schedule(cx, errors);
                } else if std::env::var("RUSTSHOT_PIN_SMOKE_CASE").as_deref() == Ok("zoom") {
                    crate::pin_zoom_smoke::schedule(cx, errors);
                } else if std::env::var("RUSTSHOT_PIN_SMOKE_CASE").as_deref()
                    == Ok("zoom_preferences")
                {
                    crate::pin_zoom_preferences_smoke::schedule(cx, errors);
                } else if std::env::var("RUSTSHOT_PIN_SMOKE_CASE").as_deref()
                    == Ok("enlarged_export")
                {
                    crate::pin_export_smoke::schedule(cx, errors);
                } else if std::env::var("RUSTSHOT_PIN_SMOKE_CASE").as_deref()
                    == Ok("export_details")
                {
                    crate::pin_export_detail_smoke::schedule(cx, errors);
                } else if std::env::var("RUSTSHOT_PIN_SMOKE_CASE").as_deref() == Ok("local_fill") {
                    crate::local_fill_smoke::schedule(cx, errors);
                } else if std::env::var("RUSTSHOT_PIN_SMOKE_CASE").as_deref() == Ok("text_contract")
                {
                    crate::text_contract_smoke::schedule(cx, errors);
                } else {
                    crate::pin_smoke::schedule(cx, errors);
                }
                return;
            }
            cx.on_window_closed(|cx| {
                if cx.windows().is_empty()
                    && !crate::pin_workspace_runtime::is_restoring(cx)
                    && !crate::pin_live_view::has_open_windows()
                {
                    cx.quit();
                }
            })
            .detach();
            if let Some(id) = record.as_deref().filter(|_| mode == "--pin-record") {
                if let Err(error) = crate::pin_workspace_runtime::restore_record(id, cx) {
                    *errors.borrow_mut() = Some(error.to_string());
                    cx.quit();
                }
                return;
            }
            if mode == "--pin-workspace" {
                // 托盘旧入口：转去主界面贴图页，本进程不留窗口。
                if let Err(error) = crate::pin_workspace_runtime::open_manager(None, cx) {
                    *errors.borrow_mut() = Some(error.to_string());
                }
                cx.quit();
                return;
            }
            if mode == "--pin-session-restore" {
                crate::pin_workspace_runtime::spawn_restore_active(cx);
                return;
            }
            if matches!(
                mode.as_str(),
                "--pin-file" | "--pin-edit-file" | "--pin-files"
            ) {
                let editing = mode == "--pin-edit-file";
                let multiple = mode == "--pin-files";
                let receiver = (initial_paths.is_empty() && !multiple).then(|| {
                    cx.prompt_for_paths(gpui::PathPromptOptions {
                        files: true,
                        directories: false,
                        multiple: false,
                        prompt: Some(tr!("选择要贴图的图片", "Choose an image to pin").into()),
                    })
                });
                cx.spawn(async move |cx| {
                    let result: std::result::Result<(), String> = async {
                        if multiple {
                            let images = cx
                                .background_executor()
                                .spawn(async move {
                                    read_pin_set(
                                        &initial_paths,
                                        crate::image_decode::MAX_DECODE_PIXELS,
                                    )
                                    .map_err(|e| e.to_string())
                                })
                                .await?;
                            return cx
                                .update(|cx| open_pin_set(images, anchor, cx))
                                .map_err(|e| e.to_string())?
                                .map_err(|e| e.to_string());
                        }
                        let chosen = if let Some(path) = initial_paths.into_iter().next() {
                            Some(path)
                        } else {
                            receiver
                                .ok_or("文件选择任务缺失")?
                                .await
                                .map_err(|e| e.to_string())?
                                .map_err(|e| e.to_string())?
                                .and_then(|p| p.into_iter().next())
                        };
                        if let Some(path) = chosen {
                            let image = if let Some(pending) = pending_image {
                                pending.await.map_err(|_| {
                                    tr!("贴图解码已中断", "Pin image decoding was interrupted")
                                })??
                            } else {
                                // File picker, or an OS thread could not be started.
                                cx.background_executor()
                                    .spawn(async move { decode_pin_file(&path) })
                                    .await?
                            };
                            cx.update(|cx| {
                                if let Some(bounds) = preview {
                                    open_preview_editing(image, bounds, cx)
                                } else if editing {
                                    open_editing(image, anchor, cx)
                                } else {
                                    let origin = place_new((image.width, image.height));
                                    PinView::open(image, origin, cx)
                                }
                            })
                            .map_err(|e| e.to_string())?
                            .map_err(|e| e.to_string())?;
                        } else {
                            cx.update(|cx| cx.quit()).map_err(|e| e.to_string())?;
                        }
                        Ok(())
                    }
                    .await;
                    if let Err(e) = result {
                        *errors.borrow_mut() = Some(e);
                        let _ = cx.update(|cx| cx.quit());
                    }
                })
                .detach();
            } else {
                let result = (|| -> Result<()> {
                    if mode == "--pin-restore" {
                        crate::pin_workspace_runtime::restore_last_closed(cx)?;
                    } else {
                        match clipboard(cx)? {
                            ClipboardPin::Image(image, Some(placement))
                                if requested_origin.is_none() =>
                            {
                                open_placed(image, placement, anchor, cx)?;
                            }
                            ClipboardPin::Image(image, _) => {
                                let origin = place_new((image.width, image.height));
                                PinView::open(image, origin, cx)?;
                            }
                            ClipboardPin::Text(source) => {
                                let origin = place_new(source.size);
                                PinView::open_text_source(source, origin, cx)?;
                            }
                        }
                    }
                    Ok(())
                })();
                if let Err(e) = result {
                    *errors.borrow_mut() = Some(e.to_string());
                    cx.quit();
                }
            }
        });
    let result = final_errors.borrow_mut().take();
    if let Some(e) = result {
        Err(e.into())
    } else {
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn history_image_tool_pin_predecode_only_reads_an_explicit_single_file() {
    let file =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/table/images/ruled-light.png");
    let single = std::slice::from_ref(&file);
    assert!(start_pin_decode("--pin-file", &[]).is_none());
    assert!(start_pin_decode("--pin-files", single).is_none());
    assert!(start_pin_decode("--pin-clipboard", single).is_none());
    assert!(start_pin_decode("--pin-file", &[file.clone(), file.clone()]).is_none());
    let expected = crate::export::read_image(&file).unwrap();
    for mode in ["--pin-file", "--pin-edit-file"] {
        let pending = start_pin_decode(mode, single).unwrap();
        let image = futures::executor::block_on(pending).unwrap().unwrap();
        assert_eq!(
            (image.width, image.height),
            (expected.width, expected.height)
        );
        assert_eq!(image.bgra, expected.bgra);
    }
    let missing = file.with_extension("missing");
    let pending = start_pin_decode("--pin-file", &[missing]).unwrap();
    assert!(futures::executor::block_on(pending).unwrap().is_err());
}

#[cfg(test)]
#[test]
fn history_image_tool_preview_edit_reuses_physical_rect_and_opens_on_top() {
    let work = crate::pin_model::Placement {
        x: -1920,
        y: -720,
        width: 1920,
        height: 1080,
    };
    for (image, (width, height)) in [
        ((320, 200), (320, 200)),
        ((1920, 1080), (800, 450)),
        ((1000, 12000), (52, 629)),
        ((12000, 1000), (629, 52)),
    ] {
        let bounds = ScreenRect {
            left: -1432,
            top: -412,
            width,
            height,
        };
        let (origin, state) = preview_placement(image, bounds, work);
        assert_eq!(origin, (bounds.left, bounds.top));
        assert!(state.topmost && !state.locked);
        assert_eq!(crate::pin_model::size(image, state.zoom), (width, height));
    }
    let tiny = ScreenRect {
        left: -1,
        top: 350,
        width: 3,
        height: 4,
    };
    let (origin, state) = preview_placement((3, 4), tiny, work);
    assert_eq!(origin, (-24, 336));
    assert_eq!(state.zoom, 1.);
}

#[cfg(test)]
#[test]
fn history_image_tool_pin_grid_fits_ordered_windows_on_both_orientations() {
    for (width, height) in [(1920, 1031), (1080, 1871)] {
        let work = crate::pin_model::Placement {
            x: -1920,
            y: -900,
            width,
            height,
        };
        for count in PIN_SET_SIZE {
            let cells: Vec<_> = (0..count).map(|i| pin_cell(work, count, i)).collect();
            assert_eq!((cells[0].x, cells[0].y), (work.x, work.y));
            if count == 2 {
                assert_eq!(cells[1].x > cells[0].x, width > height);
                assert_eq!(cells[1].y > cells[0].y, width < height);
            }
            for (index, &cell) in cells.iter().enumerate() {
                let size = (4096, 2048);
                let ((x, y), zoom) = fitted_placement(size, 1., cell, None);
                let (w, h) = crate::pin_model::size(size, zoom);
                assert!(x >= cell.x && y >= cell.y);
                assert!(x + w as i32 <= cell.x + cell.width as i32);
                assert!(y + h as i32 <= cell.y + cell.height as i32);
                for prior in &cells[..index] {
                    assert!(
                        prior.x + prior.width as i32 <= cell.x
                            || prior.y + prior.height as i32 <= cell.y
                    );
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn history_image_tool_pin_set_checks_whole_pixel_budget_before_display() {
    use std::fs;
    let root = std::env::temp_dir().join(format!("eaclip-pin-set-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let paths = [root.join("first.png"), root.join("second.png")];
    crate::export::save_png_pixels(2, 1, &[255; 8], &paths[0]).unwrap();
    crate::export::save_png_pixels(1, 1, &[255; 4], &paths[1]).unwrap();
    let images = read_pin_set(&paths, 3).unwrap();
    assert_eq!([images[0].width, images[1].width], [2, 1]);
    assert!(read_pin_set(&paths, 2).is_err());
    fs::remove_file(&paths[1]).unwrap();
    assert!(read_pin_set(&paths, 3).is_err());
    fs::remove_file(&paths[0]).unwrap();
    fs::remove_dir(root).unwrap();
}
