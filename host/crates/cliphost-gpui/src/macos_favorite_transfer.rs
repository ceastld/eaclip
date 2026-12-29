//! Local favorites transfers use the same retained page and leave barrier
//! as the other data controls. A preview is never a write authorization.
use cliphost_core::i18n::tr;
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

#[cfg(any(all(target_os = "macos", feature = "fusion"), test))]
#[path = "macos_favorite_export.rs"]
pub(crate) mod macos_favorite_export;

type Ticket = Arc<AtomicBool>;

enum Phase<P> {
    Idle,
    Picking,
    Reading,
    Preview(P),
    Writing,
}

pub(in crate::management) struct State<P> {
    ticket: Ticket,
    phase: Phase<P>,
    feedback: Option<Result<String, String>>,
}

impl<P> Default for State<P> {
    fn default() -> Self {
        Self {
            ticket: Arc::default(),
            phase: Phase::Idle,
            feedback: None,
        }
    }
}

impl<P> Drop for State<P> {
    fn drop(&mut self) {
        self.ticket.store(true, Ordering::Release);
    }
}

impl<P> State<P> {
    pub(in crate::management) fn busy(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }

    pub(in crate::management) fn writing(&self) -> bool {
        matches!(self.phase, Phase::Writing)
    }

    fn current(&self, ticket: &Ticket) -> bool {
        Arc::ptr_eq(&self.ticket, ticket) && !ticket.load(Ordering::Acquire)
    }

    fn begin(&mut self, shown: &Ticket) -> Option<Ticket> {
        if self.busy() || !self.current(shown) {
            return None;
        }
        self.ticket = Arc::default();
        self.phase = Phase::Picking;
        self.feedback = None;
        Some(self.ticket.clone())
    }

    fn read(&mut self, ticket: &Ticket) -> bool {
        if !self.current(ticket) || !matches!(self.phase, Phase::Picking) {
            return false;
        }
        self.phase = Phase::Reading;
        true
    }

    fn preview(&mut self, ticket: &Ticket, plan: P) {
        if self.current(ticket) && matches!(self.phase, Phase::Reading) {
            self.phase = Phase::Preview(plan);
        }
    }

    fn confirm(&mut self, ticket: &Ticket) -> Option<P> {
        if !self.current(ticket) || !matches!(self.phase, Phase::Preview(_)) {
            return None;
        }
        match std::mem::replace(&mut self.phase, Phase::Writing) {
            Phase::Preview(plan) => Some(plan),
            _ => unreachable!(),
        }
    }

    pub(in crate::management) fn retire(&mut self) {
        self.ticket.store(true, Ordering::Release);
        self.feedback = None;
        // Keep the slot occupied until the worker exits. SettingsWindow
        // waits for accepted writes before closing or restarting the host.
        if !matches!(self.phase, Phase::Reading | Phase::Writing) {
            self.phase = Phase::Idle;
            self.ticket = Arc::default();
        }
    }

    fn finish(&mut self, ticket: &Ticket, feedback: Option<Result<String, String>>) {
        if Arc::ptr_eq(&self.ticket, ticket) {
            self.feedback = if self.current(ticket) { feedback } else { None };
            self.phase = Phase::Idle;
            self.ticket = Arc::default();
        }
    }
}

// Do not show a different path from the one that will be used. Core is
// responsible for local-only access, pinning, archive checks and publication.
fn display_path(path: &Path) -> Option<&str> {
    path.to_str().filter(|s| {
        !s.is_empty()
            && !s.chars().any(|ch| {
                ch.is_control()
                    || matches!(ch, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' |
                    '\u{2066}'..='\u{2069}' | '\u{feff}')
            })
    })
}

fn archive(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("eaclip-favorites"))
        && display_path(path).is_some()
}

fn size_label(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.)
    } else {
        format!("{:.1} MiB", bytes as f64 / (1024. * 1024.))
    }
}

fn export_scope() -> &'static str {
    tr(
        "新建文件，不覆盖。富文本和链接仅保留文字。跳过文件、动作、无正文的富文本及外部或不可读的图片。",
        "Creates a new file. Rich text and links become plain text. Skips files, actions, rich text without a text body, and external or unreadable images.",
    )
}

fn image_warning() -> &'static str {
    tr(
        "PNG、JPEG、GIF 原样保存，可能含拍摄位置等元数据。",
        "Original PNG, JPEG and GIF files may include location and other metadata.",
    )
}

fn export_warning() -> &'static str {
    tr(
        "文件未加密，任何拿到文件的人都能读取。请妥善保管。",
        "Anyone with this unencrypted file can read it. Keep it safe.",
    )
}

#[cfg(target_os = "macos")]
mod native {
    use super::super::*;
    use super::{archive, display_path, size_label, Phase, Ticket};
    use cliphost_core::host::MacFavoriteTransfer;

