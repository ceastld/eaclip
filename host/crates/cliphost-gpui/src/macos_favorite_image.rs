//! Single-file import. Keep the original ticket and the Add menu lease through
//! the picker, worker and preview. Only a confirmation can return a write plan.
use super::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::path::PathBuf;

#[link(name = "UniformTypeIdentifiers", kind = "framework")]
unsafe extern "C" {
    fn eaclip_cancel_history_image(token: u64);
    fn eaclip_macos_favorite_image_sheet(
        view: *mut c_void,
        english: bool,
        history: u64,
        png: *const u8,
        size: usize,
        detail: *const u8,
        len: usize,
        context: *mut c_void,
        reply: extern "C" fn(*mut c_void, i32, *const u8, usize),
    ) -> bool;
}

#[derive(Debug, PartialEq)]
enum Answer {
    Picked(PathBuf),
    Approved,
    Cancel,
    Failed,
}

fn decode(status: i32, data: &[u8]) -> Answer {
    match status {
        0 if data.is_empty() => Answer::Cancel,
        2 if data.is_empty() => Answer::Approved,
        1 if data.len() <= 16384 => match std::str::from_utf8(data) {
            Ok(path) if path.starts_with('/') && !path.contains('\0') => {
                Answer::Picked(PathBuf::from(path))
            }
            _ => Answer::Failed,
        },
        _ => Answer::Failed,
    }
}

type Sender = oneshot::Sender<Answer>;

extern "C" fn reply(context: *mut c_void, status: i32, path: *const u8, len: usize) {
    // The sheet owns the sender until this one callback. The path is borrowed
    // only during the call and never used for the preview's display text.
    let sender = unsafe { Box::from_raw(context.cast::<Sender>()) };
    let answer = if len == 0 {
        decode(status, &[])
    } else if path.is_null() || len > 16384 {
        Answer::Failed
    } else {
        decode(status, unsafe { std::slice::from_raw_parts(path, len) })
    };
    let _ = sender.send(answer);
}

fn dimensions(ext: &str, width: u32, height: u32, size: usize) -> String {
    let format = match ext {
        "gif" => tr("GIF（预览首帧）", "GIF (first frame shown)"),
        "jpg" => "JPEG",
        _ => "PNG",
    };
    format!("{format} · {width} × {height} · {size} B")
}

fn detail(root: bool, ext: &str, width: u32, height: u32, size: usize) -> String {
    let target = if root {
        tr("收藏根目录", "Favorites root")
    } else {
        tr("当前收藏夹", "Current favorites folder")
    };
    let info = dimensions(ext, width, height, size);
    let warning = tr(
        "保存原图副本，移动原文件不影响收藏。图片可能含有位置等元数据。启用收藏同步后，图片和元数据也可能同步。",
        "A copy stays available if you move the original. It may include metadata such as location. Favorites sync may upload the image and its metadata.",
    );
    format!("{target}\n{info}\n\n{warning}")
}

pub(crate) struct HistoryConfirmation {
    token: u64,
    answer: oneshot::Receiver<Answer>,
}

impl Drop for HistoryConfirmation {
    fn drop(&mut self) {
        unsafe { eaclip_cancel_history_image(self.token) };
    }
}

impl HistoryConfirmation {
    pub(crate) fn show(
        window: &gpui::Window,
        plan: &cliphost_core::host::MacHistoryImage,
    ) -> Option<Self> {
        let (png, ext, w, h, size) = plan.preview();
        let info = if plan.image_count() == 1 {
            dimensions(ext, w, h, size)
        } else {
            tr(
                "{} 张图片 · 按文件顺序逐条保存 · GIF 预览首帧",
                "{} images · Saved separately in file order · GIF previews show the first frame",
            )
            .replace("{}", &plan.image_count().to_string())
        };
        let warning = tr(
            "另存原图到剪贴板历史，保留原文件记录，不更改系统剪贴板。原图可能含位置等元数据。副本也受历史清理设置影响。",
            "The original file entry stays in History. Copies may include location metadata and are subject to history cleanup. The clipboard stays unchanged.",
        );
        let token = crate::menu::next_lease();
        let answer = begin_sheet(window, token, png, &format!("{info}\n\n{warning}"))?;
        Some(Self { token, answer })
    }

    pub(crate) async fn approved(mut self) -> Result<bool, String> {
        match (&mut self.answer).await {
            Ok(Answer::Approved) => Ok(true),
            Ok(Answer::Cancel) => Ok(false),
            _ => Err(tr("图片确认已失效。", "The image confirmation expired.").into()),
        }
    }
}

