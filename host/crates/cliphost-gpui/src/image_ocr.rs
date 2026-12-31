//! 历史和收藏共用一个识别任务。返回文字只用于新建编辑草稿。
use super::*;
use cliphost_core::host::NativeClipboardActionRequest;

impl ClipboardPreview {
    pub(super) fn recognize_image(
        &mut self,
        id: String,
        favorite: bool,
        request: NativeClipboardActionRequest,
        cx: &mut Context<Self>,
    ) {
        self.recognize_image_from(
            id, favorite, request,
            #[cfg(all(target_os = "macos", feature = "fusion"))]
            None,
            cx,
        );
    }

    pub(super) fn recognize_image_from(
        &mut self,
        id: String,
        favorite: bool,
        request: NativeClipboardActionRequest,
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        sidebar: Option<crate::favorites::SidebarImage>,
        cx: &mut Context<Self>,
    ) {
        if self.image_ocr_pending.is_some() || self.exit_pending || self.list_overlay_open() {
            return;
        }
        let Some(host) = self.model.host() else {
            return;
        };
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        let Some(selection) = self.macos_ocr_selection(&id, favorite, sidebar.as_ref(), cx) else {
            return;
        };
        let session = self.native_session;
        let reply = self.action_reply_sequence;
        let active = self.primary_tab;
        let window = self.window;
        self.image_ocr_pending = Some(session);
        self.cancel_native_hover();
        cx.notify();
        cx.spawn(async move |this, cx| {
            #[cfg(all(target_os = "macos", feature = "fusion"))]
            let source = sidebar.clone();
            let (host, id, request, result) = cx
                .background_executor()
                .spawn(async move {
                    #[cfg(all(target_os = "macos", feature = "fusion"))]
                    let result = (|| {
                        if let Some(source) = &source {
                            source.verify_revision(&host)?;
                        }
                        host.macos_recognize_image_native(&id, favorite, &request, |bytes| {
                            let text = rustshot::macos_editor::recognize_text(bytes)?;
                            if let Some(source) = &source {
                                source.verify_image(&host, &request, bytes)?;
                            }
                            Ok(text)
                        })
                    })();
                    #[cfg(not(all(target_os = "macos", feature = "fusion")))]
                    let result = host.recognize_raishot_image_native(&id, favorite, &request);
                    (host, id, request, result)
                })
                .await;
            let _ = window.update(cx, |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.image_ocr_pending = None;
                    cx.notify();
                    // 路由相同不代表列表仍在原会话内。先复验输入票据，再决定是否请求焦点。
                    if this.exit_pending
                        || this.native_session != session
                        || this.primary_tab != active
                        || this.action_reply_sequence != reply
                        || this.list_overlay_open()
                        || this.menu_lease.is_some()
                        || this.favorite_lease.is_some()
                        || this.search.read(cx).is_composing()
                        || !host.is_native_clipboard_action_current(&request)
                    {
                        return;
                    }
                    #[cfg(all(target_os = "macos", feature = "fusion"))]
                    if (sidebar.is_some() && !window.is_window_active())
                        || this.macos_ocr_selection(&id, favorite, sidebar.as_ref(), cx).as_ref() != Some(&selection)
                        || result
                            .as_ref()
                            .is_ok_and(|(folder, _)| folder != &selection.1)
                    {
                        return;
                    }
                    if favorite {
                        if !this
                            .favorites
                            .as_ref()
                            .is_some_and(|v| v.read(cx).accepts_image_draft(&id, cx))
                        {
                            return;
                        }
                    } else if !this
                        .page
                        .rows
                        .iter()
                        .any(|r| r.item.id == id && r.item.kind == "ImageClipItem")
                    {
                        return;
                    }
                    match result {
                        Ok((folder, text)) => {
                            this.open_text_draft(folder, false, Some(text), window, cx)
                        }
                        Err(error) if active == ClipboardTab::Favorites => {
                            if let Some(view) = &this.favorites {
                                view.update(cx, |v, cx| v.image_draft_error(error, cx));
                            }
                        }
                        Err(error) => this.error = Some(error),
                    }
                });
            });
        })
        .detach();
    }
}
