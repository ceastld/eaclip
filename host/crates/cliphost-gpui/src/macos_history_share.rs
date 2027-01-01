//! The chooser never sends. A separate, cancel-by-default sheet discloses
//! the exact recipients, sizes and offline behavior before any staging.
use super::tr;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

#[derive(Default)]
struct Cancellation(Arc<AtomicBool>);
impl Drop for Cancellation {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

pub(super) fn approved(answer: Option<usize>, current: bool) -> bool {
    answer == Some(1) && current
}

pub(super) enum Receiver<'a> {
    Prompt,
    Conversation(&'a str),
    Menu(&'a cliphost_core::host::MacHistoryRecipients, usize),
}

async fn wait<F: std::future::Future>(
    response: F,
    cx: &mut gpui::AsyncApp,
    valid: &impl Fn(&mut gpui::AsyncApp) -> bool,
) -> Option<F::Output> {
    tokio::pin!(response);
    loop {
        tokio::select! {
            result=&mut response => return Some(result),
            _=cx.background_executor().timer(Duration::from_millis(200)) => {
                if !valid(cx) {return None;}
            }
        }
    }
}

pub(crate) async fn to_conversation(
    host: &Arc<cliphost_core::HostState>,
    owner: gpui::AnyWindowHandle,
    ids: &[String],
    conversation: &str,
    cx: &mut gpui::AsyncApp,
    current: impl Fn(&mut gpui::AsyncApp) -> bool,
) -> Result<bool, String> {
    if !current(cx) {
        return Ok(false);
    }
    let page = host.capture_native_clipboard_action(None)?;
    let lease = crate::menu::next_lease();
    if !host.acquire_native_context_menu(lease, "clipboard") {
        return Ok(false);
    }
    let result = run(
        host,
        owner,
        lease,
        &page,
        ids,
        Receiver::Conversation(conversation),
        cx,
        current,
    )
    .await;
    host.release_native_context_menu(lease);
    result
}

pub(super) async fn run(
    host: &Arc<cliphost_core::HostState>,
    owner: gpui::AnyWindowHandle,
    lease: u64,
    page: &cliphost_core::host::NativeClipboardActionRequest,
    ids: &[String],
    receiver: Receiver<'_>,
    cx: &mut gpui::AsyncApp,
    current: impl Fn(&mut gpui::AsyncApp) -> bool,
) -> Result<bool, String> {
    let deadline = Instant::now() + Duration::from_secs(120);
    let valid = |cx: &mut gpui::AsyncApp| {
        Instant::now() < deadline
            && host.native_context_menu_is_current(lease)
            && host.is_native_clipboard_action_current(page)
            && current(cx)
    };
    if !valid(cx) {
        return Ok(false);
    }
    let hold = host.capture_macos_menu_reveal(page.clone())?;
    let worker = host.clone();
    let ticket = page.clone();
    let ids = ids.to_vec();
    let plan = cx
        .background_executor()
        .spawn(async move { worker.macos_prepare_history_share(ids, ticket, lease) })
        .await?;
    if !valid(cx) {
        return Ok(false);
    }
    let index = match receiver {
        Receiver::Conversation(chat) => plan.conversation_index(chat)?,
        Receiver::Menu(snapshot, index) => snapshot.review_index(&plan, index)?,
        Receiver::Prompt => {
            let choice = crate::favorites::macos_favorites::popup(&plan.choices());
            let Some(index) = wait(choice, cx, &valid)
                .await
                .flatten()
                .filter(|_| valid(cx))
            else {
                return Ok(false);
            };
            index
        }
    };
    let pages = plan.review(index)?;
    for (number, details) in pages.iter().enumerate() {
        // AppKit may resolve the previous sheet just before the owner regains key status.
        for _ in 0..5 {
            if owner
                .update(cx, |_, window, _| window.is_window_active())
                .unwrap_or(false)
            {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(30))
                .await;
        }
        if !valid(cx) {
            return Ok(false);
        }
        let last = number + 1 == pages.len();
        let button = if last {
            tr("确认发送", "Send")
        } else {
            tr("继续核对附件", "Review Next Files")
        };
        let Some(prompt) = owner
            .update(cx, |_, window, cx| {
                window.is_window_active().then(|| {
                    window.prompt(
                        gpui::PromptLevel::Warning,
                        if last {
                            tr(
                                "将所选历史发送到设备？",
                                "Send selected history to these devices?",
                            )
                        } else {
                            tr("请核对待发送的附件", "Review the attachments")
                        },
                        Some(details),
                        &[
                            gpui::PromptButton::Cancel(tr("取消", "Cancel").into()),
                            gpui::PromptButton::new(button),
                        ],
                        cx,
                    )
                })
            })
            .ok()
            .flatten()
        else {
            return Ok(false);
        };
        let answer = wait(prompt, cx, &valid).await.and_then(Result::ok);
        if !approved(answer, valid(cx)) {
            return Ok(false);
        }
    }
    let worker = host.clone();
    let cancellation = Cancellation::default();
    let cancelled = cancellation.0.clone();
    let commit = cx.background_executor().spawn(async move {
        let _hold = hold;
        worker.macos_queue_history_share(plan, index, &cancelled)
    });
    let Some(result) = wait(commit, cx, &valid).await else {
        return Ok(false);
    };
    result?;
    Ok(true)
}
