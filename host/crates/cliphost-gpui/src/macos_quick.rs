//! A quick-paste gesture lives from the Carbon press or explicit menu command
//! to one guarded host operation. Cocoa owns focus and the preview window.
//! The panel gets only display strings and a thumbnail, never a record ID,
//! original file name to open or transferable clipboard payload.
use serde::Serialize;

const MAX_ROWS: usize = 256;
const MAX_JSON: usize = 8 * 1024 * 1024;

#[derive(Serialize)]
struct DisplayRow<'a> {
    title: &'a str,
    preview: &'a str,
    kind: &'static str,
    pinned: bool,
    #[serde(rename = "canOpen")]
    can_open: bool,
    #[serde(rename = "previewTruncated")]
    preview_truncated: bool,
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
            preview_truncated: false,
        }
    } else {
        DisplayRow {
            // The image row's generated type label follows the panel locale.
            title: if kind == "image" { "" } else { title },
            preview,
            kind,
            pinned,
            preview_truncated,
            // Only the entire visible body can authorize a click. Neither
            // titles nor URLs inside rich content are navigation targets.
            can_open: !truncated
                && matches!(kind, "link" | "text")
                && cliphost_core::macos_link::validated_url(preview).is_some()
                && !crate::sensitive_text::contains_sensitive_text(preview),
        }
    })
}

fn encode(
    rows: &[DisplayRow<'_>],
    selected: usize,
    can_arm: bool,
    can_delete: bool,
) -> Option<Vec<u8>> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Display<'a> {
        items: &'a [DisplayRow<'a>],
        selected: usize,
        can_arm: bool,
        can_delete: bool,
    }
    if selected >= rows.len() || rows.len() > MAX_ROWS {
        return None;
    }
    let bytes = serde_json::to_vec(&Display {
        items: rows,
        selected,
        can_arm,
        can_delete,
    })
    .ok()?;
    (bytes.len() <= MAX_JSON).then_some(bytes)
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub use native::{install, open_copy, refresh_language};

#[cfg(all(target_os = "macos", feature = "fusion"))]
mod native {
    use super::*;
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

