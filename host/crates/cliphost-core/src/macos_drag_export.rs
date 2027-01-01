// Part of macos_list_paste::native. A drag is copy-only and owns no board.
// The receiver can request multiple representations of the same frozen item.
pub struct MacDragExport {
    host: HostState,
    selection: Selection,
    changes: (u64, i64),
    pins: Vec<Pin>,
    items: Vec<Vec<(&'static std::ffi::CStr, Vec<u8>)>>,
    promises: Vec<Option<std::ffi::CString>>,
    accepted_until: Option<Instant>,
}

/// A single panel gesture owns this ordered selection. It is neither a
/// clipboard window ticket nor an authority to paste into another app.
pub struct MacPanelDragTicket {
    source: NativePanelPasteRequest,
    lease: u64,
    mask_epoch: u64,
    ids: Vec<String>,
    revision: String,
    deadline: Instant,
}

// The target chooses a directory only. Never publish to our data tree, even
// via a differently cased APFS path. Check ancestors using the same local-only,
// component-wise descriptor walk used for the source files.
fn drag_external_folder(folder: &Path, root: &Path) -> Result<Arc<File>, String> {
    if folder.starts_with(root) || folder.components().count() > 64 {
        return Err(unsupported());
    }
    let open = |path: &Path| macos_local_paths::open_image_library(path).ok_or_else(unsupported);
    let identity = |file: &File| {
        file.metadata().map(|m| (m.dev(), m.ino())).map_err(|_| retired())
    };
    let private = identity(&open(root)?)?;
    let directory = open(folder)?;
    for path in folder.ancestors().take_while(|p| p.file_name().is_some()) {
        if identity(&open(path)?)? == private {
            return Err(unsupported());
        }
    }
    macos_local_paths::verify_pin(folder.to_str().ok_or_else(unsupported)?, &directory)
        .map_err(|_| retired())?;
    Ok(Arc::new(directory))
}

impl MacDragExport {
    fn roots_current(&self) -> bool {
        self.selection.origin.panel_source().is_none_or(|panel| {
            FavoriteSnapshot::root_order(&panel.snapshot.paths)
                .is_ok_and(|roots| roots == panel.snapshot.roots)
        })
    }

    pub fn items(&self) -> &[Vec<(&'static std::ffi::CStr, Vec<u8>)>] {
        &self.items
    }

    pub fn promise_name(&self, index: usize) -> Option<&std::ffi::CStr> {
        self.promises.get(index)?.as_deref()
    }

    /// AppKit may ask for the bytes after the original drag lease has ended.
    /// Only an accepted external copy can transfer that right, once, after
    /// the usual whole-batch worker check. Never prolong the UI gesture.
    pub fn accept_promises(&mut self) -> bool {
        if self.promises.is_empty() || self.accepted_until.is_some()
            || !self.host.inner.try_lock().is_some_and(|inner| self.selection.valid(&self.host, &inner))
        {
            return false;
        }
        self.accepted_until = Some(self.selection.deadline.min(Instant::now() + Duration::from_secs(30)));
        true
    }

    fn promise_current(&self) -> Result<(), String> {
        let mask_epoch = match &self.selection.origin {
            Origin::Drag { mask_epoch, .. } | Origin::PanelDrag { mask_epoch, .. } => *mask_epoch,
            _ => return Err(retired()),
        };
        let valid = || {
            let inner = self.host.inner.lock();
            self.accepted_until.is_some_and(|until| Instant::now() < until)
                && !inner.config.mask_sensitive_text && inner.macos_mask_epoch == mask_epoch
                // Mouse-up may already have released the drag lease. A new
                // panel presentation or a different folder must still retire it.
                && self.selection.origin.panel_source().is_none_or(|panel| {
                    self.host.macos_panel_source_folder_locked(&inner, &panel.request).is_some()
                })
                && Arc::ptr_eq(&inner.store, &self.selection.store)
                && inner.macos_list_generation == self.selection.generation
                && (self.selection.favorite || inner.deferred_hidden.try_lock().is_some_and(|hidden| {
                    self.selection.ids.iter().all(|id| !hidden.contains(id)
                        && !inner.pending_clear.as_ref().is_some_and(|clear| clear.ids.contains(id)))
                }))
        };
        if !valid() || !self.roots_current() || verify_pins(&self.pins).is_err() {
            return Err(retired());
        }
        let stamp = self.selection.store.lock().change_stamp().ok();
        if stamp != Some(self.changes) || !valid() {
            return Err(retired());
        }
        Ok(())
    }

    /// Worker only. Stage the exact bytes under the receiver's pinned directory,
    /// recheck all sources, then publish without replacing an existing name.
    pub fn write_promise(&mut self, index: usize, path: &Path) -> Result<(), String> {
        let name = self.promises.get_mut(index).and_then(Option::take).ok_or_else(retired)?;
        let leaf = name.to_str().map_err(|_| unsupported())?;
        let raw = path.to_str().ok_or_else(unsupported)?;
        if raw.len() > 4096 || !raw.starts_with('/')
            || raw[1..].split('/').any(|part| matches!(part, "" | "." | ".."))
            || path.file_name().and_then(|n| n.to_str()) != Some(leaf)
        {
            return Err(unsupported());
        }
        self.promise_current()?;
        let root = self.host.inner.lock().paths.data_root.clone();
        let folder = path.parent().ok_or_else(unsupported)?;
        let directory = drag_external_folder(folder, &root)?;
        let pending = format!(".EaClip-{}.tmp", uuid::Uuid::new_v4().simple());
        let stage = crate::host::macos_favorite_clipboard::Asset::write_new(
            directory.clone(), folder, &pending, &self.items[index][0].1,
        )?;
        self.promise_current()?;
        macos_local_paths::verify_pin(folder.to_str().ok_or_else(unsupported)?, &directory)
            .map_err(|_| retired())?;
        stage.finish_as(leaf)
    }

    /// Check both SQLite counters as well as path identity and content stamps.
    /// Worker only. Never hold a business lock while walking filesystem entries.
    pub fn verify(&self) -> bool {
        let valid = || self.selection.valid(&self.host, &self.host.inner.lock());
        if !valid() || !self.roots_current() || verify_pins(&self.pins).is_err() {
            return false;
        }
        let stamp = self.selection.store.lock().change_stamp().ok();
        stamp == Some(self.changes) && valid()
    }

    /// The worker verifies files and database counters immediately before
    /// AppKit starts and on every data request. Only check the UI lease here.
    pub fn current(&self) -> bool {
        self.selection.valid(&self.host, &self.host.inner.lock())
    }
}

impl HostState {
    /// Captured only after GPUI has acquired its in-app drag lease.
    pub fn macos_drag_ticket(&self) -> Option<(NativeClipboardActionRequest, u64)> {
        let ticket = self.capture_native_clipboard_action(None).ok()?;
        let inner = self.inner.lock();
        (!inner.config.mask_sensitive_text && output_idle(&inner))
            .then_some((ticket, inner.macos_mask_epoch))
    }