fn sheet(
    window: &gpui::Window,
    root: bool,
    plan: Option<&MacClipboardFavorite>,
) -> Option<oneshot::Receiver<Answer>> {
    let (png, message) = match plan {
        Some(plan) => {
            let (png, ext, w, h, size) = plan.local_image_preview()?;
            (png, detail(root, ext, w, h, size))
        }
        None => (&[][..], String::new()),
    };
    begin_sheet(window, 0, png, &message)
}

fn begin_sheet(
    window: &gpui::Window,
    history: u64,
    png: &[u8],
    message: &str,
) -> Option<oneshot::Receiver<Answer>> {
    if !window.is_window_active() {
        return None;
    }
    let RawWindowHandle::AppKit(app) = HasWindowHandle::window_handle(window).ok()?.as_raw() else {
        return None;
    };
    let (sender, receiver) = oneshot::channel::<Answer>();
    let raw = Box::into_raw(Box::new(sender));
    let started = unsafe {
        eaclip_macos_favorite_image_sheet(
            app.ns_view.as_ptr(),
            cliphost_core::i18n::is_english(),
            history,
            png.as_ptr(),
            png.len(),
            message.as_ptr(),
            message.len(),
            raw.cast(),
            reply,
        )
    };
    if !started {
        unsafe { drop(Box::from_raw(raw)) };
        return None;
    }
    Some(receiver)
}

fn unavailable() -> String {
    tr(
        "无法选择或预览图片。请回到收藏窗口后重试。",
        "Could not select or preview the image. Return to Favorites and try again.",
    )
    .to_owned()
}

impl Scope {
    pub(super) async fn confirm_image(
        &self,
        view: &gpui::WeakEntity<NativeFavoritesView>,
        lease: u64,
        ticket: &NativeClipboardActionRequest,
        cx: &mut gpui::AsyncApp,
    ) -> Result<Option<MacClipboardFavorite>, String> {
        let (host, owner) = view
            .update(cx, |this, cx| {
                self.current_add(this, lease, ticket, cx)
                    .then(|| (this.host.clone(), this.window))
            })
            .ok()
            .flatten()
            .ok_or_else(changed)?;
        let current = |cx: &mut gpui::AsyncApp| {
            view.update(cx, |this, cx| self.current_add(this, lease, ticket, cx))
                .unwrap_or(false)
                && host.native_path_dialogs_enabled()
        };
        let show = |cx: &mut gpui::AsyncApp, plan: Option<&MacClipboardFavorite>| {
            if !current(cx) {
                return Err(changed());
            }
            owner
                .update(cx, |_, window, _| {
                    sheet(window, self.folder.is_none(), plan)
                })
                .ok()
                .flatten()
                .ok_or_else(unavailable)
        };
        let path = match show(cx, None)?.await {
            Ok(Answer::Picked(path)) if current(cx) => path,
            Ok(Answer::Cancel) => return Ok(None),
            _ => return Err(unavailable()),
        };
        let worker = host.clone();
        let ticket_copy = ticket.clone();
        let parent = self.folder.clone();
        let revision = self.revision.clone();
        let checked = cx
            .background_executor()
            .spawn(async move {
                worker.macos_prepare_favorite_image(
                    &path,
                    parent.as_deref(),
                    &revision,
                    &ticket_copy,
                )
            })
            .await?;
        match show(cx, Some(&checked))?.await {
            Ok(Answer::Approved) => approved(checked, Some(1), || current(cx)),
            Ok(Answer::Cancel) => Ok(None),
            _ => Err(unavailable()),
        }
    }
}

#[test]
fn macos_favorites_image_confirmation_cannot_be_a_picker_reply() {
    let path = b"/Users/local/Pictures/private-name.gif";
    assert!(matches!(decode(1, path), Answer::Picked(_)));
    assert_eq!(decode(1, &[]), Answer::Failed);
    assert_eq!(decode(1, b"file://external/share.png"), Answer::Failed);
    assert_eq!(decode(1, b"/pic\0.png"), Answer::Failed);
    assert_eq!(decode(2, path), Answer::Failed);
    assert_eq!(decode(2, &[]), Answer::Approved);
    assert_eq!(decode(0, &[]), Answer::Cancel);
    assert_eq!(decode(-1, &[]), Answer::Failed);
    let gif = detail(false, "gif", 18, 23, 745);
    assert!(gif.contains("GIF") && gif.contains("18 × 23"));
    assert!(!gif.contains("private-name"));
    assert_ne!(gif, detail(true, "gif", 18, 23, 745));
}
