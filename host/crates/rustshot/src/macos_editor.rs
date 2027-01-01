//! AppKit owns the frozen image and all edits. The view and the exported crop
//! use the same top-left, half-open physical pixel coordinates as RustShot.
pub use crate::macos_table::recognize_table;
use crate::{
    crop_resize::{
        crop_corner_aspect, crop_edges, crop_outside_edges, crop_resize, crop_resize_inside_point,
    },
    geometry::{aspect_point, pen_line_point, snap_angle, Point, Rect},
    image_tool_geometry::ContentRect,
    save_options::{file_name, FilenameTemplate, SaveFormat, SaveMoment, DATE_FORMATS},
};
use std::{ffi::c_void, fmt};

#[path = "editor_text_wrap.rs"]
mod text_wrap;
#[path = "guide_gesture.rs"]
mod gesture;
#[path = "macos_save_profile.rs"]
mod save_configuration;
#[cfg(debug_assertions)]
pub use save_configuration::fixture_save_profile;
pub use save_configuration::{
    apply_save_profile, choose_save_folder, default_save_pattern, preview_save_name, save_profile,
    use_recent_save_folder, SaveProfile,
};

// Use the Windows template language for both the live example and publication.
// macOS also limits the UTF-8 leaf size and hides names starting with a dot.
#[no_mangle]
unsafe extern "C" fn rustshot_quick_save_name(
    input: *const u8,
    len: usize,
    width: u32,
    height: u32,
    moment: SaveMoment,
    jpeg: bool,
    output: *mut u8,
    capacity: usize,
) -> bool {
    if input.is_null() || len == 0 || len > 1024 || output.is_null() || capacity == 0 {
        return false;
    }
    let Ok(pattern) = std::str::from_utf8(unsafe { std::slice::from_raw_parts(input, len) }) else {
        return false;
    };
    let format = if jpeg {
        SaveFormat::Jpeg
    } else {
        SaveFormat::Png
    };
    let template = FilenameTemplate {
        filename_template: pattern,
        date_format: DATE_FORMATS[0],
        format,
    };
    let name = template
        .suggested_stem_at(width, height, moment)
        .and_then(|stem| file_name(&stem, format));
    let (valid, text) = match name {
        Ok(name) if name.len() <= 240 && !name.starts_with('.') => (true, name),
        Ok(_) => (
            false,
            tr!(
                "文件名不能以点开头，且应在 240 字节内",
                "Use at most 240 bytes and avoid a leading dot"
            )
            .to_owned(),
        ),
        Err(error) => (false, error.to_string()),
    };
    if text.len() >= capacity {
        return false;
    }
    // The synchronous AppKit caller supplies a distinct, zeroed output buffer.
    unsafe {
        std::ptr::copy_nonoverlapping(text.as_ptr(), output, text.len());
        output.add(text.len()).write(0);
    }
    valid
}