    fn require_drag_output(&self) -> Result<(), String> {
        #[cfg(not(test))]
        {
            self.require_external_effects("drag to another application")?;
            if crate::clipboard::is_headless()
                || crate::NATIVE_ACCEPTANCE_BUILD
                || std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() == Ok("1")
            {
                return Err(retired());
            }
        }
        Ok(())
    }

    pub(super) fn panel_drag_source_current(
        &self,
        inner: &HostInner,
        source: &NativePanelPasteRequest,
        lease: u64,
        mask_epoch: u64,
    ) -> bool {
        !inner.ole_drag_active
            && !inner.macos_isolated_core
            && inner.native_reveal_in_flight == 0
            && inner.native_context_menu.is_none()
            && inner.macos_mask_epoch == mask_epoch
            && inner.native_incoming_drag.is_some_and(|drag| drag.owner == "panel" && drag.id == lease)
            && self.macos_panel_source_folder_locked(inner, source).is_some()
    }

    /// UI thread, immediately after acquiring the panel's own drag lease.
    pub fn macos_panel_drag_ticket(
        &self,
        lease: u64,
        folder: &str,
        ids: &[String],
        revision: &str,
    ) -> Option<MacPanelDragTicket> {
        if !distinct_batch(ids) || revision.is_empty() {
            return None;
        }
        let source = self.capture_macos_panel_source().ok()?;
        let inner = self.inner.lock();
        let mask_epoch = inner.macos_mask_epoch;
        if !output_idle(&inner)
            || !self.panel_drag_source_current(&inner, &source, lease, mask_epoch)
            || self.macos_panel_source_folder_locked(&inner, &source) != Some(folder)
        {
            return None;
        }
        Some(MacPanelDragTicket {
            source,
            lease,
            mask_epoch,
            ids: ids.to_vec(),
            revision: revision.into(),
            deadline: Instant::now() + Duration::from_secs(90),
        })
    }

    /// Worker only. Resolve the panel tree once and keep its counters and
    /// root order for all subsequent AppKit provider and promise checks.
    pub fn prepare_macos_panel_drag_out(
        &self,
        ticket: MacPanelDragTicket,
    ) -> Result<MacDragExport, String> {
        self.require_drag_output()?;
        let MacPanelDragTicket { source, lease, mask_epoch, ids, revision, deadline } = ticket;
        let store = {
            let inner = self.inner.lock();
            if Instant::now() >= deadline
                || !self.panel_drag_source_current(&inner, &source, lease, mask_epoch)
            {
                return Err(retired());
            }
            inner.store.clone()
        };
        let panel = PanelSource::capture(self, &ids, &revision, &source, true)?;
        let changes = panel.changes();
        let origin = Origin::PanelDrag { panel: Box::new(panel), lease, mask_epoch };
        self.prepare_drag_payload(&ids, true, origin, deadline, store, changes)
    }

