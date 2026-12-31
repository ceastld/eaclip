//! Mac uses the shared FIFO preview, queue order, expiry, cancellation and
//! advancement. Only a queue armed through that preview gets a menu capability.
//! The capability changes after each attempt, so a held key, a stale menu or a
//! delayed worker cannot silently advance the next item.
use super::*;

const RETIRED: crate::i18n::Text = crate::i18n::Text(
    "连续粘贴已失效，请重新选择。",
    "Sequential paste expired. Select the items again.",
);
const CHANGED: crate::i18n::Text = crate::i18n::Text(
    "记录已更改，请重新选择连续粘贴的内容。",
    "The items changed. Select them again for sequential paste.",
);
const BUSY: crate::i18n::Text = crate::i18n::Text(
    "正在处理上一项，请稍后重试。",
    "The previous item is still being processed. Try again shortly.",
);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) id: String,
    revision: blake3::Hash,
    // Only a Finder image explicitly inspected in Quick Paste binds a file
    // version. Ordinary file queues keep their existing path semantics.
    #[cfg(target_os = "macos")]
    pub(super) previewed_file: Option<macos_local_paths::Stamp>,
}

impl Entry {
    pub(super) fn new(record: &ClipRecord) -> Result<Self, String> {
        if record.id.is_empty()
            || !matches!(
                record.kind,
                ClipKind::TextClipItem
                    | ClipKind::HtmlClipItem
                    | ClipKind::QQRichTextItem
                    | ClipKind::LinkClipItem
                    | ClipKind::FileClipItem
                    | ClipKind::ImageClipItem
            )
        {
            return Err(tr(
                "队列中有不支持的记录，请重新选择。",
                "The queue contains an unsupported item. Select the items again.",
            )
            .into());
        }
        // Include rich formats and file references, not just the text summary.
        // Never retain the full record or image in the queue.
        let mut hasher = blake3::Hasher::new();
        // The in-place storage revision is omitted by ClipRecord's serializer.
        // An edit reverted to identical text must still retire its old receipt.
        serde_json::to_writer(&mut hasher, &(record, &record.storage_revision))
            .map_err(|_| CHANGED.get())?;
        Ok(Self {
            id: record.id.clone(),
            revision: hasher.finalize(),
            #[cfg(target_os = "macos")]
            previewed_file: None,
        })
    }

    pub(super) fn check(&self, record: &ClipRecord) -> Result<(), String> {
        let current = Self::new(record)?;
        if current.id != self.id || current.revision != self.revision {
            return Err(CHANGED.get().into());
        }
        // Step::load calls this on the worker both before preparing the
        // pasteboard and after the AX checks. Never reopen image contents.
        #[cfg(target_os = "macos")]
        if let Some(stamp) = &self.previewed_file {
            let [path] = record.file_paths.as_slice() else {
                return Err(CHANGED.get().into());
            };
            stamp.verify(Path::new(path)).map_err(|_| CHANGED.get())?;
        }
        Ok(())
    }
}

fn fresh_token() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

// AX has already checked the foreground control and pasteboard. Waiting for
// another operation here would make those observations stale before Press.
fn final_press_check<T>(state: &host_lock::HostLock<T>, current: impl FnOnce(&T) -> bool) -> bool {
    state.try_lock().is_some_and(|inner| current(&inner))
}

// A deferred clear hides rows immediately, ahead of the database delete.
// This check also runs in the AX callback and must never wait for a lock.
#[cfg(target_os = "macos")]
pub(super) fn visible(inner: &HostInner, id: &str) -> bool {
    !inner.pending_clear.as_ref().is_some_and(|clear| clear.ids.iter().any(|v| v == id))
        && inner.deferred_hidden.try_lock().is_some_and(|hidden| !hidden.contains(id))
}

pub(super) struct Queue {
    entries: Vec<Entry>,
    consumed: usize,
    token: u64,
    version: Option<i64>,
    busy: bool,
    // This handle belongs to the whole preview, including retries. The menu
    // can cancel it immediately, without a round trip through a busy worker.
    cancelled: Arc<AtomicBool>,
}

impl Queue {
    pub(super) fn from_preview(
        preview: &[Entry],
        items: &[ClipRecord],
        version: Option<i64>,
    ) -> Result<Self, String> {
        if items.is_empty()
            || items.len() > crate::fifo::MAX_MAX_QUEUE_LENGTH
            || items.len() > preview.len()
        {
            return Err(tr(
                "请选择 1 至 50 条历史记录。",
                "Select 1 to 50 history items.",
            )
            .into());
        }
        let entries = &preview[preview.len() - items.len()..];
        for (entry, item) in entries.iter().zip(items) {
            entry.check(item)?;
        }
        Self::from_verified(entries.to_vec(), version)
    }