#[repr(C)]
#[derive(Default, Clone, Copy, Debug, PartialEq)]
struct Frame {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[no_mangle]
extern "C" fn rustshot_editor_fit(bounds: Frame, width: u32, height: u32) -> Frame {
    ContentRect {
        x: bounds.x,
        y: bounds.y,
        width: bounds.width,
        height: bounds.height,
    }
    .contain(width, height)
    .map(|r| Frame {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    })
    .unwrap_or_default()
}

#[no_mangle]
extern "C" fn rustshot_editor_crop(
    ax: f64,
    ay: f64,
    bx: f64,
    by: f64,
    width: u32,
    height: u32,
) -> Frame {
    if width > i32::MAX as u32
        || height > i32::MAX as u32
        || ![ax, ay, bx, by].iter().all(|v| v.is_finite())
    {
        return Frame::default();
    }
    let r = Rect::drag(
        (ax.round() as i32, ay.round() as i32),
        (bx.round() as i32, by.round() as i32),
        width,
        height,
    );
    if !r.valid(width, height) {
        return Frame::default();
    }
    Frame {
        x: r.x.into(),
        y: r.y.into(),
        width: r.width.into(),
        height: r.height.into(),
    }
}

// Local AppKit virtual keys. The canvas owns these only while focused;
// dedicated drafts and polyline vertices keep their existing Delete keys.
// 0 = pass through, 1 = request clear, 2 = edit text, 3 = consume repeat.
#[no_mangle]
extern "C" fn rustshot_editor_annotation_shortcut(
    key: u16,
    shift: bool,
    modified: bool,
    repeat: bool,
    vertex: bool,
) -> u32 {
    if modified {
        return 0;
    }
    let action = match (key, shift) {
        (51 | 117, true) if !vertex => 1,
        (120, false) => 2,
        _ => return 0,
    };
    if repeat {
        3
    } else {
        action
    }
}

// The gesture's position is in points but the crop and steps are original
// pixels. Reject fractional or stale rectangles instead of snapping them.
#[no_mangle]
extern "C" fn rustshot_editor_wheel_crop(
    crop: Frame,
    width: u32,
    height: u32,
    steps: i32,
) -> Frame {
    if [crop.x, crop.y, crop.width, crop.height]
        .iter()
        .any(|v| v.fract() != 0. || *v < 0. || *v > f64::from(u32::MAX))
    {
        return Frame::default();
    }
    let rect = Rect {
        x: crop.x as u32,
        y: crop.y as u32,
        width: crop.width as u32,
        height: crop.height as u32,
    };
    crate::selection_wheel::crop_from_center(Rect::full(width, height), rect, steps)
        .map(|r| Frame {
            x: r.x.into(),
            y: r.y.into(),
            width: r.width.into(),
            height: r.height.into(),
        })
        .unwrap_or_default()
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Endpoint {
    x: f64,
    y: f64,
}

// Stay within the range in which Point represents each physical pixel
// exactly. Reject fractional, empty or off-canvas inputs at the ABI boundary.
fn checked_crop(frame: Frame, canvas: Rect) -> Option<Rect> {
    if canvas.width.max(canvas.height) > 1 << 24
        || [frame.x, frame.y, frame.width, frame.height]
            .iter()
            .any(|&v| v.fract() != 0. || v < 0. || v > f64::from(1 << 24))
    {
        return None;
    }
    let crop = Rect {
        x: frame.x as u32,
        y: frame.y as u32,
        width: frame.width as u32,
        height: frame.height as u32,
    };
    crop.valid(canvas.width, canvas.height).then_some(crop)
}

impl Endpoint {
    fn crop_point(self, canvas: Rect) -> Option<(i32, i32)> {
        (self.x.is_finite() && self.y.is_finite()).then(|| {
            (
                self.x.clamp(0., canvas.width.into()).round() as i32,
                self.y.clamp(0., canvas.height.into()).round() as i32,
            )
        })
    }
}

#[no_mangle]
extern "C" fn rustshot_editor_crop_edges(
    frame: Frame,
    down: Endpoint,
    width: u32,
    height: u32,
    tolerance: f64,
) -> u32 {
    let canvas = Rect::full(width, height);
    let (Some(crop), Some(p)) = (checked_crop(frame, canvas), down.crop_point(canvas)) else {
        return 0;
    };
    if !tolerance.is_finite() || tolerance < 0. {
        return 0;
    }
    let near = crop_edges(crop, p, tolerance.min(f64::from(width.max(height))) as f32);
    u32::from(if near == 0 && !crop.contains(p) {
        crop_outside_edges(crop, p)
    } else {
        near
    })
}

#[no_mangle]
extern "C" fn rustshot_editor_resize_crop(
    frame: Frame,
    edges: u32,
    down: Endpoint,
    current: Endpoint,
    width: u32,
    height: u32,
    shift: bool,
) -> Frame {
    let canvas = Rect::full(width, height);
    let (Some(crop), Some(start), Some(p)) = (
        checked_crop(frame, canvas),
        down.crop_point(canvas),
        current.crop_point(canvas),
    ) else {
        return Frame::default();
    };
    if !matches!(edges, 1 | 2 | 4 | 5 | 6 | 8 | 9 | 10) {
        return Frame::default();
    }
    if start == p {
        return frame; // A click in the dimmed area alone never expands the crop.
    }
    let edges = edges as u8;
    // Starting just inside a border preserves the grab offset. Outside the
    // selection the pointer itself is the new edge, even across the anchor.
    let mut edge = if crop.contains(start) {
        crop_resize_inside_point(crop, edges, start, p)
    } else {
        p
    };
    if shift && edges & 3 != 0 && edges & 12 != 0 {
        edge = crop_corner_aspect(crop, edges, Point::from_tuple(edge), canvas).rounded();
    }
    let r = crop_resize(crop, edges, edge, canvas);
    if !r.valid(width, height) {
        return Frame::default();
    }
    Frame {
        x: r.x.into(),
        y: r.y.into(),
        width: r.width.into(),
        height: r.height.into(),
    }
}

// AppKit supplies original image pixels. Snap a vector relative to zero so
// precision is independent of the crop origin. Clip the entire ray, not its
// components, to retain the angle or aspect ratio at a selection boundary.
#[no_mangle]
extern "C" fn rustshot_editor_snap(
    crop: Frame,
    anchor: Endpoint,
    pointer: Endpoint,
    constraint: u32,
) -> Endpoint {
    let right = crop.x + crop.width;
    let bottom = crop.y + crop.height;
    if !anchor.x.is_finite() || !anchor.y.is_finite() {
        return Endpoint::default();
    }
    if ![crop.x, crop.y, right, bottom, pointer.x, pointer.y]
        .iter()
        .all(|v| v.is_finite())
        || crop.width <= 0.
        || crop.height <= 0.
        || crop.width.max(crop.height) > f64::from(u32::MAX)
        || !(crop.x..=right).contains(&anchor.x)
        || !(crop.y..=bottom).contains(&anchor.y)
    {
        return anchor;
    }
    let origin = Point { x: 0., y: 0. };
    let offset = Point {
        x: (pointer.x.clamp(crop.x, right) - anchor.x) as f32,
        y: (pointer.y.clamp(crop.y, bottom) - anchor.y) as f32,
    };
    let target = match constraint {
        1 => pen_line_point(origin, offset),
        2 => snap_angle(origin, offset),
        3 => aspect_point(origin, offset, 1., None),
        _ => return anchor,
    };
    // sin(π) and cos(π/2) are not exactly zero in f32. A tiny outward
    // component at the left or top edge would collapse a full stroke.
    let epsilon = target.x.abs().max(target.y.abs()) * (4. * f32::EPSILON);
    let clean = |v: f32| if v.abs() <= epsilon { 0. } else { f64::from(v) };
    let (dx, dy) = (clean(target.x), clean(target.y));
    let limit = |start: f64, step: f64, min: f64, max: f64| {
        if step > 0. {
            (max - start) / step
        } else if step < 0. {
            (min - start) / step
        } else {
            1.
        }
    };
    let t = 1_f64
        .min(limit(anchor.x, dx, crop.x, right))
        .min(limit(anchor.y, dy, crop.y, bottom));
    Endpoint {
        x: (anchor.x + dx * t).clamp(crop.x, right),
        y: (anchor.y + dy * t).clamp(crop.y, bottom),
    }
}

type ByteSink = unsafe extern "C" fn(*mut c_void, *const u8, usize);

unsafe extern "C" fn copy_bytes(ctx: *mut c_void, bytes: *const u8, len: usize) {
    let result = unsafe { &mut *ctx.cast::<Vec<u8>>() };
    if !bytes.is_null() && len <= 1024 * 1024 && result.try_reserve_exact(len).is_ok() {
        result.extend_from_slice(unsafe { std::slice::from_raw_parts(bytes, len) });
    }
}

unsafe extern "C" {
    fn rustshot_macos_recognize_text(
        bytes: *const u8,
        length: usize,
        ctx: *mut c_void,
        sink: ByteSink,
    ) -> i32;
    fn rustshot_macos_pointer_display() -> u32;
    fn rustshot_macos_editor(bytes: *const u8, length: usize, display: u32) -> i32;
    fn rustshot_macos_editor_open(clipboard: bool) -> i32;
    fn rustshot_macos_multiscreen() -> i32;
    fn rustshot_macos_favorite_region(
        display: u32,
        token: u64,
        finish: unsafe extern "C" fn(u64, i32, *const u8, usize),
    ) -> i32;
    fn rustshot_quick_save_install(root: *const u8, len: usize) -> i32;
    fn rustshot_quick_save_choose() -> i32;
    fn rustshot_save_settings() -> i32;
    fn rustshot_macos_quick_region(bytes: *const u8, length: usize, display: u32) -> i32;
    fn rustshot_macos_direct_region(
        bytes: *const u8,
        length: usize,
        display: u32,
        action: u32,
    ) -> i32;
    fn rustshot_macos_region_screen(display: u32, source: u32) -> u64;
    fn rustshot_macos_forget_last_region();
    fn rustshot_macos_region_flow(
        bytes: *const u8,
        length: usize,
        display: u32,
        action: u32,
        edit: bool,
        keep_history: bool,
        source: u32,
    ) -> i32;
    fn rustshot_macos_editor_active() -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorError {
    InvalidImage,
    NoScreen,
    Busy,
    Unavailable,
    LastRegionUnavailable,
}

impl fmt::Display for EditorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidImage => tr!(
                "请使用不超过 64 MB、4000 万像素的静态图片。",
                "Use a still image up to 64 MB and 40 megapixels."
            ),
            Self::NoScreen => tr!(
                "显示器已变更，请重试。",
                "The display configuration changed. Try again."
            ),
            Self::LastRegionUnavailable => tr!(
                "上次选区不可用，请在当前屏幕重新框选。",
                "Last region unavailable. Select a new rectangle on this display."
            ),
            Self::Busy => tr!(
                "请先完成当前标注或按 Esc 取消。",
                "Finish editing or press Esc to cancel."
            ),
            Self::Unavailable => tr!(
                "无法打开标注窗口，请检查图片和访问权限。",
                "Could not open the editor. Check the image and access permissions."
            ),
        })
    }
}

