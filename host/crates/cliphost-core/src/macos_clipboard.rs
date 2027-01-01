//! Per-launch consent. A pause invalidates even queued main-thread reads.
#[path = "macos_clipboard_images.rs"]
mod images;
#[path = "macos_clipboard_payload.rs"]
mod payload;

#[cfg(target_os = "macos")]
pub(crate) enum FavoriteMedia {
    Images(images::Images),
    Files(Vec<String>),
}

pub(super) fn blocked(apps: &[String], blacklist: &str) -> bool {
    if apps.is_empty() || blacklist.trim().is_empty() {
        return false;
    }
    super::split_process_names(blacklist).iter().any(|rule| {
        let rule = rule.trim();
        // Previously the process picker could save a Windows-style .exe
        // suffix. Accept those rules without truncating a real bundle ID.
        let legacy = super::strip_exe(rule);
        apps.iter().any(|value| {
            let name = value.trim();
            !name.is_empty()
                && [rule, &legacy].iter().any(|candidate| {
                    candidate.eq_ignore_ascii_case(name)
                        || (candidate.len() == name.len() + 4
                            && candidate.as_bytes()[..name.len()]
                                .eq_ignore_ascii_case(name.as_bytes())
                            && candidate.as_bytes()[name.len()..].eq_ignore_ascii_case(b".app"))
                })
        })
    })
}

#[derive(Default)]
struct Monitor {
    epoch: u64,
    baseline: Option<i64>,
    own_write: Option<i64>,
    #[cfg(target_os = "macos")]
    observed: Option<(i64, Vec<String>)>,
}

impl Monitor {
    fn reset(&mut self, baseline: Option<i64>) {
        self.epoch = self.epoch.wrapping_add(1);
        self.baseline = baseline;
        self.own_write = None;
        #[cfg(target_os = "macos")]
        {
            self.observed = None;
        }
    }

    fn session(&self) -> Option<u64> {
        self.baseline.map(|_| self.epoch)
    }

    fn eligible(&self, session: u64, version: i64) -> bool {
        self.session() == Some(session)
            && self.baseline != Some(version)
            && self.own_write != Some(version)
    }
}

#[cfg(target_os = "macos")]
pub(super) mod native {
    use super::super::{is_headless, ClipboardReadFailure};
    use super::{payload::Payload, Monitor};
    use parking_lot::Mutex;
    use std::ffi::c_void;
    use std::sync::{mpsc, Arc, LazyLock, Weak};
    use std::time::{Duration, Instant};

    static STATE: LazyLock<Mutex<Monitor>> = LazyLock::new(Default::default);
    static BLACKLIST: Mutex<Weak<Mutex<String>>> = Mutex::new(Weak::new());

    // Notify the single history worker only when both the live host switch
    // and the user-granted pasteboard session are active. Re-enabling must
    // never authorize results started before a pause, even a very short one.
    #[cfg(feature = "fusion")]
    static OCR: LazyLock<tokio::sync::watch::Sender<Option<u64>>> =
        LazyLock::new(|| tokio::sync::watch::channel(None).0);

    #[cfg(feature = "fusion")]
    pub fn macos_history_ocr_sessions() -> tokio::sync::watch::Receiver<Option<u64>> {
        OCR.subscribe()
    }

    #[cfg(feature = "fusion")]
    pub(crate) fn update_macos_history_ocr(on: bool) {
        let state = STATE.lock();
        let active = on
            && state.session().is_some()
            && allowed()
            && std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() != Ok("1");
        publish_ocr_session(&OCR, active);
    }

