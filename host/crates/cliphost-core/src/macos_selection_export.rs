//! A history or favorites menu exports only its reviewed selection. The
//! destination is chosen later, before the user confirms the write.
use super::*;

pub(super) fn unsupported() -> String {
    tr(
        "请选择可用的文字或本机图片，一次最多 50 条。也可单独导出一个收藏夹。",
        "Choose up to 50 text or local image records, or export a single favorites folder.",
    )
    .into()
}

pub(super) struct Scope {
    page: NativeClipboardActionRequest,
    deadline: Instant,
    history: Vec<String>,
    image_hashes: HashMap<String, String>,
    pub(super) folder: bool,
}

impl Scope {
    pub(super) fn verify(&self, host: &HostState, inner: &HostInner) -> Result<(), String> {
        host.verify_native_clipboard_action_locked(inner, &self.page)
            .map_err(|_| changed())?;
        let route = &inner.ui.clipboard_route;
        let history = is_clipboard_chrome_route(route);
        let favorites = route.split(['?', '#']).next() == Some("/favorites");
        if Instant::now() >= self.deadline
            || if self.history.is_empty() {
                !history && !favorites
            } else {
                !history
                    || self
                        .history
                        .iter()
                        .any(|id| !macos_fifo::visible(inner, id))
            }
        {
            return Err(changed());
        }
        Ok(())
    }

    pub(super) fn verify_image(&self, locator: &str, bytes: &[u8]) -> Result<(), String> {
        if !self.history.is_empty()
            && !self.image_hashes.get(locator).is_some_and(|expected| {
                expected.eq_ignore_ascii_case(&crate::model::sha256_hex(bytes))
            })
        {
            return Err(changed());
        }
        Ok(())
    }

    pub(super) fn history_revision(&self, db: &AppStore) -> Result<Option<String>, String> {
        if self.history.is_empty() {
            return Ok(None);
        }
        read_history(db, &self.history, |_, _| Ok(())).map(Some)
    }
}

// Re-read the entire selected payload, not the current cursor or the order
// of a new search result. Nothing from another row may enter the archive.
fn read_history(
    db: &AppStore,
    ids: &[String],
    mut visit: impl FnMut(&ClipRecord, usize) -> Result<(), String>,
) -> Result<String, String> {
    let stamp = db.change_stamp().map_err(|_| changed())?;
    let mut hash = blake3::Hasher::new();
    let mut budget = MAX_PACKAGE;
    for (position, id) in ids.iter().enumerate() {
        let row = db.get_clip(id).map_err(|_| changed())?;
        if row.id != *id {
            return Err(changed());
        }
        if !row.kind.is_text_like() && row.kind != ClipKind::ImageClipItem {
            return Err(unsupported());
        }
        let size = [
            &row.title,
            &row.body_text,
            &row.html_data,
            &row.html_source_url,
            &row.qq_rich_text,
        ]
        .into_iter()
        .flatten()
        .map(String::len)
        .sum::<usize>();
        budget = budget.checked_sub(size).ok_or_else(unsupported)?;
        serde_json::to_writer(&mut hash, &(&row, &row.storage_revision)).map_err(|_| changed())?;
        visit(&row, position)?;
    }
    if db.change_stamp().map_err(|_| changed())? != stamp {
        return Err(changed());
    }
    Ok(hash.finalize().to_hex().to_string())
}

pub struct MacSelectionExport(MacFavoriteTransfer);

impl std::ops::Deref for MacSelectionExport {
    type Target = MacFavoriteTransfer;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl MacSelectionExport {
    pub fn file_name(&self) -> &str {
        self.path()
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
    }

    pub fn with_directory(mut self, directory: &Path) -> Result<Self, String> {
        let path = directory.join(self.file_name());
        path.to_str().ok_or_else(local)?;
        let Direction::Export {
            directory: current, ..
        } = &mut self.0.direction
        else {
            return Err(changed());
        };
        if current.is_some() {
            return Err(changed());
        }
        let handle = macos_local_paths::open_image_library(directory).ok_or_else(local)?;
        *current = Some(Arc::new(handle));
        self.0.path = path;
        Ok(self)
    }
}

impl HostState {
    pub fn macos_prepare_selection_export(
        &self,
        ids: &[String],
        favorite: bool,
        page: &NativeClipboardActionRequest,
    ) -> Result<MacSelectionExport, String> {
        let mut seen = HashSet::new();
        if !(1..=50).contains(&ids.len())
            || (favorite && ids.len() != 1)
            || ids.iter().any(|s| s.trim().is_empty() || !seen.insert(s))
        {
            return Err(unsupported());
        }
        let (store, paths) = self.favorite_transfer_target()?;
        let mut scope = Scope {
            page: page.clone(),
            deadline: Instant::now() + Duration::from_secs(300),
            history: if favorite { vec![] } else { ids.to_vec() },
            image_hashes: HashMap::new(),
            folder: false,
        };
        scope.verify(self, &self.inner.lock())?;
        let (items, revision) = if favorite {
            let _operation = self.settings_operation.lock();
            let db = store.lock();
            let (items, _, revision) = snapshot(&db, &paths)?;
            let selected =
                favorites_drag::selected_subtree(&items, &ids[0]).map_err(|_| changed())?;
            let root = selected.first().ok_or_else(changed)?;
            scope.folder = root.is_folder;
            if !scope.folder && !root.kind.is_text_like() && root.kind != ClipKind::ImageClipItem {
                return Err(unsupported());
            }
            (selected, revision)
        } else {
            let db = store.lock();
            let mut items = Vec::with_capacity(ids.len());
            let revision = read_history(&db, ids, |clip, position| {
                if clip.kind == ClipKind::ImageClipItem {
                    let locator = clip.image_path.as_ref().ok_or_else(unsupported)?;
                    let expected = clip.content_hash.to_ascii_lowercase();
                    if expected.len() != 64
                        || !expected.bytes().all(|c| c.is_ascii_hexdigit())
                        || scope
                            .image_hashes
                            .insert(locator.clone(), expected.clone())
                            .is_some_and(|old| old != expected)
                    {
                        return Err(changed());
                    }
                }
                let mut row = FavorRecord::from_clip(clip, None);
                // The list preview may use the local image file name when no
                // title exists. Keep only a title supplied by the record.
                if clip.kind == ClipKind::ImageClipItem
                    && clip
                        .title
                        .as_deref()
                        .is_none_or(|title| title.trim().is_empty())
                {
                    row.name.clear();
                }
                // The package uses this only for internal edge ordering. No
                // clipboard ID is serialized or inserted into live favorites.
                row.id = clip.id.clone();
                row.sub_index = position as i32;
                items.push(row);
                Ok(())
            })?;
            (items, revision)
        };
        // A folder export never climbs to its parent. For history the root
        // order falls back to sub_index, which preserves the user's sequence.
        let plan = Self::prepare_export(store, paths, &items, &[], revision, Some(scope), None)?;
        plan.current(self, &self.inner.lock(), &AtomicBool::new(false))?;
        Ok(MacSelectionExport(plan))
    }

    pub fn macos_commit_selection_export(
        &self,
        plan: MacSelectionExport,
        directory: &Path,
        cancelled: &AtomicBool,
    ) -> Result<PathBuf, String> {
        if plan.path().parent() != Some(directory) || !directory.is_absolute() {
            return Err(changed());
        }
        let path = plan.path().to_owned();
        self.macos_commit_favorites_transfer(plan.0, cancelled)?;
        Ok(path)
    }
}
