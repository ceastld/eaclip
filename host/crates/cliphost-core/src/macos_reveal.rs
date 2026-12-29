//! Finder reveal and explicit local previews. Only the stored record
//! supplies file paths. A menu path can disqualify a selection, never open one.
use super::*;
use crate::macos_file_preview::{classify, decode, Kind as PreviewKind};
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
    Favorite(&'a str),
}

impl<'a> Source<'a> {
    fn history(params: &'a Value) -> Result<Self, String> {
        if params.as_object().map(|obj| obj.len()) != Some(2) || params["target"] != "file" {
            return Err(unavailable());
        }
        let id = params["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or_else(unavailable)?;
        Ok(Self::History(id))
    }

    fn read(&self, db: &AppStore, paths: &AppPaths) -> Result<Selection, String> {
        let (kind, files, image, updated, revision) = match self {
            Self::History(id) => {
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

    fn allow_local_preview(&self) -> Result<(), String> {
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
        let verify = || {
            let inner = self.inner.lock();
            self.verify_native_clipboard_action_locked(&inner, request)?;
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
        let (store, paths) = {
            let inner = self.inner.lock();
            (inner.store.clone(), inner.paths.clone())
        };
        let selected = source.read(&store.lock(), &paths)?;
        verify()?;
        let [raw] = selected.files.as_slice() else {
            return Err(unavailable());
        };
        // Compare strings, not Path: Unicode, case and redundant separators
        // must match the row from which the user opened the menu exactly.
        if selected.kind != ClipKind::FileClipItem
            || raw != expected_path
            || classify(raw) != Some(kind)
        {
            return Err(unavailable());
        }
        let pin = macos_local_paths::pin_paths(&selected.files, Some(false))?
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
        if selected != source.read(&store.lock(), &paths)? {
            return Err(unavailable());
        }
        macos_local_paths::verify_pin(raw, &pin).map_err(|_| unavailable())?;
        if stamp()? != original {
            return Err(unavailable());
        }
        verify()?;
        Ok((pin, result))
    }

    /// A favorite menu already owns a page ticket. Do not capture a new one
    /// after the AppKit menu closes and accidentally revive a stale click.
    pub fn capture_macos_favorite_reveal(
        &self,
        page: NativeClipboardActionRequest,
    ) -> Result<NativeRevealRequest, String> {
        self.hold_native_reveal(page, None)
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

    fn reveal_in_finder(
        &self,
        source: Source<'_>,
        request: &NativeRevealRequest,
    ) -> Result<Value, String> {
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
        self.reveal_with_finder(
            source,
            request,
            || {},
            |mut command| {
                if command.status().is_ok_and(|status| status.success()) {
                    Ok(())
                } else {
                    Err(tr(
                        "无法在 Finder 中显示所选项目。",
                        "Could not show the selection in Finder.",
                    )
                    .into())
                }
            },
        )
    }

    fn reveal_with_finder(
        &self,
        source: Source<'_>,
        request: &NativeRevealRequest,
        after_read: impl FnOnce(),
        run: impl FnOnce(Command) -> Result<(), String>,
    ) -> Result<Value, String> {
        self.verify_native_reveal(request)?;
        let (store, paths) = {
            let inner = self.inner.lock();
            (inner.store.clone(), inner.paths.clone())
        };
        let selected = source.read(&store.lock(), &paths)?;
        self.verify_native_reveal(request)?;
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
        let pinned = selected
            .files
            .iter()
            .map(|raw| open(raw))
            .collect::<Result<Vec<_>, _>>()?;
        after_read();
        self.verify_native_reveal(request)?;
        if selected != source.read(&store.lock(), &paths)? {
            return Err(unavailable());
        }
        for (path, original) in selected.files.iter().zip(&pinned) {
            let a = original.metadata().map_err(|_| unavailable())?;
            let b = open(path)?.metadata().map_err(|_| unavailable())?;
            if (a.dev(), a.ino()) != (b.dev(), b.ino()) {
                return Err(unavailable());
            }
        }
        // Every argument is a validated absolute path, never a URL, option
        // or shell expression. -R asks Finder to select, even for .app files.
        let mut command = Command::new("/usr/bin/open");
        command
            .arg("-R")
            .args(&selected.files)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        self.verify_native_reveal(request)?;
        run(command)?;
        Ok(json!({"ok":true}))
    }
}
