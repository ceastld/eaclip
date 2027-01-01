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
        let (kind, files, image, updated, revision) = match self {
            Self::History(id) | Self::ContainingFolder(id) => {
                let row = db.get_clip(id).map_err(item_not_found)?;
                if row.id != *id {
                    return Err(unavailable());
                }
                (
                    row.kind,
                    row.file_paths,
                    row.image_path,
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
            updated,
            revision,
        })
    }
}

#[derive(PartialEq)]
struct Selection {
    kind: ClipKind,
    files: Vec<String>,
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
        self.preview_file_snapshot(id, favorite, count, shown, FileOrigin::Menu(lease), request)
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
        request: &NativeClipboardActionRequest,
    ) -> Result<FileGroup, String> {
        let origin = FileOrigin::Hover {
            masked,
            mask_epoch: self.inner.lock().macos_mask_epoch,
            retired: false.into(),
        };
        self.preview_file_snapshot(id, favorite, count, shown, origin, request)
    }

    fn preview_file_snapshot(
        &self,
        id: &str,
        favorite: bool,
        count: usize,
        shown: &[String],
        origin: FileOrigin,
        request: &NativeClipboardActionRequest,
    ) -> Result<FileGroup, String> {
        let verify = || {
            let inner = self.inner.lock();
            self.verify_native_clipboard_action_locked(&inner, request)?;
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
        } = source.read(&self.store().lock(), None)?;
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
            request,
            kind,
            read,
        )
    }

    fn with_preview_choice<T>(
        &self,
        id: &str,
        favorite: bool,
        choice: PreviewChoice<'_>,
        request: &NativeClipboardActionRequest,
        kind: PreviewKind,
        read: impl FnOnce(&Path, &File) -> Result<T, String>,
    ) -> Result<(File, T), String> {
        let verify = || {
            let inner = self.inner.lock();
            self.verify_native_clipboard_action_locked(&inner, request)?;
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
        let selected = source.read(&store.lock(), None)?;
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
        if selected != source.read(&store.lock(), None)? {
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
        // A directory named *.app is launchable, even if the source was a
        // plain file. Never ask Launch Services to open that directory.
        if folder.to_ascii_lowercase().ends_with(".app") {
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
        let request = self.hold_native_reveal(group.request.clone(), None)?;
        self.dispatch_finder(source, &request, Some((group, index)), after_read, run)
            .map(|_| ())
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
        self.dispatch_finder(source, request, None, after_read, run)
    }

    fn dispatch_finder(
        &self,
        source: Source<'_>,
        request: &NativeRevealRequest,
        member: Option<(&FileGroup, usize)>,
        after_read: impl FnOnce(),
        run: impl FnOnce(Command) -> Result<(), String>,
    ) -> Result<Value, String> {
        let verify = || {
            self.verify_native_reveal(request)?;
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
        let (store, paths) = {
            let inner = self.inner.lock();
            (inner.store.clone(), inner.paths.clone())
        };
        let image_paths = member.is_none().then_some(&paths);
        let selected = source.read(&store.lock(), image_paths)?;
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
        let pinned = files
            .iter()
            .map(|raw| open(raw))
            .collect::<Result<Vec<_>, _>>()?;
        let stamp = || -> Result<_, String> {
            let m = pinned[0].metadata().map_err(|_| unavailable())?;
            Ok((m.len(), m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec()))
        };
        let before = member.map(|_| stamp()).transpose()?;
        // Match the desktop history command: use the first path in the
        // first selected record. Never accept a parent supplied by the UI.
        let parent = if matches!(&source, Source::ContainingFolder(_)) {
            Some(Self::pin_finder_folder(
                selected.files.first().ok_or_else(unavailable)?,
            )?)
        } else {
            None
        };
        after_read();
        verify()?;
        if selected != source.read(&store.lock(), image_paths)? {
            return Err(unavailable());
        }
        for (path, original) in files.iter().zip(&pinned) {
            let a = original.metadata().map_err(|_| unavailable())?;
            let b = open(path)?.metadata().map_err(|_| unavailable())?;
            if (a.dev(), a.ino()) != (b.dev(), b.ino()) {
                return Err(unavailable());
            }
        }
        if member.map(|_| stamp()).transpose()? != before {
            return Err(unavailable());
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