    #[cfg(feature = "fusion")]
    pub(super) fn publish_ocr_session(
        sender: &tokio::sync::watch::Sender<Option<u64>>,
        active: bool,
    ) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        sender.send_if_modified(|current| {
            if current.is_some() == active {
                return false;
            }
            *current = active.then(|| NEXT.fetch_add(1, Ordering::Relaxed));
            true
        });
    }

    #[cfg(feature = "fusion")]
    pub(crate) fn macos_history_ocr_current(epoch: u64) -> bool {
        allowed() && *OCR.borrow() == Some(epoch)
    }

    pub(super) type Sink = unsafe extern "C" fn(*mut c_void, u32, *const u8, usize) -> bool;

    // Synchronous only. The Objective-C frame keeps its NSData alive until
    // this function has copied the selected fields into Rust-owned memory.
    pub(super) unsafe extern "C" fn receive(
        context: *mut c_void,
        field: u32,
        ptr: *const u8,
        len: usize,
    ) -> bool {
        if ptr.is_null() || len == 0 || len > isize::MAX as usize {
            return false;
        }
        let payload = unsafe { &mut *context.cast::<Payload>() };
        payload.accept(field, unsafe { std::slice::from_raw_parts(ptr, len) })
    }

    unsafe extern "C" {
        fn eaclip_clipboard_is_main() -> bool;
        fn eaclip_clipboard_queue(context: *mut c_void, task: extern "C" fn(*mut c_void));
        fn eaclip_clipboard_version(request: *mut c_void, emit: Sink) -> i64;
        fn eaclip_clipboard_frontmost(context: *mut c_void, emit: Sink);
        fn eaclip_clipboard_read(version: i64, context: *mut c_void, emit: Sink) -> i32;
        fn eaclip_favorite_read(scope: u64, version: i64, context: *mut c_void, emit: Sink) -> i32;
        fn eaclip_favorite_current(scope: u64, version: i64) -> bool;
    }

    pub(in crate::clipboard) fn register_blacklist(list: &Arc<Mutex<String>>) {
        *BLACKLIST.lock() = Arc::downgrade(list);
    }

    fn frontmost() -> Payload {
        let mut source = Payload::default();
        unsafe { eaclip_clipboard_frontmost(std::ptr::from_mut(&mut source).cast(), receive) };
        source
    }

    pub(in crate::clipboard) fn observed_app() -> String {
        STATE
            .lock()
            .observed
            .as_ref()
            .and_then(|(_, apps)| apps.first())
            .cloned()
            .unwrap_or_default()
    }

    fn allowed() -> bool {
        !cfg!(test) && !crate::NATIVE_ACCEPTANCE_BUILD && !is_headless()
    }

    pub(in crate::clipboard) fn session() -> Option<u64> {
        if !allowed() {
            return None;
        }
        STATE.lock().session()
    }

    // A notice paste has already been admitted by the interactive worker.
    // The final AX callback must never wait on an in-progress observation.
    #[cfg(not(test))]
    pub(crate) fn macos_try_notice_session() -> Option<u64> {
        STATE.try_lock()?.session()
    }

    pub fn macos_text_monitoring() -> bool {
        session().is_some()
    }

    /// Enable only from an explicit user action on the AppKit main thread.
    /// Check macos_text_monitoring() afterwards: permission may still be pending.
    pub fn set_macos_text_monitoring(enabled: bool) {
        if !enabled || !allowed() {
            let mut state = STATE.lock();
            #[cfg(feature = "fusion")]
            publish_ocr_session(&OCR, false);
            state.reset(None);
        } else if !macos_text_monitoring() && unsafe { eaclip_clipboard_is_main() } {
            let epoch = STATE.lock().epoch;
            let Some(list) = BLACKLIST.lock().upgrade() else {
                return;
            };
            let mut source = frontmost();
            source.blacklist = list.lock().clone();
            let request = if source.blocked() {
                std::ptr::null_mut()
            } else {
                std::ptr::from_mut(&mut source).cast()
            };
            let version = unsafe { eaclip_clipboard_version(request, receive) };
            let mut state = STATE.lock();
            if state.epoch == epoch && version >= 0 && allowed() {
                state.reset(Some(version));
            }
        }
    }

    pub(crate) fn mark_macos_self_write(version: i64) {
        STATE.lock().own_write = Some(version);
    }

    /// Only a test can select a private board. The user's clipboard is never
    /// a fallback when a named board is unavailable.
    pub(crate) struct FavoriteBoard(u64);

    impl FavoriteBoard {
        pub(crate) fn general() -> Option<Self> {
            (allowed() && std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() != Ok("1"))
                .then_some(Self(0))
        }

        #[cfg(test)]
        pub(crate) fn private(scope: u64) -> Self {
            assert_ne!(scope, 0);
            Self(scope)
        }

        pub(crate) fn current(&self, expected: i64) -> bool {
            expected >= 0
                && (self.0 != 0 || Self::general().is_some())
                && unsafe { eaclip_favorite_current(self.0, expected) }
        }

        pub(crate) fn read(
            &self,
            expected: i64,
            blacklist: &str,
        ) -> Result<super::FavoriteMedia, i32> {
            if expected < 0 || (self.0 == 0 && Self::general().is_none()) {
                return Err(-1);
            }
            let mut payload = Payload::default();
            // The current foreground app is usually EaClip. A recorded source
            // is useful only for this exact version, never a previous copy.
            if let Some((version, apps)) = &STATE.lock().observed {
                if self.0 == 0 && *version == expected {
                    payload.apps = apps.clone();
                }
            }
            payload.blacklist = blacklist.to_owned();
            if payload.blocked() {
                return Err(0);
            }
            let status = unsafe {
                eaclip_favorite_read(
                    self.0,
                    expected,
                    std::ptr::from_mut(&mut payload).cast(),
                    receive,
                )
            };
            match status {
                1 => payload.favorite_media().ok_or(0),
                other => Err(other),
            }
        }
    }

    // No state lock crosses an AppKit call. The main queue never waits for the
    // monitor, and an unresponsive main queue cannot block monitor shutdown.
    fn on_main<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        type Job = Box<dyn FnOnce() + Send>;
        extern "C" fn execute(context: *mut c_void) {
            // dispatch_async_f calls us once, with ownership of this boxed job.
            let task = unsafe { Box::from_raw(context.cast::<Job>()) };
            task();
        }
        let epoch = session()?;
        let deadline = Instant::now() + Duration::from_secs(1);
        let guarded = move || (Instant::now() < deadline && session() == Some(epoch)).then(work);
        if unsafe { eaclip_clipboard_is_main() } {
            return guarded();
        }
        let (tx, rx) = mpsc::channel();
        let job: Job = Box::new(move || {
            let _ = tx.send(guarded());
        });
        unsafe { eaclip_clipboard_queue(Box::into_raw(Box::new(job)).cast(), execute) };
        rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .ok()?
    }

    fn version_on_main() -> Option<i64> {
        let version = unsafe { eaclip_clipboard_version(std::ptr::null_mut(), receive) };
        if version < 0 {
            set_macos_text_monitoring(false);
            return None;
        }
        // Freeze the app at the first observation, before debounce or delayed rendering.
        if !STATE
            .lock()
            .observed
            .as_ref()
            .is_some_and(|(seen, _)| *seen == version)
        {
            let source = frontmost();
            STATE.lock().observed = Some((version, source.apps));
        }
        Some(version)
    }

    pub(crate) fn macos_clipboard_version() -> Option<i64> {
        on_main(version_on_main).flatten()
    }

    pub(in crate::clipboard) fn read(
        sequence: Option<u32>,
    ) -> Result<(i64, Option<Payload>), ClipboardReadFailure> {
        let epoch = session().ok_or(ClipboardReadFailure::Unavailable)?;
        let list = BLACKLIST
            .lock()
            .upgrade()
            .ok_or(ClipboardReadFailure::Unavailable)?;
        let blacklist = list.lock().clone();
        let data = on_main(move || {
            let version = version_on_main().ok_or(ClipboardReadFailure::Unavailable)?;
            let current = version as u32;
            if sequence.is_some_and(|expected| expected != current) {
                return Err(ClipboardReadFailure::Changed);
            }
            let mut payload = Payload::default();
            {
                let state = STATE.lock();
                if sequence.is_some() && !state.eligible(epoch, version) {
                    return Ok((version, None));
                }
                if let Some((_, apps)) = &state.observed {
                    payload.apps = apps.clone();
                }
            }
            payload.blacklist = blacklist;
            if payload.blocked() {
                return Ok((version, None));
            }
            let status = unsafe {
                eaclip_clipboard_read(version, std::ptr::from_mut(&mut payload).cast(), receive)
            };
            match status {
                -2 => Err(ClipboardReadFailure::Changed),
                0 => Ok((version, None)),
                1 => Ok((version, Some(payload))),
                _ => {
                    set_macos_text_monitoring(false);
                    Err(ClipboardReadFailure::Unavailable)
                }
            }
        })
        .ok_or(ClipboardReadFailure::Unavailable)??;
        if session() != Some(epoch) {
            return Err(ClipboardReadFailure::Changed);
        }
        Ok(data)
    }
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) fn read_peer_fixture(
    scope: u64,
    version: i64,
    root: &std::path::Path,
) -> (i32, Option<crate::model::ClipRecord>) {
    unsafe extern "C" {
        fn eaclip_clipboard_peer_fixture(
            scope: u64,
            expected: i64,
            context: *mut std::ffi::c_void,
            emit: native::Sink,
        ) -> i32;
    }
    let mut out = payload::Payload::default();
    let status = unsafe {
        eaclip_clipboard_peer_fixture(
            scope,
            version,
            std::ptr::from_mut(&mut out).cast(),
            native::receive,
        )
    };
    let record = if status == 1 {
        out.into_record(root, false, false, "", &|_, _| None)
    } else {
        None
    };
    (status, record)
}