fn check(code: i32) -> Result<(), EditorError> {
    Err(match code {
        0 => return Ok(()),
        1 => EditorError::InvalidImage,
        2 => EditorError::NoScreen,
        3 => EditorError::Busy,
        5 => EditorError::LastRegionUnavailable,
        _ => EditorError::Unavailable,
    })
}

/// Resolve the pointer once, before starting the background capture.
pub fn pointer_display() -> Result<u32, EditorError> {
    let id = unsafe { rustshot_macos_pointer_display() };
    (id != 0).then_some(id).ok_or(EditorError::NoScreen)
}

/// Use an explicit display for a full-screen selection, or None to annotate
/// a static image in a normal document window. Caller must run on the UI thread.
pub fn edit(bytes: &[u8], display: Option<u32>) -> Result<(), EditorError> {
    if bytes.is_empty() || display == Some(0) {
        return Err(EditorError::InvalidImage);
    }
    // AppKit copies the buffer before returning and never retains the pointer.
    check(unsafe { rustshot_macos_editor(bytes.as_ptr(), bytes.len(), display.unwrap_or(0)) })
}

/// Start only after the user has explicitly requested all displays.
pub fn capture_multiscreen() -> Result<(), EditorError> {
    check(unsafe { rustshot_macos_multiscreen() })
}

