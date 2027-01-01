//! Finder reveal and explicit local previews. Only the stored record
//! supplies file paths. A menu path can disqualify a selection, never open one.
use super::*;
use crate::macos_file_preview::{
    can_reveal_member, classify, decode, FileContents, FileGroup, FileOrigin, Kind as PreviewKind,
    MAX_GROUP_FILES,
};
use std::fs::File;
use std::os::unix::fs::MetadataExt;
use std::process::{Command, Stdio};

#[path = "macos_inline_file.rs"]
mod inline_file;

#[cfg(test)]
#[path = "macos_reveal_tests.rs"]
mod tests;

const MAX_FILES: usize = 128;

fn unavailable() -> String {
    tr(
        "记录已变化或文件在本机不可用，请重新选择。",
        "The record changed or a local file is unavailable. Select again.",
    )
    .into()
}

enum Source<'a> {
    History(&'a str),
    ContainingFolder(&'a str),
    Favorite(&'a str),
}

#[derive(Clone, Copy)]
struct FavoriteMenu<'a> {
    revision: &'a str,
    mask: u64,
    // None selects all stored references. Opening a folder additionally
    // binds the displayed row type, never an arbitrary path from the UI.
    folder_for: Option<&'a str>,
}

#[derive(Clone, Copy)]
enum FinderOrigin<'a> {
    Record(&'a NativeRevealRequest),
    Hover(&'a NativeRevealRequest, &'a FileGroup, usize),
    PanelHover(&'a FileGroup, usize),
    Favorite(&'a NativeRevealRequest, FavoriteMenu<'a>),
    Panel(&'a NativePanelPasteRequest, &'a str, FavoriteMenu<'a>),
}

impl FavoriteMenu<'_> {
    fn snapshot(
        self,
        db: &AppStore,
        paths: &AppPaths,
        id: &str,
        panel: Option<&str>,
    ) -> Result<((u64, i64), Vec<String>), String> {
        if id.is_empty() || self.revision.is_empty() || db.is_core_store()
            || favorites_drag::has_pending_recovery(paths)
        {
            return Err(unavailable());
        }
        let changes = db.change_stamp().map_err(|_| unavailable())?;
        let roots = macos_favorite_clipboard::root_order(paths).map_err(|_| unavailable())?;
        let rows = db.list_favors().map_err(|_| unavailable())?;
        // Keep shared folder edges, the unfiled page and root semantics
        // identical to panel copy. The main page may show search results.
        if favorites_drag::snapshot_revision(&rows, &roots).map_err(|_| unavailable())? != self.revision
            || panel.is_some_and(|folder| {
                !macos_list_paste::PanelSource::contains(&rows, folder, &[id.to_owned()])
            })
            || db.change_stamp().map_err(|_| unavailable())? != changes
        {
            return Err(unavailable());
        }
        Ok((changes, roots))
    }
}

impl<'a> Source<'a> {
    fn history(params: &'a Value) -> Result<Self, String> {
        if params.as_object().map(|obj| obj.len()) != Some(2) {
            return Err(unavailable());
        }
        let id = params["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or_else(unavailable)?;
        match params["target"].as_str() {
            Some("file") => Ok(Self::History(id)),
            Some("folder") => Ok(Self::ContainingFolder(id)),
            _ => Err(unavailable()),
        }
    }

    // Only Finder reveal may resolve an image record. Preview must never
    // probe a replacement record's image path, even for a stale file menu.
    fn read(&self, db: &AppStore, reveal_paths: Option<&AppPaths>) -> Result<Selection, String> {
        let (kind, files, image, created, updated, revision) = match self {
            Self::History(id) | Self::ContainingFolder(id) => {
                let row = db.get_clip(id).map_err(item_not_found)?;
                if row.id != *id {
                    return Err(unavailable());
                }
                (
                    row.kind,
                    row.file_paths,
                    row.image_path,
                    row.create_time,
                    row.update_time,
                    row.storage_revision,
                )
            }
            Self::Favorite(id) => {
                let row = db.get_favor(id).map_err(favorite_not_found)?;
                if row.is_folder || row.id != *id {
                    return Err(unavailable());
                }
                (
                    row.kind,
                    row.file_paths,
                    row.image_path,
                    row.create_time,
                    row.update_time,
                    row.storage_revision,
                )
            }
        };
        let files = match kind {
            ClipKind::FileClipItem if !files.is_empty() => files,
            ClipKind::ImageClipItem => {
                let paths = reveal_paths.ok_or_else(unavailable)?;
                let image = image.ok_or_else(unavailable)?;
                let path = Path::new(&image);
                if !path.starts_with(&paths.image_library)
                    || !paths.is_allowed_image_content_file(path)
                {
                    return Err(unavailable());
                }
                vec![image]
            }
            _ => return Err(unavailable()),
        };
        Ok(Selection {
            kind,
            files,
            created,
            updated,
            revision,
        })
    }
}

#[derive(PartialEq)]
struct Selection {
    kind: ClipKind,
    files: Vec<String>,
    created: DateTime<Utc>,
    updated: DateTime<Utc>,
    revision: Option<String>,
}

impl Selection {
    fn member(&self, group: &FileGroup, index: usize) -> Result<&String, String> {
        if self.kind != ClipKind::FileClipItem
            || self.updated != group.updated
            || self.revision != group.revision
            || self.files != group.files
        {
            return Err(unavailable());
        }
        self.files.get(index).ok_or_else(unavailable)
    }
}

enum PreviewChoice<'a> {
    Single(&'a str),
    Member(&'a FileGroup, usize),
}

fn owns_preview(origin: &FileOrigin, inner: &HostInner) -> bool {
    match origin {
        FileOrigin::Menu(lease) => inner
            .native_context_menu
            .is_some_and(|menu| menu.id == *lease && menu.owner == "clipboard"),
        FileOrigin::Hover { masked, mask_epoch, retired } => {
            !retired.load(std::sync::atomic::Ordering::Acquire)
                && inner.native_context_menu.is_none()
                && inner.config.mask_sensitive_text == *masked
                && inner.macos_mask_epoch == *mask_epoch
        }
    }
}

fn preview_text(path: &Path, pin: &File) -> Result<String, String> {
    macos_local_paths::read_pinned_preview(path, pin, decode::TEXT_LIMIT)
        .and_then(decode::text)
        .ok_or_else(|| {
            tr(
                "请选择不超过 1 MiB 的 UTF-8 或带字节顺序标记的 UTF-16 文本。",
                "Choose a UTF-8 or BOM-marked UTF-16 text file up to 1 MiB.",
            )
            .to_owned()
        })
}

fn preview_image(path: &Path, pin: &File) -> Result<Vec<u8>, String> {
    macos_local_paths::read_pinned_preview(path, pin, crate::clipboard_sync::MAX_IMAGE_BYTES)
        .and_then(|bytes| decode::still(bytes, path))
        .ok_or_else(|| {
            tr(
                "请选择不超过 32 MiB 的受支持静态图片，或缩小图片尺寸。",
                "Choose a supported still image up to 32 MiB, or reduce its dimensions.",
            )
            .to_owned()
        })
}

impl HostState {
    /// Capture database metadata only. A history row may expose just its first
    /// ten names. A filtered subset must not grant access to hidden names.
    pub fn macos_preview_file_group(
        &self,
        id: &str,
        favorite: bool,
        count: usize,
        shown: &[String],
        lease: u64,
        request: &NativeClipboardActionRequest,
    ) -> Result<FileGroup, String> {
        self.preview_file_snapshot(id, favorite, count, shown, FileOrigin::Menu(lease), &request.into())
    }

    /// Resolve the exact row and its remaining names from the local store.
    /// Pointer entry never opens a file, checks its metadata or contacts Finder.
    pub fn macos_hover_files(
        &self,
        id: &str,
        favorite: bool,
        count: usize,
        shown: &[String],
        masked: bool,
        request: impl Into<MacHoverRequest>,
    ) -> Result<FileGroup, String> {
        let origin = FileOrigin::Hover {
            masked,
            mask_epoch: self.inner.lock().macos_mask_epoch,
            retired: false.into(),
        };
        self.preview_file_snapshot(id, favorite, count, shown, origin, &request.into())
    }

    fn preview_file_snapshot(
        &self,
        id: &str,
        favorite: bool,
        count: usize,
        shown: &[String],
        origin: FileOrigin,
        request: &MacHoverRequest,
    ) -> Result<FileGroup, String> {
        if !request.authorize(self, id, favorite) {
            return Err(unavailable());
        }
        let verify = || {
            let inner = self.inner.lock();
            if !request.permits_locked(self, &inner, id, favorite) {
                return Err(unavailable());
            }
            if !owns_preview(&origin, &inner) || (!favorite && !macos_fifo::visible(&inner, id)) {
                return Err(unavailable());
            }
            Ok(())
        };
        let minimum = if matches!(origin, FileOrigin::Menu(_)) {
            2
        } else {
            1
        };
        if id.trim().is_empty() || !(minimum..=MAX_GROUP_FILES).contains(&count) {
            return Err(unavailable());
        }
        verify()?;
        let source = if favorite {
            Source::Favorite(id)
        } else {
            Source::History(id)
        };
        let Selection {
            files,
            updated,
            revision,
            ..
        } = {
            let store = self.store();
            let db = store.lock();
            if !request.matches_store(&db) {
                return Err(unavailable());
            }
            source.read(&db, None)?
        };
        let visible = if favorite {
            count
        } else {
            count.min(crate::dto::FILE_LIST_PREVIEW_LIMIT)
        };
        let finder = count > 1 && matches!(origin, FileOrigin::Hover { masked: false, .. });
        if files.len() != count
            || shown != &files[..visible]
            || files.iter().any(|p| p.len() > 16 * 1024)
            || !files.iter().any(|p| classify(p).is_some() || (finder && can_reveal_member(p)))
        {
            return Err(unavailable());
        }
        verify()?;
        Ok(FileGroup {
            id: id.to_owned(),
            favorite,
            origin,
            request: request.clone(),
            files,
            updated,
            revision,
        })
    }

    /// Consume the exact chooser snapshot, never a free-form path or an
    /// index in a newly queried row. Only the chosen member may be pinned.
    pub fn macos_preview_group_member(
        &self,
        group: FileGroup,
        index: usize,
    ) -> Result<FileContents, String> {
        self.allow_local_preview()?;
        if !matches!(group.origin, FileOrigin::Menu(_)) {
            return Err(unavailable());
        }
        self.preview_group_member(&group, index)
    }

    /// Worker only, after the user explicitly picked a row in this card.
    pub fn macos_preview_hover_file(
        &self,
        group: &FileGroup,
        index: usize,
    ) -> Result<FileContents, String> {
        self.allow_local_preview()?;
        if !matches!(group.origin, FileOrigin::Hover { .. }) {
            return Err(unavailable());
        }
        self.preview_group_member(group, index)
    }

    fn preview_group_member(
        &self,
        group: &FileGroup,
        index: usize,
    ) -> Result<FileContents, String> {
        let kind = group
            .files
            .get(index)
            .and_then(|p| classify(p))
            .ok_or_else(unavailable)?;
        let (pin, contents) = self.with_preview_choice(
            &group.id,
            group.favorite,
            PreviewChoice::Member(group, index),
            &group.request,
            kind,
            |path, pin| match kind {
                PreviewKind::Text => preview_text(path, pin).map(FileContents::Text).map(Some),
                PreviewKind::Image => preview_image(path, pin).map(FileContents::Image).map(Some),
                PreviewKind::Video => Ok(None),
            },
        )?;
        Ok(contents.unwrap_or(FileContents::Video(pin)))
    }

    /// Search may project just one matching path from a larger file group.
    /// Check the full stored list without even opening a metadata descriptor.
    pub fn macos_can_preview_history_file(
        &self,
        id: &str,
        expected_path: &str,
        ticket: &NativeClipboardActionRequest,
    ) -> bool {
        if !self.is_native_clipboard_action_current(ticket) || classify(expected_path).is_none() {
            return false;
        }
        let item = self.store().lock().get_clip(id);
        item.is_ok_and(|item| {
            item.kind == ClipKind::FileClipItem
                && matches!(item.file_paths.as_slice(), [path] if path == expected_path)
        }) && self.is_native_clipboard_action_current(ticket)
    }

    pub(in crate::host) fn allow_local_preview(&self) -> Result<(), String> {
        if cfg!(test)
            || crate::clipboard::is_headless()
            || crate::NATIVE_ACCEPTANCE_BUILD
            || std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() == Ok("1")
        {
            return Err(tr(
                "隔离模式下无法预览本地文件。",
                "Local file preview is unavailable in isolation.",
            )
            .into());
        }
        self.require_external_effects("preview a local file")
    }

    /// Worker only. Display this snapshot as literal text, including HTML.
    pub fn macos_text_preview(
        &self,
        id: &str,
        favorite: bool,
        expected_path: &str,
        request: &NativeClipboardActionRequest,
    ) -> Result<String, String> {
        self.allow_local_preview()?;
        self.with_preview(
            id,
            favorite,
            expected_path,
            request,
            PreviewKind::Text,
            preview_text,
        )
        .map(|(_, text)| text)
    }

    /// Worker only. Hand off only normalized PNG pixels to the image viewer.
    pub fn macos_image_preview(
        &self,
        id: &str,
        favorite: bool,
        expected_path: &str,
        request: &NativeClipboardActionRequest,
    ) -> Result<Vec<u8>, String> {
        self.allow_local_preview()?;
        self.with_preview(
            id,
            favorite,
            expected_path,
            request,
            PreviewKind::Image,
            preview_image,
        )
        .map(|(_, image)| image)
    }

    /// Worker only, following the user's Preview Video command. The returned
    /// O_EVTONLY descriptor pins the selected file, not a readable video
    /// stream. Keep it alive while checking the decoder's opened descriptor.
    pub fn macos_video_source(
        &self,
        id: &str,
        favorite: bool,
        expected_path: &str,
        request: &NativeClipboardActionRequest,
    ) -> Result<File, String> {
        self.allow_local_preview()?;
        self.pin_video_source(id, favorite, expected_path, request, || {})
    }

    fn pin_video_source(
        &self,
        id: &str,
        favorite: bool,
        expected_path: &str,
        request: &NativeClipboardActionRequest,
        after_pin: impl FnOnce(),
    ) -> Result<File, String> {
        self.with_preview(
            id,
            favorite,
            expected_path,
            request,
            PreviewKind::Video,
            |_, _| {
                after_pin();
                Ok(())
            },
        )
        .map(|(pin, ())| pin)
    }

    fn with_preview<T>(
        &self,
        id: &str,
        favorite: bool,
        expected_path: &str,
        request: &NativeClipboardActionRequest,
        kind: PreviewKind,
        read: impl FnOnce(&Path, &File) -> Result<T, String>,
    ) -> Result<(File, T), String> {
        self.with_preview_choice(
            id,
            favorite,
            PreviewChoice::Single(expected_path),
            &request.into(),
            kind,
            read,
        )
    }

    fn with_preview_choice<T>(
        &self,
        id: &str,
        favorite: bool,
        choice: PreviewChoice<'_>,
        request: &MacHoverRequest,
        kind: PreviewKind,
        read: impl FnOnce(&Path, &File) -> Result<T, String>,
    ) -> Result<(File, T), String> {
        let verify = || {
            let inner = self.inner.lock();
            if !request.permits_locked(self, &inner, id, favorite) {
                return Err(unavailable());
            }
            if let PreviewChoice::Member(group, _) = &choice {
                if !owns_preview(&group.origin, &inner) {
                    return Err(unavailable());
                }
            }
            if id.trim().is_empty() || (!favorite && !macos_fifo::visible(&inner, id)) {
                return Err(unavailable());
            }
            Ok(())
        };
        verify()?;
        let source = if favorite {
            Source::Favorite(id)
        } else {
            Source::History(id)
        };
        let store = self.store();
        let read_row = || {
            let db = store.lock();
            if !request.matches_store(&db) {
                return Err(unavailable());
            }
            source.read(&db, None)
        };
        let selected = read_row()?;
        verify()?;
        // Compare strings, not Path: Unicode, case and redundant separators
        // must match the row from which the user opened the menu exactly.
        let raw = match &choice {
            PreviewChoice::Single(expected) => match selected.files.as_slice() {
                [path] if path == *expected => path,
                _ => return Err(unavailable()),
            },
            PreviewChoice::Member(group, index) => selected.member(group, *index)?,
        };
        if selected.kind != ClipKind::FileClipItem || classify(raw) != Some(kind) {
            return Err(unavailable());
        }
        let pin = macos_local_paths::pin_paths(std::slice::from_ref(raw), Some(false))?
            .pop()
            .ok_or_else(unavailable)?;
        let stamp = || {
            let meta = pin.metadata().map_err(|_| unavailable())?;
            if !meta.is_file() || meta.len() == 0 {
                return Err(unavailable());
            }
            Ok((
                meta.dev(),
                meta.ino(),
                meta.len(),
                meta.mtime(),
                meta.mtime_nsec(),
            ))
        };
        let original = stamp()?;
        verify()?;
        let result = read(Path::new(raw), &pin)?;
        verify()?;
        if selected != read_row()? {
            return Err(unavailable());
        }
        macos_local_paths::verify_pin(raw, &pin).map_err(|_| unavailable())?;
        if stamp()? != original {
            return Err(unavailable());
        }
        verify()?;
        Ok((pin, result))
    }

    /// A menu already owns a page ticket. Do not capture a new one
    /// after the AppKit menu closes and accidentally revive a stale click.
    pub fn capture_macos_menu_reveal(
        &self,
        page: NativeClipboardActionRequest,
    ) -> Result<NativeRevealRequest, String> {
        self.hold_native_reveal(page, None)
    }

    pub fn capture_macos_favorite_reveal(
        &self,
        page: NativeClipboardActionRequest,
    ) -> Result<NativeRevealRequest, String> {
        self.capture_macos_menu_reveal(page)
    }

    pub fn reveal_item_native(
        &self,
        params: &Value,
        request: &NativeRevealRequest,
    ) -> Result<Value, String> {
        self.reveal_in_finder(Source::history(params)?, request)
    }

    pub fn reveal_favorite_native(
        &self,
        id: &str,
        request: &NativeRevealRequest,
    ) -> Result<Value, String> {
        self.reveal_in_finder(Source::Favorite(id), request)
    }

    /// Capture while constructing the menu. Masking and unmasking again
    /// must not re-enable a choice made against an earlier presentation.
    pub fn macos_finder_epoch(&self) -> Option<u64> {
        let inner = self.inner.lock();
        (!inner.macos_isolated_core && !inner.config.mask_sensitive_text)
            .then_some(inner.macos_mask_epoch)
    }

    pub fn macos_reveal_favorite(
        &self,
        id: &str,
        revision: &str,
        mask: u64,
        folder_for: Option<&str>,
        request: &NativeRevealRequest,
    ) -> Result<Value, String> {
        self.allow_finder()?;
        let menu = FavoriteMenu { revision, mask, folder_for };
        self.dispatch_finder(
            Source::Favorite(id), FinderOrigin::Favorite(request, menu), || {}, Self::run_finder,
        )
    }

    pub fn macos_reveal_panel_favorite(
        &self,
        id: &str,
        folder: &str,
        revision: &str,
        mask: u64,
        folder_for: Option<&str>,
        request: &NativePanelPasteRequest,
    ) -> Result<Value, String> {
        self.allow_finder()?;
        let menu = FavoriteMenu { revision, mask, folder_for };
        self.dispatch_finder(
            Source::Favorite(id), FinderOrigin::Panel(request, folder, menu), || {}, Self::run_finder,
        )
    }

    pub(in crate::host) fn allow_finder(&self) -> Result<(), String> {
        self.require_external_effects("reveal files in Finder")?;
        if cfg!(test)
            || crate::clipboard::is_headless()
            || crate::NATIVE_ACCEPTANCE_BUILD
            || std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() == Ok("1")
        {
            return Err(tr(
                "隔离模式下无法使用 Finder。",
                "Finder is unavailable in isolation.",
            )
            .into());
        }
        Ok(())
    }

    /// Selection only. Both callers keep a descriptor for each absolute
    /// path and revalidate the owning session immediately before dispatch.
    pub(in crate::host) fn finder_selection(files: &[String]) -> Command {
        let mut command = Command::new("/usr/bin/open");
        command.arg("-R").args(files)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    pub(in crate::host) fn run_finder(mut command: Command) -> Result<(), String> {
        if command.status().is_ok_and(|status| status.success()) {
            Ok(())
        } else {
            Err(tr(
                "无法在 Finder 中显示所选项目。",
                "Could not show the selection in Finder.",
            )
            .into())
        }
    }

    // Menu and notice callers must pin all source paths first. The first
    // stored path alone determines the folder, never UI text or a URL.
    pub(in crate::host) fn pin_finder_folder(first: &str) -> Result<(&str, File), String> {
        let folder = Path::new(first)
            .parent()
            .and_then(Path::to_str)
            .ok_or_else(unavailable)?;
        Self::pin_finder_directory(folder)
    }

    fn pin_finder_directory(folder: &str) -> Result<(&str, File), String> {
        // A directory named *.app is launchable, even if the source was a
        // plain file. Never ask Launch Services to open that directory.
        if Path::new(folder).file_name().and_then(|s| s.to_str())
            .is_none_or(|leaf| leaf.to_ascii_lowercase().ends_with(".app"))
        {
            return Err(unavailable());
        }
        let handle = macos_local_paths::pin_paths(&[folder.to_owned()], Some(true))?
            .pop()
            .ok_or_else(unavailable)?;
        Ok((folder, handle))
    }

    pub(in crate::host) fn finder_folder_command(
        (folder, pin): &(&str, File),
    ) -> Result<Command, String> {
        macos_local_paths::verify_pin(folder, pin).map_err(|_| unavailable())?;
        let mut command = Command::new("/usr/bin/open");
        command
            .args(["-b", "com.apple.finder", *folder])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        Ok(command)
    }

    /// Called only by the current multi-file card after an explicit click.
    /// A location is never accepted from the UI, even as a hint.
    pub fn macos_hover_reveal_member(&self, group: &FileGroup, index: usize) -> Result<(), String> {
        self.allow_finder()?;
        self.reveal_hover_with(group, index, || {}, Self::run_finder)
    }

    fn reveal_hover_with(
        &self,
        group: &FileGroup,
        index: usize,
        after_read: impl FnOnce(),
        run: impl FnOnce(Command) -> Result<(), String>,
    ) -> Result<(), String> {
        if !matches!(group.origin, FileOrigin::Hover { masked: false, .. })
            || !(2..=MAX_GROUP_FILES).contains(&group.files.len())
            || !group.files.get(index).is_some_and(|path| can_reveal_member(path))
        {
            return Err(unavailable());
        }
        let source = if group.favorite {
            Source::Favorite(&group.id)
        } else {
            Source::History(&group.id)
        };
        if let Some(ticket) = group.request.list() {
            let request = self.hold_native_reveal(ticket.clone(), None)?;
            self.dispatch_finder(source, FinderOrigin::Hover(&request, group, index), after_read, run)
        } else {
            self.dispatch_finder(source, FinderOrigin::PanelHover(group, index), after_read, run)
        }.map(|_| ())
    }

    fn reveal_in_finder(
        &self,
        source: Source<'_>,
        request: &NativeRevealRequest,
    ) -> Result<Value, String> {
        self.allow_finder()?;
        self.reveal_with_finder(source, request, || {}, Self::run_finder)
    }

    fn reveal_with_finder(
        &self,
        source: Source<'_>,
        request: &NativeRevealRequest,
        after_read: impl FnOnce(),
        run: impl FnOnce(Command) -> Result<(), String>,
    ) -> Result<Value, String> {
        self.dispatch_finder(source, FinderOrigin::Record(request), after_read, run)
    }

    fn dispatch_finder(
        &self,
        source: Source<'_>,
        origin: FinderOrigin<'_>,
        after_read: impl FnOnce(),
        run: impl FnOnce(Command) -> Result<(), String>,
    ) -> Result<Value, String> {
        let (member, menu, panel) = match origin {
            FinderOrigin::Record(_) => (None, None, None),
            FinderOrigin::Hover(_, group, index) | FinderOrigin::PanelHover(group, index) => (Some((group, index)), None, None),
            FinderOrigin::Favorite(_, menu) => (None, Some(menu), None),
            FinderOrigin::Panel(_, folder, menu) => (None, Some(menu), Some(folder)),
        };
        let started = Instant::now();
        let (store, paths) = {
            let inner = self.inner.lock();
            (inner.store.clone(), inner.paths.clone())
        };
        let verify = || {
            match origin {
                FinderOrigin::PanelHover(group, _) => {
                    if !group.request.permits_locked(self, &self.inner.lock(), &group.id, group.favorite)
                        || started.elapsed() >= Duration::from_secs(10)
                    {
                        return Err(unavailable());
                    }
                }
                FinderOrigin::Panel(request, folder, _) => {
                    let inner = self.inner.lock();
                    if self.macos_panel_copy_folder_locked(&inner, request) != Some(folder)
                        || inner.native_reveal_in_flight != 0
                    {
                        return Err(unavailable());
                    }
                }
                FinderOrigin::Record(request) | FinderOrigin::Hover(request, ..)
                | FinderOrigin::Favorite(request, _) => self.verify_native_reveal(request)?,
            }
            if let Some(menu) = menu {
                let inner = self.inner.lock();
                if inner.config.mask_sensitive_text || inner.macos_isolated_core
                    || inner.macos_mask_epoch != menu.mask || inner.native_context_menu.is_some()
                    || inner.ole_drag_active || inner.native_incoming_drag.is_some()
                    || !Arc::ptr_eq(&store, &inner.store) || started.elapsed() >= Duration::from_secs(10)
                {
                    return Err(unavailable());
                }
            }
            if member.is_some_and(|(group, _)| !owns_preview(&group.origin, &self.inner.lock())) {
                return Err(unavailable());
            }
            if let Source::History(id) | Source::ContainingFolder(id) = &source {
                if !macos_fifo::visible(&self.inner.lock(), id) {
                    return Err(unavailable());
                }
            }
            Ok(())
        };
        verify()?;
        let image_paths = member.is_none().then_some(&paths);
        let snapshot = if let Some(menu) = menu {
            let Source::Favorite(id) = &source else { return Err(unavailable()) };
            let _settings = self.settings_operation.try_lock().ok_or_else(unavailable)?;
            Some(menu.snapshot(&store.lock(), &paths, id, panel)?)
        } else {
            None
        };
        let read = || {
            let db = store.lock();
            if member.is_some_and(|(group, _)| !group.request.matches_store(&db)) {
                return Err(unavailable());
            }
            if let Some((changes, _)) = &snapshot {
                if db.change_stamp().map_err(|_| unavailable())? != *changes {
                    return Err(unavailable());
                }
            }
            source.read(&db, image_paths)
        };
        let selected = read()?;
        verify()?;
        // Pin the whole selection until dispatch. Bound descriptor use and
        // never silently reveal just the first few paths of a longer record.
        if selected.files.len() > MAX_FILES {
            return Err(tr(
                "一次最多可在 Finder 中显示 128 项。",
                "Show up to 128 items at a time in Finder.",
            )
            .into());
        }
        let open = |raw: &str| {
            if raw.starts_with("//") || raw.trim() != raw {
                return Err(unavailable());
            }
            macos_local_paths::open_for_reveal(
                Path::new(raw),
                selected.kind == ClipKind::ImageClipItem,
            )
            .ok_or_else(unavailable)
        };
        // An ordinal is valid only against the original complete list. A
        // missing unrelated sibling must not cause a probe or a fallback.
        let files = match member {
            Some((group, index)) => std::slice::from_ref(selected.member(group, index)?),
            None => selected.files.as_slice(),
        };
        let folder_for = menu.and_then(|menu| menu.folder_for);
        if (folder_for.is_some() && files.len() != 1)
            || (menu.is_some() && files.iter().collect::<HashSet<_>>().len() != files.len())
        {
            return Err(unavailable());
        }
        // A legacy selection (-R) can locate a bundle without launching it.
        // New panel/file navigation follows the same private-name restrictions
        // as explicit file previews. Managed images already passed the library guard.
        if (panel.is_some() || folder_for.is_some()) && selected.kind == ClipKind::FileClipItem
            && files.iter().any(|path| !can_reveal_member(path.trim_end_matches('/')))
        {
            return Err(unavailable());
        }
        let pinned = files
            .iter()
            .map(|raw| open(raw))
            .collect::<Result<Vec<_>, _>>()?;
        let stamps = || {
            pinned.iter().map(macos_local_paths::Stamp::read).collect::<Result<Vec<_>, _>>()
        };
        let before = (member.is_some() || menu.is_some()).then(stamps).transpose()?;
        // Match the desktop folder command. A history group uses its first
        // checked member. Favorites also bind the type shown by their menu.
        let parent = if matches!(&source, Source::ContainingFolder(_)) || folder_for.is_some() {
            let path = files.first().ok_or_else(unavailable)?;
            let directory = pinned[0].metadata().map_err(|_| unavailable())?.is_dir();
            Some(match (folder_for, selected.kind, directory) {
                (None | Some("Directory"), ClipKind::FileClipItem, true)
                    if can_reveal_member(path.trim_end_matches('/')) => Self::pin_finder_directory(path)?,
                (None | Some("File"), ClipKind::FileClipItem, false)
                | (None | Some("Image"), ClipKind::ImageClipItem, false) => Self::pin_finder_folder(path)?,
                _ => return Err(unavailable()),
            })
        } else {
            None
        };
        after_read();
        verify()?;
        if selected != read()? {
            return Err(unavailable());
        }
        if let Some((changes, roots)) = &snapshot {
            let _settings = self.settings_operation.try_lock().ok_or_else(unavailable)?;
            if favorites_drag::has_pending_recovery(&paths)
                || macos_favorite_clipboard::root_order(&paths).map_err(|_| unavailable())? != *roots
                || store.lock().change_stamp().map_err(|_| unavailable())? != *changes
            {
                return Err(unavailable());
            }
        }
        for (path, original) in files.iter().zip(&pinned) {
            let a = original.metadata().map_err(|_| unavailable())?;
            let b = open(path)?.metadata().map_err(|_| unavailable())?;
            if (a.dev(), a.ino()) != (b.dev(), b.ino())
                || (menu.is_some() && path.ends_with('/') && !a.is_dir())
            {
                return Err(unavailable());
            }
        }
        if let Some(before) = before {
            if stamps()? != before {
                return Err(unavailable());
            }
        }
        // Every argument is a validated absolute path, never a URL, option
        // or shell expression. -R asks Finder to select, even for .app files.
        let command = if let Some(parent) = &parent {
            Self::finder_folder_command(parent)?
        } else {
            Self::finder_selection(files)
        };
        verify()?;
        run(command)?;
        Ok(json!({"ok":true}))
    }
}