    pub(super) fn from_verified(entries: Vec<Entry>, version: Option<i64>) -> Result<Self, String> {
        if entries.is_empty()
            || entries.len() > crate::fifo::MAX_MAX_QUEUE_LENGTH
            || (!cfg!(test) && version.is_none())
        {
            return Err(RETIRED.get().into());
        }
        Ok(Self {
            entries,
            consumed: 0,
            token: fresh_token(),
            version,
            busy: false,
            cancelled: Arc::new(AtomicBool::new(false)),
        })
    }

    // Match the complete suffix. Removing an item elsewhere in the app
    // must not paste its neighbour into a field that expected the missing item.
    fn head(&self, ids: &[String]) -> Option<&Entry> {
        self.remaining(ids)?.first()
    }

    fn remaining(&self, ids: &[String]) -> Option<&[Entry]> {
        if self.cancelled.load(Ordering::Acquire) {
            return None;
        }
        let rest = self.entries.get(self.consumed..)?;
        (!rest.is_empty() && rest.iter().map(|e| &e.id).eq(ids.iter())).then_some(rest)
    }

    fn reserve(&mut self, token: u64, board: i64) -> Result<(), String> {
        if self.cancelled.load(Ordering::Acquire)
            || token == 0
            || self.token != token
            || self.version != Some(board)
        {
            return Err(RETIRED.get().into());
        }
        if self.busy {
            return Err(BUSY.get().into());
        }
        self.busy = true;
        Ok(())
    }

