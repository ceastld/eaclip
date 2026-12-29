//! Export the exact history selection or favorite subtree from the open menu.
//! The data page owns the common package format and privacy disclosures.
use super::{archive, display_path, export_scope, export_warning, image_warning, size_label, tr};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

fn details(
    directory: &Path,
    name: &str,
    folders: usize,
    texts: usize,
    images: usize,
    skipped: usize,
    bytes: usize,
) -> Option<String> {
    if !directory.is_absolute()
        || Path::new(name).file_name()?.to_str()? != name
        || !archive(Path::new(name))
        || (folders == 0 && texts == 0 && images == 0)
    {
        return None;
    }
    let path = directory.join(name);
    let counts = [
        format!("{} {folders}", tr("收藏夹", "Folders")),
        format!("{} {texts}", tr("文本", "Texts")),
        format!("{} {images}", tr("图片", "Images")),
        format!("{} {skipped}", tr("跳过", "Skipped")),
        size_label(bytes),
    ]
    .join(" · ");
    let mut lines = vec![counts.as_str(), export_warning(), export_scope()];
    if images != 0 {
        lines.push(image_warning());
    }
    lines.push(tr(
        "导入时会创建新收藏夹，原记录不变。",
        "Import creates a new folder and keeps existing items unchanged.",
    ));
    lines.push(display_path(&path)?);
    Some(lines.join("\n\n"))
}

fn approved<P>(plan: P, answer: Option<usize>, current: impl FnOnce() -> bool) -> Option<P> {
    (answer == Some(1) && current()).then_some(plan)
}

// The worker can outlive the GPUI task. A dropped task must revoke publication.
#[derive(Default)]
struct Cancellation(Arc<AtomicBool>);

