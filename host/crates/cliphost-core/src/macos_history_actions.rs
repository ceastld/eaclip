//! macOS history confirmations carry opaque snapshots, never clipboard contents.
//! Run preparation and writes on workers. The caller only sees the line count,
//! threshold and whether the unpinned-only shortcut was explicitly enabled.
use super::*;

fn stale() -> String {
    tr(
        "剪贴板历史或设置已更改，请重新操作。",
        "Clipboard history or settings changed. Please try again.",
    )
    .into()
}

fn pending() -> String {
    tr(
        "已有清空操作，请先撤销或等待清空完成。",
        "A clear is already pending. Undo it or wait for it to finish.",
    )
    .into()
}

#[derive(Clone, Debug)]
pub struct MacHistoryClear {
    owner: std::sync::Weak<host_lock::HostLock<HostInner>>,
    request: NativeClipboardActionRequest,
    stamp: (u64, i64),
    skip_unpinned: bool,
}

impl MacHistoryClear {
    pub fn skip_unpinned(&self) -> bool {
        self.skip_unpinned
    }
}

pub struct MacHistorySplit {
    // The AppKit sheet temporarily takes key focus. Hold automatic dismissal
    // through the worker commit, leaving explicit hide and route changes live.
    _presentation: NativeRevealRequest,
    request: NativeClipboardActionRequest,
    id: String,
    revision: blake3::Hash,
    lines: usize,
    threshold: usize,
}

impl MacHistorySplit {
    pub fn lines(&self) -> usize {
        self.lines
    }

    pub fn threshold(&self) -> usize {
        self.threshold
    }

    pub fn needs_confirmation(&self) -> bool {
        self.lines > self.threshold
    }
}

fn split_revision(row: &ClipRecord) -> Result<blake3::Hash, String> {
    let mut hash = blake3::Hasher::new();
    serde_json::to_writer(&mut hash, &(row, &row.storage_revision)).map_err(|_| stale())?;
    Ok(hash.finalize())
}

fn threshold(inner: &HostInner) -> usize {
    inner.config.split_lines_max_count.clamp(10, 5000) as usize
}

impl HostState {
    fn verify_macos_history(
        &self,
        inner: &HostInner,
        request: &NativeClipboardActionRequest,
    ) -> Result<(), String> {
        self.verify_native_clipboard_action_locked(inner, request)
            .map_err(|_| stale())?;
        if !is_clipboard_chrome_route(&inner.ui.clipboard_route) {
            return Err(stale());
        }
        Ok(())
    }

    pub fn prepare_macos_clear(
        &self,
        request: NativeClipboardActionRequest,
    ) -> Result<MacHistoryClear, String> {
        self.require_writable_document_view()?;
        let store = self.store();
        let stamp = store.lock().change_stamp().map_err(|e| e.to_string())?;
        let inner = self.inner.lock();
        self.verify_macos_history(&inner, &request)?;
        if inner.pending_clear.is_some() {
            return Err(pending());
        }
        Ok(MacHistoryClear {
            owner: Arc::downgrade(&self.inner),
            request,
            stamp,
            skip_unpinned: inner.config.do_not_remind_on_clear,
        })
    }

    pub fn clear_macos_history(
        &self,
        plan: &MacHistoryClear,
        non_top_only: bool,
        confirmed: bool,
    ) -> Result<Value, String> {
        if !plan.owner.ptr_eq(&Arc::downgrade(&self.inner)) {
            return Err(stale());
        }
        let _operation = self.history_operation.lock();
        let check = |inner: &HostInner| -> Result<(), String> {
            if inner.pending_clear.is_some() {
                return Err(pending());
            }
            // A GPUI modal changes input epochs. Once the user has confirmed
            // a visible scope, the accepted write survives closing the dialog.
            // The one-click shortcut still needs the current live page ticket.
            if !confirmed {
                self.verify_macos_history(inner, &plan.request)?;
                if !non_top_only || !plan.skip_unpinned || !inner.config.do_not_remind_on_clear {
                    return Err(stale());
                }
            }
            Ok(())
        };
        let store = {
            let inner = self.inner.lock();
            check(&inner)?;
            inner.store.clone()
        };
        let ids = {
            let db = store.lock();
            if db.change_stamp().map_err(|e| e.to_string())? != plan.stamp {
                return Err(stale());
            }
            let keys = db.list_clip_keys().map_err(|e| e.to_string())?;
            if db.change_stamp().map_err(|e| e.to_string())? != plan.stamp {
                return Err(stale());
            }
            keys.into_iter()
                .filter(|row| !non_top_only || !row.is_top)
                .map(|row| row.id)
                .collect()
        };
        check(&self.inner.lock())?;
        self.schedule_history_clear(ids, non_top_only)
    }

    pub fn prepare_macos_split(
        &self,
        id: String,
        request: NativeClipboardActionRequest,
    ) -> Result<MacHistorySplit, String> {
        let presentation = self.hold_native_reveal(request.clone(), None)?;
        self.verify_macos_history(&self.inner.lock(), &request)?;
        let item = self.store().lock().get_clip(&id).map_err(|_| stale())?;
        let lines = nonempty_history_lines(item.body_text.as_deref().unwrap_or("")).count();
        if !is_text_clip_item(item.kind) || lines < 2 {
            return Err(tr(
                "按行拆分需要至少两行非空文本。",
                "Split by Line requires at least two nonblank lines.",
            )
            .into());
        }
        let revision = split_revision(&item)?;
        let inner = self.inner.lock();
        self.verify_macos_history(&inner, &request)?;
        if inner.deferred_hidden.lock().contains(&id) {
            return Err(stale());
        }
        Ok(MacHistorySplit {
            _presentation: presentation,
            request,
            id,
            revision,
            lines,
            threshold: threshold(&inner),
        })
    }

    pub fn split_macos_history(
        &self,
        plan: MacHistorySplit,
        confirmed: bool,
    ) -> Result<Value, String> {
        if plan.needs_confirmation() && !confirmed {
            return Err(stale());
        }
        let check = |inner: &HostInner| -> Result<(), String> {
            self.verify_macos_history(inner, &plan.request)?;
            if threshold(inner) != plan.threshold
                || !inner.deferred_hidden.try_lock().is_some_and(|set| !set.contains(&plan.id))
            {
                return Err(stale());
            }
            Ok(())
        };
        check(&self.inner.lock())?;
        let store = self.store();
        let rows = {
            let db = store.lock();
            // Read the source inside the same transaction as the entire burst.
            // No edits or partial output can slip through while the prompt is up.
            let tx = db.connection().unchecked_transaction().map_err(|e| e.to_string())?;
            let item = db.get_clip(&plan.id).map_err(|_| stale())?;
            if split_revision(&item)? != plan.revision {
                return Err(stale());
            }
            let now = Utc::now();
            let mut rows = Vec::with_capacity(plan.lines);
            for (index, line) in nonempty_history_lines(item.body_text.as_deref().unwrap_or("")).enumerate() {
                let mut row = ClipRecord::new_text(line, "split");
                row.create_time = now;
                row.update_time = now;
                row.sub_index = index as i32;
                db.insert_clip(&row, true).map_err(|e| e.to_string())?;
                rows.push(row);
            }
            // Never wait on the UI lock while holding the store. A stale page
            // or a busy lock causes a full rollback before any notification.
            let inner = self.inner.try_lock().ok_or_else(stale)?;
            check(&inner)?;
            tx.commit().map_err(|e| e.to_string())?;
            rows
        };
        self.emit_clip_changed(&rows, &[]);
        self.on_new_clip_added();
        Ok(json!({"ok": true, "count": rows.len()}))
    }
}