    fn release(&mut self, token: u64, published: Option<i64>, consumed: bool) {
        if self.token == token && self.busy {
            self.busy = false;
            self.token = fresh_token();
            // A write may succeed even if the target stops accepting paste.
            // Keep the same head and adopt only our exact commit receipt.
            if let Some(version) = published {
                self.version = Some(version);
                if consumed {
                    self.consumed += 1;
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use crate::clipboard_payload::pasteboard_version;
    use std::ffi::c_void;

    #[derive(Default)]
    pub(in crate::host) struct Session {
        current: Option<Queue>,
        changed: Arc<tokio::sync::Notify>,
    }

    impl Session {
        pub(in crate::host) fn retire(&mut self) {
            if self.current.take().is_some() {
                self.changed.notify_one();
            }
        }
        pub(in crate::host) fn arm(&mut self, queue: Queue) {
            self.current = Some(queue);
            self.changed.notify_one();
        }
        pub(in crate::host) fn armed(&self) -> bool {
            self.current.is_some()
        }
        // Only an explicit held Quick Paste gesture may request the remaining
        // records. The menu indicator deliberately returns progress alone.
        pub(in crate::host) fn quick_entries(
            &self, inner: &HostInner, token: u64, board: i64,
        ) -> Option<&[Entry]> {
            let queue = self.current.as_ref()?;
            if token == 0 || queue.token != token || queue.busy || queue.version != Some(board)
                || inner.fifo_total != queue.entries.len() as i32
                || inner.qp.overlay_visible || inner.qp.commit_in_flight
                || Instant::now() >= deadline(inner)?
            {
                return None;
            }
            queue.remaining(inner.fifo.as_deref()?)
        }
        #[cfg(test)]
        pub(in crate::host) fn test_head(&self, ids: &[String]) -> Option<Entry> {
            self.current.as_ref()?.head(ids).cloned()
        }
        #[cfg(test)]
        pub(in crate::host) fn test_token(&self) -> u64 {
            self.current.as_ref().unwrap().token
        }
    }

    unsafe extern "C" {
        fn eaclip_queue_begin(handle: *mut c_void) -> i32;
        fn eaclip_queue_execute(
            handle: *mut c_void,
            version: i64,
            press: bool,
            check: extern "C" fn(*const c_void) -> bool,
            context: *const c_void,
        ) -> i32;
        fn eaclip_queue_release(handle: *mut c_void);
    }

    fn target_result(code: i32) -> Result<(), String> {
        match code {
            0 => Ok(()),
            1 => Err(tr("粘贴需要在系统设置中允许辅助功能。也可以仅复制并手动粘贴。", "Allow Accessibility access in System Settings to paste, or copy and paste manually.").into()),
            2 => Err(tr("请先点选其他应用里的目标输入框。", "Click the destination field in another app first.").into()),
            3 => Err(tr("目标应用、窗口或输入位置已变化，已停止粘贴。", "The target app, window or input field changed. Pasting stopped.").into()),
            4 => Err(tr("无法确认目标可粘贴。请仅复制并手动粘贴。", "Could not verify the paste destination. Copy and paste manually.").into()),
            5 => Err(tr("剪贴板已变化，未发送粘贴。", "The clipboard changed. No paste command was sent.").into()),
            7 => Err(tr("粘贴操作已失效，请重新选择。", "The paste request expired. Select the items again.").into()),
            _ => Err(tr("应用未确认粘贴。请先核对目标内容。", "The app did not confirm the paste. Check the destination before trying again.").into()),
        }
    }

    /// A single-use focus snapshot taken at the initiating menu/key event.
    /// Even a missing target stays a paste attempt, never a copy-only action.
    pub struct MacPasteTarget(*mut c_void);
    // The AppKit callback transfers ownership to a single worker. The retained
    // AX references can be used/released off the main thread. No shared access.
    unsafe impl Send for MacPasteTarget {}
    impl MacPasteTarget {
        /// # Safety
        /// Pass only NULL or a unique +1 result of eaclip_queue_snapshot.
        pub unsafe fn from_raw(handle: *mut c_void) -> Self {
            Self(handle)
        }
        pub(in crate::host) fn begin(&self) -> Result<(), String> {
            target_result(unsafe { eaclip_queue_begin(self.0) })
        }
        fn check(
            &self,
            version: i64,
            press: bool,
            step: &Step,
            host: &HostState,
        ) -> Result<(), String> {
            self.guarded(version, press, &|| {
                if press {
                    final_press_check(host.inner.as_ref(), |inner| step.matches(inner))
                } else {
                    step.current(host).is_ok()
                }
            })
        }

        pub(in crate::host) fn guarded<F: Fn() -> bool>(
            &self,
            version: i64,
            press: bool,
            check: &F,
        ) -> Result<(), String> {
            extern "C" fn current<F: Fn() -> bool>(context: *const c_void) -> bool {
                // Synchronous and only after the last blocking accessibility
                // query. Never hold the host lock across the target action.
                let verify = unsafe { &*context.cast::<F>() };
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(verify)).unwrap_or(false)
            }
            target_result(unsafe {
                eaclip_queue_execute(
                    self.0,
                    version,
                    press,
                    current::<F>,
                    std::ptr::from_ref(check).cast(),
                )
            })
        }
    }
    impl Drop for MacPasteTarget {
        fn drop(&mut self) {
            unsafe { eaclip_queue_release(self.0) }
        }
    }

    struct Step {
        entry: Entry,
        index: usize,
        preview: Option<Arc<macos_quick_paste::Ticket>>,
        finished: AtomicBool,
        generation: u64,
        token: u64,
        board: i64,
        deadline: Instant,
    }

    fn deadline(inner: &HostInner) -> Option<Instant> {
        let seconds = crate::fifo::clamp_session_idle_seconds(
            inner.qp_config.session_idle_seconds.max(0) as u32,
        );
        inner
            .fifo_last_activity
            .map(|time| time + Duration::from_secs(seconds as u64))
    }

    impl Step {
        fn owns(&self, inner: &HostInner) -> bool {
            inner.fifo_generation == self.generation
                && inner.macos_fifo.current.as_ref().is_some_and(|q| {
                    q.token == self.token && q.busy && q.version == Some(self.board)
                        && q.remaining(inner.fifo.as_deref().unwrap_or_default())
                            .and_then(|entries| entries.get(self.index)) == Some(&self.entry)
                })
        }

        fn matches(&self, inner: &HostInner) -> bool {
            Instant::now() < self.deadline
                && self.owns(inner)
                && visible(inner, &self.entry.id)
                && self.preview.as_ref().is_none_or(|t| t.queue_gesture_current(inner, self.token))
        }
        fn current(&self, host: &HostState) -> Result<(), String> {
            if !self.matches(&host.inner.lock()) {
                return Err(RETIRED.get().into());
            }
            Ok(())
        }
        fn load(&self, host: &HostState) -> Result<ClipRecord, String> {
            let item = host
                .store()
                .lock()
                .get_clip(&self.entry.id)
                .map_err(|_| CHANGED.get())?;
            self.entry.check(&item)?;
            crate::clipboard_payload::require_output_projection(&item)?;
            Ok(item)
        }

        fn deliver(
            &self,
            host: &HostState,
            target: Option<MacPasteTarget>,
            received: Instant,
            published: &mut Option<i64>,
            prepare: impl FnOnce(&ClipRecord) -> Result<crate::clipboard_payload::PreparedClipboard, String>,
        ) -> Result<(), String> {
            self.current(host)?;
            if received.elapsed() > Duration::from_millis(300) {
                return Err(RETIRED.get().into());
            }
            if let Some(target) = &target {
                target.begin()?;
            }
            let item = self.load(host)?;
            let handles = if item.kind == ClipKind::FileClipItem {
                macos_local_paths::pin_paths(&item.file_paths, None)?
            } else {
                Vec::new()
            };
            let prepared = prepare(&item)?;
            let _write = host.clipboard_operation.try_lock().ok_or(BUSY.get())?;
            let verify = || -> Result<(), String> {
                self.current(host)?;
                for (path, handle) in item.file_paths.iter().zip(&handles) {
                    macos_local_paths::verify_pin(path, handle).map_err(|_| CHANGED.get())?;
                }
                self.load(host)?;
                self.current(host)
            };
            let version = prepared.write_macos_if_unchanged(self.board, || {
                if let Some(target) = &target {
                    target.check(self.board, false, self, host)?;
                }
                verify()
            })?;
            *published = Some(version);
            if let Some(target) = target {
                verify()?;
                target.check(version, true, self, host)?;
            }
            Ok(())
        }

        // A side selection remains in the queue. Re-sign only the two usage
        // fields that our own confirmed delivery changed. Never take a fresh
        // payload, storage revision or file stamp from a replacement record.
        fn record_side_usage(&self, host: &HostState) -> Option<Entry> {
            let mut item = self.load(host).ok()?;
            host.touch_clip_usage(&self.entry.id);
            let usage = host.store().lock().get_usage(&crate::store::clip_usage_key(&item.id)).ok()?;
            if item.usage_count.checked_add(1) != Some(usage.usage_count) {
                return None;
            }
            item.usage_count = usage.usage_count;
            item.last_access = usage.last_use_time;
            let mut entry = Entry::new(&item).ok()?;
            entry.previewed_file = self.entry.previewed_file.clone();
            Some(entry)
        }

        // Publishing alone is not a paste receipt. A failed AX press retains
        // the head for retry. Consume a successful token exactly once, even
        // if the previous attempt and its replacement refer to the same ID.
        fn finish(&self, host: &HostState, published: Option<i64>, result: Result<(), String>) -> Result<(), String> {
            if self.finished.swap(true, Ordering::AcqRel) {
                return Err(RETIRED.get().into());
            }
            let result = result.and_then(|()| {
                let accepted = if published.is_none() {
                    false
                } else if self.index == 0 {
                    host.fifo_mark_pasted_if(&self.entry.id, self.generation, |inner| self.owns(inner))
                } else {
                    self.owns(&host.inner.lock())
                };
                if accepted { Ok(()) } else { Err(RETIRED.get().into()) }
            });
            let side = self.index != 0 && result.is_ok();
            let updated = if side { self.record_side_usage(host) } else { None };
            {
                let mut inner = host.inner.lock();
                if inner.fifo_generation == self.generation {
                    if inner.fifo.is_none() {
                        inner.macos_fifo.retire();
                    } else if let Some(queue) = inner.macos_fifo.current.as_mut() {
                        if side && queue.busy && queue.token == self.token {
                            if let Some(entry) = updated {
                                let position = queue.consumed + self.index;
                                queue.entries[position] = entry;
                            }
                        }
                        queue.release(self.token, published, self.index == 0 && result.is_ok());
                        if side {
                            inner.fifo_last_activity = Some(Instant::now());
                        }
                        inner.macos_fifo.changed.notify_one();
                    }
                }
            }
            // Same usage/event path as Quick Copy and Quick Paste, outside
            // both the clipboard operation and the host state locks.
            if self.index == 0 && result.is_ok() {
                host.touch_clip_usage(&self.entry.id);
            }
            result
        }
    }

    impl HostState {
        pub(in crate::host) fn macos_queue_preview(
            &self,
            params: &Value,
        ) -> Result<(Vec<Entry>, Value), String> {
            let selected = param_ids(params);
            let ids = self.resolve_fifo_preview_ids(params)?;
            if ids.is_empty()
                || ids.len() > crate::fifo::MAX_MAX_QUEUE_LENGTH
                || (selected.len() > 1 && ids.len() != selected.len())
            {
                return Err(tr(
                    "请重新选择 1 至 50 条历史记录。",
                    "Select 1 to 50 history items again.",
                )
                .into());
            }
            let store = self.store();
            let db = store.lock();
            let mut entries = Vec::with_capacity(ids.len());
            let mut rows = Vec::with_capacity(ids.len());
            for id in ids {
                let item = db.get_clip(&id).map_err(|_| CHANGED.get())?;
                entries.push(Entry::new(&item)?);
                rows.push(clip_to_dto(&item, None));
            }
            Ok((
                entries,
                serde_json::to_value(rows).map_err(|_| CHANGED.get())?,
            ))
        }

        pub fn macos_fifo_notifier(&self) -> Arc<tokio::sync::Notify> {
            self.inner.lock().macos_fifo.changed.clone()
        }

        /// Only progress, the action token and this queue's cancellation flag.
        /// Unlike fifo_status, this must not fetch or reveal the next item.
        pub fn macos_fifo_indicator(&self) -> Option<((u64, u32, u32, bool), Arc<AtomicBool>)> {
            let (generation, version, expired, status, cancel) = {
                let inner = self.inner.lock();
                let q = inner.macos_fifo.current.as_ref()?;
                let ids = inner.fifo.as_deref()?;
                let total = inner.fifo_total as u32;
                let next = total.checked_sub(ids.len() as u32)? + 1;
                let stale =
                    q.head(ids).is_none() || deadline(&inner).is_none_or(|d| Instant::now() >= d);
                (
                    inner.fifo_generation,
                    q.version,
                    stale,
                    (q.token, next, total, q.busy),
                    q.cancelled.clone(),
                )
            };
            if expired || (!status.3 && (version.is_none() || pasteboard_version() != version)) {
                let mut inner = self.inner.lock();
                // Reading changeCount may race our own successful write. Never
                // cancel the replacement head or a newly armed queue.
                if inner.fifo_generation != generation
                    || !inner.macos_fifo.current.as_ref().is_some_and(|q| {
                        q.token == status.0 && (!q.busy || cancel.load(Ordering::Acquire))
                    })
                {
                    return None;
                }
                retire_locked(&mut inner);
                return None;
            }
            Some((status, cancel))
        }

        /// A single action uses a fresh receiver, captured by the menu/hotkey
        /// callback. Copy-only explicitly passes no receiver at all.
        pub fn macos_fifo_next(
            &self,
            token: u64,
            target: Option<MacPasteTarget>,
            received: Instant,
        ) -> Result<(), String> {
            self.require_external_effects("advance Mac paste queue")?;
            let board = pasteboard_version().ok_or(RETIRED.get())?;
            let step = self.reserve_queue_step(token, board, 0, None)?;
            self.deliver_queue_step(step, target, received)
        }

        /// The held chooser uses the original focus snapshot, never a new
        /// foreground process or a fallback copy on failure.
        pub fn macos_quick_queue_commit(
            &self, session: &MacQuickSession, index: usize, target: MacPasteTarget, received: Instant,
        ) -> Result<(), String> {
            self.require_external_effects("paste from Mac queue preview")?;
            let board = pasteboard_version().ok_or(RETIRED.get())?;
            let token = session.queue_token().ok_or(RETIRED.get())?;
            let step = self.reserve_queue_step(token, board, index, Some(session))?;
            self.deliver_queue_step(step, Some(target), received)
        }

        fn reserve_queue_step(
            &self, token: u64, board: i64, index: usize, preview: Option<&MacQuickSession>,
        ) -> Result<Step, String> {
            let mut inner = self.inner.lock();
            let until = deadline(&inner).ok_or(RETIRED.get())?;
            let q = inner.macos_fifo.current.as_ref().ok_or(RETIRED.get())?;
            if q.token != token || q.busy {
                return Err(RETIRED.get().into());
            }
            if q.version != Some(board) || Instant::now() >= until {
                retire_locked(&mut inner);
                return Err(RETIRED.get().into());
            }
            let entry = q.remaining(inner.fifo.as_deref().unwrap_or_default())
                .and_then(|entries| entries.get(index))
                .ok_or(CHANGED.get())?
                .clone();
            let preview = match preview {
                Some(session) => Some(session.claim_queue(&inner, index, &entry, token, board)?),
                None if index == 0 => None,
                None => return Err(RETIRED.get().into()),
            };
            let step = Step {
                entry,
                index,
                preview,
                finished: AtomicBool::new(false),
                generation: inner.fifo_generation,
                token,
                board,
                deadline: until.min(Instant::now() + Duration::from_secs(10)),
            };
            let state = &mut inner.macos_fifo;
            state.current.as_mut().ok_or(RETIRED.get())?.reserve(token, board)?;
            state.changed.notify_one();
            Ok(step)
        }

        fn deliver_queue_step(
            &self, step: Step, target: Option<MacPasteTarget>, received: Instant,
        ) -> Result<(), String> {
            let mut published = None;
            let result = step.deliver(self, target, received, &mut published, |item| {
                self.prepare_macos_record(item, Some(&item.content_hash))
            });
            step.finish(self, published, result)
        }
    }

    #[cfg(test)]
    mod preview_tests {
        use super::*;
        use crate::clipboard_payload::private_search_record;

        fn fixture() -> (tempfile::TempDir, HostState, [ClipRecord; 2]) {
            crate::clipboard::force_headless(true);
            let root = crate::host::macos_quick_paste::test_root();
            let paths = AppPaths::from_data_root(root.path().to_owned());
            let host = HostState::open_isolated_visual(paths, 29065).unwrap();
            let mut rich = ClipRecord::new_text("second", "fixture");
            rich.kind = ClipKind::HtmlClipItem;
            rich.html_data = Some("<b>second</b>".into());
            let items = [ClipRecord::new_text("first", "fixture"), rich];
            host.store().lock().insert_clips(&items).unwrap();
            host.store().lock().insert_clip(&ClipRecord::new_text("not queued", "fixture"), true).unwrap();
            {
                let mut inner = host.inner.lock();
                inner.qp_config.list_limit = 1;
                inner.qp.remembered = Some(QuickPasteSelectionMemory {
                    next_index: 1, session_revision: 0, at: Instant::now(),
                });
            }
            (root, host, items)
        }

        fn arm(host: &HostState, items: &[ClipRecord], board: i64) -> u64 {
            let store = host.store();
            let entries = items.iter().map(|item| {
                Entry::new(&store.lock().get_clip(&item.id).unwrap()).unwrap()
            }).collect();
            let queue = Queue::from_verified(entries, Some(board)).unwrap();
            let token = queue.token;
            let mut inner = host.inner.lock();
            inner.fifo_generation += 1;
            inner.fifo = Some(items.iter().map(|item| item.id.clone()).collect());
            inner.fifo_total = items.len() as i32;
            inner.fifo_last_activity = Some(Instant::now());
            inner.macos_fifo.arm(queue);
            token
        }

        fn load(host: &HostState, token: u64, board: i64) -> Result<MacQuickSession, String> {
            host.test_queue_load(token, board, Arc::new(AtomicBool::new(false)))
        }

        #[test]
        fn macos_quick_queue_selection_keeps_head_rebinds_usage_and_advances_only_on_head() {
            let (_root, host, items) = fixture();
            let (prepared, version) = private_search_record(&items[1]).unwrap();
            let token = arm(&host, &items, version);
            let usage = |i: usize| host.store().lock().get_clip(&items[i].id).unwrap().usage_count;
            assert!(host.macos_quick_queue_start(token, version, Arc::new(AtomicBool::new(false))).is_err());
            let session = load(&host, token, version).unwrap();
            assert_eq!((session.selected, session.queue_progress), (0, Some((1, 2))));
            assert_eq!(session.rows.len(), 2);
            assert_eq!(session.rows[0].preview, "first");
            assert_eq!(session.rows[1].preview, "second");
            assert!(!session.can_arm && !session.can_delete);
            host.macos_quick_remember(&session, 0);
            assert_eq!(host.inner.lock().qp.remembered.unwrap().next_index, 1);
            assert!(host.macos_quick_commit(&session, 0, None, Instant::now()).is_err());
            assert!(host.reserve_queue_step(token, version, 2, Some(&session)).is_err());
            assert!(host.reserve_queue_step(token, version, 1, None).is_err());
            let step = host.reserve_queue_step(token, version, 1, Some(&session)).unwrap();
            assert!(step.matches(&host.inner.lock()));
            assert!(host.reserve_queue_step(token, version, 0, None).is_err());
            assert!(host.reserve_queue_step(token, version, 1, Some(&session)).is_err());
            assert!(load(&host, token, version).is_err());
            let mut published = None;
            let result = step.deliver(&host, None, Instant::now(), &mut published, |record| {
                assert_eq!(record.html_data, items[1].html_data);
                Ok(prepared)
            });
            step.finish(&host, published, result).unwrap();
            assert!(step.finish(&host, published, Ok(())).is_err());
            let board = published.unwrap();
            assert_ne!(board, version);
            assert_eq!((usage(0), usage(1)), (0, 1));
            let next = host.inner.lock().macos_fifo.test_token();
            assert_ne!(next, token);
            assert!(load(&host, token, board).is_err());
            assert!(load(&host, next, version).is_err());
            let reopened = load(&host, next, board).unwrap();
            assert_eq!(reopened.queue_progress, Some((1, 2)));
            assert_eq!(reopened.rows[0].preview, "first");
            assert_eq!(reopened.rows[1].preview, "second");
            // A quick tap still consumes the head, not the last selection.
            let head = host.reserve_queue_step(next, board, 0, None).unwrap();
            assert_eq!(head.load(&host).unwrap().id, items[0].id);
            head.finish(&host, Some(board + 1), Ok(())).unwrap();
            assert_eq!((usage(0), usage(1)), (1, 1));
            let next = host.inner.lock().macos_fifo.test_token();
            let last = load(&host, next, board + 1).unwrap();
            assert_eq!(last.queue_progress, Some((2, 2)));
            assert_eq!(last.rows[0].preview, "second");
            let step = host.reserve_queue_step(next, board + 1, 0, Some(&last)).unwrap();
            assert_eq!(step.load(&host).unwrap().id, items[1].id);
            step.finish(&host, Some(board + 2), Ok(())).unwrap();
            assert_eq!((usage(0), usage(1)), (1, 2));
            assert!(!host.inner.lock().macos_fifo.armed());
        }

        #[test]
        fn macos_quick_queue_failure_cancel_mask_and_replacement_never_advance() {
            let (_root, host, items) = fixture();
            let token = arm(&host, &items, 41);
            let stale = load(&host, token, 41).unwrap();
            let session = load(&host, token, 41).unwrap();
            assert!(host.reserve_queue_step(token, 41, 1, Some(&stale)).is_err());
            let step = host.reserve_queue_step(token, 41, 1, Some(&session)).unwrap();
            assert!(step.finish(&host, Some(42), Err("target did not confirm".into())).is_err());
            let token = host.inner.lock().macos_fifo.test_token();
            assert!(load(&host, token, 41).is_err());
            let cancelled = Arc::new(AtomicBool::new(false));
            let session = host.test_queue_load(token, 42, cancelled.clone()).unwrap();
            assert_eq!(session.queue_progress, Some((1, 2)));
            let step = host.reserve_queue_step(token, 42, 1, Some(&session)).unwrap();
            cancelled.store(true, Ordering::Release);
            assert!(!step.matches(&host.inner.lock()));
            assert!(step.finish(&host, None, Err("cancelled".into())).is_err());
            let token = host.inner.lock().macos_fifo.test_token();
            let session = load(&host, token, 42).unwrap();
            let step = host.reserve_queue_step(token, 42, 1, Some(&session)).unwrap();
            host.inner.lock().macos_mask_epoch += 1;
            assert!(!step.matches(&host.inner.lock()));
            assert!(step.finish(&host, None, Err("mask changed".into())).is_err());
            let token = host.inner.lock().macos_fifo.test_token();
            let session = load(&host, token, 42).unwrap();
            let step = host.reserve_queue_step(token, 42, 1, Some(&session)).unwrap();
            let replacement = arm(&host, &items, 43);
            assert!(!step.matches(&host.inner.lock()));
            assert!(step.finish(&host, Some(44), Ok(())).is_err());
            let session = load(&host, replacement, 43).unwrap();
            assert_eq!(session.queue_progress, Some((1, 2)));
            assert!(host.reserve_queue_step(replacement, 44, 1, Some(&session)).is_err());
            assert!(!host.inner.lock().macos_fifo.armed());
            for item in &items {
                assert_eq!(host.store().lock().get_clip(&item.id).unwrap().usage_count, 0);
            }
        }

        #[test]
        fn macos_quick_queue_edited_or_hidden_item_never_falls_back_to_history() {
            let (_root, host, items) = fixture();
            let token = arm(&host, &items, 41);
            host.inner.lock().deferred_hidden.lock().insert(items[0].id.clone());
            assert!(load(&host, token, 41).is_err());
            host.inner.lock().deferred_hidden.lock().remove(&items[0].id);
            let session = load(&host, token, 41).unwrap();
            let step = host.reserve_queue_step(token, 41, 1, Some(&session)).unwrap();
            let mut changed = host.store().lock().get_clip(&items[1].id).unwrap();
            changed.html_data = Some("<i>second</i>".into());
            host.store().lock().save_clip(&changed).unwrap();
            assert!(step.load(&host).is_err());
            assert!(step.finish(&host, None, Err("record changed".into())).is_err());
            let token = host.inner.lock().macos_fifo.test_token();
            assert!(load(&host, token, 41).is_err());
            assert_eq!(host.inner.lock().fifo.as_ref().unwrap()[0], items[0].id);
        }
    }

    #[test]
    fn macos_fifo_usage_counts_only_confirmed_heads_once_across_retry_and_replay() {
        crate::clipboard::force_headless(true);
        let root = crate::host::macos_quick_paste::test_root();
        let paths = AppPaths::from_data_root(root.path().to_owned());
        let host = HostState::open_isolated_visual(paths, 29065).unwrap();
        let items = [ClipRecord::new_text("first", "fixture"), ClipRecord::new_text("next", "fixture")];
        let store = host.store();
        store.lock().insert_clips(&items).unwrap();
        let usage = |index: usize| store.lock().get_clip(&items[index].id).unwrap().usage_count;
        let arm = || {
            let entries = items.iter().map(|item| Entry::new(&store.lock().get_clip(&item.id).unwrap()).unwrap()).collect();
            let queue = Queue::from_verified(entries, Some(41)).unwrap();
            let mut inner = host.inner.lock();
            inner.fifo_generation += 1;
            inner.fifo = Some(items.iter().map(|item| item.id.clone()).collect());
            inner.fifo_total = 2;
            inner.fifo_last_activity = Some(Instant::now());
            inner.macos_fifo.arm(queue);
        };
        let reserve = |board| {
            let mut inner = host.inner.lock();
            let generation = inner.fifo_generation;
            let q = inner.macos_fifo.current.as_mut().unwrap();
            let token = q.token;
            q.reserve(token, board).unwrap();
            Step { entry: q.entries[q.consumed].clone(), index: 0, preview: None, generation, token, board,
                finished: AtomicBool::new(false),
                deadline: Instant::now() + Duration::from_secs(10) }
        };
        arm();
        let failed = reserve(41);
        assert!(failed.finish(&host, Some(42), Err("unconfirmed paste".into())).is_err());
        let retry = reserve(42);
        assert!(failed.finish(&host, Some(42), Ok(())).is_err());
        assert_eq!((usage(0), usage(1)), (0, 0));
        retry.finish(&host, Some(43), Ok(())).unwrap();
        assert!(retry.finish(&host, Some(43), Ok(())).is_err());
        assert_eq!((usage(0), usage(1)), (1, 0));
        let last = reserve(43);
        last.finish(&host, Some(44), Ok(())).unwrap();
        assert!(last.finish(&host, Some(44), Ok(())).is_err());
        assert_eq!((usage(0), usage(1)), (1, 1));
        arm();
        let retired = reserve(41);
        arm();
        let cancelled = reserve(41);
        assert!(retired.finish(&host, Some(42), Ok(())).is_err());
        host.inner.lock().macos_fifo.current.as_ref().unwrap().cancelled.store(true, Ordering::Release);
        assert!(cancelled.finish(&host, Some(42), Ok(())).is_err());
        assert_eq!((usage(0), usage(1)), (1, 1));
    }

    fn retire_locked(inner: &mut HostInner) {
        HostState::qp_retire_fifo_session_locked(inner);
        inner.fifo_generation = inner.fifo_generation.wrapping_add(1);
        inner.fifo = None;
        inner.fifo_total = 0;
        inner.fifo_last_activity = None;
    }
}
#[cfg(target_os = "macos")]
pub use native::MacPasteTarget;
#[cfg(target_os = "macos")]
pub(super) use native::Session;

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(text: &str) -> ClipRecord {
        ClipRecord::new_text(text, "fixture")
    }
    fn entries(items: &[ClipRecord]) -> Vec<Entry> {
        items.iter().map(|r| Entry::new(r).unwrap()).collect()
    }

    #[test]
    fn macos_fifo_arm_binds_the_exact_suffix_and_rich_content() {
        let mut rich = sample("label");
        rich.kind = ClipKind::HtmlClipItem;
        rich.html_data = Some("<b>label</b>".into());
        let mut items = vec![sample("first"), sample("second"), rich];
        let bound = entries(&items);
        assert!(Queue::from_preview(&bound, &items[..2], Some(1)).is_err());
        assert!(Queue::from_preview(&bound, &[], Some(1)).is_err());
        assert!(Queue::from_preview(&bound, &items[1..], Some(1)).is_ok());
        items.swap(0, 1);
        assert!(Queue::from_preview(&bound, &items, Some(1)).is_err());
        items.swap(0, 1);
        items[2].html_data = Some("<i>label</i>".into());
        assert!(Queue::from_preview(&bound, &items[1..], Some(1)).is_err());
        let too_many = vec![sample("one"); 51];
        assert!(Queue::from_preview(&entries(&too_many), &too_many, Some(3)).is_err());
    }

    #[test]
    fn macos_fifo_one_gesture_one_item_rejects_replay_missing_rows_and_external_copy() {
        let items = [sample("first"), sample("second"), sample("third")];
        let mut ids = items.iter().map(|i| i.id.clone()).collect::<Vec<_>>();
        let mut q = Queue::from_preview(&entries(&items), &items, Some(87)).unwrap();
        assert!(q.head(&[ids[0].clone(), ids[2].clone()]).is_none());
        assert_eq!(q.head(&ids).unwrap().id, ids[0]);
        let old = q.token;
        assert!(q.reserve(old, 88).is_err());
        q.reserve(old, 87).unwrap();
        assert!(q.reserve(old, 87).is_err());
        q.release(old, None, false);
        assert!(q.reserve(old, 87).is_err());
        assert_eq!(q.head(&ids).unwrap().id, ids[0]);
        q.reserve(q.token, 87).unwrap();
        q.release(q.token, Some(90), false);
        assert!(q.head(&ids[1..]).is_none());
        assert_eq!(q.head(&ids).unwrap().id, ids[0]);
        q.reserve(q.token, 90).unwrap();
        q.release(q.token, Some(92), true);
        assert!(q.reserve(q.token, 87).is_err());
        ids.remove(0);
        assert_eq!(q.head(&ids).unwrap().id, ids[0]);
        q.reserve(q.token, 92).unwrap();
        q.release(old, Some(99), true);
        assert!(q.busy);
        assert_eq!(q.version, Some(92));
        q.release(q.token, Some(96), false);
        assert!(q.reserve(q.token, 96 + (1i64 << 32)).is_err());
        let mut next = Queue::from_preview(&entries(&items), &items, Some(96)).unwrap();
        assert!(next.reserve(q.token, 96).is_err());
    }

    #[test]
    fn macos_fifo_final_press_rejects_contention_and_rechecks_the_live_token() {
        let state = host_lock::HostLock::new(12_u64);
        assert!(final_press_check(&state, |token| *token == 12));
        {
            let mut guard = state.lock();
            assert!(!final_press_check(&state, |_| panic!(
                "busy state was read"
            )));
            *guard = 13;
        }
        assert!(!final_press_check(&state, |token| *token == 12));
        assert!(final_press_check(&state, |token| *token == 13));
    }

    #[test]
    fn macos_fifo_cancel_follows_a_busy_queue_but_never_its_replacement() {
        let items = [sample("first"), sample("second")];
        let ids = items.iter().map(|i| i.id.clone()).collect::<Vec<_>>();
        for advanced in [false, true] {
            let mut q = Queue::from_preview(&entries(&items), &items, Some(1)).unwrap();
            let menu = q.cancelled.clone();
            let token = q.token;
            q.reserve(token, 1).unwrap();
            if !advanced {
                menu.store(true, Ordering::Release);
                assert!(q.head(&ids).is_none());
            }
            q.release(token, Some(2), advanced);
            assert_ne!(q.token, token);
            menu.store(true, Ordering::Release);
            assert!(q.head(&ids[usize::from(advanced)..]).is_none());
            assert!(q.reserve(q.token, 2).is_err());
            let mut next = Queue::from_preview(&entries(&items), &items, Some(2)).unwrap();
            menu.store(true, Ordering::Release);
            assert!(next.reserve(next.token, 2).is_ok());
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_fifo_target_accepts_only_standard_paste_and_refuses_secure_fields() {
        unsafe extern "C" {
            fn eaclip_queue_test_command() -> bool;
        }
        assert!(unsafe { eaclip_queue_test_command() });
    }
}
