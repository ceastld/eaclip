//! Non-activating AppKit notices. Cocoa sees display strings, a small PNG
//! and an opaque number. Only the Rust side retains the saved record ticket.
use cliphost_core::i18n::{is_english, tr};
use serde::Serialize;
use serde_json::Value;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Display {
    title: String,
    summary: String,
    kind: &'static str,
    placement: &'static str,
    duration_ms: u64,
    english: bool,
    copy: bool,
    image: bool,
    annotate: bool,
    pinnable: bool,
    masked: bool,
    link: bool,
    paste: bool,
    folder: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    swatch: Option<[u8; 4]>,
}

fn label(raw: &str, max: usize) -> String {
    let mut chars = raw
        .chars()
        .take(max * 8)
        .filter(|c| !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .skip_while(|ch| ch.is_whitespace());
    let mut text: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        text.push('…');
    }
    text.trim_end().to_owned()
}

fn placement(raw: &str) -> &'static str {
    match raw.replace(['-', '_'], "").to_ascii_lowercase().as_str() {
        "topright" => "top-right",
        "bottomcenter" => "bottom-center",
        _ => "bottom-right",
    }
}

impl Display {
    fn status(detail: &Value) -> Option<Self> {
        // A legacy payload must never be interpreted as a user-actionable
        // copy notification, even when sent with ordinary toast fields.
        if detail.get("clipItem").is_some() {
            return None;
        }
        let title = label(detail["title"].as_str().unwrap_or(""), 64);
        let summary = label(detail["message"].as_str().unwrap_or(""), 256);
        if title.is_empty() && summary.is_empty() {
            return None;
        }
        let kind = match detail["kind"].as_str() {
            Some("error") => "error",
            Some("warning") => "warning",
            Some("success") => "success",
            _ => "info",
        };
        Some(Self {
            title,
            summary,
            kind,
            english: is_english(),
            placement: placement(detail["placement"].as_str().unwrap_or("")),
            duration_ms: detail["durationMs"]
                .as_u64()
                .unwrap_or(3200)
                .clamp(1000, 60000),
            copy: false,
            image: false,
            annotate: false,
            pinnable: false,
            masked: false,
            link: false,
            paste: false,
            folder: false,
            swatch: None,
        })
    }

    fn saved(
        title: &str,
        summary: &str,
        position: &str,
        image: bool,
        pinnable: bool,
        masked: bool,
        tools: bool,
    ) -> Self {
        Self {
            title: if masked {
                String::new()
            } else {
                label(title, 64)
            },
            summary: if masked {
                String::new()
            } else {
                label(summary, 120)
            },
            kind: "success",
            placement: placement(position),
            duration_ms: 3200,
            english: is_english(),
            copy: true,
            image: !masked && image,
            annotate: !masked && image && tools,
            pinnable: !masked && pinnable && tools,
            masked,
            link: false,
            paste: false,
            folder: false,
            swatch: None,
        }
    }

    fn with_paste(mut self, enabled: bool) -> Self {
        self.paste = enabled && self.copy && !self.masked;
        self
    }

    fn with_folder(mut self, offered: bool) -> Self {
        self.folder = offered && self.copy && !self.masked && !self.link && self.swatch.is_none();
        self
    }

    fn with_color(mut self, candidate: Option<&str>) -> Self {
        if self.copy && !self.masked && !self.image && !self.link {
            self.swatch = candidate
                .filter(|raw| {
                    raw.len() <= 120
                        && !raw.chars().any(char::is_control)
                        && raw.trim() == self.summary
                })
                .and_then(crate::native_content::colors::parse_swatch_color)
                .map(|color| [color.red, color.green, color.blue, color.alpha]);
        }
        self
    }

    fn with_address(mut self, address: Option<&str>) -> Self {
        if let Some(address) = address {
            if self.copy
                && !self.masked
                && !self.image
                && address.len() <= 120
                && cliphost_core::macos_link::validated_url(&self.summary).as_deref()
                    == Some(address)
                && !crate::sensitive_text::contains_sensitive_text(&self.summary)
                && !crate::sensitive_text::contains_sensitive_text(address)
            {
                self.summary = address.into();
                self.link = true;
            }
        }
        self
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    Copy,
    Favorite,
    PinText,
    PinImage,
    Annotate,
    History,
    Edit,
    OpenLink,
    Paste,
    OpenFolder,
}

impl Action {
    fn needs_capture(self) -> bool {
        matches!(self, Self::PinText | Self::PinImage | Self::Annotate)
    }

