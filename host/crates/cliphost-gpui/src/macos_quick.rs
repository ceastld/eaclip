//! A quick-paste gesture lives from the Carbon press or explicit menu command
//! to one guarded host operation. Cocoa owns focus and the preview window.
//! The panel gets only display strings and a thumbnail, never a record ID,
//! original file name to open or transferable clipboard payload.
use serde::Serialize;

const MAX_ROWS: usize = 256;
const MAX_JSON: usize = 8 * 1024 * 1024;

// AppKit displays up to nine rows. Masks refer to positions in this
// viewport, never indices in a new or differently scrolled session.
fn row_slots(first: u32, visible: u16, loaded: u16, total: usize) -> Vec<(usize, bool)> {
    if total > MAX_ROWS || first as usize >= total || visible >> 9 != 0 || loaded & !visible != 0 {
        return Vec::new();
    }
    (0..9)
        .filter_map(|slot| {
            let index = first as usize + slot;
            let bit = 1_u16 << slot;
            (index < total && visible & bit != 0).then_some((index, loaded & bit != 0))
        })
        .collect()
}

fn row_thumbnail(bytes: Vec<u8>) -> Option<image::RgbaImage> {
    if bytes.len() > 8 * 1024 * 1024 {
        return None;
    }
    let format = image::guess_format(&bytes).ok()?;
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(&bytes), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let (w, h) = reader.into_dimensions().ok()?;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 12_000_000 {
        return None;
    }
    // Reuse the selected preview's EXIF orientation and bounded GIF first
    // frame. Pass only a small static raster across the native boundary.
    crate::view::macos_hover::thumbnail_rgba(bytes, 64)
}

fn gif_delay_ms(delay: image::Delay) -> u32 {
    // GIF encodes hundredths of a second. Don't spin on zero or 10 ms
    // delays, and preserve the original timing of slower frames.
    match std::time::Duration::from(delay).as_millis() {
        0 => 100,
        value => value.clamp(20, 655_350) as u32,
    }
}

fn animated_gif(bytes: &[u8]) -> bool {
    matches!(bytes.get(..6), Some(b"GIF87a" | b"GIF89a"))
        && !matches!(crate::native_content::gif_layout(bytes, 641_000_000), Some((1, _)))
}

#[derive(Serialize)]
struct DisplayRow<'a> {
    title: &'a str,
    preview: &'a str,
    kind: &'static str,
    pinned: bool,
    #[serde(rename = "canOpen")]
    can_open: bool,
    #[serde(rename = "canPreviewFile")]
    can_preview_file: bool,
    #[serde(rename = "canReveal")]
    can_reveal: bool,
    #[serde(rename = "rowActions")]
    row_actions: [u8; 2],
    #[serde(rename = "rowImage")]
    row_image: bool,
    #[serde(rename = "fileCount", skip_serializing_if = "Option::is_none")]
    file_count: Option<u8>,
    #[serde(rename = "filePages", skip_serializing_if = "Vec::is_empty")]
    file_pages: Vec<usize>,
    #[serde(rename = "previewTruncated")]
    preview_truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    swatch: Option<[u8; 4]>,
}

fn swatch(kind: &str, preview: &str, truncated: bool) -> Option<[u8; 4]> {
    if kind != "text" || truncated || preview.len() > 256 {
        return None;
    }
    let color = crate::native_content::colors::parse_swatch_color(preview)?;
    Some([color.red, color.green, color.blue, color.alpha])
}

fn display_row<'a>(
    [title, preview, source]: [&'a str; 3],
    kind: &str,
    pinned: bool,
    truncated: bool,
    preview_truncated: bool,
    mask: bool,
) -> Option<DisplayRow<'a>> {
    let kind = match kind {
        "TextClipItem" => "text",
        "LinkClipItem" => "link",
        "QQRichTextItem" | "HtmlClipItem" => "html",
        "FileClipItem" => "file",
        "ImageClipItem" => "image",
        _ => return None,
    };
    if title.chars().nth(200).is_some() || preview.chars().nth(4096).is_some() {
        return None;
    }
    // Never leak a password through an alternative title or a partial prefix.
    let truncated = truncated || preview_truncated;
    let hide = mask
        && (truncated
            || [title, preview, source]
                .iter()
                .any(|part| crate::sensitive_text::contains_sensitive_text(part)));
    Some(if hide {
        // The panel draws the localized placeholder. Neither language ever
        // receives the original content, even if it changes while visible.
        DisplayRow {
            title: "",
            preview: "",
            kind: "masked",
            pinned,
            can_open: false,
            can_preview_file: false,
            can_reveal: false,
            row_actions: [0; 2],
            row_image: false,
            file_count: None,
            file_pages: Vec::new(),
            preview_truncated: false,
            swatch: None,
        }
    } else {
        DisplayRow {
            // The image row's generated type label follows the panel locale.
            title: if kind == "image" { "" } else { title },
            preview,
            kind,
            pinned,
            can_preview_file: false,
            can_reveal: false,
            row_actions: [0; 2],
            row_image: !mask && kind == "image",
            file_count: None,
            file_pages: Vec::new(),
            preview_truncated,
            swatch: swatch(kind, preview, truncated),
            // Only the entire visible body can authorize a click. Neither
            // titles nor URLs inside rich content are navigation targets.
            can_open: !truncated
                && matches!(kind, "link" | "text")
                && cliphost_core::macos_link::validated_url(preview).is_some()
                && !crate::sensitive_text::contains_sensitive_text(preview),
        }
    })
}

impl DisplayRow<'_> {
    // Keep Windows slot numbers even when a preceding action is unavailable.
    fn set_actions(&mut self, actions: [u8; 2], can_pin: bool) {
        self.row_actions = actions.map(|action| match action {
            1 if can_pin && self.kind == "image" => 1,
            2 if self.can_open => 2,
            3 if self.can_reveal && self.kind == "file" && self.file_count == Some(1) => 3,
            _ => 0,
        });
    }
}

fn encode(
    rows: &[DisplayRow<'_>],
    selected: usize,
    can_arm: bool,
    can_delete: bool,
    can_pin: bool,
    mut action_keys: [u8; 6],
    queue: Option<(u32, u32)>,
) -> Option<Vec<u8>> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Display<'a> {
        items: &'a [DisplayRow<'a>],
        selected: usize,
        can_arm: bool,
        can_delete: bool,
        can_pin: bool,
        action_keys: [u8; 6],
        #[serde(skip_serializing_if = "Option::is_none")]
        queue_next: Option<u32>,
    }
    if selected >= rows.len() || rows.len() > MAX_ROWS {
        return None;
    }
    // The panel sees only the 1-based position of the first remaining row.
    // The capability and source receipts never cross the display boundary.
    if let Some((next, total)) = queue {
        if next == 0 || next > total || total > cliphost_core::fifo::MAX_MAX_QUEUE_LENGTH as u32
            || rows.len() != (total - next + 1) as usize || selected != 0
            || can_arm || can_delete || can_pin
            || rows.iter().any(|row| row.can_open || row.can_preview_file || !row.file_pages.is_empty()
                || row.can_reveal || row.row_actions != [0; 2])
        {
            return None;
        }
        action_keys[..2].fill(0);
        action_keys[4..].fill(0);
    }
    let bytes = serde_json::to_vec(&Display {
        items: rows,
        selected,
        can_arm,
        can_delete,
        can_pin,
        action_keys,
        queue_next: queue.map(|(next, _)| next),
    })
    .ok()?;
    (bytes.len() <= MAX_JSON).then_some(bytes)
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub use native::{install, open_copy, refresh_language};

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub(crate) use native::{capture_feature_changed, interrupt_for_mask_change};
#[cfg(all(target_os = "macos", feature = "fusion"))]
pub(crate) use native::{check_action_keys, recorded_letter};