#[cfg(test)]
mod tests {
    use super::payload::Payload;
    use super::*;
    use crate::model::ClipKind;

    #[test]
    fn macos_source_exclusion_keeps_bundle_ids_spaces_and_legacy_rules() {
        let names = [
            "星光 阅读".into(),
            "Reader Pro".into(),
            "com.example.Reader.exe".into(),
        ];
        for rule in [
            "星光 阅读",
            " reader pro.APP ",
            "a，b； READER PRO.exe",
            "com.example.reader.EXE",
        ] {
            assert!(blocked(&names, rule), "{rule}");
        }
        for rule in [
            "",
            "Reader",
            "com.example.Reader",
            "星光",
            "com.example",
            "Reader Pro.app2",
        ] {
            assert!(!blocked(&names, rule), "{rule}");
        }
        assert!(!blocked(&["".into(), " ".into()], ".app"));
    }

    #[test]
    fn macos_payload_checks_aliases_and_text_limits_before_publication() {
        let mut data = Payload::default();
        assert!(data.accept(1, "文本编辑".as_bytes()));
        assert!(data.accept(1, b"TextEdit"));
        assert!(data.accept(1, b"com.apple.TextEdit"));
        for name in ["TextEdit.app", "safari,COM.APPLE.TEXTEDIT", "文本编辑"] {
            data.blacklist = name.into();
            assert!(data.blocked());
        }
        data.blacklist = "other".into();
        assert!(!data.blocked());
        assert!(!data.accept(3, "🦀".repeat(51201).as_bytes()));
        assert!(data.accept(3, "🦀".repeat(51200).as_bytes()));
        assert!(!data.accept(5, b"relative/path"));
        assert!(!data.accept(5, b"/path\0unsafe"));
        let dir = tempfile::tempdir().unwrap();
        let item = data
            .into_record(dir.path(), false, false, "", &|_, _| None)
            .unwrap();
        assert_eq!(item.kind, ClipKind::TextClipItem);
        assert_eq!(item.source_process_name, "文本编辑");
    }