    fn success(self) -> &'static str {
        match self {
            Self::Paste => tr("已请求粘贴", "Paste requested"),
            Self::Copy => tr("已复制", "Copied"),
            Self::Favorite => tr("已收藏到总目录", "Saved to Favorites"),
            Self::PinImage | Self::PinText => tr("已发送到贴图", "Sent to Pins"),
            Self::Annotate => tr("已打开标注", "Opened editor"),
            Self::History => tr("已打开历史", "Opened history"),
            Self::Edit => tr("已打开记录编辑器", "Opened item editor"),
            Self::OpenLink => tr("已打开网址", "Opened web address"),
            Self::OpenFolder => tr("已打开所在文件夹", "Opened containing folder"),
        }
    }
}

#[derive(PartialEq, Eq, Debug)]
enum State {
    Ready,
    Busy(Action),
    Done,
}

struct Controls {
    state: State,
    edit: bool,
    paste: bool,
    folder: bool,
    link: bool,
    image: bool,
    annotate: bool,
    pin: bool,
}

impl Controls {
    fn for_display(display: &Display) -> Option<Self> {
        display.copy.then_some(Self {
            state: State::Ready,
            edit: !display.masked,
            paste: display.paste && !display.masked,
            folder: display.folder && !display.masked && !display.link && display.swatch.is_none(),
            link: display.link && !display.masked && !display.image,
            image: display.image,
            annotate: display.annotate,
            pin: display.pinnable,
        })
    }

    fn begin(&mut self, command: u32) -> Option<Action> {
        if self.state != State::Ready {
            return None;
        }
        let action = match command {
            1 => Action::Copy,
            2 => Action::Favorite,
            3 if self.pin && self.image => Action::PinImage,
            3 if self.pin => Action::PinText,
            4 if self.annotate => Action::Annotate,
            5 => Action::History,
            6 if self.edit => Action::Edit,
            7 if self.link => Action::OpenLink,
            8 if self.paste => Action::Paste,
            9 if self.folder => Action::OpenFolder,
            _ => return None,
        };
        self.state = State::Busy(action);
        Some(action)
    }

    fn finish(&mut self, action: Action, success: bool) -> bool {
        if self.state != State::Busy(action) {
            return false;
        }
        self.state = if success { State::Done } else { State::Ready };
        true
    }
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub(crate) use native::capture_feature_changed;
#[cfg(target_os = "macos")]
pub use native::install;
#[cfg(target_os = "macos")]
pub(crate) use native::{hide_status, set_exit_pending, show_status};

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use crate::{editor::NoticeEdit, view::ClipboardPreview};
    use cliphost_core::{
        host::{MacCopyNotice, MacPasteTarget},
        HostState,
    };
    use gpui::{App, AsyncApp, Timer, WindowHandle};
    use std::{
        cell::RefCell,
        collections::HashMap,
        sync::Arc,
        time::{Duration, Instant},
    };
    use tokio::sync::mpsc;

    unsafe extern "C" {
        fn ec_notice_present(
            token: u64,
            json: *const u8,
            len: usize,
            event: extern "C" fn(u64, u32),
        ) -> bool;
        fn ec_notice_paste_epoch() -> u64;
        fn ec_notice_paste_target(token: u64, epoch: u64) -> *mut std::ffi::c_void;
        fn ec_notice_hide_paste(token: u64);
        fn ec_notice_preview(token: u64, bytes: *const u8, len: usize);
        fn ec_notice_opening(token: u64, address: *const u8, len: usize) -> bool;
        #[cfg(feature = "fusion")]
        fn ec_notice_hide_capture(token: u64);
        fn ec_notice_result(token: u64, success: bool, bytes: *const u8, len: usize);
        fn ec_notice_close(token: u64);
        fn ec_notice_close_all();
    }

    // The final AX check may hold host locks. No AppKit or GPUI access here.
    fn paste_current(epoch: u64) -> bool {
        epoch & 1 != 0 && unsafe { ec_notice_paste_epoch() } == epoch
    }

    struct Card {
        paste_epoch: u64,
        notice: Arc<MacCopyNotice>,
        controls: Controls,
        capture_epoch: u64,
    }
    struct Request {
        paste_epoch: u64,
        target: Option<MacPasteTarget>,
        token: u64,
        action: Action,
        received: Instant,
        version: Option<i64>,
        capture_epoch: u64,
    }
    struct Stack {
        cards: HashMap<u64, Card>,
        status: Option<u64>,
        actions: mpsc::Sender<Request>,
        exiting: bool,
    }
    thread_local! {
        static STACK: RefCell<Option<Stack>> = const {RefCell::new(None)};
    }

