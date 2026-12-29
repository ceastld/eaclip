//! Mac uses the shared FIFO preview, queue order, expiry, cancellation and
//! advancement. Only a queue armed through that preview gets a menu capability.
//! The capability changes after each attempt, so a held key, a stale menu or a
//! delayed worker cannot silently advance the next item.
use super::*;

const RETIRED: &str = "连续粘贴已失效，请重新选择。";
const CHANGED: &str = "记录已更改，请重新选择连续粘贴的内容。";
const BUSY: &str = "正在处理上一项，请稍后重试。";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    id: String,
    revision: blake3::Hash,
}

impl Entry {
    fn new(record: &ClipRecord) -> Result<Self, String> {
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
            return Err("队列中有不支持的记录，请重新选择。".into());
        }
        // Include rich formats and file references, not just the text summary.
        // Never retain the full record or image in the queue.
        let mut hasher = blake3::Hasher::new();
        serde_json::to_writer(&mut hasher, record).map_err(|_| CHANGED)?;
        Ok(Self {
            id: record.id.clone(),
            revision: hasher.finalize(),
        })
    }

    fn check(&self, record: &ClipRecord) -> Result<(), String> {
        if &Self::new(record)? == self {
            Ok(())
        } else {
            Err(CHANGED.into())
        }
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
        if !cfg!(test) && version.is_none() {
            return Err(RETIRED.into());
        }
        if items.is_empty()
            || items.len() > crate::fifo::MAX_MAX_QUEUE_LENGTH
            || items.len() > preview.len()
        {
            return Err("请选择 1 至 50 条历史记录。".into());
        }
        let entries = &preview[preview.len() - items.len()..];
        for (entry, item) in entries.iter().zip(items) {
            entry.check(item)?;
        }
        Ok(Self {
            entries: entries.to_vec(),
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
        if self.cancelled.load(Ordering::Acquire) {
            return None;
        }
        let rest = self.entries.get(self.consumed..)?;
        (rest.iter().map(|e| &e.id).eq(ids.iter()))
            .then(|| rest.first())
            .flatten()
    }

    fn reserve(&mut self, token: u64, board: i64) -> Result<(), String> {
        if self.cancelled.load(Ordering::Acquire)
            || token == 0
            || self.token != token
            || self.version != Some(board)
        {
            return Err(RETIRED.into());
        }
        if self.busy {
            return Err(BUSY.into());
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
    use crate::clipboard_payload::{fifo_version, prepare_fifo_image, PreparedClipboard};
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
            1 => Err("粘贴需要在系统设置中允许辅助功能。也可以从菜单栏选择“复制下一项”。".into()),
            2 => Err("请先点选其他应用里的目标输入框。".into()),
            3 => Err("目标应用、窗口或输入位置已变化，已停止粘贴。".into()),
            4 => Err("无法确认目标可粘贴。请使用“复制下一项”并手动粘贴。".into()),
            5 => Err("剪贴板已变化，未发送粘贴。".into()),
            7 => Err(RETIRED.into()),
            _ => Err("应用未确认粘贴，队列未前进。请先核对目标内容。".into()),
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
        fn begin(&self) -> Result<(), String> {
            target_result(unsafe { eaclip_queue_begin(self.0) })
        }
        fn check(
            &self,
            version: i64,
            press: bool,
            step: &Step,
            host: &HostState,
        ) -> Result<(), String> {
            struct Gate<'a> {
                step: &'a Step,
                host: &'a HostState,
                press: bool,
            }
            extern "C" fn current(context: *const c_void) -> bool {
                // Synchronous and only after the last blocking accessibility
                // query. Never hold the host lock across the target action.
                let gate = unsafe { &*context.cast::<Gate<'_>>() };
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if gate.press {
                        final_press_check(gate.host.inner.as_ref(), |inner| {
                            gate.step.matches(inner)
                        })
                    } else {
                        // The preparation pass still has a full recheck ahead.
                        gate.step.current(gate.host).is_ok()
                    }
                }))
                .unwrap_or(false)
            }
            let guard = Gate { step, host, press };
            target_result(unsafe {
                eaclip_queue_execute(
                    self.0,
                    version,
                    press,
                    current,
                    std::ptr::from_ref(&guard).cast(),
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
        fn matches(&self, inner: &HostInner) -> bool {
            Instant::now() < self.deadline
                && inner.fifo_generation == self.generation
                && inner.macos_fifo.current.as_ref().is_some_and(|q| {
                    q.token == self.token
                        && q.busy
                        && q.head(inner.fifo.as_deref().unwrap_or_default()) == Some(&self.entry)
                })
        }
        fn current(&self, host: &HostState) -> Result<(), String> {
            if !self.matches(&host.inner.lock()) {
                return Err(RETIRED.into());
            }
            Ok(())
        }
        fn load(&self, host: &HostState) -> Result<ClipRecord, String> {
            let item = host
                .store()
                .lock()
                .get_clip(&self.entry.id)
                .map_err(|_| CHANGED)?;
            self.entry.check(&item)?;
            crate::clipboard_payload::require_output_projection(&item)?;
            Ok(item)
        }

        fn prepare(
            &self,
            host: &HostState,
            item: &ClipRecord,
        ) -> Result<PreparedClipboard, String> {
            let (paths, opts) = {
                let inner = host.inner.lock();
                (
                    inner.paths.clone(),
                    paste_options_from_config(&inner.config),
                )
            };
            if item.kind == ClipKind::ImageClipItem {
                let path = Path::new(item.image_path.as_deref().ok_or(CHANGED)?);
                if !path.starts_with(&paths.image_library)
                    || !paths.is_allowed_image_content_file(path)
                {
                    return Err(CHANGED.into());
                }
                let bytes = macos_local_paths::read_local_image(
                    path,
                    crate::clipboard_sync::MAX_IMAGE_BYTES as u64,
                )
                .ok_or("请确认受管图片仍可访问且未超过 32 MiB。")?;
                if !crate::model::sha256_hex(&bytes).eq_ignore_ascii_case(&item.content_hash) {
                    return Err(CHANGED.into());
                }
                return prepare_fifo_image(bytes);
            }
            crate::paste::prepare_copy_record(item, &opts)
        }

        fn deliver(
            &self,
            host: &HostState,
            target: Option<MacPasteTarget>,
            received: Instant,
            published: &mut Option<i64>,
        ) -> Result<(), String> {
            self.current(host)?;
            if received.elapsed() > Duration::from_millis(300) {
                return Err(RETIRED.into());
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
            let prepared = self.prepare(host, &item)?;
            let _write = host.clipboard_operation.try_lock().ok_or(BUSY)?;
            let verify = || -> Result<(), String> {
                self.current(host)?;
                for (path, handle) in item.file_paths.iter().zip(&handles) {
                    macos_local_paths::verify_pin(path, handle).map_err(|_| CHANGED)?;
                }
                self.load(host)?;
                self.current(host)
            };
            let version = prepared.write_macos_fifo(self.board, || {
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
            if !host.fifo_mark_pasted(&self.entry.id, self.generation) {
                return Err(RETIRED.into());
            }
            Ok(())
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
                return Err("请重新选择 1 至 50 条历史记录。".into());
            }
            let store = self.store();
            let db = store.lock();
            let mut entries = Vec::with_capacity(ids.len());
            let mut rows = Vec::with_capacity(ids.len());
            for id in ids {
                let item = db.get_clip(&id).map_err(|_| CHANGED)?;
                entries.push(Entry::new(&item)?);
                rows.push(clip_to_dto(&item, None));
            }
            Ok((entries, serde_json::to_value(rows).map_err(|_| CHANGED)?))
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
            if expired || (!status.3 && (version.is_none() || fifo_version() != version)) {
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
            let board = fifo_version().ok_or(RETIRED)?;
            let step = {
                let mut inner = self.inner.lock();
                let until = deadline(&inner).ok_or(RETIRED)?;
                let q = inner.macos_fifo.current.as_ref().ok_or(RETIRED)?;
                if q.token != token || q.busy {
                    return Err(RETIRED.into());
                }
                if q.version != Some(board) || Instant::now() >= until {
                    retire_locked(&mut inner);
                    return Err(RETIRED.into());
                }
                let entry = q
                    .head(inner.fifo.as_deref().unwrap_or_default())
                    .ok_or(CHANGED)?
                    .clone();
                let step = Step {
                    entry,
                    generation: inner.fifo_generation,
                    token,
                    board,
                    deadline: until.min(Instant::now() + Duration::from_secs(10)),
                };
                let state = &mut inner.macos_fifo;
                state
                    .current
                    .as_mut()
                    .ok_or(RETIRED)?
                    .reserve(token, board)?;
                state.changed.notify_one();
                step
            };
            let mut published = None;
            let result = step.deliver(self, target, received, &mut published);
            let mut inner = self.inner.lock();
            if inner.fifo_generation == step.generation {
                if inner.fifo.is_none() {
                    inner.macos_fifo.retire();
                } else if let Some(queue) = inner.macos_fifo.current.as_mut() {
                    queue.release(token, published, result.is_ok());
                    inner.macos_fifo.changed.notify_one();
                }
            }
            result
        }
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