impl Drop for Cancellation {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

// An AppKit panel may outlive the original GPUI entity or menu. Drop the
// snapshot and its directory handle even if a late answer never arrives.
#[cfg(all(target_os = "macos", feature = "fusion"))]
async fn wait_for_panel<F: std::future::Future + Unpin>(
    mut response: F,
    cx: &mut gpui::AsyncApp,
    valid: &impl Fn(&mut gpui::AsyncApp) -> bool,
) -> Option<F::Output> {
    loop {
        tokio::select! {
            answer = &mut response => return Some(answer),
            _ = cx.background_executor().timer(std::time::Duration::from_millis(300)) => {
                if !valid(cx) {
                    return None;
                }
            }
        }
    }
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub(crate) async fn run(
    host: &Arc<cliphost_core::HostState>,
    owner: gpui::AnyWindowHandle,
    lease: u64,
    ticket: &cliphost_core::host::NativeClipboardActionRequest,
    ids: &[String],
    favorite: bool,
    cx: &mut gpui::AsyncApp,
    current: impl Fn(&mut gpui::AsyncApp) -> bool,
) -> Result<(), String> {
    use std::time::Duration;

    let changed = || {
        tr(
            "选择或窗口已变化，请重新选择。",
            "The selection or window changed. Select the items again.",
        )
        .to_owned()
    };
    let invalid_folder = || tr("请选择本机上的文件夹。", "Choose a local folder.").to_owned();
    let valid = |cx: &mut gpui::AsyncApp| {
        host.native_context_menu_is_current(lease)
            && host.is_native_clipboard_action_current(ticket)
            && current(cx)
    };
    if cfg!(test)
        || cliphost_core::NATIVE_ACCEPTANCE_BUILD
        || std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() == Ok("1")
        || !valid(cx)
        || !host.native_path_dialogs_enabled()
    {
        return Err(changed());
    }
    // Retain the original list ticket through both panels and the write.
    // Never recapture it after an await, even for the same visible row.
    let hold = host.capture_macos_menu_reveal(ticket.clone())?;
    let worker = host.clone();
    let page = ticket.clone();
    let ids = ids.to_vec();
    let plan = cx
        .background_executor()
        .spawn(async move { worker.macos_prepare_selection_export(&ids, favorite, &page) })
        .await?;
    if plan.folders == 0 && plan.texts == 0 && plan.images == 0 {
        return Err(tr(
            "所选内容中没有可导出的项目。",
            "No selected items can be exported.",
        )
        .into());
    }
    if !valid(cx) || !host.native_path_dialogs_enabled() {
        return Err(changed());
    }
    let picker = owner
        .update(cx, |_, window, cx| {
            window.is_window_active().then(|| {
                cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some(tr("选择导出目录", "Choose Export Folder").into()),
                })
            })
        })
        .ok()
        .flatten()
        .ok_or_else(changed)?;
    let Some(answer) = wait_for_panel(picker, cx, &valid).await else {
        return Ok(());
    };
    let directory = match answer {
        Ok(Ok(Some(mut paths)))
            if paths.len() == 1 && paths[0].is_absolute() && display_path(&paths[0]).is_some() =>
        {
            paths.remove(0)
        }
        Ok(Ok(None)) => return Ok(()),
        _ => return Err(invalid_folder()),
    };
    if !valid(cx) {
        return Err(changed());
    }
    // Pin the selected directory before showing its path for approval.
    let destination = directory.clone();
    let plan = cx
        .background_executor()
        .spawn(async move { plan.with_directory(&destination) })
        .await?;
    let detail = details(
        &directory,
        plan.file_name(),
        plan.folders,
        plan.texts,
        plan.images,
        plan.skipped,
        plan.bytes,
    )
    .ok_or_else(invalid_folder)?;
    // NSOpenPanel's completion can arrive just before the previous key
    // window becomes active again. Never activate or replace that window.
    for _ in 0..5 {
        if owner
            .update(cx, |_, window, _| window.is_window_active())
            .map_err(|_| changed())?
        {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(30))
            .await;
    }
    if !valid(cx) {
        return Err(changed());
    }
    let prompt = owner
        .update(cx, |_, window, cx| {
            window.is_window_active().then(|| {
                window.prompt(
                    gpui::PromptLevel::Warning,
                    tr("导出为收藏文件？", "Export as a Favorites File?"),
                    Some(&detail),
                    &[
                        gpui::PromptButton::Cancel(tr("取消", "Cancel").into()),
                        gpui::PromptButton::new(tr("确认导出", "Export")),
                    ],
                    cx,
                )
            })
        })
        .ok()
        .flatten()
        .ok_or_else(changed)?;
    let answer = wait_for_panel(prompt, cx, &valid)
        .await
        .and_then(Result::ok);
    let Some(plan) = approved(plan, answer, || valid(cx)) else {
        return Ok(());
    };
    let worker = host.clone();
    let cancellation = Cancellation::default();
    let cancelled = cancellation.0.clone();
    let mut writing = cx.background_executor().spawn(async move {
        let _hold = hold;
        worker.macos_commit_selection_export(plan, &directory, &cancelled)
    });
    loop {
        tokio::select! {
            result = &mut writing => {
                result?;
                if valid(cx) {
                    host.show_host_toast(
                        tr("已导出收藏文件。", "Favorites file exported."),
                        "success", None, None, None,
                    );
                }
                return Ok(());
            }
            _ = cx.background_executor().timer(Duration::from_millis(100)) => {
                if !valid(cx) {
                    drop(cancellation);
                    // Keep the menu occupied until the worker has cleaned up.
                    let _ = writing.await;
                    return Ok(());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_selection_export_preview_includes_destination_and_disclosures() {
        let directory = if cfg!(windows) {
            Path::new(r"C:\Archive")
        } else {
            Path::new("/Archive")
        };
        let filename = "我的收藏.eaclip-favorites";
        let preview = |images, name| details(directory, name, 1, 2, images, 7, 1024).unwrap();
        let body = preview(1, filename);
        assert!(body.ends_with(directory.join(filename).to_str().unwrap()));
        assert!(body.contains(export_scope()));
        assert!(body.contains(export_warning()));
        assert!(body.contains(image_warning()));
        assert!(body.contains("1.0 KiB"));
        assert!(body.contains(&format!("{} 7", tr("跳过", "Skipped"))));
        assert!(!preview(0, filename).contains(image_warning()));
        for name in [
            "../other.eaclip-favorites",
            "bad.txt",
            "a\nb.eaclip-favorites",
            "x\u{202e}.eaclip-favorites",
        ] {
            assert!(details(directory, name, 0, 1, 0, 0, 1).is_none());
        }
        assert!(details(directory, filename, 0, 0, 0, 1, 1).is_none());
        assert!(details(Path::new("relative"), filename, 0, 1, 0, 0, 1).is_none());
    }

    #[test]
    fn macos_selection_export_requires_current_order_and_explicit_confirmation() {
        let pending = ["second", "first"];
        for answer in [None, Some(0), Some(2)] {
            assert!(approved(pending, answer, || true).is_none());
        }
        let mut now = pending;
        now.reverse();
        assert!(approved(pending, Some(1), || now == pending).is_none());
        assert_eq!(approved(pending, Some(1), || true), Some(pending));
        let cancellation = Cancellation::default();
        let worker = cancellation.0.clone();
        assert!(!worker.load(Ordering::Acquire));
        drop(cancellation);
        assert!(worker.load(Ordering::Acquire));
    }
}
