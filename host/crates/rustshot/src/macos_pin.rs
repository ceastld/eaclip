//! Pins stay in memory unless users save a snapshot or enable startup restore.
//! AppKit owns all windows. A serial queue handles image decoding and snapshot I/O.
//! Invoke these functions from the main thread in response to a user action.

use std::{fmt, path::Path};

#[path = "pin_adjustments.rs"]
mod adjustments;
#[path = "macos_pin_embedded.rs"]
pub mod embedded;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PinError {
    MainThread,
    InvalidContent,
    TooLarge,
    LimitReached,
    ClipboardUnavailable,
    NoDisplay,
    Unavailable,
    NoClosedPin,
}

impl fmt::Display for PinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::MainThread => "请在主线程上操作贴图。",
            Self::InvalidContent => "请选择一张静态图片或一段普通文本。",
            Self::TooLarge => "内容太大，请先缩小图片或缩短文本。",
            Self::LimitReached => "贴图过多或正在处理中，请关闭部分贴图或稍后重试。",
            Self::ClipboardUnavailable => "无法访问剪贴板，请确认访问权限后重试。",
            Self::NoDisplay => "无法找到可用的显示器。",
            Self::Unavailable => "暂时无法操作贴图。",
            Self::NoClosedPin => "没有可恢复的最近关闭贴图。",
        })
    }
}

impl std::error::Error for PinError {}

#[repr(C)]
struct PinImage {
    bytes: *const u8,
    len: usize,
}

type PinScanSink = unsafe extern "C" fn(*mut std::ffi::c_void, *const u8, usize);

// The pin worker lends a single immutable PNG. Use the same Vision reader and
// Unicode checks as the clipboard image tools before exposing any text to UI.
#[no_mangle]
unsafe extern "C" fn rustshot_macos_pin_barcodes(
    bytes: *const u8,
    len: usize,
    context: *mut std::ffi::c_void,
    sink: Option<PinScanSink>,
) -> i32 {
    use crate::macos_image_inspect::{read_barcodes, BarcodeError};
    let Some(sink) = sink else { return 4 };
    if context.is_null() || bytes.is_null() || !(1..=32 * 1024 * 1024).contains(&len) {
        return 3;
    }
    // SAFETY: the worker keeps both NSData and its output buffer alive for
    // this synchronous call. The callback copies the borrowed result once.
    let input = unsafe { std::slice::from_raw_parts(bytes, len) };
    match std::panic::catch_unwind(|| read_barcodes(input)) {
        Ok(Ok(text)) => {
            unsafe { sink(context, text.as_ptr(), text.len()) };
            0
        }
        Ok(Err(BarcodeError::Busy)) => 2,
        Ok(Err(BarcodeError::Image)) => 3,
        Ok(Err(BarcodeError::InvalidText)) => 5,
        Ok(Err(BarcodeError::NoText)) => 6,
        Ok(Err(BarcodeError::Unavailable)) | Err(_) => 4,
    }
}

