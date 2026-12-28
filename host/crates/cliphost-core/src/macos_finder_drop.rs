//! Finder provides an explicit set of paths, not a clipboard snapshot.
//! Pin metadata on the worker; never run volatile-image capture on a drop.
use super::*;
use crate::host::macos_local_paths::{cloud_path, pin_paths, verify_pin, MAX_PATHS};

#[cfg(test)]
#[path = "macos_finder_drop_tests.rs"]
mod tests;

fn changed() -> String {
    tr(
        "列表或文件已变化，请重新拖入。",
        "The list or files changed. Drop again.",
    )
    .into()
}

fn interactive() -> bool {
    !cfg!(test)
        && !crate::clipboard::is_headless()
        && !crate::NATIVE_ACCEPTANCE_BUILD
        && std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() != Ok("1")
}

struct FinderDrop {
    page: NativeClipboardActionRequest,
    paths: Vec<String>,
    // None targets history. A favorite destination may itself be at the root.
    favorite: Option<(Option<String>, String)>,
}

impl HostState {
    /// Capture a single-use worker on the original page. No storage, filesystem
    /// or pasteboard work is performed on the UI thread.
    pub fn prepare_macos_finder_drop(
        &self,
        paths: &[PathBuf],
        favorite: Option<(Option<String>, String)>,
    ) -> Result<impl FnOnce() -> Result<Value, String> + Send + 'static, String> {
        if !interactive() || self.keyboard_input_qa {
            return Err(changed());
        }
        let drop = FinderDrop::capture(self, paths, favorite)?;
        let host = self.clone();
        Ok(move || {
            if !interactive() {
                return Err(changed());
            }
            host.require_external_effects("import Finder paths")?;
            drop.save(&host, || {})
        })
    }
}

impl FinderDrop {
    fn capture(
        host: &HostState,
        paths: &[PathBuf],
        favorite: Option<(Option<String>, String)>,
    ) -> Result<Self, String> {
        if !(1..=MAX_PATHS).contains(&paths.len()) {
            return Err(tr(
                "请一次拖入 1 到 50 个本地文件或文件夹。",
                "Drop 1 to 50 local files or folders at a time.",
            )
            .into());
        }
        if let Some((parent, revision)) = &favorite {
            if revision.is_empty()
                || parent.as_deref().is_some_and(|id| {
                    id.trim().is_empty()
                        || crate::panel::is_root_folder_id(id)
                        || crate::panel::is_orphans_folder_id(id)
                })
            {
                return Err(changed());
            }
        }
        let page = host.capture_native_clipboard_action(None)?;
        let paths = paths
            .iter()
            .map(|path| {
                // Keep exact, representable local names. A lossy substitution may
                // refer to a different APFS entry.
                path.to_str()
                    .filter(|s| {
                        path.is_absolute()
                            && s.len() <= 4096
                            && !s.contains('\0')
                            && !s.contains("//")
                            && !s.split('/').any(|part| matches!(part, "." | ".."))
                            && !cloud_path(path)
                    })
                    .map(str::to_owned)
                    .ok_or_else(changed)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let drop = Self {
            page,
            paths,
            favorite,
        };
        drop.verify(host, &host.inner.lock())?;
        Ok(drop)
    }

    fn verify(&self, host: &HostState, inner: &HostInner) -> Result<(), String> {
        host.verify_native_clipboard_action_locked(inner, &self.page)
            .map_err(|_| changed())?;
        let route = &inner.ui.clipboard_route;
        let surface = if self.favorite.is_some() {
            if route.split(['?', '#']).next() != Some("/favorites") {
                return Err(changed());
            }
            Surface::Favorites
        } else {
            if !is_clipboard_chrome_route(route) {
                return Err(changed());
            }
            Surface::History
        };
        verify_drop_surface(inner, surface, inner.host_hwnd).map_err(|_| changed())
    }

    fn save(self, host: &HostState, before_verify: impl FnOnce()) -> Result<Value, String> {
        host.require_writable_document_view()?;
        self.verify(host, &host.inner.lock())?;
        let handles = pin_paths(&self.paths, None)?;
        // As with an explicit Add, keep order and duplicates across drops.
        // History gets a single file-list record. Favorites match the picker.
        let clip = self
            .favorite
            .is_none()
            .then(|| crate::clipboard::file_drop_record(&self.paths, "manual"));
        let ids = {
            let _operation = self
                .favorite
                .as_ref()
                .map(|_| host.settings_operation.lock());
            let (store, paths, mut config) = {
                let inner = host.inner.lock();
                self.verify(host, &inner)?;
                (
                    inner.store.clone(),
                    inner.paths.clone(),
                    inner.extras.favor.clone(),
                )
            };
            let db = store.lock();
            if db.is_core_store() {
                return Err(changed());
            }
            if self.favorite.is_some() {
                favorites_drag::recover_pending(&db, &paths, &mut config)?;
                config = crate::config_compat::load(&paths.configs.join("FavorConfig.json"))?;
            }
            let tx = db
                .connection()
                .unchecked_transaction()
                .map_err(|e| e.to_string())?;
            let mut ids = Vec::new();
            if let Some((parent, expected)) = &self.favorite {
                let rows = db.list_favors().map_err(|e| e.to_string())?;
                if favorites_drag::snapshot_revision(&rows, &config.root_children)? != *expected
                    || parent
                        .as_ref()
                        .is_some_and(|id| !rows.iter().any(|r| r.id == *id && r.is_folder))
                {
                    return Err(changed());
                }
                for path in &self.paths {
                    let row = favor_from_path_kind(path, parent.clone(), true);
                    db.insert_favor_at(&row, -1).map_err(|e| e.to_string())?;
                    ids.push(row.id);
                }
                db.validate_favorite_graph().map_err(|e| e.to_string())?;
            } else if let Some(row) = &clip {
                db.insert_clip(row, true).map_err(|e| e.to_string())?;
                ids.push(row.id.clone());
            }
            before_verify();
            for (path, handle) in self.paths.iter().zip(&handles) {
                verify_pin(path, handle).map_err(|e| e.to_string())?;
            }
            // Never wait for the host while holding SQLite. Retire the whole
            // batch if the original page cannot be verified before commit.
            {
                let inner = host.inner.try_lock().ok_or_else(changed)?;
                self.verify(host, &inner)?;
                tx.commit().map_err(|e| e.to_string())?;
            }
            ids
        };
        if let Some(row) = clip {
            host.emit_clip_changed(&[row], &[]);
            host.trigger_cleanup();
            host.on_new_clip_added();
        } else {
            host.emit_favorites_changed(&ids, &[]);
        }
        Ok(json!({"ok":true, "count":ids.len(), "createdIds":ids}))
    }
}