#[cfg(all(target_os = "macos", feature = "fusion"))]
mod native {
    use super::*;
    use crate::view::macos_hover::GifPreview;
    use cliphost_core::{
        host::{MacPasteTarget, MacQuickSession},
        i18n::tr,
        HostState,
    };
    use std::{
        cell::RefCell,
        ffi::c_void,
        sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            Arc, OnceLock,
        },
        time::Instant,
    };
    use tokio::sync::{mpsc, watch};

    const START: u32 = 1;
    const CANCEL: u32 = 2;
    const REMEMBER: u32 = 3;
    const PREVIEW: u32 = 4;
    const COPY: u32 = 5;
    const PASTE: u32 = 6;
    const ARM: u32 = 7;
    const DELETE: u32 = 8;
    const PIN: u32 = 9;
    const OPEN_LINK: u32 = 10;
    const PREVIEW_FILE: u32 = 11;
    const HIDE_FILE: u32 = 12;
    const REVEAL: u32 = 13;

    unsafe extern "C" {
        fn ec_quick_install(
            send: extern "C" fn(u64, u32, u32, i64, u64, *mut c_void) -> bool,
            keys: extern "C" fn() -> u64,
            english: bool,
        );
        fn ec_quick_check_key(vk: u8) -> bool;
        fn ec_quick_record_letter() -> u8;
        fn ec_quick_language(english: bool);
        fn ec_quick_link_current(session: u64, index: u32, version: i64) -> bool;
        fn ec_quick_ready(
            session: u64,
            json: *const u8,
            len: usize,
            count: u32,
            selected: u32,
            can_arm: bool,
            can_delete: bool,
            key_snapshot: u64,
        );
        fn ec_quick_finish(session: u64, error: *const u8, len: usize);
        fn ec_quick_panel_image(session: u64, index: u32, bytes: *const u8, len: usize);
        fn ec_quick_panel_rows(session: u64, first: *mut u32, visible: *mut u16, loaded: *mut u16) -> u64;
        fn ec_quick_panel_row(
            session: u64, revision: u64, index: u32, width: u32, height: u32,
            rgba: *const u8, len: usize,
        ) -> bool;
        fn ec_quick_panel_file(
            session: u64,
            index: u32,
            page: usize,
            width: u32,
            height: u32,
            rgba: *const u8,
            len: usize,
            request: extern "C" fn(u64, u32, usize) -> bool,
        );
        fn ec_quick_panel_disable_pin(session: u64);
        fn ec_quick_panel_gif(
            session: u64,
            index: u32,
            width: u32,
            height: u32,
            frames: *const GifFrame,
            count: usize,
            source_frames: usize,
            owner: *const c_void,
            retain: extern "C" fn(*const c_void),
            release: extern "C" fn(*const c_void, *const c_void, usize),
        );
        fn ec_quick_panel_rich(session: u64, index: u32, bytes: *const u8, len: usize);
        fn ec_quick_panel_text(
            session: u64,
            index: u32,
            page: usize,
            pages: usize,
            bytes: *const u8,
            len: usize,
            request: extern "C" fn(u64, u32, usize) -> bool,
        );
        fn ec_quick_copy();
        fn ec_quick_interrupt();
    }

    struct Gesture {
        id: u64,
        queue: u64,
        version: i64,
        capture_epoch: u64,
        cancelled: Arc<AtomicBool>,
        data: OnceLock<MacQuickSession>,
        image: AtomicUsize,
        revision: AtomicUsize,
        committing: AtomicBool,
    }

    impl Gesture {
        fn can_pin(&self) -> bool {
            self.queue == 0 && crate::macos_capture_feature::current(self.capture_epoch)
        }

        fn live(&self) -> bool {
            !self.cancelled.load(Ordering::Acquire)
        }
        fn preview_current(&self, index: usize) -> bool {
            self.live()
                && !self.committing.load(Ordering::Acquire)
                && self.image.load(Ordering::Acquire) == index
        }
        fn request_current(&self, index: usize, revision: usize) -> bool {
            self.preview_current(index) && self.revision.load(Ordering::Acquire) == revision
        }
    }

    enum Action {
        Start,
        Copy,
        Paste(MacPasteTarget),
        Arm,
        Delete,
        Pin,
        OpenLink,
        Reveal,
    }

    enum Output {
        List(Vec<u8>),
        OpenLink {
            index: usize,
            received: Instant,
        },
        Pin {
            bytes: Vec<u8>,
            index: usize,
            received: Instant,
        },
        Done,
    }
    struct Work {
        gesture: Arc<Gesture>,
        action: Action,
        index: usize,
        received: Instant,
    }

    #[derive(Clone)]
    struct PreviewRequest {
        gesture: Arc<Gesture>,
        index: usize,
        revision: usize,
        page: usize,
        file: bool,
    }

    impl PreviewRequest {
        fn new(gesture: Arc<Gesture>, index: usize, page: usize, file: bool) -> Self {
            // A → B → A, paging and collapsing a file all retire prior work.
            let revision = gesture
                .revision
                .fetch_add(1, Ordering::AcqRel)
                .wrapping_add(1);
            gesture.image.store(index, Ordering::Release);
            Self {
                gesture,
                index,
                revision,
                page,
                file,
            }
        }
    }

    struct Bridge {
        host: Arc<HostState>,
        work: mpsc::Sender<Work>,
        preview: watch::Sender<Option<PreviewRequest>>,
        active: Option<Arc<Gesture>>,
    }

    thread_local! {
        static BRIDGE: RefCell<Option<Bridge>> = const { RefCell::new(None) };
    }

    impl Bridge {
        fn request_preview(&self, gesture: Arc<Gesture>, index: usize, page: usize, file: bool) {
            self.preview
                .send_replace(Some(PreviewRequest::new(gesture, index, page, file)));
        }

        fn accept(
            &mut self,
            id: u64,
            action: u32,
            index: usize,
            version: i64,
            queue: u64,
            target: Option<MacPasteTarget>,
        ) -> bool {
            let received = Instant::now();
            if id == 0 || (action == PASTE) != target.is_some()
                || (queue != 0 && !matches!(action, START | CANCEL | PREVIEW | PASTE))
            {
                return false;
            }
            if action == START {
                if self.active.is_some()
                    || version < 0
                    || HostState::macos_quick_version() != Some(version)
                {
                    return false;
                }
                self.active = Some(Arc::new(Gesture {
                    id,
                    queue,
                    version,
                    capture_epoch: crate::macos_capture_feature::epoch(),
                    data: OnceLock::new(),
                    cancelled: Arc::new(AtomicBool::new(false)),
                    image: AtomicUsize::new(usize::MAX),
                    revision: AtomicUsize::new(0),
                    committing: AtomicBool::new(false),
                }));
            }
            let Some(gesture) = self.active.as_ref().filter(|g| g.id == id && g.queue == queue).cloned() else {
                return false;
            };
            if matches!(action, CANCEL | REMEMBER) {
                if action == REMEMBER && !gesture.committing.load(Ordering::Acquire) {
                    if let Some(data) = gesture.data.get() {
                        self.host.macos_quick_remember(data, index);
                    }
                }
                gesture.cancelled.store(true, Ordering::Release);
                self.preview.send_replace(None);
                self.active = None;
                return true;
            }
            if version != gesture.version || !gesture.live() || gesture.committing.load(Ordering::Acquire) {
                return false;
            }
            if action != START && !gesture.data.get().is_some_and(|s| index < s.rows.len()) {
                return false;
            }
            if matches!(action, PREVIEW_FILE | HIDE_FILE) {
                let Some(data) = gesture.data.get() else {
                    return false;
                };
                if target.is_some()
                    || version != gesture.version
                    || !gesture.preview_current(index)
                    || !data.can_preview_file(index)
                    || (action == PREVIEW_FILE && !self.host.macos_quick_request_file(data, index, 0))
                {
                    return false;
                }
                // A local preview has no authority to consume the paste
                // target. Hiding it retires even an unfinished decoder.
                self.request_preview(gesture, index, 0, action == PREVIEW_FILE);
                return true;
            }
            if action == PREVIEW {
                // The gesture may re-confirm the same row while a page is
                // loading. Do not replace that request with page zero.
                if self.preview.borrow().as_ref().is_some_and(|old| {
                    old.index == index && Arc::ptr_eq(&gesture, &old.gesture)
                        && (old.file || gesture.data.get().and_then(|data| data.rows.get(index))
                            .is_some_and(|row| row.preview_truncated))
                }) {
                    return true;
                }
                self.request_preview(gesture, index, 0, false);
                return true;
            }
            let command = match (action, target) {
                (START, None) => Action::Start,
                (COPY, None) => Action::Copy,
                (PASTE, Some(receiver)) => Action::Paste(receiver),
                (ARM, None) if gesture.data.get().is_some_and(|s| s.can_arm) => Action::Arm,
                (PIN, None)
                    if gesture.version == version
                        && gesture.can_pin()
                        && gesture.preview_current(index)
                        && gesture.data.get().is_some_and(|s| visible_image(s, index)) =>
                {
                    Action::Pin
                }
                (OPEN_LINK, None)
                    if gesture.version == version
                        && gesture.preview_current(index)
                        && gesture.data.get().is_some_and(|s| visible_link(s, index)) =>
                {
                    Action::OpenLink
                }
                (REVEAL, None)
                    if gesture.version == version
                        && gesture.preview_current(index)
                        && gesture.data.get().is_some_and(|s|
                            visible_row(s, index).is_some_and(|row| row.can_reveal)) =>
                {
                    Action::Reveal
                }
                (DELETE, None) if gesture.data.get().is_some_and(|s| s.can_delete) => {
                    Action::Delete
                }
                _ => return false,
            };
            if action != START {
                gesture.committing.store(true, Ordering::Release);
                self.preview.send_replace(None);
            }
            if self
                .work
                .try_send(Work {
                    gesture: gesture.clone(),
                    action: command,
                    index,
                    received,
                })
                .is_err()
            {
                gesture.cancelled.store(true, Ordering::Release);
                self.active = None;
                return false;
            }
            true
        }
    }

    // Page navigation is local to the preview. It cannot select a record,
    // publish a clipboard item, arm an action or change the paste target.
    extern "C" fn request_file_page(id: u64, index: u32, page: usize) -> bool {
        let index = index as usize;
        BRIDGE.try_with(|slot| {
            let slot = slot.try_borrow().ok()?;
            let bridge = slot.as_ref()?;
            let gesture = bridge.active.as_ref()?;
            let data = gesture.data.get()?;
            // A row can be revisited with a collapsed preview. Only a live
            // expansion can be paged, and only after an explicit click.
            if gesture.id != id || !bridge.preview.borrow().as_ref().is_some_and(|r| {
                r.file && r.index == index && Arc::ptr_eq(&r.gesture, gesture)
                    && gesture.request_current(index, r.revision)
            }) || !bridge.host.macos_quick_request_file(data, index, page) {
                return None;
            }
            bridge.request_preview(gesture.clone(), index, page, true);
            Some(())
        }).ok().flatten().is_some()
    }

    extern "C" fn request_text_page(id: u64, index: u32, page: usize) -> bool {
        let index = index as usize;
        BRIDGE.try_with(|slot| {
            let slot = slot.try_borrow().ok()?;
            let bridge = slot.as_ref()?;
            let gesture = bridge.active.as_ref()?;
            let data = gesture.data.get()?;
            if gesture.id != id
                || !gesture.preview_current(index)
                || !bridge.host.macos_quick_text_current(data, index)
            {
                return None;
            }
            bridge.request_preview(gesture.clone(), index, page, false);
            Some(())
        }).ok().flatten().is_some()
    }

    extern "C" fn send(
        id: u64, action: u32, index: u32, version: i64, queue: u64, raw: *mut c_void,
    ) -> bool {
        // Consume the retained focus snapshot on every path, even if no work
        // can be queued. A null paste receiver cannot become a Copy action.
        let target = (!raw.is_null()).then(|| unsafe { MacPasteTarget::from_raw(raw) });
        BRIDGE.with(|state| {
            let Ok(mut bridge) = state.try_borrow_mut() else {
                return false;
            };
            bridge
                .as_mut()
                .is_some_and(|b| b.accept(id, action, index as usize, version, queue, target))
        })
    }

    fn start(host: &HostState, g: &Gesture) -> Result<Vec<u8>, String> {
        let data = if g.queue == 0 {
            host.macos_quick_start(g.version, g.cancelled.clone())?
        } else {
            host.macos_quick_queue_start(g.queue, g.version, g.cancelled.clone())?
        };
        if data.queue_progress.is_some() != (g.queue != 0) {
            return Err(tr("连续粘贴已变化，请重试。", "The paste queue changed. Try again.").into());
        }
        let rows = (0..data.rows.len())
            .map(|index| {
                let mut row = visible_row(&data, index)?;
                if g.queue == 0 {
                    row.set_actions(data.row_actions(index), g.can_pin());
                }
                Some(row)
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| tr("无法预览这组记录。", "Could not preview these items."))?;
        let json = encode(
            &rows,
            data.selected,
            data.can_arm,
            data.can_delete,
            g.can_pin(),
            data.key_snapshot.to_le_bytes()[..6].try_into().unwrap(),
            data.queue_progress,
        )
        .ok_or_else(|| {
            tr(
                "便捷粘贴列表过大或为空。",
                "The Quick Paste list is empty or too large.",
            )
        })?;
        g.data
            .set(data)
            .map_err(|_| tr("便捷粘贴已过期。", "Quick Paste expired."))?;
        Ok(json)
    }

    fn visible_row(session: &MacQuickSession, index: usize) -> Option<DisplayRow<'_>> {
        let row = session.rows.get(index)?;
        let mut visible = display_row(
            [&row.title, &row.preview, &row.source],
            &row.kind,
            row.pinned,
            row.truncated,
            row.preview_truncated,
            session.mask_sensitive,
        )?;
        visible.can_open &= session.queue_progress.is_none();
        if visible.kind == "file" && session.queue_progress.is_none() && !session.mask_sensitive {
            visible.file_pages = session.file_preview_members(index);
            visible.can_preview_file = !visible.file_pages.is_empty();
        }
        visible.row_image &= session.can_preview_row(index);
        if visible.kind == "file" && (1..=50).contains(&row.file_count) {
            visible.file_count = Some(row.file_count);
            visible.can_reveal = session.queue_progress.is_none()
                && !session.mask_sensitive && row.file_count == 1
                && !visible.preview_truncated && !visible.preview.is_empty()
                && !visible.preview.contains(['/', '\r', '\n'])
                && session.can_reveal_file(index);
        }
        Some(visible)
    }

    fn visible_kind(session: &MacQuickSession, index: usize) -> Option<&'static str> {
        visible_row(session, index).map(|row| row.kind)
    }

    fn visible_link(session: &MacQuickSession, index: usize) -> bool {
        visible_row(session, index).is_some_and(|row| row.can_open)
    }

    fn visible_image(session: &MacQuickSession, index: usize) -> bool {
        visible_kind(session, index) == Some("image")
    }

    enum Frame {
        Text(Option<(String, usize)>),
        Rich(Vec<u8>),
        Image(Vec<u8>),
        File(u32, u32, Vec<u8>, Instant),
        Animation(GifPreview),
    }

    fn retire_file(session: u64, index: usize, page: usize) {
        unsafe {
            ec_quick_panel_file(session, index as u32, page, 0, 0, std::ptr::null(), 0, request_file_page)
        }
    }

    #[repr(C)]
    struct GifFrame {
        bgra: *const u8,
        bytes: usize,
        delay_ms: u32,
    }

    fn present_gif(session: u64, index: u32, gif: GifPreview) {
        // Each CGDataProvider holds one reference to the same immutable
        // worker buffers. No GIF bytes or compressed data reach AppKit.
        extern "C" fn retain(owner: *const c_void) {
            unsafe { Arc::increment_strong_count(owner.cast::<GifPreview>()) }
        }
        extern "C" fn release(owner: *const c_void, _: *const c_void, _: usize) {
            unsafe { Arc::decrement_strong_count(owner.cast::<GifPreview>()) }
        }
        let owner = Arc::new(gif);
        let (width, height) = owner.frames[0].buffer().dimensions();
        let frames = owner.frames.iter().map(|frame| {
            let pixels = frame.buffer().as_raw();
            GifFrame {
                bgra: pixels.as_ptr(),
                bytes: pixels.len(),
                delay_ms: gif_delay_ms(frame.delay()),
            }
        }).collect::<Vec<_>>();
        // The descriptors are borrowed only during this synchronous call.
        // Retained providers release their references on any thread.
        let source_frames = owner.source_frames;
        let raw = Arc::into_raw(owner);
        unsafe {
            ec_quick_panel_gif(
                session, index, width, height, frames.as_ptr(), frames.len(),
                source_frames, raw.cast(), retain, release,
            );
            drop(Arc::from_raw(raw));
        }
    }

    fn execute(host: &HostState, work: Work) -> Result<Output, String> {
        let g = work.gesture;
        if !g.live() {
            return Ok(Output::Done);
        }
        if matches!(work.action, Action::Start) {
            return start(host, &g).map(Output::List);
        }
        let data = g
            .data
            .get()
            .ok_or_else(|| tr("便捷粘贴已取消。", "Quick Paste was cancelled."))?;
        match work.action {
            Action::Copy => host.macos_quick_commit(data, work.index, None, work.received)?,
            Action::Paste(target) if g.queue != 0 => {
                host.macos_quick_queue_commit(data, work.index, target, work.received)?
            }
            Action::Paste(target) => {
                host.macos_quick_commit(data, work.index, Some(target), work.received)?
            }
            Action::Arm => host.macos_quick_arm(data, work.index)?,
            Action::Delete => host.macos_quick_delete(data, work.index, work.received)?,
            Action::Reveal => host.macos_quick_reveal(data, work.index, work.received)?,
            Action::OpenLink => {
                host.macos_quick_check_link(data, work.index)?;
                return Ok(Output::OpenLink {
                    index: work.index,
                    received: work.received,
                });
            }
            Action::Pin => {
                if !g.can_pin() {
                    return Ok(Output::Done);
                }
                // Reload the verified original. The AppKit thumbnail may be
                // downscaled and is never used as the pinned content.
                let bytes = host.macos_quick_image(data, work.index).ok_or_else(|| {
                    tr(
                        "图片已更改或不可用，无法贴图。",
                        "The image changed or is unavailable. Could not pin it.",
                    )
                    .to_owned()
                })?;
                if animated_gif(&bytes) {
                    return Err(tr("动图不支持静态贴图。", "Cannot pin an animated GIF as a still.").into());
                }
                return Ok(Output::Pin {
                    bytes,
                    index: work.index,
                    received: work.received,
                });
            }
            Action::Start => unreachable!(),
        }
        Ok(Output::Done)
    }

    fn complete(host: &HostState, g: &Gesture, result: Result<Output, String>) {
        if !g.live() {
            return;
        }
        if let (Ok(Output::List(bytes)), Some(data)) = (&result, g.data.get()) {
            // ec_quick_ready can synchronously close the panel or request a
            // frame. Do not borrow BRIDGE over this call.
            unsafe {
                ec_quick_ready(
                    g.id,
                    bytes.as_ptr(),
                    bytes.len(),
                    data.rows.len() as u32,
                    data.selected as u32,
                    data.can_arm,
                    data.can_delete,
                    data.key_snapshot,
                );
                // The worker might have encoded the model just before a
                // switch. Retire only this session, never its replacement.
                if !g.can_pin() {
                    ec_quick_panel_disable_pin(g.id);
                }
            };
            return;
        }
        let result = result.and_then(|output| {
            if let Output::OpenLink { index, received } = output {
                let data = g
                    .data
                    .get()
                    .filter(|s| visible_link(s, index))
                    .ok_or_else(|| tr("已无法打开此网址。", "This link is no longer available."))?;
                if !unsafe { ec_quick_link_current(g.id, index as u32, g.version) } {
                    return Err(tr("预览已失效，请重试。", "The preview expired. Try again.").into());
                }
                let body = host.macos_quick_claim_link(data, index, received)?;
                return host.open_macos_link(&body);
            }
            if let Output::Pin {
                bytes,
                index,
                received,
            } = output
            {
                if !g.can_pin() {
                    return Ok(());
                }
                let data = g
                    .data
                    .get()
                    .ok_or_else(|| tr("便捷粘贴已取消。", "Quick Paste was cancelled."))?;
                host.macos_quick_claim_pin(data, index, received)?;
                rustshot::macos_pin::pin_image(&bytes).map_err(|err| err.to_string())?;
            }
            Ok(())
        });
        BRIDGE.with(|slot| {
            if let Some(b) = slot
                .borrow_mut()
                .as_mut()
                .filter(|b| b.active.as_ref().is_some_and(|a| a.id == g.id))
            {
                b.active = None;
                b.preview.send_replace(None);
            }
        });
        let message = result.err().unwrap_or_default();
        unsafe { ec_quick_finish(g.id, message.as_ptr(), message.len()) };
    }

    extern "C" fn key_snapshot() -> u64 {
        BRIDGE.try_with(|slot| {
            slot.try_borrow().ok()?.as_ref()?.host.macos_quick_key_snapshot()
        }).ok().flatten().unwrap_or(u64::MAX)
    }

    pub(crate) fn recorded_letter() -> Option<String> {
        let vk = unsafe { ec_quick_record_letter() };
        vk.is_ascii_uppercase().then(|| char::from(vk).to_string())
    }

    pub(crate) fn check_action_keys(
        config: &cliphost_core::settings_form::QuickPasteConfig, field: &str,
    ) -> Result<(), String> {
        use cliphost_core::settings_form::macos_quick_keys::{codes, FIELDS};
        if cliphost_core::is_headless() {
            return Ok(());
        }
        for (key, vk) in FIELDS.into_iter().zip(codes(config)) {
            if field != "ResetQuickPasteKeys" && field != key {
                continue;
            }
            if !unsafe { ec_quick_check_key(vk) } {
                let label = match vk {
                    0x70..=0x83 => format!("F{}", vk - 0x6f),
                    _ => char::from(vk).to_string(),
                };
                return Err(format!("⌥{label} {}", tr(
                    "已被占用或不可用，请换一个键。",
                    "is already taken or unavailable. Choose a different key.",
                )));
            }
        }
        Ok(())
    }

    enum RowUpdate {
        Keep,
        Paint(image::RgbaImage, Instant),
    }

    fn row_update(
        host: &HostState, request: &PreviewRequest, index: usize, loaded: bool,
    ) -> Option<RowUpdate> {
        let gesture = &request.gesture;
        let current = || gesture.request_current(request.index, request.revision);
        let data = gesture.data.get()?;
        if !current() || !data.can_preview_row(index) || !host.macos_quick_row_unchanged(data, index) {
            return None;
        }
        if loaded {
            // Recheck visible receipts and metadata, never reread image bytes
            // while the cached pixels still match the same file.
            return Some(RowUpdate::Keep);
        }
        let bytes = host.macos_quick_image(data, index)?;
        if !current() {
            return None;
        }
        let pixels = row_thumbnail(bytes)?;
        if !current() || !host.macos_quick_row_unchanged(data, index) {
            return None;
        }
        Some(RowUpdate::Paint(pixels, Instant::now()))
    }

    fn install_rows(
        host: Arc<HostState>, mut rows: watch::Receiver<Option<PreviewRequest>>, cx: &mut gpui::App,
    ) {
        use std::time::Duration;
        // A separate, serial worker keeps list work off the selected image's
        // critical path. The watch channel retains only the latest viewport.
        cx.spawn(async move |cx| {
            let mut monitoring = false;
            loop {
                let changed = if monitoring {
                    tokio::select! {
                        change = rows.changed() => {
                            if change.is_err() { break; }
                            true
                        }
                        _ = cx.background_executor().timer(Duration::from_millis(400)) => false,
                    }
                } else {
                    if rows.changed().await.is_err() { break; }
                    true
                };
                monitoring = false;
                if changed {
                    // Coalesce a wheel burst before any file access. Fast
                    // key-up pastes need no list thumbnails.
                    cx.background_executor().timer(Duration::from_millis(75)).await;
                }
                // If a selection change races the monitor timer, leave the
                // notification pending for a full pass over the new viewport.
                let request = if changed {
                    rows.borrow_and_update().clone()
                } else {
                    rows.borrow().clone()
                };
                let Some(request) = request else { continue };
                let g = &request.gesture;
                let current = || g.request_current(request.index, request.revision);
                let Some(data) = g.data.get() else { continue };
                if !current() || data.mask_sensitive { continue; }
                let (mut first, mut visible, mut loaded) = (0, 0, 0);
                let revision = unsafe { ec_quick_panel_rows(g.id, &mut first, &mut visible, &mut loaded) };
                if revision == 0 { continue; }
                for (index, cached) in row_slots(first, visible, loaded, data.rows.len()) {
                    if !current() { break; }
                    if !cached && !changed { continue; }
                    let owner = host.clone();
                    let batch = request.clone();
                    let update = cx.background_executor()
                        .spawn(async move { row_update(&owner, &batch, index, cached) }).await;
                    if !current() { break; }
                    match update {
                        Some(RowUpdate::Keep) => monitoring = true,
                        Some(RowUpdate::Paint(pixels, verified))
                            if verified.elapsed() <= Duration::from_millis(150)
                                && host.macos_quick_row_current(data, index) && current() =>
                        {
                            monitoring |= unsafe {
                                ec_quick_panel_row(g.id, revision, index as u32, pixels.width(),
                                    pixels.height(), pixels.as_ptr(), pixels.len())
                            };
                        }
                        _ if cached => unsafe {
                            ec_quick_panel_row(g.id, revision, index as u32, 0, 0, std::ptr::null(), 0);
                        },
                        _ => {}
                    }
                }
            }
        }).detach();
    }

    pub fn install(host: Arc<HostState>, cx: &mut gpui::App) {
        let (work, mut jobs) = mpsc::channel::<Work>(4);
        let (preview, mut frames) = watch::channel::<Option<PreviewRequest>>(None);
        install_rows(host.clone(), frames.clone(), cx);
        BRIDGE.with(|slot| {
            slot.replace(Some(Bridge {
                host: host.clone(),
                work,
                preview,
                active: None,
            }))
        });
        unsafe { ec_quick_install(send, key_snapshot, cliphost_core::i18n::is_english()) };
        let worker = host.clone();
        cx.spawn(async move |cx| {
            while let Some(job) = jobs.recv().await {
                let g = job.gesture.clone();
                if !g.live() {
                    continue;
                }
                let pinning = matches!(job.action, Action::Pin);
                let host = worker.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { execute(&host, job) })
                    .await;
                // Even a decoder error belongs to the original tool session.
                if pinning && !g.can_pin() {
                    complete(&worker, &g, Ok(Output::Done));
                } else {
                    complete(&worker, &g, result);
                }
            }
        })
        .detach();
        // One decoder, latest selection wins. Rapid wheel movement cannot
        // enqueue a separate large allocation per row.
        cx.spawn(async move |cx| {
            while frames.changed().await.is_ok() {
                let Some(PreviewRequest { gesture: g, index, revision, page, file }) =
                    frames.borrow_and_update().clone()
                else {
                    continue;
                };
                if !g.request_current(index, revision) {
                    continue;
                }
                let owner = host.clone();
                let active = g.clone();
                let frame = cx
                    .background_executor()
                    .spawn(async move {
                        let data = active.data.get()?;
                        if !active.request_current(index, revision) {
                            return None;
                        }
                        match visible_kind(data, index)? {
                            "file" if file => {
                                let (width, height, pixels) =
                                    owner.macos_quick_file_pixels(data, index, page, || {
                                        active.request_current(index, revision)
                                    })?;
                                Some(Frame::File(width, height, pixels, Instant::now()))
                            }
                            "text" | "link" | "html" if data.rows[index].preview_truncated => {
                                Some(Frame::Text(owner.macos_quick_text_page(data, index, page)))
                            }
                            "html" => {
                                let html = owner.macos_quick_html(data, index)?;
                                let bytes = crate::view::macos_hover::quick_rich_preview(
                                    &html,
                                    &data.rows[index].preview,
                                    data.mask_sensitive,
                                )?;
                                // Recheck the session, board and full item receipt after parsing.
                                if !active.preview_current(index)
                                    || owner.macos_quick_html(data, index)? != html
                                {
                                    return None;
                                }
                                Some(Frame::Rich(bytes))
                            }
                            "image" => {
                                let bytes = owner.macos_quick_image(data, index)?;
                                let current = || active.request_current(index, revision);
                                if !current() {
                                    return None;
                                }
                                if matches!(bytes.get(..6), Some(b"GIF87a" | b"GIF89a")) {
                                    let gif = crate::view::macos_hover::quick_gif(&bytes, current)?;
                                    drop(bytes);
                                    // A full animation can outlive a record edit. Recheck
                                    // its receipt, managed image digest and board version.
                                    if !current() || owner.macos_quick_image(data, index).is_none() {
                                        return None;
                                    }
                                    return Some(Frame::Animation(gif));
                                }
                                crate::view::macos_hover::quick_thumbnail(bytes).map(Frame::Image)
                            }
                            _ => None,
                        }
                    })
                    .await;
                if g.request_current(index, revision) {
                    match frame {
                        Some(Frame::Text(result)) => {
                            let (text, pages) = result
                                .filter(|_| {
                                    g.data.get().is_some_and(|data| {
                                        host.macos_quick_text_current(data, index)
                                    })
                                })
                                .unwrap_or_default();
                            if !g.request_current(index, revision) {
                                continue;
                            }
                            unsafe {
                                ec_quick_panel_text(
                                    g.id, index as u32, page, pages, text.as_ptr(), text.len(),
                                    request_text_page,
                                );
                            }
                        }
                        Some(Frame::Rich(bytes)) => unsafe {
                            ec_quick_panel_rich(g.id, index as u32, bytes.as_ptr(), bytes.len())
                        },
                        Some(Frame::Image(bytes)) => unsafe {
                            ec_quick_panel_image(g.id, index as u32, bytes.as_ptr(), bytes.len())
                        },
                        Some(Frame::File(w, h, pixels, verified)) => {
                            let valid = g
                                .data
                                .get()
                                .is_some_and(|data| host.macos_quick_file_current(data, index));
                            if !g.request_current(index, revision) {
                                continue;
                            }
                            if !valid || verified.elapsed() > std::time::Duration::from_millis(150)
                            {
                                retire_file(g.id, index, page);
                                continue;
                            }
                            unsafe {
                                ec_quick_panel_file(
                                    g.id,
                                    index as u32,
                                    page,
                                    w,
                                    h,
                                    pixels.as_ptr(),
                                    pixels.len(),
                                    request_file_page,
                                );
                            }
                            // Revalidate metadata while this one thumbnail is
                            // on screen. No persistent file handle or cache.
                            let checker = host.clone();
                            cx.spawn(async move |cx| {
                                while g.request_current(index, revision) {
                                    cx.background_executor()
                                        .timer(std::time::Duration::from_millis(150))
                                        .await;
                                    if !g.request_current(index, revision) {
                                        break;
                                    }
                                    let owner = checker.clone();
                                    let active = g.clone();
                                    let valid = cx
                                        .background_executor()
                                        .spawn(async move {
                                            active.request_current(index, revision)
                                                && active.data.get().is_some_and(|data| {
                                                    owner.macos_quick_file_unchanged(data, index, page)
                                                })
                                        })
                                        .await;
                                    if !valid {
                                        if g.request_current(index, revision) {
                                            retire_file(g.id, index, page);
                                        }
                                        break;
                                    }
                                }
                            })
                            .detach();
                        }
                        Some(Frame::Animation(gif)) => present_gif(g.id, index as u32, gif),
                        None if file => retire_file(g.id, index, page),
                        // Only image rows react to a missing thumbnail.
                        None => unsafe {
                            ec_quick_panel_image(g.id, index as u32, std::ptr::null(), 0)
                        },
                    }
                }
            }
        })
        .detach();
    }

    pub fn refresh_language(english: bool) {
        unsafe { ec_quick_language(english) }
    }

    pub fn open_copy() {
        unsafe { ec_quick_copy() }
    }

    pub(crate) fn interrupt_for_mask_change() {
        unsafe { ec_quick_interrupt() }
    }

    pub(crate) fn capture_feature_changed() {
        // Keep previews, links and the original clipboard destination live.
        unsafe { ec_quick_panel_disable_pin(0) }
    }

    #[test]
    fn macos_quick_file_thumbnail_expires_on_hide_switch_and_commit() {
        let gesture = Arc::new(Gesture {
            id: 12,
            queue: 0,
            version: 4,
            capture_epoch: crate::macos_capture_feature::epoch(),
            data: OnceLock::new(),
            cancelled: Arc::new(AtomicBool::new(false)),
            image: AtomicUsize::new(usize::MAX),
            revision: AtomicUsize::new(0),
            committing: AtomicBool::new(false),
        });
        let request = |index, file| PreviewRequest::new(gesture.clone(), index, 0, file);
        let current = |r: &PreviewRequest| r.file && gesture.request_current(r.index, r.revision);
        assert!(!current(&request(1, false)));
        let first = request(1, true);
        assert!(current(&first));
        let next = PreviewRequest::new(gesture.clone(), 1, 1, true);
        assert!(current(&next) && !current(&first));
        let back = request(1, true);
        assert!(current(&back) && !current(&next) && !current(&first));
        assert!(!current(&request(1, false)) && !current(&back));
        let reopened = request(1, true);
        assert!(current(&reopened));
        request(2, false);
        let returned = request(1, false);
        assert!(!current(&reopened) && !current(&returned));
        let last = request(1, true);
        gesture.committing.store(true, Ordering::Release);
        assert!(!current(&last));
    }

    #[test]
    fn macos_quick_gif_rejects_stale_selection_revision() {
        let gesture = Gesture {
            id: 10,
            queue: 0,
            version: 3,
            capture_epoch: crate::macos_capture_feature::epoch(),
            data: OnceLock::new(),
            cancelled: Arc::new(AtomicBool::new(false)),
            image: AtomicUsize::new(1),
            revision: AtomicUsize::new(7),
            committing: AtomicBool::new(false),
        };
        assert!(gesture.request_current(1, 7));
        gesture.image.store(2, Ordering::Release);
        assert!(!gesture.request_current(1, 7));
        gesture.revision.store(9, Ordering::Release);
        gesture.image.store(1, Ordering::Release);
        assert!(!gesture.request_current(1, 7));
        assert!(gesture.request_current(1, 9));
        gesture.committing.store(true, Ordering::Release);
        assert!(!gesture.request_current(1, 9));
        gesture.committing.store(false, Ordering::Release);
        gesture.cancelled.store(true, Ordering::Release);
        assert!(!gesture.request_current(1, 9));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(rows: &[DisplayRow<'_>], selected: usize, arm: bool, delete: bool, pin: bool) -> Option<Vec<u8>> {
        super::encode(rows, selected, arm, delete, pin, [b'D', b'F', b'Q', 0x28, 0, 0], None)
    }

    #[test]
    fn macos_quick_queue_preview_encodes_only_remaining_progress_and_navigation() {
        let rows = [
            display_row(["name", "private", "token=abc123"], "TextClipItem", false, false, false, true).unwrap(),
            display_row(["image", "", "Notes"], "ImageClipItem", true, false, false, false).unwrap(),
        ];
        let bytes = super::encode(&rows, 0, false, false, false, *b"DFJKPO", Some((2, 3))).unwrap();
        let json = String::from_utf8(bytes).unwrap();
        let model: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(model["queueNext"], 2);
        assert_eq!(model["items"].as_array().unwrap().len(), 2);
        assert_eq!(model["items"][0]["kind"], "masked");
        assert_eq!(model["items"][1]["kind"], "image");
        assert_eq!(model["actionKeys"], serde_json::json!([0, 0, 74, 75, 0, 0]));
        for key in ["canPin", "canDelete", "canArm"] {
            assert_eq!(model[key], false);
        }
        for hidden in ["private", "abc123", "Notes", "source", "recordId", "queueToken", "receipt"] {
            assert!(!json.contains(hidden));
        }
        let normal = encode(&rows, 0, true, true, true).unwrap();
        let model: serde_json::Value = serde_json::from_slice(&normal).unwrap();
        assert!(model.get("queueNext").is_none());
    }

    #[test]
    fn macos_quick_queue_preview_rejects_bad_progress_and_actions() {
        let row = || display_row(["a", "b", ""], "TextClipItem", false, false, false, false).unwrap();
        let mut rows = [row(), row()];
        let queue = Some((2, 3));
        let keys = *b"DFJKPO";
        for bounds in [(0, 1), (3, 2), (1, 3), (2, 2), (50, 51), (1, u32::MAX)] {
            assert!(super::encode(&rows, 0, false, false, false, keys, Some(bounds)).is_none());
        }
        assert!(super::encode(&rows, 1, false, false, false, keys, queue).is_none());
        assert!(super::encode(&rows, 0, true, false, false, keys, queue).is_none());
        assert!(super::encode(&rows, 0, false, true, false, keys, queue).is_none());
        assert!(super::encode(&rows, 0, false, false, true, keys, queue).is_none());
        rows[1].can_open = true;
        assert!(super::encode(&rows, 0, false, false, false, keys, queue).is_none());
        rows[1].can_open = false;
        rows[0].can_preview_file = true;
        assert!(super::encode(&rows, 0, false, false, false, keys, queue).is_none());
    }

    #[test]
    fn macos_quick_keys_panel_receives_only_six_labels() {
        let row = display_row(["t", "text", ""], "TextClipItem", false, false, false, false).unwrap();
        let json = super::encode(&[row], 0, true, false, false, [0, 0x83, b'A', 0x28, b'P', b'O'], None).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&json).unwrap();
        assert_eq!(value["actionKeys"], serde_json::json!([0, 131, 65, 40, 80, 79]));
        assert_eq!(value["canDelete"], false);
        assert_eq!(value["canArm"], true);
        assert!(value.get("keySnapshot").is_none());
    }

    #[test]
    fn macos_quick_keys_actions_require_the_displayed_capability_and_preserve_slot_order() {
        let mut image = display_row(["", "", ""], "ImageClipItem", false, false, false, false).unwrap();
        image.set_actions([1, 3], false);
        assert_eq!(image.row_actions, [0, 0]);
        // A large preview may be available without a small list thumbnail.
        image.row_image = false;
        image.set_actions([1, 3], true);
        let mut link = display_row(["", "https://example.org", ""], "LinkClipItem", false, false, false, false).unwrap();
        link.set_actions([1, 2], true);
        let mut file = display_row(["report", "report.pdf", "/private/report.pdf"], "FileClipItem", false, false, false, false).unwrap();
        file.can_reveal = true;
        file.file_count = Some(2);
        file.set_actions([3, 2], true);
        assert_eq!(file.row_actions, [0, 0]);
        file.file_count = Some(1);
        file.set_actions([3, 2], true);
        assert!(super::encode(std::slice::from_ref(&file), 0, false, false, false, *b"DFJKPO", Some((1, 1))).is_none());
        let mut hidden = display_row(["", "password=abc123", ""], "TextClipItem", false, false, false, true).unwrap();
        hidden.set_actions([2, 3], true);
        let json = super::encode(&[image, link, file, hidden], 0, true, true, true, *b"DFJKPO", None).unwrap();
        let wire: serde_json::Value = serde_json::from_slice(&json).unwrap();
        for (i, slots) in [[1, 0], [0, 2], [3, 0], [0, 0]].iter().enumerate() {
            assert_eq!(wire["items"][i]["rowActions"], serde_json::json!(slots));
        }
        assert_eq!(wire["items"][2]["canReveal"], true);
        assert!(!wire.to_string().contains("/private/"));
    }

    #[test]
    fn macos_capture_feature_quick_keeps_image_preview_and_list_commands() {
        let image = display_row(["", "", ""], "ImageClipItem", true, false, false, false).unwrap();
        for enabled in [true, false] {
            let bytes = encode(std::slice::from_ref(&image), 0, true, true, enabled).unwrap();
            let model: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(model["canPin"], enabled);
            assert_eq!(model["canArm"], true);
            assert_eq!(model["canDelete"], true);
            assert_eq!(model["items"][0]["kind"], "image");
            assert_eq!(model["items"][0]["pinned"], true);
        }
    }

    #[test]
    fn macos_quick_display_masks_the_whole_row_and_never_sends_source_or_ids() {
        for (title, summary, source, clipped) in [
            ("密码：abc123", "private", "Notes", false),
            ("private", "password=abc123", "Notes", false),
            ("private", "private", "token=abc123", false),
            ("private", "cut short", "Notes", true),
        ] {
            let row =
                display_row([title, summary, source], "TextClipItem", false, clipped, false, true).unwrap();
            assert_eq!(row.kind, "masked");
            assert!(row.title.is_empty() && row.preview.is_empty());
            let json = String::from_utf8(encode(&[row], 0, false, false, false).unwrap()).unwrap();
            for value in ["private", "abc123", "Notes", "source", "recordId"] {
                assert!(!json.contains(value));
            }
        }
        let row = display_row(
            ["工作", "第一行\n第二行", "Notes"],
            "HtmlClipItem",
            true,
            false,
            false,
            false,
        )
        .unwrap();
        assert!(encode(&[row], 1, false, false, false).is_none());
        assert!(display_row(["", "", ""], "ActionClipItem", false, false, false, false).is_none());
        let rows = (0..=MAX_ROWS)
            .map(|_| display_row(["t", "v", ""], "TextClipItem", false, false, false, false).unwrap())
            .collect::<Vec<_>>();
        assert!(encode(&rows, 0, false, false, false).is_none());
        let val: serde_json::Value =
            serde_json::from_slice(&encode(&rows[..1], 0, true, true, true).unwrap()).unwrap();
        assert_eq!(val["canArm"], true);
        assert_eq!(val["canDelete"], true);
        assert_eq!(val["selected"], 0);
    }

    #[test]
    fn macos_quick_localizes_generated_labels_and_preserves_user_text() {
        let row =
            display_row(["图片", "", ""], "ImageClipItem", true, false, false, false).unwrap();
        assert_eq!(row.kind, "image");
        assert!(row.title.is_empty() && row.pinned);
        let user =
            display_row(["图片", "Hidden content", ""], "TextClipItem", false, false, false, false).unwrap();
        assert_eq!((user.title, user.preview), ("图片", "Hidden content"));
        let hidden =
            display_row(["Image", "", "password=abc123"], "ImageClipItem", false, false, false, true).unwrap();
        assert_eq!(hidden.kind, "masked");
        assert!(hidden.title.is_empty() && hidden.preview.is_empty());
    }

    #[test]
    fn macos_quick_links_require_a_complete_unmasked_http_body() {
        let address = "https://example.org/path";
        for (kind, body) in [("LinkClipItem", address), ("TextClipItem", "http://example.org/")] {
            let row = display_row(["caption", body, "Notes"], kind, false, false, false, true).unwrap();
            assert!(row.can_open);
            let json: serde_json::Value =
                serde_json::from_slice(&encode(&[row], 0, false, false, false).unwrap()).unwrap();
            assert_eq!(json["items"][0]["canOpen"], true);
            assert_eq!(json["items"][0]["preview"], body);
        }
        for (kind, text, source, truncated, mask) in [
            ("LinkClipItem", address, "", true, false),
            ("LinkClipItem", address, "password=abc123", false, true),
            ("LinkClipItem", "https://a:b@example.org/", "", false, false),
            ("TextClipItem", "https://example.org/?token=abc123", "", false, false),
            ("TextClipItem", "https://example.org/\nsecond", "", false, false),
            ("TextClipItem", "open https://example.org/", "", false, false),
            ("LinkClipItem", "file:///private/file", "", false, false),
            ("LinkClipItem", "javascript:alert(1)", "", false, false),
            ("TextClipItem", "ordinary caption", "", false, false),
            ("HtmlClipItem", address, "", false, false),
            ("QQRichTextItem", address, "", false, false),
            ("FileClipItem", address, "", false, false),
            ("ImageClipItem", address, "", false, false),
        ] {
            let row = display_row([address, text, source], kind, false, truncated, false, mask).unwrap();
            assert!(!row.can_open, "{kind}");
        }
    }

    #[test]
    fn macos_quick_swatch_uses_complete_visible_plain_text_only() {
        for (value, rgba) in [
            (" #abc ", [170, 187, 204, 255]),
            ("#11223380", [17, 34, 51, 128]),
            ("rgba(255,0,0,0.5)", [255, 0, 0, 128]),
            ("rgb(100% 0% 50% / 50%)", [255, 0, 128, 128]),
            ("hsl(120,100%,50%)", [0, 255, 0, 255]),
        ] {
            let row = display_row(["title", value, ""], "TextClipItem", false, false, false, false).unwrap();
            assert_eq!(row.swatch, Some(rgba));
            let model = serde_json::to_value(row).unwrap();
            assert_eq!(model["swatch"], serde_json::json!(rgba));
            assert_eq!(model["preview"], value);
        }
        for text in ["#abcd", "color #abc", "#abc\n#def", "rgb(?)", "#1234567"] {
            assert!(swatch("text", text, false).is_none());
        }
        for (kind, text, source, truncated, masked) in [
            ("HtmlClipItem", "#abc", "", false, false),
            ("FileClipItem", "#abc", "", false, false),
            ("TextClipItem", "plain", "", false, false),
            ("TextClipItem", "#abc", "", true, false),
            ("TextClipItem", "#abc", "token=abc123", false, true),
        ] {
            let row = display_row(["#123", text, source], kind, true, truncated, false, masked).unwrap();
            let model = serde_json::to_value(row).unwrap();
            assert!(model.get("swatch").is_none());
            if masked {
                assert_eq!(model["kind"], "masked");
                assert_eq!(model["preview"], "");
            }
        }
    }

    #[test]
    fn macos_quick_preview_only_reports_unmasked_body_truncation() {
        let text = ["caption", "https://example.org/", "Notes"];
        for (metadata, body, mask, reported, kind) in [
            (true, false, false, false, "text"),
            (false, true, false, true, "text"),
            (true, true, true, false, "masked"),
            (false, true, true, false, "masked"),
        ] {
            let row = display_row(text, "TextClipItem", false, metadata, body, mask).unwrap();
            assert_eq!(row.kind, kind);
            assert!(!row.can_open);
            let json: serde_json::Value =
                serde_json::from_slice(&encode(&[row], 0, false, false, false).unwrap()).unwrap();
            assert_eq!(json["items"][0]["previewTruncated"], reported);
            assert_eq!(json["items"][0]["preview"], if mask { "" } else { text[1] });
        }
    }

    #[test]
    fn macos_quick_gif_frames_pin_policy_and_cancellation() {
        use crate::view::macos_hover::quick_gif;
        use image::{codecs::gif::GifEncoder, Delay, Frame, Rgba, RgbaImage};
        let fixture = |count: u8| {
            let mut bytes = Vec::new();
            {
                let mut encoder = GifEncoder::new(&mut bytes);
                for i in 0..count {
                    let mut pixels = RgbaImage::from_pixel(2, 1, Rgba([20, 35, 90 + i, 255]));
                    pixels.put_pixel(1, 0, Rgba([255, 99, 25, 0]));
                    let delay = Delay::from_numer_denom_ms(60 + 20 * u32::from(i), 1);
                    encoder.encode_frame(Frame::from_parts(pixels, 0, 0, delay)).unwrap();
                }
            }
            bytes
        };
        let bytes = fixture(2);
        assert!(animated_gif(&bytes));
        let gif = quick_gif(&bytes, || true).unwrap();
        assert_eq!((gif.source_frames, gif.frames.len()), (2, 2));
        for (i, frame) in gif.frames.iter().enumerate() {
            assert_eq!(gif_delay_ms(frame.delay()), 60 + i as u32 * 20);
            assert_eq!(frame.buffer().get_pixel(0, 0).0, [90 + i as u8, 35, 20, 255]);
            assert_eq!(frame.buffer().get_pixel(1, 0).0, [0, 0, 0, 0]);
        }
        assert_eq!(gif_delay_ms(Delay::from_numer_denom_ms(0, 1)), 100);
        assert_eq!(gif_delay_ms(Delay::from_numer_denom_ms(10, 1)), 20);
        let still = fixture(1);
        assert!(!animated_gif(&still));
        assert_eq!(quick_gif(&still, || true).unwrap().source_frames, 1);
        let many = fixture(61);
        assert!(animated_gif(&many));
        let fallback = quick_gif(&many, || true).unwrap();
        assert_eq!((fallback.source_frames, fallback.frames.len()), (61, 1));
        let checks = std::cell::Cell::new(0);
        assert!(quick_gif(&bytes, || {
            checks.set(checks.get() + 1);
            checks.get() < 4
        }).is_none());
        assert_eq!(checks.get(), 4);
        assert!(quick_gif(&bytes[..bytes.len() - 1], || true).is_none());
        assert!(quick_gif(b"GIF89a", || true).is_none());
    }

    #[test]
    fn macos_quick_rows_limit_work_to_visible_unmasked_managed_images() {
        assert_eq!(row_slots(4, 0b100000101, 0b100, 15), [(4, false), (6, true), (12, false)]);
        assert_eq!(row_slots(253, 0x1ff, 0, 256), [(253, false), (254, false), (255, false)]);
        assert!(row_slots(0, 1, 0, 0).is_empty());
        assert!(row_slots(u32::MAX, 1, 0, 3).is_empty());
        assert!(row_slots(0, 0x200, 0, 11).is_empty());
        assert!(row_slots(1, 1, 2, 10).is_empty());
        for (kind, mask, allowed) in [
            ("ImageClipItem", false, true), ("ImageClipItem", true, false),
            ("FileClipItem", false, false), ("TextClipItem", false, false),
            ("HtmlClipItem", false, false),
        ] {
            let row = display_row(["", "", ""], kind, false, false, false, mask).unwrap();
            assert_eq!(row.row_image, allowed);
        }
        let mut file = display_row(["a", "a\nb", ""], "FileClipItem", false, false, false, false).unwrap();
        file.file_count = Some(2);
        let masked = display_row(["", "", "password=demo"], "ImageClipItem", false, false, false, true).unwrap();
        let wire: serde_json::Value = serde_json::from_slice(&encode(&[file, masked], 0, false, false, false).unwrap()).unwrap();
        assert_eq!(wire["items"][0]["fileCount"], 2);
        assert_eq!(wire["items"][1]["kind"], "masked");
        assert_eq!(wire["items"][1]["rowImage"], false);
        assert!(wire["items"][1].get("fileCount").is_none());
    }

    #[test]
    fn macos_quick_file_pages_expose_only_positions_and_never_extend_queue_access() {
        let mut row = display_row(
            ["copy", "notes.txt\nx.png\nx.png", "Finder"], "FileClipItem", false, false, false, false,
        ).unwrap();
        row.file_count = Some(3);
        row.can_preview_file = true;
        row.file_pages = vec![1, 2];
        let rows = [row];
        let wire: serde_json::Value = serde_json::from_slice(&encode(&rows, 0, false, false, false).unwrap()).unwrap();
        assert_eq!(wire["items"][0]["filePages"], serde_json::json!([1, 2]));
        assert_eq!(wire["items"][0]["canReveal"], false);
        assert!(super::encode(&rows, 0, false, false, false, [0; 6], Some((1, 1))).is_none());
    }

    #[test]
    fn macos_quick_rows_keep_small_static_rasters_and_gif_first_frames() {
        use image::{codecs::gif::GifEncoder, DynamicImage, Frame, ImageFormat, Rgba, RgbaImage};
        let source = RgbaImage::from_pixel(240, 120, Rgba([18, 230, 48, 255]));
        let mut png = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(source.clone()).write_to(&mut png, ImageFormat::Png).unwrap();
        let still = row_thumbnail(png.into_inner()).unwrap();
        assert_eq!(still.dimensions(), (64, 32));
        assert_eq!(still.get_pixel(12, 12).0, [18, 230, 48, 255]);
        let mut bytes = Vec::new();
        {
            let mut gif = GifEncoder::new(&mut bytes);
            gif.encode_frame(Frame::new(source)).unwrap();
            gif.encode_frame(Frame::new(RgbaImage::from_pixel(240, 120, Rgba([240, 4, 15, 255])))).unwrap();
        }
        let first = row_thumbnail(bytes).unwrap();
        assert_eq!(first.dimensions(), (64, 32));
        assert!(first.get_pixel(12, 12).0[1] > 200);
        assert!(row_thumbnail(Vec::new()).is_none());
        assert!(row_thumbnail(vec![0; 8 * 1024 * 1024 + 1]).is_none());
    }

    #[test]
    fn macos_quick_thumbnails_preserve_channel_order_and_bound_memory() {
        use crate::view::macos_hover::quick_thumbnail;
        use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
        let raster = RgbaImage::from_pixel(1700, 850, Rgba([192, 80, 4, 255]));
        let mut encoded = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(raster)
            .write_to(&mut encoded, ImageFormat::Png)
            .unwrap();
        let thumb = quick_thumbnail(encoded.into_inner()).unwrap();
        assert!(thumb.len() < 3 * 1024 * 1024);
        let result = image::load_from_memory(&thumb).unwrap().into_rgba8();
        assert_eq!(result.dimensions(), (640, 320));
        assert_eq!(result.get_pixel(5, 5).0, [192, 80, 4, 255]);
        assert!(quick_thumbnail(b"not an image".to_vec()).is_none());
    }
}
