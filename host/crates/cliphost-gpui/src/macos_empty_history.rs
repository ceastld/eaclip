//! The first history screen can explain the per-session opt-in without
//! requesting pasteboard access during startup or a search.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Prompt {
    Unavailable,
    Filtered,
    Paused,
    Recording,
}

fn prompt(request: &ListRequest, query: &str, interactive: bool, paused: Option<bool>) -> Prompt {
    if !interactive || paused.is_none() {
        return Prompt::Unavailable;
    }
    if !query.is_empty()
        || request.type_key != "all"
        || request.process_filter.is_some()
        || request.advanced.usage_filter != 0
        || request.advanced.create_time_filter != 0
    {
        return Prompt::Filtered;
    }
    if paused == Some(true) {
        Prompt::Paused
    } else {
        Prompt::Recording
    }
}

#[cfg(target_os = "macos")]
impl ClipboardPreview {
    fn macos_empty_prompt(&self) -> Prompt {
        let Some((query, request)) = self.committed_query.as_ref() else {
            return Prompt::Unavailable;
        };
        let interactive = matches!(&self.model, UiModel::Live(service) if !service.isolated())
            && !cliphost_core::is_headless()
            && !cliphost_core::NATIVE_ACCEPTANCE_BUILD
            && !self.loading
            && !self.favorites_active
            && !self.exit_pending
            && self.page.rows.is_empty()
            && self.page.total == 0
            && *query == self.query
            && *request == self.current_request();
        prompt(
            request,
            query,
            interactive,
            self.window_state["isMonitorPaused"].as_bool(),
        )
    }

    pub(super) fn macos_history_prompt(
        &self,
        t: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let block = div().p_4().text_color(color(&t.text_muted));
        match self.macos_empty_prompt() {
            Prompt::Unavailable => block.child(tr("暂无剪贴板记录", "No history")),
            Prompt::Filtered => block.child(tr("没有匹配的记录", "No matching items")),
            Prompt::Recording => block.child(tr(
                "已开启记录。试试复制一段普通文字。",
                "Recording is on. Try copying some plain text.",
            )),
            Prompt::Paused => {
                let hint = if cfg!(feature = "fusion") {
                    tr(
                        "开启后会记录新复制的内容，并在本机识别历史图片中的文字。",
                        "Save new copies and index text in history images on this Mac.",
                    )
                } else {
                    tr(
                        "开启后会记录新复制的文字、图片和文件。",
                        "Save newly copied text, images and files on this Mac.",
                    )
                };
                block
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(7.))
                    .child(
                        div()
                            .text_color(color(&t.text))
                            .font_weight(FontWeight::MEDIUM)
                            .child(tr("剪贴板记录已暂停", "Clipboard history is paused")),
                    )
                    .child(div().text_size(px(12.)).child(hint))
                    .child(
                        div()
                            .id("mac-start-history")
                            .cursor_pointer()
                            .rounded_md()
                            .px_3()
                            .py_1()
                            .bg(color(&t.accent))
                            .text_color(gpui::white())
                            .text_size(px(12.))
                            .child(tr("本次开启记录", "Enable for this session"))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, _, cx| {
                                // A refresh, menu or a second click can invalidate this button.
                                if this.macos_empty_prompt() == Prompt::Paused
                                    && !this.list_overlay_open()
                                    && this.menu_lease.is_none()
                                    && !this.search.read(cx).is_composing()
                                {
                                    this.window_action("setMonitorPaused", "isMonitorPaused", cx);
                                }
                            })),
                    )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_empty_history_offers_recording_only_on_the_unfiltered_live_list() {
        let mut all = ListRequest::category("all");
        assert_eq!(prompt(&all, "", false, Some(true)), Prompt::Unavailable);
        assert_eq!(prompt(&all, "", true, None), Prompt::Unavailable);
        assert_eq!(prompt(&all, "", true, Some(false)), Prompt::Recording);
        assert_eq!(prompt(&all, "", true, Some(true)), Prompt::Paused);
        assert_eq!(prompt(&all, "text", true, Some(true)), Prompt::Filtered);
        let paused = |r: &ListRequest| prompt(r, "", true, Some(true));
        assert_eq!(paused(&ListRequest::category("image")), Prompt::Filtered);
        all.advanced.sort_type = 1;
        assert_eq!(paused(&all), Prompt::Paused);
        all.advanced.usage_filter = 1;
        assert_eq!(paused(&all), Prompt::Filtered);
        all.advanced.usage_filter = 0;
        all.advanced.create_time_filter = 2;
        assert_eq!(paused(&all), Prompt::Filtered);
        all.advanced.create_time_filter = 0;
        all.process_filter = Some(serde_json::json!({"includeExeNames": ["Finder"]}));
        assert_eq!(paused(&all), Prompt::Filtered);
    }
}