unsafe extern "C" {
    fn rustshot_macos_pin_png(bytes: *const u8, len: usize) -> i32;
    fn rustshot_macos_pin_image(bytes: *const u8, len: usize) -> i32;
    fn rustshot_macos_prepare_preview_image(
        bytes: *const u8,
        len: usize,
        out: *mut *mut std::ffi::c_void,
    ) -> i32;
    fn rustshot_macos_release_preview_image(image: *mut std::ffi::c_void);
    fn rustshot_macos_pin_preview_image(
        image: *mut std::ffi::c_void,
        frame: *const f64,
        edit: bool,
    ) -> i32;
    fn rustshot_macos_pin_images(images: *const PinImage, count: usize) -> i32;
    fn rustshot_macos_pin_text(bytes: *const u8, len: usize) -> i32;
    fn rustshot_macos_pin_clipboard() -> i32;
    fn rustshot_macos_pin_command(command: i32) -> i32;
    fn rustshot_macos_pin_session(command: i32, root: *const u8, len: usize) -> i32;
    fn rustshot_macos_pin_resume(configure: bool, root: *const u8, len: usize) -> i32;
    fn rustshot_macos_pin_prepare_exit(
        context: *mut std::ffi::c_void,
        reply: extern "C" fn(*mut std::ffi::c_void, i32, u64),
    ) -> i32;
    fn rustshot_macos_pin_finish_exit(token: u64, root: *const u8, len: usize) -> i32;
    fn rustshot_macos_pin_abort_exit(token: u64);
    fn rustshot_macos_pin_busy() -> bool;
    fn rustshot_macos_pin_menu(
        actions: u64,
        submenu: u64,
        target: *const u8,
        target_len: usize,
        site: *const u8,
        site_len: usize,
        summary: HistoryMenuSummary,
        context: *mut std::ffi::c_void,
        reply: extern "C" fn(*mut std::ffi::c_void, u64),
    ) -> bool;
    #[cfg(test)]
    fn rustshot_macos_pin_test_geometry() -> bool;
    #[cfg(test)]
    fn rustshot_macos_pin_test_preview_geometry() -> bool;
    #[cfg(test)]
    fn rustshot_macos_pin_test_compact() -> bool;
    #[cfg(test)]
    fn rustshot_macos_pin_test_image() -> bool;
    #[cfg(test)]
    fn rustshot_macos_pin_test_tools() -> bool;
    #[cfg(test)]
    fn rustshot_macos_pin_test_text() -> bool;
    #[cfg(test)]
    fn rustshot_macos_pin_test_inline(clipboard: bool) -> i32;
    #[cfg(test)]
    fn rustshot_macos_pin_test_text_image(clipboard: bool) -> i32;
    #[cfg(test)]
    fn rustshot_macos_pin_test_reading() -> bool;
    #[cfg(test)]
    fn rustshot_macos_pin_test_find() -> i32;
    #[cfg(test)]
    fn rustshot_macos_pin_test_adjustments() -> i32;
    #[cfg(test)]
    fn rustshot_macos_pin_test_color_history() -> i32;
    #[cfg(test)]
    fn rustshot_macos_pin_test_mark_ranges() -> i32;
    #[cfg(test)]
    fn rustshot_macos_pin_test_mark_pixels() -> i32;
    #[cfg(test)]
    fn rustshot_macos_pin_test_redacted_png() -> bool;
    #[cfg(test)]
    fn rustshot_macos_pin_test_manager_preview() -> bool;
    #[cfg(test)]
    fn rustshot_macos_pin_test_apply() -> i32;
    #[cfg(test)]
    fn rustshot_macos_pin_test_history(scenario: u32) -> i32;
    #[cfg(test)]
    fn rustshot_macos_pin_test_batch() -> bool;
    #[cfg(test)]
    fn rustshot_macos_pin_test_batch_layout() -> bool;
    #[cfg(test)]
    fn rustshot_macos_pin_test_session(guardrails: bool) -> i32;
    #[cfg(test)]
    fn rustshot_macos_pin_test_resume(guardrails: bool) -> i32;
    #[cfg(test)]
    fn rustshot_macos_pin_test_reopen(privacy: bool) -> i32;
    #[cfg(test)]
    fn rustshot_macos_pin_test_closed_queue(limits: bool) -> i32;
}

/// Main thread only. Pending edits, saves and image batches must finish before quit.
pub fn is_busy() -> bool {
    unsafe { rustshot_macos_pin_busy() }
}

#[cfg(feature = "smoke-tests")]
pub fn check_offscreen_pin_shortcuts() -> i32 {
    unsafe extern "C" {
        fn rustshot_pin_shortcuts_smoke() -> i32;
    }
    unsafe { rustshot_pin_shortcuts_smoke() }
}

fn check(status: i32) -> Result<(), PinError> {
    Err(match status {
        0 => return Ok(()),
        1 => PinError::MainThread,
        2 => PinError::InvalidContent,
        3 => PinError::TooLarge,
        4 => PinError::LimitReached,
        5 => PinError::ClipboardUnavailable,
        6 => PinError::NoDisplay,
        8 => PinError::NoClosedPin,
        _ => PinError::Unavailable,
    })
}

/// Queue a static PNG. Late decode failures are reported in the pin manager.
pub fn pin_png(png: &[u8]) -> Result<(), PinError> {
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(PinError::InvalidContent);
    }
    // The native side copies exactly len bytes into an owning NSData.
    check(unsafe { rustshot_macos_pin_png(png.as_ptr(), png.len()) })
}

/// Decode one managed still image. Other raster formats are converted to PNG
/// before offering Copy or Annotate.
pub fn pin_image(bytes: &[u8]) -> Result<(), PinError> {
    if bytes.is_empty() {
        return Err(PinError::InvalidContent);
    }
    check(unsafe { rustshot_macos_pin_image(bytes.as_ptr(), bytes.len()) })
}

// One detached raster may wait for a final authorization check. A cancelled
// task releases its reservation even if it never returns to the UI thread.
static PREVIEW_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
struct PreviewSlot;