    fn image_sample(format: image::ImageFormat) -> Vec<u8> {
        let sample = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            3,
            2,
            image::Rgb([30, 90, 180]),
        ));
        let mut output = std::io::Cursor::new(Vec::new());
        sample.write_to(&mut output, format).unwrap();
        output.into_inner()
    }

    #[test]
    fn macos_image_validation_keeps_original_png_and_gif_and_decodes_tiff_jpeg() {
        use image::ImageFormat::*;
        let dir = tempfile::tempdir().unwrap();
        for (field, format) in [(6, Png), (7, Tiff), (8, Jpeg), (9, Gif)] {
            let bytes = image_sample(format);
            let mut data = Payload::default();
            assert!(data.accept(field, &bytes));
            let item = data
                .into_record(dir.path(), false, false, "", &|_, _| None)
                .unwrap();
            assert_eq!(item.kind, ClipKind::ImageClipItem);
            let saved = std::fs::read(item.image_path.unwrap()).unwrap();
            if matches!(format, Png | Gif) {
                assert_eq!(saved, bytes);
            } else {
                assert_eq!(image::guess_format(&saved).unwrap(), Png);
            }
            assert_eq!(image::load_from_memory(&saved).unwrap().width(), 3);
        }
        let mut malformed = Payload::default();
        assert!(malformed.accept(7, b"broken TIFF"));
        assert!(malformed
            .into_record(dir.path(), false, false, "", &|_, _| None)
            .is_none());
    }

    #[test]
    fn macos_device_sync_only_stages_one_decoded_static_image() {
        use image::ImageFormat::{Png, Gif, Tiff, Jpeg};
        let dir = tempfile::tempdir().unwrap();
        for (field, format) in [(6, Png), (7, Tiff), (8, Jpeg), (9, Gif)] {
            let mut payload = Payload::default();
            assert!(payload.accept(field, &image_sample(format)));
            let batch = payload.image_batch(dir.path()).unwrap();
            if format == Gif {
                assert!(batch.sync_png.is_none());
            } else {
                assert_eq!(image::guess_format(batch.sync_png.as_ref().unwrap()).unwrap(), Png);
            }
        }
        let mut pair = Payload::default();
        assert!(pair.accept(6, &image_sample(Png)));
        assert!(pair.accept(6, &image_sample(Png)));
        assert!(pair.image_batch(dir.path()).unwrap().sync_png.is_none());
    }

    #[test]
    fn macos_notice_image_batch_uses_one_observation_and_one_fifo_notification() {
        use crate::{clipboard::CaptureHub, store::AppStore};
        use parking_lot::Mutex;
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        let dir = tempfile::tempdir().unwrap();
        let store = Mutex::new(AppStore::open(&dir.path().join("userdata.db")).unwrap());
        let hub = CaptureHub::default();
        let fifo = Arc::new(AtomicUsize::new(0));
        let count = fifo.clone();
        hub.set_on_new_item(move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        let ids = Arc::new(Mutex::new(Vec::new()));
        let captured = ids.clone();
        hub.set_macos_notice_factory(move || {
            let captured = captured.clone();
            Some(Box::new(move |item: &crate::model::ClipRecord| {
                captured.lock().push(item.id.clone())
            }))
        });
        let notification = hub.capture_notifications();
        hub.set_macos_notice_factory(|| panic!("do not reissue after saving"));
        let mut data = Payload::default();
        assert!(data.accept(6, &image_sample(image::ImageFormat::Png)));
        assert!(data.accept(9, &image_sample(image::ImageFormat::Gif)));
        data.image_batch(dir.path()).unwrap().publish(
            &store,
            &hub,
            true,
            &Default::default(),
            notification,
            || true,
            |_| true,
        );
        assert_eq!(fifo.load(Ordering::Relaxed), 1);
        let ids = ids.lock();
        assert_eq!(ids.len(), 2);
        for id in ids.iter() {
            assert!(store.lock().get_clip(id).is_ok());
        }
    }

    #[test]
    fn macos_image_batch_preserves_order_reuses_ids_and_reclaims_duplicates() {
        use crate::{
            clipboard::{CaptureHub, ClipImageDirs},
            store::AppStore,
        };
        use parking_lot::Mutex;
        use std::sync::Arc;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Mutex::new(
            AppStore::open(&dir.path().join("userdata.db")).unwrap(),
        ));
        let hub = CaptureHub::default();
        let events = Arc::new(Mutex::new(Vec::new()));
        let callback_store = store.clone();
        let callback_events = events.clone();
        hub.set_on_captured(move |item| {
            assert!(callback_store
                .try_lock()
                .unwrap()
                .get_clip(&item.id)
                .is_ok());
            callback_events.lock().push(item.id);
        });
        let png = image_sample(image::ImageFormat::Png);
        let gif = image_sample(image::ImageFormat::Gif);
        let submit = |order: &[u32], allow| {
            let mut data = Payload::default();
            assert!(data.accept(1, b"Photos"));
            for &field in order {
                assert!(data.accept(field, if field == 6 { &png } else { &gif }));
            }
            data.image_batch(dir.path()).unwrap().publish(
                &store,
                &hub,
                allow,
                &Default::default(),
                hub.capture_notifications(),
                || true,
                |_| true,
            );
            assert_eq!(hub.drain().len(), 1);
            let result = store.lock().list_clips().unwrap();
            assert_eq!(
                std::fs::read_dir(ClipImageDirs::under(dir.path()).temp)
                    .unwrap()
                    .count(),
                result.len()
            );
            result
        };
        let first = submit(&[6, 9, 6], false);
        assert_eq!(first.len(), 2);
        assert_eq!(first[0].source_process_name, "Photos");
        assert_eq!(first[0].create_time, first[1].create_time);
        assert_eq!((first[0].sub_index, first[1].sub_index), (0, 1));
        assert_eq!(
            std::fs::read(first[0].image_path.as_ref().unwrap()).unwrap(),
            png
        );
        assert_eq!(
            std::fs::read(first[1].image_path.as_ref().unwrap()).unwrap(),
            gif
        );
        assert_eq!(
            events.lock().as_slice(),
            [first[0].id.clone(), first[1].id.clone()]
        );
        let reversed = submit(&[9, 6], false);
        assert_eq!(reversed.len(), 2);
        assert_eq!(reversed[0].id, first[1].id);
        assert_eq!(reversed[1].id, first[0].id);
        assert_eq!(submit(&[6, 6], true).len(), 4);
    }

    #[test]
    fn macos_bad_stale_or_cancelled_image_batch_leaves_no_rows_or_files() {
        use crate::{
            clipboard::{CaptureHub, ClipImageDirs},
            store::AppStore,
        };
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let store = parking_lot::Mutex::new(AppStore::open(&dir.join("userdata.db")).unwrap());
        let hub = CaptureHub::default();
        let png = image_sample(image::ImageFormat::Png);
        let pair = |second: &[u8]| {
            let mut data = Payload::default();
            assert!(data.accept(6, &png));
            data.accept(6, second);
            data
        };
        assert!(pair(b"invalid").image_batch(dir).is_none());
        assert!(pair(&[]).image_batch(dir).is_none());
        let mut over = pair(&png);
        for _ in 2..20 {
            assert!(over.accept(6, &png));
        }
        assert!(!over.accept(6, &png));
        assert!(over.image_batch(dir).is_none());
        let mut blocked = pair(&png);
        blocked.blacklist = "Photos.app".into();
        assert!(!blocked.accept(1, b"Photos"));
        assert!(blocked.image_batch(dir).is_none());
        assert!(!ClipImageDirs::under(dir).temp.exists());
        assert!(pair(&png)
            .into_record(dir, false, false, "", &|_, _| None)
            .is_none());
        // A long-running database operation intervenes after validation.
        // Do not commit the first check's version once the board has changed.
        let checks = std::cell::Cell::new(0);
        let busy = store.lock();
        pair(&png).image_batch(dir).unwrap().publish(
            &store,
            &hub,
            true,
            &Default::default(),
            hub.capture_notifications(),
            || {
                checks.set(checks.get() + 1);
                checks.get() == 1
            },
            |_| true,
        );
        assert_eq!(checks.get(), 2);
        assert!(busy.list_clips().unwrap().is_empty());
        drop(busy);
        for current in [false, true] {
            let checks = std::cell::Cell::new(0);
            pair(&png).image_batch(dir).unwrap().publish(
                &store,
                &hub,
                false,
                &Default::default(),
                hub.capture_notifications(),
                || current,
                |_| {
                    checks.set(checks.get() + 1);
                    checks.get() < 4 // consent revoked immediately before commit
                },
            );
            assert_eq!(checks.get(), if current { 4 } else { 1 });
            assert!(store.lock().list_clips().unwrap().is_empty());
            assert!(store
                .lock()
                .cached_image_identity(&crate::model::sha256_hex(&png))
                .unwrap()
                .is_none());
            assert!(hub.drain().is_empty());
            assert_eq!(
                std::fs::read_dir(ClipImageDirs::under(dir).temp)
                    .unwrap()
                    .count(),
                0
            );
        }
    }

    #[test]
    fn macos_payload_preserves_plain_fallback_and_never_imports_html_resources() {
        let dir = tempfile::tempdir().unwrap();
        let record = |text: &[u8], html: &[u8], rtf: &[u8]| {
            let mut data = Payload::default();
            assert!(data.accept(1, b"WeChat"));
            data.accept(3, text);
            data.accept(4, html);
            data.accept(10, rtf);
            data.into_record(dir.path(), false, false, "", &|_, _| None)
        };
        let path = dir.path().join("private.png");
        std::fs::write(&path, image_sample(image::ImageFormat::Png)).unwrap();
        let html = format!(
            "<b>title</b><img src='{}'>",
            url::Url::from_file_path(path).unwrap()
        );
        let rich = record(b"", html.as_bytes(), b"").unwrap();
        assert_eq!(rich.kind, ClipKind::HtmlClipItem);
        assert_eq!(rich.body_text.as_deref(), Some("title"));
        assert!(!dir.path().join("Image").exists());

        let rtf = br"{\rtf1{\b styled}}";
        let rich = record(b"explicit", b"", rtf).unwrap();
        assert_eq!(rich.body_text.as_deref(), Some("explicit"));
        assert!(rich.html_data.unwrap().contains("<b>styled</b>"));
        let only_rtf = record(b"", b"<style>hidden</style>", rtf).unwrap();
        assert_eq!(only_rtf.body_text.as_deref(), Some("styled"));
        let plain = record(b"safe", b"\xff", b"invalid").unwrap();
        assert_eq!(plain.kind, ClipKind::TextClipItem);
        assert_eq!(plain.body_text.as_deref(), Some("safe"));
        assert!(record(b"", b"", br"{\rtf1{\object private}}").is_none());
        let native = "a\u{2028}b\u{2029}c";
        let rich = record(native.as_bytes(), b"a<br>b<br>c", b"").unwrap();
        assert_eq!(rich.body_text.as_deref(), Some("a\nb\nc"));
        let plain = record(native.as_bytes(), b"", b"").unwrap();
        assert_eq!(plain.body_text.as_deref(), Some(native));
    }

    #[test]
    fn macos_monitor_skips_baseline_and_own_write_but_keeps_next_external_copy() {
        let mut monitor = Monitor::default();
        assert_eq!(monitor.session(), None);
        monitor.reset(Some(10));
        let epoch = monitor.session().unwrap();
        assert!(!monitor.eligible(epoch, 10));
        assert!(monitor.eligible(epoch, 11));
        monitor.own_write = Some(12);
        assert!(!monitor.eligible(epoch, 12));
        assert!(monitor.eligible(epoch, 13));
        monitor.reset(None);
        assert!(!monitor.eligible(epoch, 14));
        monitor.reset(Some(14));
        let resumed = monitor.session().unwrap();
        assert!(!monitor.eligible(epoch, 15));
        assert!(!monitor.eligible(resumed, 14));
        assert!(monitor.eligible(resumed, 15));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_tests_cannot_opt_into_the_general_pasteboard() {
        native::set_macos_text_monitoring(true);
        assert!(!native::macos_text_monitoring());
        assert_eq!(native::macos_clipboard_version(), None);
        assert!(native::read(Some(1)).is_err());
    }

    #[cfg(all(target_os = "macos", feature = "fusion"))]
    #[test]
    fn macos_history_ocr_reissue_invalidates_the_previous_session() {
        let (sender, mut worker) = tokio::sync::watch::channel(None);
        native::publish_ocr_session(&sender, false);
        assert!(!worker.has_changed().unwrap());
        native::publish_ocr_session(&sender, true);
        let first = worker.borrow_and_update().unwrap();
        native::publish_ocr_session(&sender, true);
        assert!(!worker.has_changed().unwrap());
        native::publish_ocr_session(&sender, false);
        assert!(sender.borrow().is_none());
        // Pause and resume may coalesce into one notification.
        native::publish_ocr_session(&sender, true);
        assert_ne!(worker.borrow_and_update().unwrap(), first);
    }

    #[cfg(target_os = "macos")]
    fn fixture(
        mode: u32,
        bytes: &[u8],
        marker: Option<&str>,
        stale: bool,
        blacklist: &str,
    ) -> (i32, Payload) {
        fixture_pair(mode, bytes, &[], marker, stale, blacklist)
    }

    #[cfg(target_os = "macos")]
    fn fixture_pair(
        mode: u32,
        bytes: &[u8],
        second: &[u8],
        marker: Option<&str>,
        stale: bool,
        blacklist: &str,
    ) -> (i32, Payload) {
        use std::ffi::{c_char, CString};
        unsafe extern "C" {
            fn eaclip_clipboard_fixture(
                marker: *const c_char,
                stale: bool,
                mode: u32,
                bytes: *const u8,
                length: usize,
                second: *const u8,
                second_length: usize,
                context: *mut std::ffi::c_void,
                emit: native::Sink,
            ) -> i32;
        }
        let marker = marker.map(|name| CString::new(name).unwrap());
        let mut out = Payload::default();
        out.blacklist = blacklist.to_owned();
        let status = unsafe {
            eaclip_clipboard_fixture(
                marker.as_ref().map_or(std::ptr::null(), |m| m.as_ptr()),
                stale,
                mode,
                bytes.as_ptr(),
                bytes.len(),
                second.as_ptr(),
                second.len(),
                std::ptr::from_mut(&mut out).cast(),
                native::receive,
            )
        };
        (status, out)
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_private_pasteboard_filters_sensitive_stale_and_oversized_text() {
        assert_eq!(fixture(3, &[], None, true, "").0, -2);
        assert_eq!(fixture(2, &[], None, false, "org.example.Editor").0, 0);
        assert_eq!(fixture(10, &[], None, false, "").0, 0);
        assert_eq!(fixture(11, &[], None, false, "").0, 0);
        for marker in [
            "cc.alinko.eaclip.internal",
            "org.nspasteboard.ConcealedType",
            "org.nspasteboard.TransientType",
            "org.nspasteboard.AutoGeneratedType",
            "com.apple.is-remote-clipboard",
            "com.agilebits.onepassword",
        ] {
            assert_eq!(fixture(3, &[], Some(marker), false, "").0, 0, "{marker}");
            assert_eq!(fixture(5, &[], Some(marker), false, "").0, 0, "{marker}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_private_pasteboard_image_items_are_independent_and_files_win_over_previews() {
        use crate::{clipboard::CaptureHub, store::AppStore};
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let png = image_sample(image::ImageFormat::Png);
        let gif = image_sample(image::ImageFormat::Gif);
        let read = |mode, marker, stale| fixture_pair(mode, &png, &gif, marker, stale, "");
        for marker in [
            "org.nspasteboard.ConcealedType",
            "cc.alinko.eaclip.internal",
            "com.apple.is-remote-clipboard",
        ] {
            let (status, data) = read(14, Some(marker), false);
            assert_eq!(status, 0);
            assert!(!data.has_images());
        }
        assert_eq!(read(14, None, true).0, -2);
        let (status, files) = read(15, None, false);
        assert_eq!(status, 1);
        assert!(!files.has_images());
        let item = files
            .into_record(dir, false, false, "", &|_, _| None)
            .unwrap();
        assert_eq!(item.kind, ClipKind::FileClipItem);
        assert_eq!(item.file_paths, ["/tmp/a.png", "/tmp/b.gif"]);
        assert_eq!(read(16, None, false).0, 0);
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 0);

        let (status, data) = read(14, None, false);
        assert_eq!(status, 1);
        let store = parking_lot::Mutex::new(AppStore::open(&dir.join("userdata.db")).unwrap());
        data.image_batch(dir).unwrap().publish(
            &store,
            &CaptureHub::default(),
            false,
            &Default::default(),
            Default::default(),
            || true,
            |_| true,
        );
        let items = store.lock().list_clips().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(
            std::fs::read(items[0].image_path.as_ref().unwrap()).unwrap(),
            png
        );
        assert_eq!(
            std::fs::read(items[1].image_path.as_ref().unwrap()).unwrap(),
            gif
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_rich_cells_private_pasteboard_imports_empty_columns_from_html_only() {
        let root = tempfile::tempdir().unwrap();
        let html = "<table><tr><td></td><td>甲</td><td></td><td>乙</td><td></td></tr></table>";
        let (status, payload) = fixture(12, html.as_bytes(), None, false, "");
        assert_eq!(status, 1);
        let row = payload.into_record(root.path(), false, false, "", &|_, _| None).unwrap();
        assert_eq!(row.kind, ClipKind::HtmlClipItem);
        assert_eq!(row.body_text.as_deref(), Some("\t甲\t\t乙\t"));
        assert_eq!(crate::clipboard::macos_rich::html_text(row.html_data.as_deref().unwrap()), row.body_text);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_private_pasteboard_rich_only_formats_reach_searchable_history() {
        use crate::clipboard::macos_rich;
        let dir = tempfile::tempdir().unwrap();
        let html = "<b>中文 🦀</b><br>second line";
        let rtf = macos_rich::to_rtf(html).unwrap();
        let utf16: Vec<u8> = format!("\u{feff}{html}")
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        for (mode, bytes) in [
            (12, html.as_bytes()),
            (12, utf16.as_slice()),
            (13, rtf.as_slice()),
        ] {
            assert_eq!(
                fixture(
                    mode,
                    bytes,
                    Some("org.nspasteboard.ConcealedType"),
                    false,
                    ""
                )
                .0,
                0
            );
            assert_eq!(fixture(mode, bytes, None, true, "").0, -2);
            let (status, payload) = fixture(mode, bytes, None, false, "");
            assert_eq!(status, 1);
            let record = payload
                .into_record(dir.path(), false, false, "", &|_, _| None)
                .unwrap();
            assert_eq!(record.kind, ClipKind::HtmlClipItem);
            assert_eq!(
                record.body_text.as_deref(),
                Some("中文 🦀\nsecond line"),
                "format {mode}"
            );
            let stored = record.html_data.unwrap();
            assert_eq!(macos_rich::html_text(&stored), record.body_text);
            // Compare the bold run, not AppKit's choice of HTML tag vs CSS.
            let converted = macos_rich::to_rtf(&stored).unwrap();
            let (_, styled) = macos_rich::from_rtf(&converted).unwrap();
            assert!(
                styled.contains("<b>中文 🦀</b>"),
                "missing bold run for format {mode}: {styled}"
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_private_pasteboard_images_html_and_file_urls_reach_history() {
        use image::ImageFormat::*;
        let dir = tempfile::tempdir().unwrap();
        let record = |mode, bytes: &[u8]| {
            let (status, payload) = fixture(mode, bytes, None, false, "");
            assert_eq!(status, 1, "fixture {mode}");
            payload
                .into_record(dir.path(), false, false, "", &|_, _| None)
                .unwrap()
        };
        for (mode, format) in [(6, Png), (7, Tiff), (8, Jpeg), (9, Gif)] {
            assert_eq!(
                record(mode, &image_sample(format)).kind,
                ClipKind::ImageClipItem
            );
        }
        let html = record(4, &[]);
        assert_eq!(html.kind, ClipKind::HtmlClipItem);
        assert_eq!(html.body_text.as_deref(), Some("中文 🦀\nsecond line"));
        assert!(html.html_data.unwrap().contains("<b>中文 🦀</b>"));
        let files = record(5, &[]);
        assert_eq!(files.kind, ClipKind::FileClipItem);
        assert_eq!(files.file_paths, ["/tmp/first file.txt", "/tmp/中文.txt"]);
        assert_eq!(record(2, &[]).source_process_name, "org.example.Editor");
    }
}