type FavoriteResult = Result<Option<Vec<u8>>, EditorError>;
type FavoriteReply = Box<dyn FnOnce(FavoriteResult)>;

// Both entry points run on the AppKit thread. Never hand the native panel a
// pointer to a Rust closure. Late callbacks can only name the original request.
thread_local! {
    static NEXT_REGION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static REGION: std::cell::RefCell<Option<(u64, FavoriteReply)>> = const { std::cell::RefCell::new(None) };
}

fn take_region(token: u64) -> Option<FavoriteReply> {
    REGION.with(|slot| {
        slot.borrow_mut()
            .take_if(|(id, _)| *id == token)
            .map(|(_, reply)| reply)
    })
}

unsafe extern "C" fn finish_region(token: u64, status: i32, bytes: *const u8, len: usize) {
    let Some(reply) = take_region(token) else {
        return;
    };
    let result = check(status).and_then(|()| {
        if len == 0 && bytes.is_null() {
            return Ok(None);
        }
        if bytes.is_null() || len == 0 || len > 32 * 1024 * 1024 {
            return Err(EditorError::InvalidImage);
        }
        // The native NSData is held for the duration of this call only.
        let png = unsafe { std::slice::from_raw_parts(bytes, len) };
        if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(EditorError::InvalidImage);
        }
        Ok(Some(png.to_vec()))
    });
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| reply(result)));
}

/// Capture a selection on one specified screen. Cancellation returns None.
/// The caller owns the result and decides whether the destination is current.
pub fn capture_favorite_region(
    display: u32,
    reply: impl FnOnce(FavoriteResult) + 'static,
) -> Result<(), EditorError> {
    if display == 0 {
        return Err(EditorError::NoScreen);
    }
    if REGION.with(|slot| slot.borrow().is_some()) {
        return Err(EditorError::Busy);
    }
    let token = NEXT_REGION.with(|next| {
        let token = next.get().wrapping_add(1).max(1);
        next.set(token);
        token
    });
    REGION.with(|slot| *slot.borrow_mut() = Some((token, Box::new(reply))));
    let result = check(unsafe { rustshot_macos_favorite_region(display, token, finish_region) });
    if result.is_err() {
        drop(take_region(token));
    }
    result
}

#[test]
fn macos_favorite_region_delivers_only_the_current_result_once() {
    use std::{cell::RefCell, ptr, rc::Rc};
    let events = Rc::new(RefCell::new(Vec::new()));
    let png = b"\x89PNG\r\n\x1a\ndata";
    for (token, status, data, size) in [
        (1, 0, png.as_ptr(), png.len()),
        (2, 0, ptr::null(), 0),
        (3, 4, ptr::null(), 0),
        (4, 0, ptr::null(), 4),
        (5, 0, png.as_ptr(), 3),
    ] {
        let out = events.clone();
        REGION.with(|slot| {
            *slot.borrow_mut() = Some((token, Box::new(move |event| out.borrow_mut().push(event))))
        });
        assert_eq!(capture_favorite_region(1, |_| {}), Err(EditorError::Busy));
        unsafe {
            finish_region(token - 1, 0, ptr::null(), 0);
            finish_region(token, status, data, size);
            finish_region(token, 0, png.as_ptr(), png.len());
        }
    }
    assert_eq!(
        *events.borrow(),
        vec![
            Ok(Some(png.to_vec())),
            Ok(None),
            Err(EditorError::Unavailable),
            Err(EditorError::InvalidImage),
            Err(EditorError::InvalidImage),
        ]
    );
    assert_eq!(
        capture_favorite_region(0, |_| {}),
        Err(EditorError::NoScreen)
    );
}