impl Drop for PreviewSlot {
    fn drop(&mut self) {
        PREVIEW_BUSY.store(false, std::sync::atomic::Ordering::Release);
    }
}

/// An independent, orientation-corrected still. No file or pasteboard handle.
pub struct PreparedPreviewImage {
    image: std::ptr::NonNull<std::ffi::c_void>,
    _slot: PreviewSlot,
}

// SAFETY: the retained payload contains only a CGImage and immutable PNG data.
// It has one owner, has no AppKit objects, and can be released on either thread.
unsafe impl Send for PreparedPreviewImage {}

impl Drop for PreparedPreviewImage {
    fn drop(&mut self) {
        unsafe { rustshot_macos_release_preview_image(self.image.as_ptr()) };
    }
}

/// Worker thread only. Call after obtaining an authorized, full-size image.
/// Recheck the source, visibility and feature epoch before publishing the pin.
pub fn prepare_preview_image(bytes: &[u8]) -> Result<PreparedPreviewImage, PinError> {
    if bytes.is_empty() {
        return Err(PinError::InvalidContent);
    }
    if bytes.len() > 32 * 1024 * 1024 {
        return Err(PinError::TooLarge);
    }
    if PREVIEW_BUSY.swap(true, std::sync::atomic::Ordering::Acquire) {
        return Err(PinError::LimitReached);
    }
    let slot = PreviewSlot;
    let mut raw = std::ptr::null_mut();
    check(unsafe { rustshot_macos_prepare_preview_image(bytes.as_ptr(), bytes.len(), &mut raw) })?;
    Ok(PreparedPreviewImage {
        image: std::ptr::NonNull::new(raw).ok_or(PinError::Unavailable)?,
        _slot: slot,
    })
}

impl PreparedPreviewImage {
    /// Main thread only. The optional image rectangle uses global AppKit points
    /// [x, y, width, height] with the origin at the lower left. Editing targets
    /// only this new pin. An unavailable display or editor aborts the operation.
    pub fn pin(self, frame: Option<[f64; 4]>, edit: bool) -> Result<(), PinError> {
        let rect = frame.as_ref().map_or(std::ptr::null(), |r| r.as_ptr());
        check(unsafe { rustshot_macos_pin_preview_image(self.image.as_ptr(), rect, edit) })
    }
}

fn check_batch(lengths: impl ExactSizeIterator<Item = usize>) -> Result<(), PinError> {
    match lengths.len() {
        0 => return Err(PinError::InvalidContent),
        1..=24 => {}
        _ => return Err(PinError::LimitReached),
    }
    let mut remaining: usize = 64 * 1024 * 1024;
    for len in lengths {
        if len == 0 {
            return Err(PinError::InvalidContent);
        }
        remaining = remaining.checked_sub(len).ok_or(PinError::TooLarge)?;
    }
    Ok(())
}

/// Queue one batch of still images. All must decode before any window is
/// published. A late failure is shown in the pin manager.
pub fn pin_images(images: &[Vec<u8>]) -> Result<(), PinError> {
    check_batch(images.iter().map(Vec::len))?;
    let parts: Vec<_> = images
        .iter()
        .map(|image| PinImage {
            bytes: image.as_ptr(),
            len: image.len(),
        })
        .collect();
    // No pointers survive this call. The native queue owns a copy of each input.
    check(unsafe { rustshot_macos_pin_images(parts.as_ptr(), parts.len()) })
}

/// Pin plain UTF-8 text. Inline edits affect only the pin. Copy uses the
/// selection when present and the entire text otherwise.
pub fn pin_text(text: &str) -> Result<(), PinError> {
    if text.trim().is_empty() {
        return Err(PinError::InvalidContent);
    }
    // The native side constructs its own NSString before returning.
    check(unsafe { rustshot_macos_pin_text(text.as_ptr(), text.len()) })
}

/// Only use for an explicit paste action. AppKit may ask for pasteboard access.
pub fn pin_clipboard() -> Result<(), PinError> {
    check(unsafe { rustshot_macos_pin_clipboard() })
}

pub fn show_manager() -> Result<(), PinError> {
    check(unsafe { rustshot_macos_pin_command(0) })
}

pub fn hide_all() -> Result<(), PinError> {
    check(unsafe { rustshot_macos_pin_command(1) })
}

pub fn show_all() -> Result<(), PinError> {
    check(unsafe { rustshot_macos_pin_command(2) })
}

/// Reveal hidden and off-screen pins, reset zoom and opacity, and remove
/// movement locks and click-through so every pin can be operated again.
pub fn restore_all() -> Result<(), PinError> {
    check(unsafe { rustshot_macos_pin_command(3) })
}