    fn with_stack<R>(f: impl FnOnce(&mut Stack) -> R) -> Option<R> {
        STACK
            .try_with(|slot| slot.borrow_mut().as_mut().map(f))
            .ok()
            .flatten()
    }

    fn removed(token: u64) {
        let card = with_stack(|stack| {
            if stack.status == Some(token) {
                stack.status = None;
            }
            stack.cards.remove(&token)
        })
        .flatten();
        if let Some(card) = card {
            card.notice.cancel();
        }
    }

    fn close(token: u64) {
        removed(token);
        unsafe { ec_notice_close(token) };
    }

    #[cfg(feature = "fusion")]
    use crate::macos_capture_feature::current as capture_current;
    #[cfg(not(feature = "fusion"))]
    fn capture_current(_: u64) -> bool {
        false
    }

    // A notice owns its original ticket for life. Never add tools to an old
    // notice when the feature comes back, or cancel unrelated copy/star jobs.
    #[cfg(feature = "fusion")]
    pub(crate) fn capture_feature_changed() {
        let stale = with_stack(|stack| {
            let mut stale = Vec::new();
            for (&token, card) in &mut stack.cards {
                let tools = &mut card.controls;
                if (tools.pin || tools.annotate) && !capture_current(card.capture_epoch) {
                    tools.pin = false;
                    tools.annotate = false;
                    let busy = matches!(tools.state, State::Busy(action) if action.needs_capture());
                    stale.push((token, busy));
                }
            }
            stale
        });
        for (token, busy) in stale.unwrap_or_default() {
            if busy {
                close(token);
            } else {
                unsafe { ec_notice_hide_capture(token) };
            }
        }
    }

    // AppKit can synchronously close an old card while presenting a new one.
    // Never call back into it or borrow GPUI while mutably borrowing the map.
    extern "C" fn event(token: u64, command: u32) {
        if command == 0 {
            removed(token);
            return;
        }
        let received = Instant::now();
        let request = with_stack(|stack| {
            if stack.exiting {
                return None;
            }
            let card = stack.cards.get_mut(&token)?;
            let action = card.controls.begin(command)?;
            Some((
                stack.actions.clone(),
                action,
                card.capture_epoch,
                card.paste_epoch,
            ))
        })
        .flatten();
        if let Some((sender, action, capture_epoch, paste_epoch)) = request {
            if action.needs_capture() && !capture_current(capture_epoch) {
                close(token);
                return;
            }
            // Bind event-time changeCount before a busy worker could stall.
            let version = if matches!(action, Action::Copy | Action::Paste) {
                HostState::macos_quick_version()
            } else {
                None
            };
            let target = if action == Action::Paste {
                if !paste_current(paste_epoch) {
                    close(token);
                    return;
                }
                let raw = unsafe { ec_notice_paste_target(token, paste_epoch) };
                if raw.is_null() {
                    finish(
                        token,
                        action,
                        Err(tr(
                            "请在其他应用的普通文本框中定位光标，并检查辅助功能权限。",
                            "Focus a text field in another app and check Accessibility access.",
                        )
                        .to_owned()),
                    );
                    return;
                }
                // Take ownership of the retained receiver even if the queue is full.
                Some(unsafe { MacPasteTarget::from_raw(raw) })
            } else {
                None
            };
            if sender
                .try_send(Request {
                    paste_epoch,
                    target,
                    token,
                    action,
                    received,
                    version,
                    capture_epoch,
                })
                .is_err()
            {
                close(token);
            }
        }
    }

    fn present(token: u64, display: &Display) -> bool {
        let Ok(data) = serde_json::to_vec(display) else {
            return false;
        };
        unsafe { ec_notice_present(token, data.as_ptr(), data.len(), event) }
    }

    pub(crate) fn hide_status() {
        if let Some(token) = with_stack(|s| s.status.take()).flatten() {
            close(token);
        }
    }

    pub(crate) fn show_status(detail: &Value) {
        let Some(display) = Display::status(detail) else {
            return;
        };
        if with_stack(|s| !s.exiting) != Some(true) {
            return;
        }
        hide_status();
        let token = crate::view::next_native_session();
        with_stack(|s| s.status = Some(token));
        if !present(token, &display) {
            removed(token);
        }
    }

