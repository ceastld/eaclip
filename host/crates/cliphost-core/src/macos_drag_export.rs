// Part of macos_list_paste::native. A drag is copy-only and owns no board.
// The receiver can request multiple representations of the same frozen item.
pub struct MacDragExport {
    host: HostState,
    selection: Selection,
    changes: (u64, i64),
    pins: Vec<Pin>,
    items: Vec<Vec<(&'static std::ffi::CStr, Vec<u8>)>>,
}

impl MacDragExport {
    pub fn items(&self) -> &[Vec<(&'static std::ffi::CStr, Vec<u8>)>] {
        &self.items
    }

    /// Check both SQLite counters as well as path identity and content stamps.
    /// Worker only. Never hold a business lock while walking filesystem entries.
    pub fn verify(&self) -> bool {
        let valid = || self.selection.valid(&self.host, &self.host.inner.lock());
        if !valid() || verify_pins(&self.pins).is_err() {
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

    pub fn prepare_macos_drag_out(
        &self,
        ids: &[String],
        history: Option<&MacHistoryShortcut>,
        favorite_revision: Option<&str>,
        lease: u64,
        (ticket, mask_epoch): (NativeClipboardActionRequest, u64),
    ) -> Result<MacDragExport, String> {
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
        let (selection, rows) = Selection::capture_origin(
            self,
            ids,
            favorite,
            false,
            origin,
            Instant::now() + Duration::from_secs(90),
        )?;
        if !Arc::ptr_eq(&selection.store, &store) || selection.changes != changes.0 {
            return Err(retired());
        }
        // A file destination might otherwise silently accept only part of a
        // mixed selection. Text and image clients share the regular formats.
        let files = rows
            .iter()
            .filter(|r| r.kind == ClipKind::FileClipItem)
            .count();
        if files != 0 && files != rows.len() {
            return Err(unsupported());
        }
        let pins = Pin::collect(self, &rows)?;
        let items = crate::clipboard_payload::pinned_items(&rows, &selection.opts, &|item| {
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
        let export = MacDragExport {
            host: self.clone(),
            selection,
            changes,
            pins,
            items,
        };
        export.verify().then_some(export).ok_or_else(retired)
    }
}
