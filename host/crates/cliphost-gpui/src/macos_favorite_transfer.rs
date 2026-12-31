//! History and favorites share one transfer slot and the settings leave
//! barrier. A preview is never a write authorization.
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

#[path = "macos_history_transfer.rs"]
mod history;

type Ticket = Arc<AtomicBool>;

#[cfg(any(windows, target_os = "macos"))]
use cliphost_core::host::HistoryScope;

#[cfg(any(windows, target_os = "macos"))]
#[derive(Clone, Copy)]
enum Group {
    Text,
    Images,
    Files,
}

#[cfg(any(windows, target_os = "macos"))]
impl Group {
    fn button(
        self,
        scope: HistoryScope,
    ) -> (&'static str, &'static str, bool, Option<HistoryScope>) {
        let mut next = scope;
        let (id, field, on, off) = match self {
            Self::Text => (
                "history-scope-text",
                &mut next.text,
                tr("✓ 文字与链接", "✓ Text & links"),
                tr("文字与链接", "Text & links"),
            ),
            Self::Images => (
                "history-scope-images",
                &mut next.images,
                tr("✓ 图片", "✓ Images"),
                tr("图片", "Images"),
            ),
            Self::Files => (
                "history-scope-files",
                &mut next.files,
                tr("✓ 文件路径", "✓ File paths"),
                tr("文件路径", "File paths"),
            ),
        };
        let active = *field;
        *field = !active;
        (
            id,
            if active { on } else { off },
            active,
            (next.text || next.images || next.files).then_some(next),
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Package {
    Favorites,
    History,
}

impl Package {
    fn accepts(self, path: &Path) -> bool {
        match self {
            Self::Favorites => archive(path),
            Self::History => history::archive(path),
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
enum LocalPlan {
    Favorites(cliphost_core::host::LocalFavoriteTransfer),
    History(cliphost_core::host::LocalHistoryTransfer, history::Summary),
}

#[cfg(any(windows, target_os = "macos"))]
pub(in crate::management) struct ReviewedPlan {
    plan: LocalPlan,
    // Reject an old preview even if a hidden settings window reused its HWND.
    #[cfg(windows)]
    picker: cliphost_core::host::NativePickerWindowRequest,
}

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
    package: Package,
    #[cfg(any(windows, target_os = "macos"))]
    scope: HistoryScope,
    references: bool,
    feedback: Option<Result<String, String>>,
}

impl<P> Default for State<P> {
    fn default() -> Self {
        Self {
            ticket: Arc::default(),
            phase: Phase::Idle,
            package: Package::Favorites,
            #[cfg(any(windows, target_os = "macos"))]
            scope: HistoryScope::ALL,
            references: false,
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

    #[cfg(any(windows, target_os = "macos"))]
    fn change_scope(&mut self, shown: &Ticket, group: Group) -> bool {
        if self.busy() || !self.current(shown) {
            return false;
        }
        let Some(next) = group.button(self.scope).3 else {
            return false;
        };
        self.ticket.store(true, Ordering::Release);
        self.ticket = Arc::default();
        self.scope = next;
        self.feedback = None;
        true
    }

    fn begin(&mut self, shown: &Ticket, package: Package) -> Option<Ticket> {
        if self.busy() || !self.current(shown) {
            return None;
        }
        self.ticket = Arc::default();
        self.phase = Phase::Picking;
        self.package = package;
        self.references = false;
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

    // A second review changes the meaning of confirmation. Invalidate all
    // callbacks from the previous view, including a delayed double-click.
    fn review_references(&mut self, ticket: &Ticket, references: bool) -> bool {
        if self.package != Package::History
            || !self.current(ticket)
            || self.references == references
            || !matches!(self.phase, Phase::Preview(_))
        {
            return false;
        }
        self.ticket.store(true, Ordering::Release);
        self.ticket = Arc::default();
        self.references = references;
        true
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

#[derive(Default)]
struct FavoriteCounts {
    folders: usize,
    texts: usize,
    links: usize,
    rich_texts: usize,
    flattened: usize,
    images: usize,
    skipped: usize,
    bytes: usize,
}

impl FavoriteCounts {
    #[cfg(any(windows, target_os = "macos"))]
    fn new(plan: &cliphost_core::host::LocalFavoriteTransfer) -> Self {
        Self {
            folders: plan.folders,
            texts: plan.texts,
            links: plan.links,
            rich_texts: plan.rich_texts,
            flattened: plan.flattened,
            images: plan.images,
            skipped: plan.skipped,
            bytes: plan.bytes,
        }
    }

    fn labels(&self) -> Vec<String> {
        let plain = self.texts.saturating_sub(self.links + self.rich_texts);
        let mut parts = vec![
            format!("{} {}", tr("收藏夹", "Folders"), self.folders),
            format!("{} {plain}", tr("纯文本", "Plain text")),
        ];
        if self.flattened > 0 {
            parts.push(format!(
                "{} {}",
                tr("其中转为纯文本", "Converted to plain text"),
                self.flattened
            ));
        }
        if self.rich_texts > 0 {
            parts.push(format!("{} {}", tr("富文本", "Rich text"), self.rich_texts));
        }
        if self.links > 0 {
            parts.push(format!("{} {}", tr("链接", "Links"), self.links));
        }
        parts.push(format!("{} {}", tr("图片", "Images"), self.images));
        parts.push(format!("{} {}", tr("跳过", "Skipped"), self.skipped));
        parts.push(size_label(self.bytes));
        parts
    }
}

fn export_scope() -> &'static str {
    tr(
        "保留可移植的富文本和网页链接，导入这些格式需要新版 EaClip。含外部资源、格式不支持或超限的条目只保留正文。跳过文件、动作、无正文的富文本和不可用的图片。",
        "Portable rich text and web links require a recent EaClip to import. External resources, unsupported formats and oversized formatting fall back to plain text. Files, actions, rich text without a text body and unavailable images are skipped.",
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

fn pick_failed() -> String {
    tr(
        "无法完成选择，请重试。",
        "Could not complete the selection. Try again.",
    )
    .to_owned()
}

// The Windows file picker supports multiple selection for other commands.
// Never infer which package to import from its first result.
#[cfg(any(windows, test))]
fn windows_choice(
    reply: serde_json::Value,
    import: bool,
    package: Package,
) -> Result<Option<Vec<std::path::PathBuf>>, String> {
    match reply["cancelled"].as_bool() {
        Some(true) => return Ok(None),
        Some(false) => {}
        None => return Err(pick_failed()),
    }
    let path = if import && reply.get("path").is_none() {
        let paths = reply["paths"].as_array().ok_or_else(pick_failed)?;
        let [file] = paths.as_slice() else {
            return Err(match package {
                Package::Favorites => tr(
                    "请只选择一个 .eaclip-favorites 文件。",
                    "Select only one .eaclip-favorites file.",
                ),
                Package::History => tr(
                    "请只选择一个 .eaclip-history 文件。",
                    "Select only one .eaclip-history file.",
                ),
            }
            .into());
        };
        file.as_str()
    } else if !import && reply.get("paths").is_none() {
        reply["path"].as_str()
    } else {
        None
    };
    let path = path
        .filter(|s| !s.is_empty() && s.trim() == *s)
        .ok_or_else(pick_failed)?;
    Ok(Some(vec![path.into()]))
}

#[cfg(any(windows, target_os = "macos"))]
mod native {
    use super::super::*;
    use super::{
        display_path, history, pick_failed, LocalPlan, Package, Phase, ReviewedPlan, Ticket,
    };

    fn unavailable(package: Package) -> String {
        match package {
            Package::Favorites => tr(
                "请选择本机上的 .eaclip-favorites 文件。",
                "Choose a local .eaclip-favorites file.",
            ),
            Package::History => tr(
                "请选择本机上的 .eaclip-history 文件。",
                "Choose a local .eaclip-history file.",
            ),
        }
        .to_owned()
    }

    impl LocalPlan {
        fn history(plan: cliphost_core::host::LocalHistoryTransfer) -> Self {
            // Compute both projections once on the same worker as the plan.
            let summary = history::Summary::from(&plan);
            Self::History(plan, summary)
        }

        fn path(&self) -> &std::path::Path {
            match self {
                Self::Favorites(plan) => plan.path(),
                Self::History(plan, _) => plan.path(),
            }
        }

        fn is_import(&self) -> bool {
            match self {
                Self::Favorites(plan) => plan.is_import(),
                Self::History(plan, _) => plan.is_import(),
            }
        }

        fn eligible(&self, references: bool) -> bool {
            match self {
                Self::Favorites(plan) => {
                    !references && (plan.folders != 0 || plan.texts != 0 || plan.images != 0)
                }
                Self::History(_, summary) => summary.eligible(references),
            }
        }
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
            package: Package,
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
            let scope = self.transfer.scope;
            let Some(ticket) = self.transfer.begin(shown, package) else {
                return;
            };
            let owner = window.window_handle();
            let generation = self.generation;
            #[cfg(windows)]
            let request = match crate::platform::hwnd(window)
                .and_then(|hwnd| self.host.capture_native_picker_window(hwnd.0 as isize))
            {
                Ok(request) => request,
                Err(_) => {
                    self.transfer.finish(&ticket, Some(Err(pick_failed())));
                    cx.notify();
                    return;
                }
            };
            #[cfg(windows)]
            let picker_host = self.host.clone();
            #[cfg(target_os = "macos")]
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
                #[cfg(target_os = "macos")]
                let selection = picker
                    .await
                    .map_err(|_| pick_failed())
                    .and_then(|reply| reply.map_err(|_| pick_failed()));
                #[cfg(windows)]
                let selection = {
                    let picker = request.clone();
                    let cancelled = ticket.clone();
                    crate::native_dialog::run(move || {
                        let live = || !cancelled.load(std::sync::atomic::Ordering::Acquire);
                        if import {
                            picker_host.pick_files_native_window_guarded(&json!({}), &picker, live)
                        } else {
                            picker_host.pick_folder_native_window_guarded(&json!({}), &picker, live)
                        }
                    })
                    .await
                    .map_err(|_| pick_failed())
                    .and_then(|reply| super::windows_choice(reply, import, package))
                };
                let picked = this.update_in(cx, |page, window, cx| {
                    cx.notify();
                    #[cfg(windows)]
                    if !page.host.native_picker_window_is_current(&request) {
                        page.transfer.finish(&ticket, None);
                        return None;
                    }
                    if page.generation != generation
                        || owner != window.window_handle()
                        || !page.transfer_allowed(cx)
                        || !page.transfer.current(&ticket)
                    {
                        page.transfer.finish(&ticket, None);
                        return None;
                    }
                    let paths = match selection {
                        Ok(Some(paths)) if !paths.is_empty() => paths,
                        Ok(_) => {
                            page.transfer.finish(&ticket, None);
                            return None;
                        }
                        Err(error) => {
                            page.transfer.finish(&ticket, Some(Err(error)));
                            return None;
                        }
                    };
                    if paths.len() != 1
                        || !paths[0].is_absolute()
                        || display_path(&paths[0]).is_none()
                        || (import && !package.accepts(&paths[0]))
                    {
                        let error = if import {
                            unavailable(package)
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
                        let path = &paths[0];
                        match (package, import) {
                            (Package::Favorites, true) => {
                                host.plan_favorites_import(path).map(LocalPlan::Favorites)
                            }
                            (Package::Favorites, false) => {
                                host.plan_favorites_export(path).map(LocalPlan::Favorites)
                            }
                            (Package::History, true) => host
                                .plan_history_import_scope(path, scope)
                                .map(LocalPlan::history),
                            (Package::History, false) => host
                                .plan_history_export_scope(path, scope)
                                .map(LocalPlan::history),
                        }
                    })
                    .await;
                let _ = this.update_in(cx, |page, window, cx| {
                    #[cfg(windows)]
                    if !page.host.native_picker_window_is_current(&request) {
                        page.transfer.finish(&ticket, None);
                        cx.notify();
                        return;
                    }
                    if owner != window.window_handle()
                        || generation != page.generation
                        || !page.transfer_allowed(cx)
                        || !page.transfer.current(&ticket)
                    {
                        page.transfer.finish(&ticket, None);
                    } else {
                        match result {
                            Ok(plan)
                                if plan.is_import() == import && package.accepts(plan.path()) =>
                            {
                                page.transfer.preview(
                                    &ticket,
                                    ReviewedPlan {
                                        plan,
                                        #[cfg(windows)]
                                        picker: request,
                                    },
                                )
                            }
                            Ok(_) => page
                                .transfer
                                .finish(&ticket, Some(Err(unavailable(package)))),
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
            let references = self.transfer.references;
            if !window.is_window_active()
                || !self.transfer_allowed(cx)
                || !matches!(&self.transfer.phase, Phase::Preview(review) if review.plan.eligible(references))
            {
                return;
            }
            let Some(review) = self.transfer.confirm(ticket) else {
                return;
            };
            #[cfg(windows)]
            if !self.host.native_picker_window_is_current(&review.picker) {
                self.transfer.finish(ticket, Some(Err(pick_failed())));
                cx.notify();
                return;
            }
            let ReviewedPlan {
                plan,
                #[cfg(windows)]
                picker,
            } = review;
            let import = plan.is_import();
            let added = match &plan {
                LocalPlan::History(_, summary) if import => Some(summary.added(references)),
                _ => None,
            };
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
                    #[cfg(windows)]
                    if !host.native_picker_window_is_current(&picker) {
                        return Err(pick_failed());
                    }
                    match plan {
                        LocalPlan::Favorites(plan) => host.commit_favorites_transfer(plan, &cancelled),
                        LocalPlan::History(plan, _) if references => host.commit_history_transfer_with_references(plan, &cancelled),
                        LocalPlan::History(plan, _) => host.commit_history_transfer(plan, &cancelled),
                    }
                }).await;
                let _ = this.update_in(cx, |page, window, cx| {
                    let visible = page.generation == generation && owner == window.window_handle()
                        && !page.data_leave_locked && page.page == "data";
                    let reply = result.map(|()| {
                        if let Some(count) = added {
                            cliphost_core::trf!("已向剪贴板历史追加 {count} 条，已有记录保持不变。",
                                "Added {count} items to clipboard history. Existing items are unchanged.")
                        } else if import {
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
        pub(in crate::management::data) fn local_transfer(&self, package: Package) -> Div {
            let state = &self.page.transfer;
            let tokens = &self.page.tokens.settings;
            let description = || widgets::description(self.palette);
            let mut row = widgets::row(true, false, tokens);
            let active = state.package == package;
            let enabled = self.page.transfer_allowed(self.cx) && (active || !state.busy());
            let token = state.ticket.clone();
            let (key, title) = match package {
                Package::Favorites => ("favorites", tr("本地收藏迁移", "Transfer local favorites")),
                Package::History => (
                    "history",
                    tr(
                        "剪贴板历史备份与导入",
                        "Clipboard history backup and import",
                    ),
                ),
            };
            let phase = if active { &state.phase } else { &Phase::Idle };
            match phase {
                Phase::Idle => {
                    let (scope, limits, export, import) = match package {
                        Package::Favorites => (
                            tr("支持收藏夹、文字、网页链接、可移植的富文本和 EaClip 保存的 PNG、JPEG、GIF。",
                                "Transfer folders, text, web links, portable rich text and PNG, JPEG or GIF images stored by EaClip."),
                            tr("导出到本机文件夹，或导入本地 .eaclip-favorites 文件。文件上限 128 MiB。",
                                "Choose a local folder to export or a local .eaclip-favorites file to import. Limit 128 MiB."),
                            tr("导出收藏…", "Export favorites…"),
                            tr("导入收藏…", "Import favorites…"),
                        ),
                        Package::History => (
                            tr("备份文字、链接、富文本、EaClip 保存的 PNG、JPEG、GIF 和文件路径，保留来源、时间和置顶状态。导入仅追加新记录。",
                                "Back up text, links, rich text, stored PNG, JPEG and GIF images, and file paths, including sources, times and pins. Import adds new items only."),
                            tr("选择本机文件夹或 .eaclip-history 文件。备份未加密，最多 50,000 条、512 MiB。",
                                "Choose a local folder or .eaclip-history file. Backups are unencrypted. Maximum 50,000 items and 512 MiB."),
                            tr("备份历史…", "Back up history…"),
                            tr("导入历史…", "Import history…"),
                        ),
                    };
                    row = row
                        .child(description().child(scope))
                        .child(description().child(limits));
                    if let Some(reply) = state.feedback.as_ref().filter(|_| active) {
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
                    if package == Package::History {
                        use super::Group;
                        let kinds = [Group::Text, Group::Images, Group::Files];
                        row = row.child(actions().children(kinds.into_iter().map(|group| {
                            let token = token.clone();
                            let (id, label, active, next) = group.button(state.scope);
                            self.data_button(
                                id,
                                label,
                                if active { Primary } else { Normal },
                                enabled && next.is_some(),
                                move |page, window, cx| {
                                    if window.is_window_active()
                                        && page.transfer_allowed(cx)
                                        && page.transfer.change_scope(&token, group)
                                    {
                                        cx.notify();
                                    }
                                },
                            )
                        })));
                    }
                    let buttons = [
                        (format!("export-{key}"), export, false),
                        (format!("import-{key}"), import, true),
                    ];
                    row = row.child(actions().children(buttons.into_iter().map(
                        |(id, label, import)| {
                            let token = token.clone();
                            self.data_button(id, label, Normal, enabled, move |page, window, cx| {
                                page.select_transfer(package, import, &token, window, cx)
                            })
                        },
                    )));
                }
                Phase::Preview(review) => {
                    let plan = &review.plan;
                    let import = plan.is_import();
                    let references = state.references;
                    let (head, confirm) = if references {
                        (
                            tr("确认恢复本机文件引用", "Review local file references"),
                            tr("确认按原路径导入", "Import with file references"),
                        )
                    } else if import {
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
                    let (parts, scope, warning, images, blocked) = match plan {
                        LocalPlan::Favorites(plan) => (
                            super::FavoriteCounts::new(plan).labels(),
                            if import {
                                tr("在总目录新建「导入的收藏」，不覆盖原有收藏。若已开启同步，新内容也按现有设置同步。",
                                    "Adds a new top-level Imported Favorites folder without overwriting favorites. Existing sync settings apply to imported items.")
                            } else {
                                super::export_scope()
                            },
                            if import {
                                tr(
                                    "文件未加密。请只导入来源可信的文件。",
                                    "Unencrypted file. Import only if you trust its source.",
                                )
                            } else {
                                super::export_warning()
                            },
                            plan.images > 0,
                            (!review.plan.eligible(false)).then(|| {
                                tr(
                                    "没有可迁移的收藏。",
                                    "No favorites are eligible for transfer.",
                                )
                                .to_owned()
                            }),
                        ),
                        LocalPlan::History(_, summary) => (
                            summary.counts(references),
                            summary.scope(references),
                            summary.warning(references),
                            false,
                            summary.blocked(references),
                        ),
                    };
                    // Wrap between counts, never between a label and its value.
                    let counts = actions()
                        .gap(px(10.))
                        .text_size(px(13.))
                        .text_color(color(&self.theme.text))
                        .children(
                            parts
                                .into_iter()
                                .map(|part| div().flex_none().whitespace_nowrap().child(part)),
                        );
                    row = row
                        .child(self.heading("folder-open", head))
                        .child(self.path_label(
                            format!("{key}-transfer-path"),
                            display_path(plan.path()).unwrap_or_default().to_owned(),
                            "",
                            &[],
                        ))
                        .child(counts)
                        .child(description().child(scope))
                        .when(images, |row| {
                            row.child(description().child(super::image_warning()))
                        })
                        .child(
                            description()
                                .text_color(color(&self.theme.error))
                                .child(warning),
                        );
                    if let Some(text) = blocked {
                        row = row.child(
                            description()
                                .text_color(color(&self.theme.error))
                                .child(text),
                        );
                    }
                    if let LocalPlan::History(history, summary) = plan {
                        if references {
                            row = row.child(
                                div()
                                    .id("history-transfer-reference-paths")
                                    .w_full()
                                    .min_w_0()
                                    .max_h(px(140.))
                                    .overflow_scroll()
                                    .flex()
                                    .flex_col()
                                    .items_start()
                                    .gap(px(4.))
                                    .text_size(px(12.))
                                    .text_color(color(&self.theme.text))
                                    .children(history.reference_paths().enumerate().map(
                                        |(i, path)| {
                                            div()
                                                .flex_none()
                                                .whitespace_nowrap()
                                                .child(format!("{}. {path}", i + 1))
                                        },
                                    )),
                            );
                        }
                        if summary.has_references() {
                            let switch = token.clone();
                            let (id, label) = if references {
                                (
                                    "review-history-text",
                                    tr("返回默认导入", "Back to paths as text"),
                                )
                            } else {
                                (
                                    "review-history-references",
                                    tr(
                                        "按原路径恢复文件引用并导入…",
                                        "Restore file references and import…",
                                    ),
                                )
                            };
                            row = row.child(actions().child(self.data_button(
                                id,
                                label,
                                Link,
                                enabled,
                                move |page, window, cx| {
                                    if window.is_window_active()
                                        && page.transfer_allowed(cx)
                                        && page.transfer.review_references(&switch, !references)
                                    {
                                        cx.notify();
                                    }
                                },
                            )));
                        }
                    }
                    let cancel = token.clone();
                    row = row.child(
                        actions()
                            .justify_end()
                            .child(self.data_button(
                                format!("cancel-{key}-transfer"),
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
                                if references {
                                    "confirm-history-references".to_owned()
                                } else {
                                    format!("confirm-{key}-transfer")
                                },
                                confirm,
                                if references { Danger } else { Primary },
                                enabled && plan.eligible(references),
                                move |page, window, cx| {
                                    page.commit_transfer(&token, window, cx);
                                },
                            )),
                    );
                }
                Phase::Picking | Phase::Reading | Phase::Writing => {
                    let status = if !state.current(&token) {
                        tr("正在结束当前操作…", "Finishing the current operation…")
                    } else if package == Package::History && state.writing() {
                        tr("正在写入，请等待完成…", "Writing history. Please wait…")
                    } else if state.writing() {
                        tr("正在迁移收藏…", "Transferring favorites…")
                    } else if package == Package::History && matches!(state.phase, Phase::Reading) {
                        tr(
                            "正在检查历史并准备预览…",
                            "Checking history and preparing the preview…",
                        )
                    } else if matches!(state.phase, Phase::Reading) {
                        tr(
                            "正在检查收藏并准备预览…",
                            "Checking favorites and preparing the preview…",
                        )
                    } else {
                        tr("等待选择文件或文件夹…", "Waiting for a file or folder…")
                    };
                    row = row.child(description().child(status));
                    if package == Package::History
                        && matches!(state.phase, Phase::Reading)
                        && state.current(&token)
                    {
                        row = row.child(actions().child(self.data_button(
                            "cancel-history-preview",
                            tr("取消预览", "Cancel preview"),
                            Normal,
                            true,
                            move |page, _, cx| {
                                if page.transfer.current(&token)
                                    && matches!(page.transfer.phase, Phase::Reading)
                                {
                                    page.transfer.retire();
                                    cx.notify();
                                }
                            },
                        )));
                    }
                }
            }
            widgets::section(title, tokens, self.theme).child(widgets::card(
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
    fn macos_transfer_preview_separates_rich_links_and_plain_fallbacks() {
        let counts = FavoriteCounts {
            texts: 10,
            rich_texts: 2,
            links: 3,
            flattened: 1,
            ..Default::default()
        };
        let labels = counts.labels();
        for (label, count) in [
            (tr("纯文本", "Plain text"), 5),
            (tr("富文本", "Rich text"), 2),
            (tr("链接", "Links"), 3),
            (tr("其中转为纯文本", "Converted to plain text"), 1),
        ] {
            assert!(labels.contains(&format!("{label} {count}")));
        }
    }

    #[test]
    fn favorite_transfer_windows_picker_accepts_one_path_or_cancel_only() {
        use serde_json::json;
        use std::path::PathBuf;

        let folder = r"C:\Local Export\收藏";
        let file = r"C:\Local Export\收藏\示例.eaclip-favorites";
        for (import, reply, expected) in [
            (true, json!({"cancelled":false, "paths":[file]}), file),
            (false, json!({"cancelled":false, "path":folder}), folder),
        ] {
            let picked = windows_choice(reply.clone(), import, Package::Favorites)
                .unwrap()
                .unwrap();
            assert_eq!(picked, [PathBuf::from(expected)]);
            assert!(windows_choice(reply, !import, Package::Favorites).is_err());
            let cancel = json!({"cancelled":true, "path":folder, "paths":[file]});
            assert_eq!(
                windows_choice(cancel, import, Package::Favorites).unwrap(),
                None
            );
        }
        for reply in [
            json!({"cancelled":false, "paths":[file, file]}),
            json!({"cancelled":false, "path":folder, "paths":[file]}),
            json!({"cancelled":false, "paths":[]}),
            json!({"cancelled":false, "paths":[null]}),
            json!({"cancelled":false, "paths":[""]}),
            json!({"cancelled":false, "paths":[format!("{file} ")]}),
            json!({"paths":[file]}),
        ] {
            assert!(windows_choice(reply, true, Package::Favorites).is_err());
        }
    }

    #[test]
    fn macos_favorite_transfer_only_confirms_the_reviewed_plan_once() {
        let mut flow = State::default();
        let shown = flow.ticket.clone();
        let ticket = flow.begin(&shown, Package::Favorites).unwrap();
        assert!(!flow.writing());
        assert!(flow.begin(&shown, Package::Favorites).is_none());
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
        assert!(flow.begin(&shown, Package::Favorites).is_none());
        let retry = flow
            .begin(&flow.ticket.clone(), Package::Favorites)
            .unwrap();
        flow.finish(&ticket, Some(Ok("late".into())));
        assert!(flow.current(&retry) && flow.feedback.is_none());
    }

    #[test]
    fn macos_favorite_transfer_closing_or_replacing_cancels_each_stage() {
        let mut flow = State::default();
        let picking = flow
            .begin(&flow.ticket.clone(), Package::Favorites)
            .unwrap();
        flow.retire();
        assert!(!flow.read(&picking));
        let reading = flow
            .begin(&flow.ticket.clone(), Package::Favorites)
            .unwrap();
        assert!(flow.read(&reading));
        flow.retire();
        flow.preview(&reading, 7);
        assert!(flow.confirm(&reading).is_none());
        flow.finish(&reading, Some(Err("stale".into())));
        assert!(!flow.busy() && flow.feedback.is_none());
        let review = flow
            .begin(&flow.ticket.clone(), Package::Favorites)
            .unwrap();
        assert!(flow.read(&review));
        flow.preview(&review, 9);
        flow.retire();
        let writing = flow
            .begin(&flow.ticket.clone(), Package::Favorites)
            .unwrap();
        assert!(flow.read(&writing));
        flow.preview(&writing, 11);
        assert!(flow.confirm(&review).is_none());
        assert_eq!(flow.confirm(&writing), Some(11));
        flow.retire();
        assert!(writing.load(Ordering::Acquire) && flow.writing());
        flow.finish(&writing, Some(Ok("late".into())));
        assert!(!flow.busy() && flow.feedback.is_none());
        let final_ticket = flow
            .begin(&flow.ticket.clone(), Package::Favorites)
            .unwrap();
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

    #[test]
    fn macos_history_transfer_rejects_other_packages_and_multiple_windows_paths() {
        use serde_json::json;
        let history = Package::History;
        let path = Path::new("历史备份.eaclip-history");
        assert!(history.accepts(path));
        assert!(!Package::Favorites.accepts(path));
        for name in [
            "a.eaclip-favorites",
            "b.eaclip-history.zip",
            "c\nd.eaclip-history",
            "e\u{202e}f.eaclip-history",
        ] {
            assert!(!history.accepts(Path::new(name)));
        }
        let one = json!({"cancelled":false, "paths":[path]});
        assert_eq!(
            windows_choice(one, true, history).unwrap().unwrap(),
            [path.to_owned()]
        );
        let two = json!({"cancelled":false, "paths":[path,path]});
        assert!(windows_choice(two, true, history)
            .unwrap_err()
            .contains(".eaclip-history"));
        assert!(windows_choice(json!({"cancelled":true}), true, history)
            .unwrap()
            .is_none());
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn macos_history_transfer_scope_requires_one_group_and_retires_previous_picker() {
        let mut flow = State::default();
        assert_eq!(flow.scope, HistoryScope::ALL);
        let old = flow.ticket.clone();
        assert!(flow.change_scope(&old, Group::Files));
        assert!(flow.begin(&old, Package::History).is_none());
        assert!(!flow.change_scope(&old, Group::Text));
        assert!(flow.change_scope(&flow.ticket.clone(), Group::Text));
        assert!(!flow.change_scope(&flow.ticket.clone(), Group::Images));
        assert!(flow.scope.images && !flow.scope.files && !flow.scope.text);
        let pick = flow.begin(&flow.ticket.clone(), Package::History).unwrap();
        assert!(!flow.change_scope(&pick, Group::Files));
        assert!(flow.read(&pick));
        flow.preview(&pick, "images");
        assert!(!flow.change_scope(&pick, Group::Text));
        assert_eq!(flow.confirm(&pick), Some("images"));
        assert!(!flow.change_scope(&pick, Group::Text));
    }

    #[test]
    fn macos_history_transfer_reference_review_invalidates_previous_buttons() {
        let mut flow = State::default();
        let pick = flow.begin(&flow.ticket.clone(), Package::History).unwrap();
        assert!(!flow.references);
        assert!(flow.begin(&pick, Package::Favorites).is_none());
        assert!(!flow.review_references(&pick, true));
        assert!(flow.read(&pick));
        flow.preview(&pick, "history");
        assert!(flow.review_references(&pick, true));
        assert!(flow.confirm(&pick).is_none());
        let warning = flow.ticket.clone();
        assert!(flow.review_references(&warning, false));
        assert!(!flow.references);
        assert!(flow.confirm(&warning).is_none());
        assert!(flow.review_references(&flow.ticket.clone(), true));
        assert!(flow.confirm(&warning).is_none());
        let confirmed = flow.ticket.clone();
        assert_eq!(flow.confirm(&confirmed), Some("history"));
        flow.retire();
        assert!(confirmed.load(Ordering::Acquire));
        assert!(flow.begin(&confirmed, Package::Favorites).is_none());
        flow.finish(&confirmed, Some(Ok("late".into())));
        assert!(flow.feedback.is_none());
        let favorites = flow
            .begin(&flow.ticket.clone(), Package::Favorites)
            .unwrap();
        assert!(flow.read(&favorites));
        flow.preview(&favorites, "favorites");
        assert!(!flow.references && !flow.review_references(&favorites, true));
        assert_eq!(flow.confirm(&favorites), Some("favorites"));
    }
}