    pub(crate) fn set_exit_pending(exiting: bool) {
        with_stack(|stack| {
            stack.exiting = exiting;
            if exiting {
                stack.status = None;
                for (_, card) in stack.cards.drain() {
                    card.notice.cancel();
                }
            }
        });
        if exiting {
            unsafe { ec_notice_close_all() };
        }
    }

    fn lookup(token: u64) -> Option<Arc<MacCopyNotice>> {
        with_stack(|s| s.cards.get(&token).map(|card| card.notice.clone())).flatten()
    }

    fn current(host: &HostState, token: u64) -> Option<Arc<MacCopyNotice>> {
        let notice = lookup(token)?;
        if host.macos_notice_current(&notice) {
            Some(notice)
        } else {
            close(token);
            None
        }
    }

    fn expire(host: &HostState) {
        let Some(tokens) = with_stack(|s| s.cards.keys().copied().collect::<Vec<_>>()) else {
            return;
        };
        for token in tokens {
            let _ = current(host, token);
        }
    }

    fn publish(host: &HostState, notice: MacCopyNotice, previews: &mpsc::Sender<u64>) {
        if !host.macos_notice_current(&notice) || with_stack(|s| !s.exiting) != Some(true) {
            notice.cancel();
            return;
        }
        #[cfg(feature = "fusion")]
        let capture_epoch = crate::macos_capture_feature::epoch();
        #[cfg(not(feature = "fusion"))]
        let capture_epoch = 0;
        let paste_epoch = unsafe { ec_notice_paste_epoch() };
        let display = Display::saved(
            &notice.title,
            &notice.summary,
            &notice.placement,
            notice.image,
            notice.pinnable,
            notice.masked,
            capture_current(capture_epoch),
        )
        .with_address(notice.link_address())
        .with_color(notice.color_candidate())
        .with_folder(notice.can_reveal_folder())
        .with_paste(paste_current(paste_epoch));
        let Some(controls) = Controls::for_display(&display) else {
            return;
        };
        let token = crate::view::next_native_session();
        with_stack(|s| {
            s.cards.insert(
                token,
                Card {
                    notice: Arc::new(notice),
                    controls,
                    paste_epoch,
                    capture_epoch,
                },
            );
        });
        if !present(token, &display) {
            removed(token);
            return;
        }
        if display.image {
            let _ = previews.try_send(token);
        }
    }

    enum Output {
        Done,
        Edit(NoticeEdit),
        #[cfg(feature = "fusion")]
        Text(String),
        #[cfg(feature = "fusion")]
        Image(Vec<u8>),
    }

    fn execute(
        host: &HostState,
        notice: &MacCopyNotice,
        action: Action,
        version: Option<i64>,
        received: Instant,
    ) -> Result<Output, String> {
        match action {
            Action::Copy => {
                let version = version.ok_or_else(|| {
                    tr(
                        "剪贴板不可用，请重试。",
                        "Clipboard unavailable. Try again.",
                    )
                    .to_owned()
                })?;
                host.macos_notice_copy(notice, version)?;
            }
            Action::Favorite => host.macos_notice_favorite(notice)?,
            Action::OpenFolder => host.macos_notice_reveal_folder(notice, received)?,
            Action::Edit => return NoticeEdit::prepare(host, notice).map(Output::Edit),
            #[cfg(feature = "fusion")]
            Action::PinText => return host.macos_notice_text(notice).map(Output::Text),
            #[cfg(feature = "fusion")]
            Action::PinImage | Action::Annotate => {
                return host.macos_notice_preview(notice).map(Output::Image)
            }
            #[cfg(not(feature = "fusion"))]
            Action::PinText | Action::PinImage | Action::Annotate => {
                return Err(tr("图片工具不可用", "Image tools unavailable").into())
            }
            // These commands have a dedicated path in run.
            Action::History | Action::OpenLink | Action::Paste => {
                return Err(tr("操作已过期。", "Action expired.").into())
            }
        }
        Ok(Output::Done)
    }