/// Ask for confirmation before closing all pins, including hidden ones.
pub fn close_all() -> Result<(), PinError> {
    check(unsafe { rustshot_macos_pin_command(4) })
}

/// Restore the newest closed pin once. An unsafe close blocks implicit fallback
/// to an earlier pin, which can still be selected explicitly in the manager.
pub fn reopen_last() -> Result<(), PinError> {
    check(unsafe { rustshot_macos_pin_command(5) })
}

/// Clear all in-memory closed pins without changing the desktop or disk.
pub fn clear_last_closed() -> Result<(), PinError> {
    check(unsafe { rustshot_macos_pin_command(6) })
}

fn session_root(root: &Path) -> Result<&str, PinError> {
    let path = root.to_str().ok_or(PinError::Unavailable)?;
    if !root.is_absolute() || path.len() > 4096 || path.as_bytes().contains(&0) {
        return Err(PinError::Unavailable);
    }
    Ok(path)
}

fn session(command: i32, root: &Path) -> Result<(), PinError> {
    let path = session_root(root)?;
    // The native side owns a copy before presenting any confirmation sheet.
    check(unsafe { rustshot_macos_pin_session(command, path.as_ptr(), path.len()) })
}

/// Ask before replacing the local snapshot, including hidden pins.
pub fn save_session(root: &Path) -> Result<(), PinError> {
    session(0, root)
}

/// Append the saved pins as a single batch. No current pins are closed.
pub fn restore_session(root: &Path) -> Result<(), PinError> {
    session(1, root)
}

/// Ask before clearing the saved snapshot and the in-memory recovery entry.
/// Open windows are untouched.
pub fn clear_session(root: &Path) -> Result<(), PinError> {
    session(2, root)
}

/// Called once, only by the interactive host after its first window opens.
pub fn install_startup_restore(root: &Path) -> Result<(), PinError> {
    let path = session_root(root)?;
    check(unsafe { rustshot_macos_pin_resume(false, path.as_ptr(), path.len()) })
}

/// The confirmation sheet discloses hidden pins and unencrypted local storage.
pub fn configure_startup_restore(root: &Path) -> Result<(), PinError> {
    let path = session_root(root)?;
    check(unsafe { rustshot_macos_pin_resume(true, path.as_ptr(), path.len()) })
}

/// The temporary file is not eligible for startup restoration until commit.
/// Dropping a ticket also covers cancellation of the asynchronous exit task.
pub struct PendingPinExit(u64);

impl PendingPinExit {
    pub fn commit(self, root: Option<&Path>) -> Result<(), PinError> {
        let path = if self.0 == 0 {
            ""
        } else {
            session_root(root.ok_or(PinError::Unavailable)?)?
        };
        check(unsafe { rustshot_macos_pin_finish_exit(self.0, path.as_ptr(), path.len()) })
    }
}

impl Drop for PendingPinExit {
    fn drop(&mut self) {
        unsafe { rustshot_macos_pin_abort_exit(self.0) }
    }
}

/// Start the optional save on the serial image worker while AppKit can
/// still dispatch callbacks. GPUI's final application-quit hook is too late.
pub fn prepare_exit<F>(reply: F)
where
    F: FnOnce(Result<PendingPinExit, PinError>) + Send + 'static,
{
    extern "C" fn done<F: FnOnce(Result<PendingPinExit, PinError>)>(
        context: *mut std::ffi::c_void,
        status: i32,
        token: u64,
    ) {
        // A nonzero immediate status leaves the callback with the caller.
        // Otherwise exactly one callback is made by the native implementation.
        let reply = unsafe { Box::from_raw(context.cast::<F>()) };
        reply(check(status).map(|()| PendingPinExit(token)));
    }
    let context = Box::into_raw(Box::new(reply)).cast();
    let status = unsafe { rustshot_macos_pin_prepare_exit(context, done::<F>) };
    if status != 0 {
        done::<F>(context, status, 0);
    }
}