    fn unavailable() -> String {
        tr(
            "请选择本机上的 .eaclip-favorites 文件。",
            "Choose a local .eaclip-favorites file.",
        )
        .to_owned()
    }

    fn portable(plan: &MacFavoriteTransfer) -> bool {
        plan.folders != 0 || plan.texts != 0 || plan.images != 0
    }

    impl ManagementPage {
        fn transfer_allowed(&self, cx: &App) -> bool {
            self.embedded_data
                && self.page == "data"
                && !self.data_leave_locked
                && !self.loading
                && !self.saving
                && !self.clearing
                && !self.picking
                && !self.editing_folder
                && !self.reset_confirm
                && self.clear_confirm.is_none()
                && self.pending_clear.is_null()
                && !self.is_composing(cx)
                && !cfg!(test)
                && !cliphost_core::NATIVE_ACCEPTANCE_BUILD
                && std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() != Ok("1")
                && cliphost_core::clipboard::native_dialogs_enabled()
        }

        fn select_transfer(
            &mut self,
            import: bool,
            shown: &Ticket,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            // The host policy checks the store. Keep that off the render
            // path, especially while the transfer worker owns a transaction.
            if !self.transfer_allowed(cx)
                || !window.is_window_active()
                || self.transfer.busy()
                || !self.host.native_path_dialogs_enabled()
            {
                return;
            }
            let Some(ticket) = self.transfer.begin(shown) else {
                return;
            };
            let owner = window.window_handle();
            let generation = self.generation;
            let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                files: import,
                directories: !import,
                multiple: false,
                prompt: Some(
                    if import {
                        tr("预览导入", "Preview Import")
                    } else {
                        tr("选择导出目录", "Choose Export Folder")
                    }
                    .into(),
                ),
            });
            cx.notify();
            cx.spawn_in(window, async move |this, cx| {
                let selection = picker.await;
                let picked = this.update_in(cx, |page, window, cx| {
                    cx.notify();
                    if page.generation != generation
                        || owner != window.window_handle()
                        || !page.transfer_allowed(cx)
                        || !page.transfer.current(&ticket)
                    {
                        page.transfer.finish(&ticket, None);
                        return None;
                    }
                    let paths = match selection {
                        Ok(Ok(Some(paths))) if !paths.is_empty() => paths,
                        Ok(Ok(_)) => {
                            page.transfer.finish(&ticket, None);
                            return None;
                        }
                        _ => {
                            let error = tr(
                                "无法完成选择，请重试。",
                                "Could not complete the selection. Try again.",
                            );
                            page.transfer.finish(&ticket, Some(Err(error.to_owned())));
                            return None;
                        }
                    };
                    if paths.len() != 1
                        || !paths[0].is_absolute()
                        || display_path(&paths[0]).is_none()
                        || (import && !archive(&paths[0]))
                    {
                        let error = if import {
                            unavailable()
                        } else {
                            tr("请选择本机上的文件夹。", "Choose a local folder.").to_owned()
                        };
                        page.transfer.finish(&ticket, Some(Err(error)));
                        return None;
                    }
                    page.transfer
                        .read(&ticket)
                        .then(|| (page.host.clone(), paths))
                });
                let Ok(Some((host, paths))) = picked else {
                    return;
                };
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        if import {
                            host.macos_plan_favorites_import(&paths[0])
                        } else {
                            host.macos_plan_favorites_export(&paths[0])
                        }
                    })
                    .await;
                let _ = this.update_in(cx, |page, window, cx| {
                    if owner != window.window_handle()
                        || generation != page.generation
                        || !page.transfer_allowed(cx)
                        || !page.transfer.current(&ticket)
                    {
                        page.transfer.finish(&ticket, None);
                    } else {
                        match result {
                            Ok(plan) if plan.is_import() == import && archive(plan.path()) => {
                                page.transfer.preview(&ticket, plan)
                            }
                            Ok(_) => page.transfer.finish(&ticket, Some(Err(unavailable()))),
                            Err(error) => page.transfer.finish(&ticket, Some(Err(error))),
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }

        fn commit_transfer(
            &mut self,
            ticket: &Ticket,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if !window.is_window_active()
                || !self.transfer_allowed(cx)
                || !matches!(&self.transfer.phase, Phase::Preview(plan) if portable(plan))
            {
                return;
            }
            let Some(plan) = self.transfer.confirm(ticket) else {
                return;
            };
            let import = plan.is_import();
            let name = plan
                .path()
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_owned();
            let ticket = ticket.clone();
            let cancelled = ticket.clone();
            let host = self.host.clone();
            let owner = window.window_handle();
            let generation = self.generation;
            cx.notify();
            cx.spawn_in(window, async move |this, cx| {
                let result = cx.background_executor().spawn(async move {
                    host.macos_commit_favorites_transfer(plan, &cancelled)
                }).await;
                let _ = this.update_in(cx, |page, window, cx| {
                    let visible = page.generation == generation && owner == window.window_handle()
                        && !page.data_leave_locked && page.page == "data";
                    let reply = result.map(|()| {
                        if import {
                            tr("导入完成。请到收藏总目录查看新建的「导入的收藏」。",
                                "Import complete. Find the new Imported Favorites folder in Favorites.").to_owned()
                        } else {
                            format!("{} {name}", tr("已导出", "Exported"))
                        }
                    });
                    page.transfer.finish(&ticket, visible.then_some(reply));
                    cx.notify();
                });
            }).detach();
        }
    }

    impl DataView<'_, '_> {
        pub(in crate::management::data) fn favorite_transfer(&self) -> Div {
            let state = &self.page.transfer;
            let tokens = &self.page.tokens.settings;
            let description = || widgets::description(self.palette);
            let mut row = widgets::row(true, false, tokens);
            let enabled = self.page.transfer_allowed(self.cx);
            let token = state.ticket.clone();
            match &state.phase {
                Phase::Idle => {
                    row = row.child(description().child(tr(
                        "支持收藏夹、纯文本和 EaClip 保存的 PNG、JPEG、GIF。富文本和链接仅保留文字。",
                        "Transfer folders, plain text and PNG, JPEG or GIF images stored by EaClip. Rich text and links become plain text.",
                    ))).child(description().child(tr(
                        "导出到本机文件夹，或导入本地 .eaclip-favorites 文件。文件上限 128 MiB。",
                        "Choose a local folder to export or a local .eaclip-favorites file to import. Limit 128 MiB.",
                    )));
                    if let Some(reply) = &state.feedback {
                        let (text, ink) = match reply {
                            Ok(text) => (text, &self.theme.accent),
                            Err(text) => (text, &self.theme.error),
                        };
                        row = row.child(description().text_color(color(ink)).child(text.clone()));
                    }
                    if !enabled
                        && (self.page.editing_folder
                            || self.page.clear_confirm.is_some()
                            || !self.page.pending_clear.is_null())
                    {
                        row = row.child(description().child(tr(
                            "请先完成或取消当前的数据操作。",
                            "Finish or cancel the current data operation first.",
                        )));
                    }
                    let buttons = [
                        (
                            "export-favorites",
                            tr("导出收藏…", "Export favorites…"),
                            false,
                        ),
                        (
                            "import-favorites",
                            tr("导入收藏…", "Import favorites…"),
                            true,
                        ),
                    ];
                    row = row.child(actions().children(buttons.into_iter().map(
                        |(id, label, import)| {
                            let token = token.clone();
                            self.data_button(id, label, Normal, enabled, move |page, window, cx| {
                                page.select_transfer(import, &token, window, cx)
                            })
                        },
                    )));
                }
                Phase::Preview(plan) => {
                    let import = plan.is_import();
                    let (head, confirm) = if import {
                        (
                            tr("导入预览", "Import preview"),
                            tr("确认导入", "Confirm import"),
                        )
                    } else {
                        (
                            tr("导出预览", "Export preview"),
                            tr("确认导出", "Confirm export"),
                        )
                    };
                    // Wrap between counts, never between a label and its value.
                    let counts = actions()
                        .gap(px(10.))
                        .text_size(px(13.))
                        .text_color(color(&self.theme.text))
                        .children(
                            [
                                format!("{} {}", tr("收藏夹", "Folders"), plan.folders),
                                format!("{} {}", tr("文本", "Texts"), plan.texts),
                                format!("{} {}", tr("图片", "Images"), plan.images),
                                format!("{} {}", tr("跳过", "Skipped"), plan.skipped),
                                size_label(plan.bytes),
                            ]
                            .into_iter()
                            .map(|part| div().flex_none().whitespace_nowrap().child(part)),
                        );
                    row = row.child(self.heading("folder-open", head))
                        .child(self.path_label("favorites-transfer-path",
                            display_path(plan.path()).unwrap_or_default().to_owned(), "", &[]))
                        .child(counts)
                        .child(description().child(if import {
                            tr("在总目录新建「导入的收藏」，不覆盖原有收藏。若已开启同步，新内容也按现有设置同步。",
                                "Adds a new top-level Imported Favorites folder without overwriting favorites. Existing sync settings apply to imported items.")
                        } else {
                            super::export_scope()
                        }))
                        .when(plan.images > 0, |row| row.child(description().child(super::image_warning())))
                        .child(description().text_color(color(&self.theme.error)).child(if import {
                            tr("文件未加密。请只导入来源可信的文件。",
                                "Unencrypted file. Import only if you trust its source.")
                        } else {
                            super::export_warning()
                        }));
                    if !portable(plan) {
                        row = row.child(description().child(tr(
                            "没有可迁移的收藏。",
                            "No favorites are eligible for transfer.",
                        )));
                    }
                    let cancel = token.clone();
                    row = row.child(
                        actions()
                            .justify_end()
                            .child(self.data_button(
                                "cancel-favorites-transfer",
                                tr("取消", "Cancel"),
                                Normal,
                                true,
                                move |page, _, cx| {
                                    if page.transfer.current(&cancel)
                                        && matches!(page.transfer.phase, Phase::Preview(_))
                                    {
                                        page.transfer.retire();
                                        cx.notify();
                                    }
                                },
                            ))
                            .child(self.data_button(
                                "confirm-favorites-transfer",
                                confirm,
                                Primary,
                                enabled && portable(plan),
                                move |page, window, cx| {
                                    page.commit_transfer(&token, window, cx);
                                },
                            )),
                    );
                }
                Phase::Picking | Phase::Reading | Phase::Writing => {
                    let status = if state.writing() {
                        tr("正在迁移收藏…", "Transferring favorites…")
                    } else if matches!(state.phase, Phase::Reading) {
                        tr(
                            "正在检查收藏并准备预览…",
                            "Checking favorites and preparing the preview…",
                        )
                    } else {
                        tr("等待选择文件或文件夹…", "Waiting for a file or folder…")
                    };
                    row = row.child(description().child(status));
                }
            }
            widgets::section(
                tr("本地收藏迁移", "Transfer local favorites"),
                tokens,
                self.theme,
            )
            .child(widgets::card(
                [row.into_any_element()],
                tokens,
                self.palette,
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_favorite_transfer_only_confirms_the_reviewed_plan_once() {
        let mut flow = State::default();
        let shown = flow.ticket.clone();
        let ticket = flow.begin(&shown).unwrap();
        assert!(!flow.writing());
        assert!(flow.begin(&shown).is_none());
        assert!(flow.confirm(&ticket).is_none());
        assert!(flow.read(&ticket));
        assert!(flow.confirm(&ticket).is_none());
        flow.preview(&ticket, "first");
        flow.preview(&ticket, "different");
        assert_eq!(flow.confirm(&ticket), Some("first"));
        assert!(flow.confirm(&ticket).is_none());
        assert!(flow.writing());
        flow.finish(&ticket, Some(Err("failed".into())));
        assert!(!flow.busy());
        assert_eq!(flow.feedback, Some(Err("failed".into())));
        assert!(flow.begin(&shown).is_none());
        let retry = flow.begin(&flow.ticket.clone()).unwrap();
        flow.finish(&ticket, Some(Ok("late".into())));
        assert!(flow.current(&retry) && flow.feedback.is_none());
    }

    #[test]
    fn macos_favorite_transfer_closing_or_replacing_cancels_each_stage() {
        let mut flow = State::default();
        let picking = flow.begin(&flow.ticket.clone()).unwrap();
        flow.retire();
        assert!(!flow.read(&picking));
        let reading = flow.begin(&flow.ticket.clone()).unwrap();
        assert!(flow.read(&reading));
        flow.retire();
        flow.preview(&reading, 7);
        assert!(flow.confirm(&reading).is_none());
        flow.finish(&reading, Some(Err("stale".into())));
        assert!(!flow.busy() && flow.feedback.is_none());
        let review = flow.begin(&flow.ticket.clone()).unwrap();
        assert!(flow.read(&review));
        flow.preview(&review, 9);
        flow.retire();
        let writing = flow.begin(&flow.ticket.clone()).unwrap();
        assert!(flow.read(&writing));
        flow.preview(&writing, 11);
        assert!(flow.confirm(&review).is_none());
        assert_eq!(flow.confirm(&writing), Some(11));
        flow.retire();
        assert!(writing.load(Ordering::Acquire) && flow.writing());
        flow.finish(&writing, Some(Ok("late".into())));
        assert!(!flow.busy() && flow.feedback.is_none());
        let final_ticket = flow.begin(&flow.ticket.clone()).unwrap();
        drop(flow);
        assert!(final_ticket.load(Ordering::Acquire));
    }

    #[test]
    fn macos_favorite_transfer_uses_unambiguous_archive_names_and_sizes() {
        assert!(archive(Path::new("本地 收藏.eaclip-favorites")));
        for name in [
            "private.zip",
            "file.eaclip-favorites.txt",
            "a\nb.eaclip-favorites",
            "a\u{202e}b.eaclip-favorites",
        ] {
            assert!(!archive(Path::new(name)));
        }
        assert_eq!(size_label(0), "0 B");
        assert_eq!(size_label(1536), "1.5 KiB");
        assert_eq!(size_label(1 << 20), "1.0 MiB");
    }
}