    fn display_result(
        owner: WindowHandle<ClipboardPreview>,
        notice: &MacCopyNotice,
        action: Action,
        output: Output,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        match output {
            Output::Done => Ok(()),
            Output::Edit(edit) => {
                let unavailable =
                    || tr("剪贴板窗口已关闭。", "Clipboard window closed.").to_owned();
                // Finish outside the original window borrow. The live GPUI
                // owner shares a single editor with list and favorite actions.
                cx.update(|app| {
                    let root = owner.entity(app).map_err(|_| unavailable())?;
                    root.update(app, |view, cx| view.open_notice_editor(notice, edit, cx))?;
                    app.activate(true);
                    Ok::<_, String>(())
                })
                .map_err(|_| unavailable())?
            }
            #[cfg(feature = "fusion")]
            Output::Text(text) => rustshot::macos_pin::pin_text(&text).map_err(|e| e.to_string()),
            #[cfg(feature = "fusion")]
            Output::Image(bytes) if action == Action::Annotate => {
                rustshot::macos_editor::edit(&bytes, None).map_err(|e| e.to_string())
            }
            #[cfg(feature = "fusion")]
            Output::Image(bytes) => {
                rustshot::macos_pin::pin_image(&bytes).map_err(|e| e.to_string())
            }
        }
    }

    async fn run(
        host: &Arc<HostState>,
        owner: WindowHandle<ClipboardPreview>,
        request: Request,
        cx: &mut AsyncApp,
    ) {
        let Request {
            paste_epoch,
            target,
            token,
            action,
            received,
            version,
            capture_epoch,
        } = request;
        let Some(notice) = current(host, token) else {
            return;
        };
        if action == Action::History {
            close(token);
            host.show_web_route("/clipboard");
            let _ = cx.update(|cx| cx.activate(true));
            return;
        }
        if action == Action::OpenLink {
            // Never recover a target from the current clipboard or a generic
            // toast. Check the actual painted card again on the main thread.
            if !notice.link_address().is_some_and(|address| unsafe {
                ec_notice_opening(token, address.as_ptr(), address.len())
            }) {
                close(token);
                return;
            }
            finish(token, action, notice.open_link(host, received));
            return;
        }
        let paste_card = (action == Action::Paste).then(|| notice.clone());
        let worker = host.clone();
        let result = cx
            .background_executor()
            .spawn(async move {
                if action.needs_capture() && !capture_current(capture_epoch) {
                    return Ok(Output::Done);
                }
                if action == Action::Paste {
                    let (Some(target), Some(version)) = (target, version) else {
                        return Err(tr("剪贴板不可用。", "Clipboard unavailable.").to_owned());
                    };
                    worker.macos_paste_notice(
                        notice,
                        target,
                        version,
                        received,
                        paste_epoch,
                        paste_current,
                    )?;
                    return Ok(Output::Done);
                }
                execute(&worker, &notice, action, version, received)
            })
            .await;
        // The card can disappear while the other app handles the menu
        // action. Never redisplay its content or infer success from dismissal.
        let uncertain = result.is_err() && paste_card.is_some_and(|card| card.paste_attempted());
        let Some(notice) = current(host, token) else {
            if uncertain {
                show_status(&serde_json::json!({
                    "kind": "warning",
                    "title": tr("请勿重复粘贴", "Do not paste again"),
                    "message": tr(
                        "剪贴板可能已更新，请先检查目标应用。",
                        "The clipboard may have changed. Check the destination app first.",
                    ),
                    "durationMs": 6000,
                }));
            }
            return;
        };
        if action.needs_capture() && !capture_current(capture_epoch) {
            close(token);
            return;
        }
        if action == Action::Paste && notice.paste_attempted() {
            // A handoff with an uncertain result must never offer a second press.
            with_stack(|stack| {
                if let Some(card) = stack.cards.get_mut(&token) {
                    card.controls.paste = false;
                }
            });
            unsafe { ec_notice_hide_paste(token) };
        }
        let result = result.and_then(|out| display_result(owner, &notice, action, out, cx));
        finish(token, action, result);
    }

    fn finish(token: u64, action: Action, result: Result<(), String>) {
        let success = result.is_ok();
        if with_stack(|s| {
            s.cards
                .get_mut(&token)
                .is_some_and(|card| card.controls.finish(action, success))
        }) != Some(true)
        {
            return;
        }
        let message = result
            .err()
            .map(|error| label(&error, 200))
            .unwrap_or_else(|| action.success().into());
        unsafe { ec_notice_result(token, success, message.as_ptr(), message.len()) };
    }