    unsafe extern "C" {
        fn ec_quick_install(
            send: extern "C" fn(u64, u32, u32, i64, *mut c_void) -> bool,
            english: bool,
        );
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
        );
        fn ec_quick_finish(session: u64, error: *const u8, len: usize);
        fn ec_quick_panel_image(session: u64, index: u32, bytes: *const u8, len: usize);
        fn ec_quick_panel_rich(session: u64, index: u32, bytes: *const u8, len: usize);
        fn ec_quick_copy();
    }

    struct Gesture {
        id: u64,
        version: i64,
        cancelled: Arc<AtomicBool>,
        data: OnceLock<MacQuickSession>,
        image: AtomicUsize,
        committing: AtomicBool,
    }

    impl Gesture {
        fn live(&self) -> bool {
            !self.cancelled.load(Ordering::Acquire)
        }
        fn preview_current(&self, index: usize) -> bool {
            self.live()
                && !self.committing.load(Ordering::Acquire)
                && self.image.load(Ordering::Acquire) == index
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

    struct Bridge {
        host: Arc<HostState>,
        work: mpsc::Sender<Work>,
        preview: watch::Sender<Option<(Arc<Gesture>, usize)>>,
        active: Option<Arc<Gesture>>,
    }

    thread_local! {
        static BRIDGE: RefCell<Option<Bridge>> = const { RefCell::new(None) };
    }

    impl Bridge {
        fn accept(
            &mut self,
            id: u64,
            action: u32,
            index: usize,
            version: i64,
            target: Option<MacPasteTarget>,
        ) -> bool {
            let received = Instant::now();
            if id == 0 {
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
                    version,
                    data: OnceLock::new(),
                    cancelled: Arc::new(AtomicBool::new(false)),
                    image: AtomicUsize::new(usize::MAX),
                    committing: AtomicBool::new(false),
                }));
            }
            let Some(gesture) = self.active.as_ref().filter(|g| g.id == id).cloned() else {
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
            if !gesture.live() || gesture.committing.load(Ordering::Acquire) {
                return false;
            }
            if action != START && !gesture.data.get().is_some_and(|s| index < s.rows.len()) {
                return false;
            }
            if action == PREVIEW {
                gesture.image.store(index, Ordering::Release);
                self.preview.send_replace(Some((gesture, index)));
                return true;
            }
            let command = match (action, target) {
                (START, None) => Action::Start,
                (COPY, None) => Action::Copy,
                (PASTE, Some(receiver)) => Action::Paste(receiver),
                (ARM, None) => Action::Arm,
                (PIN, None)
                    if gesture.version == version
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

    extern "C" fn send(id: u64, action: u32, index: u32, version: i64, raw: *mut c_void) -> bool {
        // Consume the retained focus snapshot on every path, even if no work
        // can be queued. A null paste receiver cannot become a Copy action.
        let target = (!raw.is_null()).then(|| unsafe { MacPasteTarget::from_raw(raw) });
        BRIDGE.with(|state| {
            let Ok(mut bridge) = state.try_borrow_mut() else {
                return false;
            };
            bridge
                .as_mut()
                .is_some_and(|b| b.accept(id, action, index as usize, version, target))
        })
    }

    fn start(host: &HostState, g: &Gesture) -> Result<Vec<u8>, String> {
        let data = host.macos_quick_start(g.version, g.cancelled.clone())?;
        let rows = (0..data.rows.len())
            .map(|index| visible_row(&data, index))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| tr("无法预览这组记录。", "Could not preview these items."))?;
        let json = encode(&rows, data.selected, data.can_arm, data.can_delete).ok_or_else(|| {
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
        display_row(
            [&row.title, &row.preview, &row.source],
            &row.kind,
            row.pinned,
            row.truncated,
            row.preview_truncated,
            session.mask_sensitive,
        )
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
        Rich(Vec<u8>),
        Image(Vec<u8>),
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
            Action::Paste(target) => {
                host.macos_quick_commit(data, work.index, Some(target), work.received)?
            }
            Action::Arm => host.macos_quick_arm(data, work.index)?,
            Action::Delete => host.macos_quick_delete(data, work.index, work.received)?,
            Action::OpenLink => {
                host.macos_quick_check_link(data, work.index)?;
                return Ok(Output::OpenLink {
                    index: work.index,
                    received: work.received,
                });
            }
            Action::Pin => {
                // Reload the verified original. The AppKit thumbnail may be
                // downscaled and is never used as the pinned content.
                let bytes = host.macos_quick_image(data, work.index).ok_or_else(|| {
                    tr(
                        "图片已更改或不可用，无法贴图。",
                        "The image changed or is unavailable. Could not pin it.",
                    )
                    .to_owned()
                })?;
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
                )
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

    pub fn install(host: Arc<HostState>, cx: &mut gpui::App) {
        let (work, mut jobs) = mpsc::channel::<Work>(4);
        let (preview, mut frames) = watch::channel::<Option<(Arc<Gesture>, usize)>>(None);
        BRIDGE.with(|slot| {
            slot.replace(Some(Bridge {
                host: host.clone(),
                work,
                preview,
                active: None,
            }))
        });
        unsafe { ec_quick_install(send, cliphost_core::i18n::is_english()) };
        let worker = host.clone();
        cx.spawn(async move |cx| {
            while let Some(job) = jobs.recv().await {
                let g = job.gesture.clone();
                if !g.live() {
                    continue;
                }
                let host = worker.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { execute(&host, job) })
                    .await;
                complete(&worker, &g, result);
            }
        })
        .detach();
        // One decoder, latest selection wins. Rapid wheel movement cannot
        // enqueue a separate large allocation per row.
        cx.spawn(async move |cx| {
            while frames.changed().await.is_ok() {
                let Some((g, index)) = frames.borrow_and_update().clone() else {
                    continue;
                };
                if !g.preview_current(index) {
                    continue;
                }
                let owner = host.clone();
                let active = g.clone();
                let frame = cx
                    .background_executor()
                    .spawn(async move {
                        let data = active.data.get()?;
                        if !active.preview_current(index) {
                            return None;
                        }
                        match visible_kind(data, index)? {
                            "html" => {
                                let html = owner.macos_quick_html(data, index)?;
                                let bytes = crate::view::macos_hover::quick_rich_preview(
                                    &html,
                                    &data.rows[index].preview,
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
                                if !active.preview_current(index) {
                                    return None;
                                }
                                crate::view::macos_hover::quick_thumbnail(bytes).map(Frame::Image)
                            }
                            _ => None,
                        }
                    })
                    .await;
                if g.preview_current(index) {
                    match frame {
                        Some(Frame::Rich(bytes)) => unsafe {
                            ec_quick_panel_rich(g.id, index as u32, bytes.as_ptr(), bytes.len())
                        },
                        Some(Frame::Image(bytes)) => unsafe {
                            ec_quick_panel_image(g.id, index as u32, bytes.as_ptr(), bytes.len())
                        },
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let json = String::from_utf8(encode(&[row], 0, false, false).unwrap()).unwrap();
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
        assert!(encode(&[row], 1, false, false).is_none());
        assert!(display_row(["", "", ""], "ActionClipItem", false, false, false, false).is_none());
        let rows = (0..=MAX_ROWS)
            .map(|_| display_row(["t", "v", ""], "TextClipItem", false, false, false, false).unwrap())
            .collect::<Vec<_>>();
        assert!(encode(&rows, 0, false, false).is_none());
        let val: serde_json::Value =
            serde_json::from_slice(&encode(&rows[..1], 0, true, true).unwrap()).unwrap();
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
                serde_json::from_slice(&encode(&[row], 0, false, false).unwrap()).unwrap();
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
                serde_json::from_slice(&encode(&[row], 0, false, false).unwrap()).unwrap();
            assert_eq!(json["items"][0]["previewTruncated"], reported);
            assert_eq!(json["items"][0]["preview"], if mask { "" } else { text[1] });
        }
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