    pub fn prepare_macos_drag_out(
        &self,
        ids: &[String],
        history: Option<&MacHistoryShortcut>,
        favorite_revision: Option<&str>,
        lease: u64,
        (ticket, mask_epoch): (NativeClipboardActionRequest, u64),
    ) -> Result<MacDragExport, String> {
        self.require_drag_output()?;
        validate_batch(ids, false)?;
        let origin = Origin::Drag {
            ticket,
            lease,
            mask_epoch,
        };
        let store = {
            let inner = self.inner.lock();
            if !origin.current(self, &inner) {
                return Err(retired());
            }
            inner.store.clone()
        };
        let changes = store.lock().change_stamp().map_err(|_| retired())?;
        let favorite = match (history, favorite_revision) {
            (Some(shown), None)
                if shown.store.ptr_eq(&Arc::downgrade(&store)) && shown.changes == changes =>
            {
                false
            }
            (None, Some(shown)) if !shown.is_empty() && self.favorite_drag_revision()? == shown => {
                true
            }
            _ => return Err(retired()),
        };
        self.prepare_drag_payload(
            ids, favorite, origin, Instant::now() + Duration::from_secs(90), store, changes,
        )
    }

    fn prepare_drag_payload(
        &self,
        ids: &[String],
        favorite: bool,
        origin: Origin,
        deadline: Instant,
        store: Arc<Mutex<AppStore>>,
        changes: (u64, i64),
    ) -> Result<MacDragExport, String> {
        let (selection, rows) =
            Selection::capture_origin(self, ids, favorite, false, origin, deadline)?;
        if !Arc::ptr_eq(&selection.store, &store) || selection.changes != changes.0 {
            return Err(retired());
        }
        // Give file destinations one promise per managed image, interleaved
        // with the original local URLs. Never invent a file for arbitrary text.
        let files = rows
            .iter()
            .filter(|r| r.kind == ClipKind::FileClipItem)
            .count();
        let mixed = files != 0 && files != rows.len();
        if mixed && rows.iter().any(|r| {
            !matches!(r.kind, ClipKind::FileClipItem | ClipKind::ImageClipItem)
        }) {
            return Err(unsupported());
        }
        let pins = Pin::collect(self, &rows)?;
        let mut items = crate::clipboard_payload::pinned_items(&rows, &selection.opts, &|item| {
            Pin::read_image(&selection, &pins, self, item)
        })?;
        let size = items
            .iter()
            .flatten()
            .map(|(_, bytes)| bytes.len())
            .sum::<usize>();
        if !(1..=50).contains(&items.len())
            || items.iter().any(Vec::is_empty)
            || !(1..=64 * 1024 * 1024).contains(&size)
        {
            return Err(unsupported());
        }
        let mut promises = Vec::new();
        if mixed {
            let root = self.inner.lock().paths.data_root.clone();
            // Pin::collect stores the local URLs before the managed images.
            let urls = rows.iter().filter(|r| r.kind == ClipKind::FileClipItem)
                .map(|r| r.file_paths.len()).sum::<usize>();
            for pin in pins.iter().take(urls) {
                let path = Path::new(&pin.path);
                let folder = if pin.file.metadata().map_err(|_| retired())?.is_dir() {
                    path
                } else {
                    path.parent().ok_or_else(unsupported)?
                };
                drag_external_folder(folder, &root)?;
            }
            for (index, item) in items.iter_mut().enumerate() {
                let ext = match item[0].0.to_bytes() {
                    b"public.file-url" if item.len() == 1 => {
                        promises.push(None);
                        continue;
                    }
                    b"public.png" => "png",
                    b"public.jpeg" => "jpg",
                    b"public.tiff" => "tiff",
                    b"org.webmproject.webp" => "webp",
                    b"com.compuserve.gif" => "gif",
                    b"com.microsoft.bmp" => "bmp",
                    _ => return Err(unsupported()),
                };
                // The first representation is the original validated format.
                item.truncate(1);
                let leaf = format!("EaClip-{:02}-{}.{ext}", index + 1, uuid::Uuid::new_v4().simple());
                promises.push(Some(std::ffi::CString::new(leaf).map_err(|_| unsupported())?));
            }
            if promises.iter().filter(|n| n.is_some()).count() != rows.len() - files
                || urls == 0 || promises.len() != urls + rows.len() - files
            {
                return Err(unsupported());
            }
        }
        let export = MacDragExport {
            host: self.clone(),
            selection,
            changes,
            pins,
            items,
            promises,
            accepted_until: None,
        };
        export.verify().then_some(export).ok_or_else(retired)
    }
}