// Bit values are also the native menu tags in macos_pin.m.
#[repr(u64)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemAction {
    Copy = 1,
    Pin = 2,
    Annotate = 4,
    CopyPlain = 8,
    CopyReversed = 16,
    Edit = 32,
    MoveToTop = 64,
    Unpin = 128,
    ToggleTop = 256,
    Delete = 512,
    Favorite = 1024,
    Recognize = 2048,
    FavoriteTo = 4096,
    SplitLines = 8192,
    SplitFiles = 16384,
    PinImages = 32768,
    Compose = 65536,
    Reveal = 131072,
    CopyGif = 262144,
    ExportPdf = 524288,
    Adjust = 1048576,
    Inspect = 2097152,
    Compare = 4194304,
    SplitImage = 8388608,
    ExportBatch = 16777216,
    PasteQueue = 33554432,
    PreviewVideo = 67108864,
    PreviewText = 134217728,
    PreviewImage = 268435456,
    TextTools = 536870912,
    PasteTo = 1 << 30,
    PastePlainTo = 1 << 31,
    PasteReversedTo = 1 << 32,
    RevealFolder = 1 << 33,
    ExportFavorites = 1 << 34,
    PreviewFiles = 1 << 35,
    Measure = 1 << 36,
    Barcode = 1 << 37,
    ImageMenuSettings = 1 << 38,
    SendToDevice = 1 << 39,
    Table = 1 << 40,
    OpenUrl = 1 << 41,
    SaveImageToHistory = 1 << 42,
    EditableText = 1 << 43,
}

fn menu_mask(actions: &[ItemAction]) -> u64 {
    actions.iter().fold(0, |mask, &choice| mask | choice as u64)
}

fn menu_choice(actions: &[ItemAction], tag: u64) -> Option<ItemAction> {
    actions.iter().copied().find(|&choice| choice as u64 == tag)
}

/// The host retains the original list lease until a choice or cancellation.
pub fn item_menu<F>(actions: &[ItemAction], on_select: F)
where
    F: FnOnce(Option<ItemAction>) + Send + 'static,
{
    use ItemAction::*;
    item_menu_with_tools(
        actions,
        &[
            Inspect,
            Measure,
            Barcode,
            SplitImage,
            Recognize,
            CopyGif,
            ExportPdf,
            ExportBatch,
        ],
        on_select,
    );
}

/// Only actions also present in the allowlist can appear under Image Tools.
pub fn item_menu_with_tools<F>(actions: &[ItemAction], submenu: &[ItemAction], on_select: F)
where
    F: FnOnce(Option<ItemAction>) + Send + 'static,
{
    item_menu_with_target(actions, submenu, None, on_select);
}

/// The target is a display name only. The host rechecks the real destination
/// and selected records after the popup closes.
pub fn item_menu_with_target<F>(
    actions: &[ItemAction],
    submenu: &[ItemAction],
    target: Option<&str>,
    on_select: F,
) where
    F: FnOnce(Option<ItemAction>) + Send + 'static,
{
    item_menu_with_site(actions, submenu, target, None, on_select);
}

pub fn menu_site(site: Option<&str>) -> Option<&str> {
    site.filter(|text| {
        !text.is_empty()
            && text.len() <= 260
            && text
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".-_[]:".contains(&c))
    })
}

/// Only the normalized domain and port are for display. Menu replies are
/// action tags and never supply the host with an address to open.
pub fn item_menu_with_site<F>(
    actions: &[ItemAction],
    submenu: &[ItemAction],
    target: Option<&str>,
    site: Option<&str>,
    on_select: F,
) where
    F: FnOnce(Option<ItemAction>) + Send + 'static,
{
    history_item_menu(
        actions,
        submenu,
        target,
        site,
        HistoryMenuSummary::default(),
        on_select,
    );
}

/// Aggregate counts for the menu heading only. These never grant actions
/// or identify a record. A zero count preserves menus outside history.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HistoryMenuSummary {
    pub count: usize,
    pub images: usize,
    pub texts: usize,
    pub files: usize,
}