/// Bind the profile's output settings only in an interactive desktop session.
pub fn install_quick_save(root: &std::path::Path) -> Result<(), String> {
    use std::os::unix::ffi::OsStrExt;
    let bytes = root.as_os_str().as_bytes();
    if !root.is_absolute() || root.parent().is_none() || bytes.contains(&0) {
        return Err(tr!(
            "快速保存需要有效的本地数据目录。",
            "Quick Save needs a valid local data folder."
        )
        .into());
    }
    match unsafe { rustshot_quick_save_install(bytes.as_ptr(), bytes.len()) } {
        0 => Ok(()),
        3 => Err(tr!(
            "快速保存已绑定其他数据目录。",
            "Quick Save is already set up for another data folder."
        )
        .into()),
        _ => Err(tr!(
            "当前数据目录无法启用快速保存。",
            "Quick Save is unavailable in this data folder."
        )
        .into()),
    }
}

pub fn choose_quick_save_folder() -> Result<(), String> {
    match unsafe { rustshot_quick_save_choose() } {
        0 => Ok(()),
        3 => Err(tr!(
            "请先完成当前的保存设置。",
            "Finish the current save settings first."
        )
        .into()),
        _ => Err(tr!(
            "无法设置快速保存目录，请检查保存权限。",
            "Could not set the Quick Save folder. Check write permissions."
        )
        .into()),
    }
}

/// Show the native, modeless Save & Output panel on the AppKit main thread.
pub fn open_save_settings() -> Result<(), String> {
    match unsafe { rustshot_save_settings() } {
        0 => Ok(()),
        3 => Err(tr!(
            "请先完成当前的保存设置。",
            "Finish the current save settings first."
        )
        .into()),
        _ => Err(tr!("无法打开保存与输出设置。", "Could not open Save & Output.").into()),
    }
}

/// One explicit action on the first nonempty drag in a new screen overlay.
/// These wire values are independent of editor tools and status menu tags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum RegionAction {
    CopyImage = 1,
    Pin = 2,
    CopyText = 3,
    CopyAndSave = 4,
    QuickSave = 5,
    CopyAndPin = 6,
    SaveAndPin = 7,
    CopySaveAndPin = 8,
    CopyTable = 9,
    CopyQr = 10,
    OpenQr = 11,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum RegionSource {
    Region = 0,
    CurrentScreen = 1,
    LastRegion = 2,
}

/// A main-thread display preflight. Only an opaque generation travels
/// through the worker. No pixels or window information are retained here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionScreen {
    display: u32,
    source: RegionSource,
    generation: u64,
}

impl RegionScreen {
    pub fn check(&self) -> Result<(), EditorError> {
        if region_screen(self.display, self.source)? == *self {
            Ok(())
        } else if self.source == RegionSource::LastRegion {
            Err(EditorError::LastRegionUnavailable)
        } else {
            Err(EditorError::NoScreen)
        }
    }
}

/// Retire the last rectangle and pending display guards on disable (main thread).
pub fn forget_last_region() {
    unsafe { rustshot_macos_forget_last_region() }
}

/// Call on main before capturing, then check again on main before dispatch.
pub fn region_screen(display: u32, source: RegionSource) -> Result<RegionScreen, EditorError> {
    if display == 0 {
        return Err(EditorError::NoScreen);
    }
    let generation = unsafe { rustshot_macos_region_screen(display, source as u32) };
    if generation == 0 {
        return Err(if source == RegionSource::LastRegion {
            EditorError::LastRegionUnavailable
        } else {
            EditorError::NoScreen
        });
    }
    Ok(RegionScreen {
        display,
        source,
        generation,
    })
}

/// Open the captured display on main. Editing defers the requested output
/// until confirmation. A flow may opt out of, never override, history policy.
pub fn region_flow(
    bytes: &[u8],
    display: u32,
    action: RegionAction,
    edit: bool,
    keep_history: bool,
    source: RegionSource,
) -> Result<(), EditorError> {
    if bytes.is_empty() || display == 0 {
        return Err(EditorError::InvalidImage);
    }
    check(unsafe {
        rustshot_macos_region_flow(
            bytes.as_ptr(),
            bytes.len(),
            display,
            action as u32,
            edit,
            keep_history,
            source as u32,
        )
    })
}

