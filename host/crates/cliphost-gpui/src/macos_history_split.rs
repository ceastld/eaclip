//! Keep the native menu ticket and the exact list selection through both
//! the background count and the optional AppKit sheet.
use super::*;
use cliphost_core::host::NativeClipboardActionRequest;

impl ClipboardPreview {
    pub(super) fn macos_split_lines(
        &mut self,
        id: String,
        request: NativeClipboardActionRequest,
        cx: &mut Context<Self>,
    ) {
        if cfg!(test)
            || cliphost_core::NATIVE_ACCEPTANCE_BUILD
            || cliphost_core::is_headless()
            || !matches!(&self.model, UiModel::Live(service) if !service.isolated())
        {
            return;
        }
        let Some(host) = self.model.host() else { return };
        let root = self.window;
        self.action_reply_sequence = self.action_reply_sequence.wrapping_add(1);
        let scope = (self.native_session, self.generation, self.action_reply_sequence);
        cx.spawn(async move |this, cx| {
            let valid = |view: &ClipboardPreview, app: &gpui::App| {
                (view.native_session, view.generation, view.action_reply_sequence) == scope
                    && !view.exit_pending
                    && !view.favorites_active()
                    && !view.loading
                    && view.generation == view.page_generation
                    && !view.list_overlay_open()
                    && view.menu_lease.is_none()
                    && view.favorite_lease.is_none()
                    && !view.search.read(app).is_composing()
                    && view.selected_id == id
                    && view.selection().as_slice() == std::slice::from_ref(&id)
                    && !view.history_delete_pending.contains(&id)
                    && view.page.rows.iter().any(|row| row.item.id == id)
                    && host.is_native_clipboard_action_current(&request)
            };
            let worker = host.clone();
            let ticket = request.clone();
            let source = id.clone();
            let result = cx
                .background_executor()
                .spawn(async move { worker.prepare_macos_split(source, ticket) })
                .await;
            if !this.update(cx, |view, cx| valid(view, cx)).unwrap_or(false) {
                return;
            }
            let plan = match result {
                Ok(plan) => plan,
                Err(error) => {
                    let _ = this.update(cx, |view, cx| view.show_notice(error, cx));
                    return;
                }
            };
            let confirmed = plan.needs_confirmation();
            if confirmed {
                let lines = plan.lines();
                let threshold = plan.threshold();
                let title = cliphost_core::trf!(
                    "拆分为 {lines} 条历史记录？",
                    "Split into {lines} history items?"
                );
                let detail = cliphost_core::trf!(
                    "非空行数超过了设置的 {threshold} 行。将保留原记录，按原顺序添加每一行。超出历史容量时，旧记录可能被清理。",
                    "This exceeds your threshold of {threshold} nonblank lines. The original is kept and the lines are added in order. Older items may be removed to stay within your history limit."
                );
                let Ok(prompt) = root.update(cx, |_, window, cx| {
                    window.prompt(
                        gpui::PromptLevel::Warning,
                        &title,
                        Some(&detail),
                        &[
                            gpui::PromptButton::Cancel(tr("取消", "Cancel").into()),
                            gpui::PromptButton::new(tr("按行拆分", "Split by Line")),
                        ],
                        cx,
                    )
                }) else { return };
                if !matches!(prompt.await, Ok(1)) {
                    return;
                }
            }
            let _ = this.update(cx, |view, cx| {
                if valid(view, cx) {
                    view.run_host(true, None, cx, move |host| host.split_macos_history(plan, confirmed));
                }
            });
        })
        .detach();
    }
}