pub fn history_item_menu<F>(
    actions: &[ItemAction],
    submenu: &[ItemAction],
    target: Option<&str>,
    site: Option<&str>,
    summary: HistoryMenuSummary,
    on_select: F,
) where
    F: FnOnce(Option<ItemAction>) + Send + 'static,
{
    extern "C" fn complete<F: FnOnce(Option<ItemAction>)>(
        context: *mut std::ffi::c_void,
        tag: u64,
    ) {
        // AppKit returns the exact pointer once, including cancellation.
        let (choices, callback) = *unsafe { Box::from_raw(context.cast::<(Vec<ItemAction>, F)>()) };
        let action = menu_choice(&choices, tag);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback(action)));
    }
    let site = menu_site(site).unwrap_or_default();
    let mut choices = actions.to_vec();
    if site.is_empty() {
        choices.retain(|a| *a != ItemAction::OpenUrl);
    }
    let mask = menu_mask(&choices);
    let context = Box::into_raw(Box::new((choices, on_select))).cast();
    let tools = menu_mask(submenu);
    let target = target.unwrap_or_default();
    if !unsafe {
        rustshot_macos_pin_menu(
            mask,
            mask & tools,
            target.as_ptr(),
            target.len(),
            site.as_ptr(),
            site.len(),
            summary,
            context,
            complete::<F>,
        )
    } {
        // Nothing was queued, so ownership never passed to AppKit.
        complete::<F>(context, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_pin_barcodes_rejects_invalid_buffers_before_vision() {
        unsafe extern "C" fn mark(ptr: *mut std::ffi::c_void, _: *const u8, _: usize) {
            unsafe { *ptr.cast::<bool>() = true };
        }
        let mut called = false;
        let ctx = std::ptr::from_mut(&mut called).cast();
        let scan = rustshot_macos_pin_barcodes;
        let p = b"x".as_ptr();
        unsafe {
            assert_eq!(scan(p, 1, ctx, None), 4);
            assert_eq!(scan(p, 1, std::ptr::null_mut(), Some(mark)), 3);
            assert_eq!(scan(std::ptr::null(), 1, ctx, Some(mark)), 3);
            assert_eq!(scan(p, 0, ctx, Some(mark)), 3);
            assert_eq!(scan(p, usize::MAX, ctx, Some(mark)), 3);
        }
        assert!(!called);
    }

    #[test]
    fn macos_url_history_menu_displays_only_the_site_and_accepts_one_tag() {
        for site in [
            "example.invalid",
            "127.0.0.1:8123",
            "[::1]",
            "xn--fsqu00a.invalid",
        ] {
            assert_eq!(menu_site(Some(site)), Some(site));
        }
        for bad in [
            "",
            "test.invalid/path",
            "name@host",
            "a\nb",
            "host?secret",
            "a#id",
            "a b",
            &"x".repeat(261),
        ] {
            assert_eq!(menu_site(Some(bad)), None);
        }
        use ItemAction::*;
        let actions = [Copy, OpenUrl, PasteTo];
        let tag = 1u64 << 41;
        assert_eq!(menu_choice(&actions, tag), Some(OpenUrl));
        assert_eq!(menu_choice(&actions, tag | 1), None);
        assert_eq!(menu_choice(&[Copy], tag), None);
        assert_ne!(menu_mask(&actions) & tag, 0);
    }

    #[test]
    fn macos_history_image_menu_requires_an_explicit_allowed_command() {
        use ItemAction::*;
        let choices = [Copy, PreviewImage, SaveImageToHistory];
        let tag = 1u64 << 42;
        assert_eq!(menu_mask(&choices) & tag, tag);
        assert_eq!(menu_choice(&choices, tag), Some(SaveImageToHistory));
        assert_eq!(menu_choice(&choices[..2], tag), None);
        assert_eq!(menu_choice(&choices, tag | PreviewImage as u64), None);
    }

    #[test]
    fn macos_pin_menu_requires_a_single_allowed_tag_including_reverse_paste() {
        use ItemAction::*;
        let choices = [Copy, PasteTo, PastePlainTo, PasteReversedTo];
        let reverse = 1u64 << 32;
        assert_eq!(menu_mask(&choices), 0x1_c000_0001);
        assert_eq!(menu_choice(&choices, reverse), Some(PasteReversedTo));
        assert_eq!(menu_choice(&choices[..3], reverse), None);
        assert_eq!(menu_choice(&choices, reverse | 1), None);
        assert_eq!(menu_choice(&choices, 0), None);
        assert_eq!(menu_choice(&choices, 1 << 31), Some(PastePlainTo));
        let export = 1u64 << 34;
        assert_eq!(menu_choice(&choices, export), None);
        assert_eq!(menu_mask(&[ExportFavorites]), export);
        let tools = [Measure, Barcode, ImageMenuSettings, SendToDevice, Table];
        for (index, choice) in tools.into_iter().enumerate() {
            let tag = 1u64 << (36 + index);
            assert_eq!(menu_choice(&tools, tag), Some(choice));
            assert_eq!(menu_choice(&choices, tag), None);
            assert_eq!(menu_choice(&tools, tag | 1), None);
        }
        assert_eq!(
            menu_choice(&[ExportFavorites], export),
            Some(ExportFavorites)
        );
    }

    #[test]
    fn macos_pin_reopen_is_single_use_and_keeps_layout_on_failed_restore() {
        assert_eq!(check(8), Err(PinError::NoClosedPin));
        assert_eq!(unsafe { rustshot_macos_pin_test_reopen(false) }, 0);
    }

    #[test]
    fn macos_pin_reopen_discards_private_edits_and_counts_only_the_current_raster() {
        assert_eq!(unsafe { rustshot_macos_pin_test_reopen(true) }, 0);
    }

    #[test]
    fn macos_pin_reopen_queue_targets_stable_ids_and_preserves_other_groups() {
        assert_eq!(unsafe { rustshot_macos_pin_test_closed_queue(false) }, 0);
    }

    #[test]
    fn macos_pin_reopen_queue_evicts_oldest_by_count_and_memory() {
        assert_eq!(unsafe { rustshot_macos_pin_test_closed_queue(true) }, 0);
    }

    #[test]
    fn macos_pin_session_roundtrips_text_redacted_pixels_and_layout() {
        assert_eq!(unsafe { rustshot_macos_pin_test_session(false) }, 0);
    }

    #[test]
    fn macos_pin_resume_is_opt_in_single_use_and_preserves_manual_snapshots() {
        assert_eq!(unsafe { rustshot_macos_pin_test_resume(false) }, 0);
    }

    #[test]
    fn macos_pin_resume_rejects_stale_stages_unsafe_paths_and_corrupt_files() {
        assert_eq!(
            install_startup_restore(Path::new("relative")),
            Err(PinError::Unavailable)
        );
        assert_eq!(
            configure_startup_restore(Path::new("/tmp/\0bad")),
            Err(PinError::Unavailable)
        );
        assert_eq!(unsafe { rustshot_macos_pin_test_resume(true) }, 0);
    }

    #[test]
    fn macos_pin_session_rejects_unsafe_paths_corruption_and_over_budget_batches() {
        assert_eq!(
            save_session(Path::new("relative")),
            Err(PinError::Unavailable)
        );
        assert_eq!(
            restore_session(Path::new("/tmp/\0bad")),
            Err(PinError::Unavailable)
        );
        assert_eq!(unsafe { rustshot_macos_pin_test_session(true) }, 0);
    }

    #[test]
    fn pin_adjustments_preserve_png_alpha_redactions_and_history() {
        assert_eq!(unsafe { rustshot_macos_pin_test_adjustments() }, 0);
    }

    #[test]
    fn macos_pin_color_history_accounts_for_evicted_bases_and_clears_private_steps() {
        assert_eq!(unsafe { rustshot_macos_pin_test_color_history() }, 0);
    }

    #[test]
    fn macos_pin_mark_ranges_only_cover_selected_complete_ocr_boxes() {
        assert_eq!(unsafe { rustshot_macos_pin_test_mark_ranges() }, 0);
    }

    #[test]
    fn macos_pin_mark_pixels_preserve_alpha_bounds_and_undo() {
        assert_eq!(unsafe { rustshot_macos_pin_test_mark_pixels() }, 0);
    }

    #[test]
    fn pin_find_handles_graphemes_overlaps_stale_results_and_limits() {
        assert_eq!(unsafe { rustshot_macos_pin_test_find() }, 0);
    }

    #[test]
    fn macos_pin_reading_tracks_unicode_reverse_selection_and_preview_cancellation() {
        assert!(unsafe { rustshot_macos_pin_test_reading() });
    }

    #[test]
    fn macos_pin_redacted_png_is_opaque_through_export_and_undo() {
        assert!(unsafe { rustshot_macos_pin_test_redacted_png() });
    }

    #[test]
    fn macos_pin_manager_hides_private_previews() {
        assert!(unsafe { rustshot_macos_pin_test_manager_preview() });
    }

    #[test]
    fn pin_annotation_rejects_stale_targets_and_roundtrips_undo_redo() {
        assert_eq!(unsafe { rustshot_macos_pin_test_apply() }, 0);
    }

    #[test]
    fn macos_pin_history_text_trims_oldest_and_keeps_redo_until_edit() {
        assert_eq!(unsafe { rustshot_macos_pin_test_history(0) }, 0);
    }

    #[test]
    fn macos_pin_history_byte_budget_preserves_the_immediate_inverse() {
        assert_eq!(unsafe { rustshot_macos_pin_test_history(1) }, 0);
    }

    #[test]
    fn macos_pin_history_images_keep_both_stacks_on_rejected_restores() {
        assert_eq!(unsafe { rustshot_macos_pin_test_history(2) }, 0);
    }

    #[test]
    fn macos_pin_history_redaction_protects_branches_and_closed_snapshots() {
        assert_eq!(unsafe { rustshot_macos_pin_test_history(3) }, 0);
    }

    #[test]
    fn invalid_input_does_not_create_a_window() {
        assert_eq!(pin_png(b"not a png"), Err(PinError::InvalidContent));
        assert_eq!(pin_text("  \n"), Err(PinError::InvalidContent));
        assert_eq!(check(4), Err(PinError::LimitReached));
        assert_eq!(check(999), Err(PinError::Unavailable));
    }

    #[test]
    fn macos_pin_compact_restores_the_expanded_scale_and_limits_wheel_steps() {
        assert!(unsafe { rustshot_macos_pin_test_compact() });
    }

    #[test]
    fn offscreen_pins_fit_visible_bounds_including_negative_origins() {
        // Pure AppKit geometry math, no NSScreen or application instance.
        assert!(unsafe { rustshot_macos_pin_test_geometry() });
    }

    #[test]
    fn macos_pin_preview_fits_offset_displays_and_rejects_stale_bounds() {
        assert!(unsafe { rustshot_macos_pin_test_preview_geometry() });
    }

    #[test]
    fn macos_pin_preview_worker_owns_one_still_and_releases_cancelled_requests() {
        let mut input = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut input, 2, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer
                .write_image_data(&[255, 0, 0, 255, 0, 0, 255, 0])
                .unwrap();
        }
        let (prepared, input) = std::thread::spawn(move || {
            assert!(matches!(
                prepare_preview_image(b"not an image"),
                Err(PinError::InvalidContent)
            ));
            let pending = prepare_preview_image(&input).unwrap();
            assert!(matches!(
                prepare_preview_image(&input),
                Err(PinError::LimitReached)
            ));
            (pending, input)
        })
        .join()
        .unwrap();
        drop(prepared);
        std::thread::spawn(move || {
            let next = prepare_preview_image(&input).unwrap();
            assert_eq!(next.pin(None, true), Err(PinError::MainThread));
        })
        .join()
        .unwrap();
    }

    #[test]
    fn synthetic_png_decodes_without_reading_the_desktop_or_pasteboard() {
        assert!(unsafe { rustshot_macos_pin_test_image() });
    }

    #[test]
    fn synthetic_pixels_keep_orientation_through_rotate_flip_crop_and_color_pick() {
        assert!(unsafe { rustshot_macos_pin_test_tools() });
    }

    #[test]
    fn edited_text_is_limited_by_utf8_bytes_without_opening_a_window() {
        assert!(unsafe { rustshot_macos_pin_test_text() });
    }

    #[test]
    fn macos_pin_inline_selection_limits_and_history_are_independent_of_preview() {
        assert_eq!(unsafe { rustshot_macos_pin_test_inline(false) }, 0);
    }

    #[test]
    fn macos_pin_inline_private_pasteboard_copies_selection_and_guards_plain_paste() {
        assert_eq!(unsafe { rustshot_macos_pin_test_inline(true) }, 0);
    }

    #[test]
    fn macos_pin_text_image_renders_full_multiline_both_themes_and_rejects_overflow() {
        assert_eq!(unsafe { rustshot_macos_pin_test_text_image(false) }, 0);
    }

    #[test]
    fn macos_pin_text_image_private_pasteboard_rejects_stale_copy_and_tags_png() {
        assert_eq!(unsafe { rustshot_macos_pin_test_text_image(true) }, 0);
    }

    #[test]
    fn batch_input_checks_count_bytes_and_empty_parts() {
        const MAX: usize = 64 * 1024 * 1024;
        assert_eq!(pin_images(&[]), Err(PinError::InvalidContent));
        assert_eq!(
            pin_images(&[vec![1], vec![]]),
            Err(PinError::InvalidContent)
        );
        assert_eq!(check_batch([1; 24].into_iter()), Ok(()));
        assert_eq!(
            check_batch([1; 25].into_iter()),
            Err(PinError::LimitReached)
        );
        assert_eq!(check_batch([1, MAX - 1].into_iter()), Ok(()));
        assert_eq!(check_batch([MAX, 1].into_iter()), Err(PinError::TooLarge));
        assert_eq!(
            check_batch([1, usize::MAX].into_iter()),
            Err(PinError::TooLarge)
        );
    }

    #[test]
    fn batch_decodes_all_or_nothing_with_a_shared_memory_budget() {
        assert!(unsafe { rustshot_macos_pin_test_batch() });
    }

    #[test]
    fn batch_tiles_in_input_order_on_offset_displays() {
        assert!(unsafe { rustshot_macos_pin_test_batch_layout() });
    }
}