pub fn direct_region(
    bytes: &[u8],
    display: u32,
    action: RegionAction,
) -> Result<(), EditorError> {
    if bytes.is_empty() || display == 0 {
        return Err(EditorError::InvalidImage);
    }
    check(unsafe {
        rustshot_macos_direct_region(bytes.as_ptr(), bytes.len(), display, action as u32)
    })
}

pub fn quick_region(bytes: &[u8], display: u32) -> Result<(), EditorError> {
    if bytes.is_empty() || display == 0 {
        return Err(EditorError::InvalidImage);
    }
    check(unsafe { rustshot_macos_quick_region(bytes.as_ptr(), bytes.len(), display) })
}

pub fn edit_clipboard() -> Result<(), EditorError> {
    check(unsafe { rustshot_macos_editor_open(true) })
}

/// Local Vision OCR on a worker thread. The caller must check the original
/// history or favorites ticket again before presenting the draft.
pub fn recognize_text(bytes: &[u8]) -> Result<String, String> {
    let _reading = crate::macos_capture::recognition_guard();
    let text = read_text(bytes)?;
    if text.is_empty() {
        return Err(tr!("图片中没有识别到文字。", "No text was found in the image.").into());
    }
    Ok(text)
}

/// Only a successful Vision request may cache a negative result. Missing
/// engines, corrupt images and interrupted requests must remain retryable.
pub fn recognize_for_index(bytes: &[u8]) -> Option<String> {
    read_text(bytes).ok().map(index_prefix)
}

fn index_prefix(mut text: String) -> String {
    // Match the shared database ceiling without splitting a Unicode scalar.
    let mut limit = 64 * 1024;
    if text.len() > limit {
        while !text.is_char_boundary(limit) {
            limit -= 1;
        }
        text.truncate(limit);
    }
    text
}

fn read_text(bytes: &[u8]) -> Result<String, String> {
    let mut text = Vec::<u8>::new();
    // Both buffers live through the synchronous call. The native method
    // copies its input and calls the sink once before returning on success.
    let code = unsafe {
        rustshot_macos_recognize_text(
            bytes.as_ptr(),
            bytes.len(),
            std::ptr::from_mut(&mut text).cast(),
            copy_bytes,
        )
    };
    vision_result(code, text)
}

fn vision_result(code: i32, text: Vec<u8>) -> Result<String, String> {
    match code {
        0 if !text.is_empty() => String::from_utf8(text).map_err(|_| {
            tr!(
                "无法读取识别结果。",
                "Could not read the recognition result."
            )
            .into()
        }),
        1 => Err(EditorError::InvalidImage.to_string()),
        2 => Ok(String::new()),
        3 => Err(tr!(
            "识别内容超过 102400 个字符，请裁剪后再试。",
            "The recognized text exceeds 102,400 characters. Crop the image and try again."
        )
        .into()),
        _ => Err(tr!(
            "无法识别这张图片，请裁剪或缩小后再试。",
            "Could not recognize text. Crop or resize the image and try again."
        )
        .into()),
    }
}

#[cfg(feature = "smoke-tests")]
pub fn sample_text_png(list: bool) -> Vec<u8> {
    sample_png(u8::from(list))
}

#[cfg(feature = "smoke-tests")]
pub fn sample_table_png() -> Vec<u8> {
    sample_png(2)
}

#[cfg(feature = "smoke-tests")]
fn sample_png(kind: u8) -> Vec<u8> {
    unsafe extern "C" {
        fn rustshot_ocr_fixture(ctx: *mut c_void, sink: ByteSink, kind: u8) -> bool;
    }
    let mut image = Vec::new();
    assert!(unsafe {
        rustshot_ocr_fixture(std::ptr::from_mut(&mut image).cast(), copy_bytes, kind)
    });
    image
}

pub fn open_file() -> Result<(), EditorError> {
    check(unsafe { rustshot_macos_editor_open(false) })
}

/// A document can own an unsaved selection or a pending write. Main thread only.
pub fn is_active() -> bool {
    unsafe { rustshot_macos_editor_active() }
}

