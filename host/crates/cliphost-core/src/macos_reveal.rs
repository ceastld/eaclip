//! Reveal the original records in Finder. Do not pass a path supplied by a
//! menu to Launch Services, or fall back to opening a file on failure.
use super::*;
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
                if row.is_folder {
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

impl HostState {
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