    pub fn install(host: Arc<HostState>, owner: WindowHandle<ClipboardPreview>, cx: &mut App) {
        if cliphost_core::is_headless()
            || cliphost_core::NATIVE_ACCEPTANCE_BUILD
            || std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() == Ok("1")
            || with_stack(|_| ()).is_some()
        {
            return;
        }
        let (actions, mut jobs) = mpsc::channel(8);
        let (previews, mut images) = mpsc::channel(4);
        let mut notices = host.macos_copy_notices();
        STACK.with(|slot| {
            slot.replace(Some(Stack {
                cards: HashMap::new(),
                actions,
                status: None,
                exiting: false,
            }));
        });
        let source = host.clone();
        cx.spawn(async move |_| loop {
            let notice = if with_stack(|s| s.cards.is_empty()).unwrap_or(true) {
                notices.recv().await
            } else {
                tokio::select! {
                    next=notices.recv()=>next,
                    _=Timer::after(Duration::from_millis(250))=>{expire(&source);continue;}
                }
            };
            let Some(notice) = notice else { break };
            publish(&source, notice, &previews);
        })
        .detach();
        let worker = host.clone();
        cx.spawn(async move |cx| {
            while let Some(request) = jobs.recv().await {
                run(&worker, owner, request, cx).await;
            }
        })
        .detach();
        // Only one raster decoder at a time. The queue holds numbers, not
        // full images. A dismissed notice never gets a late thumbnail.
        cx.spawn(async move |cx| {
            while let Some(token) = images.recv().await {
                let Some(notice) = current(&host, token) else {
                    continue;
                };
                let worker = host.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let bytes = worker.macos_notice_preview(&notice).ok()?;
                        crate::view::macos_hover::thumbnail_png(bytes, 192, 512 * 1024)
                    })
                    .await;
                if let Some(bytes) = result.filter(|_| current(&host, token).is_some()) {
                    unsafe { ec_notice_preview(token, bytes.as_ptr(), bytes.len()) };
                }
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn macos_notice_folder_requires_an_explicit_unmasked_offer_without_capture_tools() {
        assert!(!Action::OpenFolder.needs_capture());
        for image in [true, false] {
            for tools in [true, false] {
                let display = Display::saved(
                    "Copied", "2 items", "top-right", image, image, false, tools,
                )
                .with_folder(true);
                let payload = serde_json::to_value(&display).unwrap();
                assert_eq!(payload["folder"], true);
                for field in ["id", "path", "filePaths", "imagePath"] {
                    assert!(payload.get(field).is_none());
                }
                let mut controls = Controls::for_display(&display).unwrap();
                assert_eq!(controls.begin(9), Some(Action::OpenFolder));
                assert_eq!(controls.begin(9), None);
                assert!(!controls.finish(Action::History, true));
                assert!(controls.finish(Action::OpenFolder, false));
                assert_eq!(controls.begin(9), Some(Action::OpenFolder));
                assert!(controls.finish(Action::OpenFolder, true));
                assert_eq!(controls.begin(9), None);
            }
        }
        for display in [
            Display::saved("Copied", "text", "", false, true, false, true),
            Display::saved("Copied", "", "", true, true, true, true).with_folder(true),
            Display::saved("Copied", "#abc", "", false, true, false, true)
                .with_color(Some("#abc"))
                .with_folder(true),
            Display::saved("Copied", "https://example.org/", "", false, true, false, true)
                .with_address(Some("https://example.org/"))
                .with_folder(true),
        ] {
            assert!(!display.folder);
            assert_eq!(Controls::for_display(&display).unwrap().begin(9), None);
        }
        let status = Display::status(&json!({"message":"ok","folder":true})).unwrap();
        assert!(!status.folder && Controls::for_display(&status).is_none());
    }

    #[test]
    fn macos_capture_feature_notice_keeps_thumbnail_without_pin_or_annotate() {
        let image = Display::saved("图片", "摘要", "top-right", true, true, false, false);
        let model = serde_json::to_value(&image).unwrap();
        assert_eq!(model["image"], true);
        assert_eq!(model["annotate"], false);
        assert_eq!(model["pinnable"], false);
        let mut controls = Controls::for_display(&image).unwrap();
        assert_eq!(controls.begin(3), None);
        assert_eq!(controls.begin(4), None);
        for (command, action) in [
            (1, Action::Copy),
            (2, Action::Favorite),
            (5, Action::History),
            (6, Action::Edit),
        ] {
            assert!(!action.needs_capture());
            assert_eq!(controls.begin(command), Some(action));
            assert!(controls.finish(action, false));
        }
        for action in [Action::PinText, Action::PinImage, Action::Annotate] {
            assert!(action.needs_capture());
        }
    }

    #[test]
    fn macos_notice_mask_and_status_never_expose_a_record_or_hidden_tools() {
        let sensitive = "private.field/secret";
        let notification = Display::saved(sensitive, sensitive, "TopRight", true, true, true, true);
        let payload = serde_json::to_value(&notification).unwrap();
        assert!(!payload.to_string().contains(sensitive));
        assert_eq!(payload["placement"], "top-right");
        assert_eq!(payload["durationMs"], 3200);
        for flag in ["image", "annotate", "pinnable"] {
            assert_eq!(payload[flag], false);
        }
        let mut buttons = Controls::for_display(&notification).unwrap();
        assert_eq!(buttons.begin(3), None);
        assert_eq!(buttons.begin(4), None);
        assert_eq!(buttons.begin(6), None);
        assert_eq!(buttons.begin(2), Some(Action::Favorite));
        assert!(Display::status(&json!({"clipItem":{"id":"x"},"message":sensitive})).is_none());
        assert!(Display::status(&json!({"message":"\0\n  "})).is_none());
        let status = Display::status(&json!({
            "message":" 错误\n请检查。","title":"操作\u{202e}提示","kind":"warning",
            "placement":"BottomCenter","durationMs":u64::MAX,
            "image":true,"copy":true,"id":sensitive,"source":sensitive
        }))
        .unwrap();
        assert_eq!(status.placement, "bottom-center");
        assert_eq!(status.kind, "warning");
        assert_eq!(status.duration_ms, 60000);
        assert_eq!(status.title, "操作提示");
        assert_eq!(status.summary, "错误 请检查。");
        assert!(Controls::for_display(&status).is_none());
        assert!(!serde_json::to_string(&status).unwrap().contains(sensitive));
    }

    #[test]
    fn macos_notice_link_shows_only_the_checked_destination_and_keeps_edit_and_pin() {
        let raw = "HTTPS://EXAMPLE.ORG:443/a";
        let address = "https://example.org/a";
        for tools in [false, true] {
            let display = Display::saved("Copied", raw, "top-right", false, true, false, tools)
                .with_address(Some(address));
            let model = serde_json::to_value(&display).unwrap();
            assert_eq!(model["link"], true);
            assert_eq!(model["summary"], address);
            let mut controls = Controls::for_display(&display).unwrap();
            assert_eq!(controls.begin(6), Some(Action::Edit));
            assert!(controls.finish(Action::Edit, false));
            assert_eq!(controls.begin(3), tools.then_some(Action::PinText));
            if tools {
                assert!(controls.finish(Action::PinText, false));
            }
            assert_eq!(controls.begin(7), Some(Action::OpenLink));
            assert!(!Action::OpenLink.needs_capture());
            assert_eq!(controls.begin(7), None);
            assert!(controls.finish(Action::OpenLink, false));
            assert_eq!(controls.begin(7), Some(Action::OpenLink));
            assert!(controls.finish(Action::OpenLink, true));
            assert_eq!(controls.begin(7), None);
        }
    }

    #[test]
    fn macos_notice_link_never_uses_a_title_masked_status_or_mismatched_target() {
        let url = "https://example.org/a";
        for (body, image, masked, offer) in [
            ("description", false, false, Some(url)),
            (url, true, false, Some(url)),
            (url, false, true, Some(url)),
            (url, false, false, None),
            (url, false, false, Some("https://example.org/b")),
            (
                "https://example.org/?password=demo",
                false,
                false,
                Some("https://example.org/?password=demo"),
            ),
        ] {
            let display = Display::saved(url, body, "top-right", image, true, masked, true)
                .with_address(offer);
            assert!(!display.link);
            assert_eq!(Controls::for_display(&display).unwrap().begin(7), None);
            if masked {
                assert!(!serde_json::to_string(&display)
                    .unwrap()
                    .contains("example.org"));
            }
        }
        let status = Display::status(&json!({"message":url,"link":true}))
            .unwrap()
            .with_address(Some(url));
        assert!(!status.link && Controls::for_display(&status).is_none());
    }

    #[test]
    fn macos_notice_paste_is_explicit_session_only_and_never_for_masked_items() {
        for image in [true, false] {
            let card = Display::saved("title", "text", "top-right", image, true, false, false);
            assert_eq!(Controls::for_display(&card).unwrap().begin(8), None);
            let mut buttons = Controls::for_display(&card.with_paste(true)).unwrap();
            assert_eq!(buttons.begin(8), Some(Action::Paste));
            assert_eq!(buttons.begin(8), None);
            assert!(buttons.finish(Action::Paste, false));
            buttons.paste = false;
            assert_eq!(buttons.begin(8), None);
            assert_eq!(buttons.begin(1), Some(Action::Copy));
            let masked = Display::saved("title", "text", "top-right", image, true, true, true)
                .with_paste(true);
            assert!(!masked.paste);
            assert_eq!(Controls::for_display(&masked).unwrap().begin(8), None);
        }
        let status = Display::status(&json!({"message":"status","paste":true}))
            .unwrap()
            .with_paste(true);
        assert!(!status.paste);
    }

    #[test]
    fn macos_notice_swatch_requires_matching_complete_plain_text() {
        let saved = |summary: &str, image, masked| {
            Display::saved("#abc", summary, "top-right", image, true, masked, true)
        };
        for (value, rgba) in [
            (" #abc ", [170, 187, 204, 255]),
            ("#11223380", [17, 34, 51, 128]),
            ("rgba(255,0,0,0.5)", [255, 0, 0, 128]),
            ("hsl(120,100%,50%)", [0, 255, 0, 255]),
        ] {
            let display = saved(value, false, false).with_color(Some(value));
            assert_eq!(display.swatch, Some(rgba));
            assert_eq!(
                serde_json::to_value(display).unwrap()["swatch"],
                json!(rgba)
            );
        }
        for display in [
            saved("#abc", false, false).with_color(None),
            saved("title", false, false).with_color(Some("#abc")),
            saved("#abc", true, false).with_color(Some("#abc")),
            saved("#abc", false, true).with_color(Some("#abc")),
            saved("#abc", false, false).with_color(Some("#abc\n")),
            saved("text #abc", false, false).with_color(Some("text #abc")),
            saved("#abc", false, false).with_color(Some(&format!("#abc{}", " ".repeat(120)))),
            Display::status(&json!({"message":"#abc"}))
                .unwrap()
                .with_color(Some("#abc")),
        ] {
            assert!(serde_json::to_value(display)
                .unwrap()
                .get("swatch")
                .is_none());
        }
    }

    #[test]
    fn macos_notice_commands_reject_replay_and_wrong_completions() {
        for (command, action) in [
            (1, Action::Copy),
            (2, Action::Favorite),
            (3, Action::PinImage),
            (4, Action::Annotate),
            (5, Action::History),
            (6, Action::Edit),
        ] {
            let card = Display::saved(
                "图片",
                &"中".repeat(500),
                "bottom_right",
                true,
                true,
                false,
                true,
            );
            assert_eq!(card.placement, "bottom-right");
            assert_eq!(card.summary.chars().count(), 121);
            assert!(!action.success().is_empty());
            let mut buttons = Controls::for_display(&card).unwrap();
            assert_eq!(buttons.begin(0), None);
            assert_eq!(buttons.begin(99), None);
            assert_eq!(buttons.begin(command), Some(action));
            assert_eq!(buttons.begin(1), None);
            assert!(!buttons.finish(Action::PinText, true));
            assert!(buttons.finish(action, false));
            assert_eq!(buttons.begin(command), Some(action));
            assert!(buttons.finish(action, true));
            assert_eq!(buttons.begin(command), None);
            assert!(!buttons.finish(action, false));
        }
        for (image, pin, tools, expected) in [
            (false, true, true, Some(Action::PinText)),
            (false, false, true, None),
            (true, true, false, None),
        ] {
            let card = Display::saved("title", "summary", "invalid", image, pin, false, tools);
            let mut buttons = Controls::for_display(&card).unwrap();
            assert_eq!(buttons.begin(4), None);
            assert_eq!(buttons.begin(3), expected);
        }
    }

    #[test]
    fn macos_notice_thumbnails_preserve_alpha_and_bound_the_native_preview() {
        use crate::view::macos_hover::thumbnail_png;
        use image::{ImageFormat, Rgba, RgbaImage};
        let raster = RgbaImage::from_pixel(540, 180, Rgba([14, 87, 201, 167]));
        let mut original = std::io::Cursor::new(Vec::new());
        raster.write_to(&mut original, ImageFormat::Png).unwrap();
        let bytes = original.into_inner();
        let output = thumbnail_png(bytes.clone(), 192, 512 * 1024).unwrap();
        let view = image::load_from_memory(&output).unwrap().into_rgba8();
        assert_eq!(view.dimensions(), (192, 64));
        assert_eq!(*view.get_pixel(100, 31), Rgba([14, 87, 201, 167]));
        assert!(thumbnail_png(bytes.clone(), 192, 10).is_none());
        assert!(thumbnail_png(bytes, 0, 1024).is_none());
        assert!(thumbnail_png(b"text".to_vec(), 192, 512 * 1024).is_none());
    }
}