#[cfg(feature = "smoke-tests")]
pub fn check_offscreen_canvas() -> i32 {
    unsafe extern "C" {
        fn rustshot_macos_canvas_smoke() -> i32;
    }
    let code = unsafe { rustshot_macos_canvas_smoke() };
    if code == 0 {
        save_configuration::check_workspace()
    } else {
        code
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" {
        fn rustshot_macos_editor_test() -> bool;
        fn rustshot_macos_direct_text_test() -> i32;
        fn rustshot_quick_save_test() -> bool;
        fn rustshot_save_settings_test() -> i32;
        fn rustshot_save_as_test() -> i32;
    }

    #[test]
    fn direct_region_actions_require_an_image_and_an_explicit_display() {
        for (wire, action) in [
            (1, RegionAction::CopyImage),
            (2, RegionAction::Pin),
            (3, RegionAction::CopyText),
            (4, RegionAction::CopyAndSave),
            (5, RegionAction::QuickSave),
            (6, RegionAction::CopyAndPin),
            (7, RegionAction::SaveAndPin),
            (8, RegionAction::CopySaveAndPin),
            (9, RegionAction::CopyTable),
            (10, RegionAction::CopyQr),
            (11, RegionAction::OpenQr),
        ] {
            assert_eq!(action as u32, wire);
            assert_eq!(direct_region(&[], 1, action), Err(EditorError::InvalidImage));
            assert_eq!(direct_region(&[1], 0, action), Err(EditorError::InvalidImage));
            for source in [
                RegionSource::Region,
                RegionSource::CurrentScreen,
                RegionSource::LastRegion,
            ] {
                assert_eq!(region_screen(0, source), Err(EditorError::NoScreen));
                for edit in [false, true] {
                    assert_eq!(
                        region_flow(&[], 1, action, edit, false, source),
                        Err(EditorError::InvalidImage)
                    );
                    assert_eq!(
                        region_flow(&[1], 0, action, edit, true, source),
                        Err(EditorError::InvalidImage)
                    );
                }
            }
        }
        assert_eq!(check(5), Err(EditorError::LastRegionUnavailable));
    }

    #[test]
    fn direct_region_ocr_keeps_newer_copy_and_preserves_multiline_text() {
        assert_eq!(unsafe { rustshot_macos_direct_text_test() }, 0);
    }

    #[test]
    fn quick_save_keeps_existing_files_and_rejects_unsafe_destinations() {
        assert!(install_quick_save(std::path::Path::new("./relative")).is_err());
        assert!(unsafe { rustshot_quick_save_test() });
    }

    #[test]
    fn save_settings_round_trip_templates_legacy_jpeg_and_transparent_png() {
        assert_eq!(unsafe { rustshot_save_settings_test() }, 0);
    }

    #[test]
    fn save_as_preserves_alpha_and_checks_format_collision_folder_and_defaults() {
        assert_eq!(unsafe { rustshot_save_as_test() }, 0);
    }

    #[test]
    fn shift_snaps_pen_and_arrow_to_different_angle_steps() {
        let crop = Frame {
            x: 100.,
            y: 50.,
            width: 80.,
            height: 60.,
        };
        let start = Endpoint { x: 130., y: 70. };
        let end = Endpoint { x: 150., y: 78. };
        let pen = rustshot_editor_snap(crop, start, end, 1);
        let angle = (pen.y - start.y).atan2(pen.x - start.x).to_degrees();
        assert!((angle - 22.5).abs() < 0.0001);
        let arrow = rustshot_editor_snap(crop, start, end, 2);
        assert_eq!(arrow.y, start.y);
        assert!((arrow.x - start.x - 20_f64.hypot(8.)).abs() < 0.0001);
        for kind in 1..=3 {
            assert_eq!(rustshot_editor_snap(crop, start, start, kind), start);
            assert_eq!(
                rustshot_editor_snap(crop, start, Endpoint { x: f64::NAN, y: 5. }, kind),
                start
            );
        }
    }

    #[test]
    fn shift_clips_diagonals_and_squares_as_a_unit_at_offset_crop_edges() {
        let crop = Frame {
            x: 100.,
            y: 50.,
            width: 80.,
            height: 60.,
        };
        let start = Endpoint { x: 130., y: 70. };
        let end = Endpoint { x: 100., y: 50. };
        for kind in [2, 3] {
            let p = rustshot_editor_snap(crop, start, end, kind);
            assert!((p.x - 110.).abs() < 0.0001 && (p.y - 50.).abs() < 0.0001);
        }
        // Starting on an edge must not turn a cardinal direction into a dot.
        assert_eq!(
            rustshot_editor_snap(crop, end, Endpoint { x: 100., y: 110. }, 2),
            Endpoint { x: 100., y: 110. }
        );
        assert_eq!(
            rustshot_editor_snap(crop, Endpoint { x: 150., y: 50. }, end, 2),
            end
        );
        assert_eq!(
            rustshot_editor_snap(crop, start, Endpoint { x: 999., y: 72. }, 3),
            Endpoint { x: 170., y: 110. }
        );
    }

    #[test]
    fn macos_annotation_shortcuts_respect_delete_vertices_modifiers_and_repeats() {
        let route = rustshot_editor_annotation_shortcut;
        for key in [51, 117] {
            assert_eq!(route(key, true, false, false, false), 1);
            assert_eq!(route(key, false, false, false, false), 0);
            assert_eq!(route(key, true, false, false, true), 0);
            assert_eq!(route(key, true, true, false, false), 0);
            assert_eq!(route(key, true, false, true, false), 3);
        }
        assert_eq!(route(120, false, false, false, false), 2);
        assert_eq!(route(120, false, false, true, false), 3);
        assert_eq!(route(120, false, true, false, false), 0);
        assert_eq!(route(120, true, false, false, false), 0);
        assert_eq!(route(53, false, false, true, false), 0);
    }

    #[test]
    fn shared_crop_resize_ffi_validates_inputs_and_keeps_clicks_stationary() {
        let crop = Frame {
            x: 80.,
            y: 60.,
            width: 160.,
            height: 80.,
        };
        let down = Endpoint { x: 380., y: 140. };
        let drag = |frame, mask, point| {
            rustshot_editor_resize_crop(frame, mask, down, point, 400, 300, true)
        };
        assert_eq!(rustshot_editor_crop_edges(crop, down, 400, 300, 12.), 10);
        assert_eq!(drag(crop, 10, down), crop);
        let end = Endpoint { x: 360., y: 150. };
        assert_eq!(
            drag(crop, 10, end),
            Frame {
                width: 280.,
                height: 140.,
                ..crop
            }
        );
        for bad in [0, 3, 7, 12, 16, u32::MAX] {
            assert_eq!(drag(crop, bad, end), Frame::default());
        }
        for x in [f64::NAN, f64::INFINITY, -1., 1.25, 300.] {
            let bad = Frame { x, ..crop };
            assert_eq!(rustshot_editor_crop_edges(bad, down, 400, 300, 6.), 0);
            assert_eq!(drag(bad, 10, end), Frame::default());
        }
        let bad = Endpoint { x: f64::NAN, ..end };
        assert_eq!(drag(crop, 10, bad), Frame::default());
        assert_eq!(
            rustshot_editor_crop_edges(crop, down, 400, 300, f64::NAN),
            0
        );
    }

    #[test]
    fn centered_wheel_uses_source_pixels_and_rejects_stale_or_fractional_crops() {
        let crop = rustshot_editor_crop(10., 20., 31., 49., 90, 70);
        assert_eq!(
            rustshot_editor_wheel_crop(crop, 90, 70, 2),
            rustshot_editor_crop(8., 18., 33., 51., 90, 70)
        );
        for x in [-1., 0.5, f64::INFINITY, f64::NAN, 70.] {
            assert_eq!(
                rustshot_editor_wheel_crop(Frame { x, ..crop }, 90, 70, -1),
                Frame::default()
            );
        }
    }

    #[test]
    fn pixel_crop_clamps_reverse_drag_without_losing_bottom_edge() {
        assert_eq!(
            rustshot_editor_crop(400.8, 900., 2.5, -0.1, 512, 384),
            Frame {
                x: 3.,
                y: 0.,
                width: 398.,
                height: 384.
            }
        );
        assert_eq!(rustshot_editor_crop(1., 1., 1., 2., 3, 4), Frame::default());
        assert_eq!(
            rustshot_editor_crop(0., f64::NAN, 2., 2., 3, 4),
            Frame::default()
        );
        let bounds = Frame {
            x: 0.,
            y: 0.,
            width: 500.,
            height: 500.,
        };
        assert_eq!(
            rustshot_editor_fit(bounds, 1000, 600),
            Frame {
                x: 0.,
                y: 100.,
                width: 500.,
                height: 300.
            }
        );
    }

    #[test]
    fn cropped_annotations_preserve_pixels_without_a_window() {
        assert!(unsafe { rustshot_macos_editor_test() });
    }

    #[test]
    fn vision_index_distinguishes_blank_text_and_failed_requests() {
        assert_eq!(
            vision_result(0, "测试".as_bytes().to_vec()).unwrap(),
            "测试"
        );
        assert_eq!(vision_result(2, Vec::new()).unwrap(), "");
        for code in [0, 1, 3, 4] {
            assert!(vision_result(code, Vec::new()).is_err());
        }
        assert!(vision_result(0, vec![0xff]).is_err());
        assert!(recognize_for_index(b"corrupt").is_none());
        let long = "文字".repeat(11000);
        assert_eq!(index_prefix(long.clone()), &long[..65535]);
    }
}
