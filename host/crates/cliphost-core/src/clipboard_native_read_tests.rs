// Native cases are explicitly ignored: they must create their own non-visible
// window station before any clipboard access, or fail closed. No WinSta0 fallback.
use super::*;
use std::{cell::RefCell, sync::{Arc, atomic::{AtomicUsize, Ordering}, mpsc}, time::Instant};
use windows::{core::{HSTRING, w}, Win32::{Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::{DataExchange::{EmptyClipboard, OpenClipboard, SetClipboardData}, LibraryLoader::GetModuleHandleW,
        Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE}},
    UI::WindowsAndMessaging::*}};

#[path = "clipboard_private_station_test.rs"]
mod private_station;

thread_local! { static DECODE_PROBE: RefCell<Option<Box<dyn Fn()>>> = RefCell::new(None); }
pub(super) fn before_decode() { DECODE_PROBE.with(|probe| { if let Some(probe) = probe.borrow().as_ref() { probe(); } }); }

#[test]
fn clipboard_privacy_targets_are_independent_and_never_enable_collection() {
    let both = CaptureTargets { history: true, upload: true };
    for history in [false, true] {
        for upload in [false, true] {
            let requested = CaptureTargets { history, upload };
            assert_eq!(requested.restrict(true, |_| panic!("global exclusion must win")), CaptureTargets::default());
            assert_eq!(requested.restrict(false, |name| {
                match name {
                    "CanIncludeInClipboardHistory" => assert!(history),
                    "CanUploadToCloudClipboard" => assert!(upload),
                    _ => panic!("unexpected format {name}"),
                }
                true
            }), requested);
            assert_eq!(both.restrict(false, |name| match name {
                "CanIncludeInClipboardHistory" => history,
                "CanUploadToCloudClipboard" => upload,
                _ => panic!("unexpected format {name}"),
            }), requested);
        }
    }
}

#[test]
fn clipboard_privacy_reads_only_the_leading_dword_from_owned_memory() {
    use windows::Win32::Foundation::GlobalFree;
    assert_eq!(permission_value(HANDLE::default()), None);
    for value in [0u32, 1, 2, u32::MAX] {
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, 64).unwrap();
            let pointer = GlobalLock(memory);
            assert!(!pointer.is_null());
            std::ptr::write_bytes(pointer.cast::<u8>(), 0xff, 64);
            pointer.cast::<u32>().write_unaligned(value.to_le());
            let _ = GlobalUnlock(memory);
            let read = permission_value(HANDLE(memory.0));
            let _ = GlobalFree(memory);
            assert_eq!(read, Some(value));
        }
    }
}

#[test]
fn clipboard_privacy_blocked_upload_only_forwards_an_empty_invalidation() {
    let hub = CaptureHub::default();
    let count = Arc::new(AtomicUsize::new(0));
    let received = count.clone();
    hub.set_on_raw_snapshot(move |seq, snapshot| {
        assert_eq!(seq, 42);
        assert!(snapshot.exclude_monitor);
        assert!(snapshot.sync_origin.is_none() && snapshot.text.is_none() && snapshot.html.is_none());
        assert!(snapshot.png.is_none() && snapshot.files.is_empty());
        received.fetch_add(1, Ordering::SeqCst);
    });
    for history in [false, true] {
        let blocked = CaptureTargets { history, upload: false };
        assert!(blocked.upload_observer(42, Some(&hub)).is_none());
        let permitted = CaptureTargets { history, upload: true };
        assert!(permitted.upload_observer(43, Some(&hub)).is_some());
    }
    assert_eq!(count.load(Ordering::SeqCst), 2);
}

#[test]
#[ignore = "requires create-only non-visible private window station; never accesses WinSta0 clipboard"]
fn clipboard_privacy_private_station_history_and_upload() {
    assert_eq!(std::env::var("CLIPHOST_RUN_PRIVATE_CLIPBOARD_TESTS").as_deref(), Ok("1"));
    let station = private_station::PrivateStation::create().expect("Private clipboard required");
    station.verify_current().unwrap();
    struct ReaderCleanup;
    impl Drop for ReaderCleanup { fn drop(&mut self) { release_reader_window(); } }
    let _cleanup = ReaderCleanup;
    let dir = tempfile::tempdir_in(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.tmp")).unwrap();
    let hwnd = reader_window().unwrap();
    let raw = Arc::new(std::sync::Mutex::new(Vec::new()));
    let received = raw.clone();
    let hub = CaptureHub::default();
    hub.set_raw_enabled(true);
    hub.set_on_raw_snapshot(move |seq, snapshot| {
        received.lock().unwrap().push((seq, snapshot.clone()));
    });
    let text = "private station only";
    let bytes = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<_>>();
    for (history, upload, excluded, expect_history, expect_upload) in [
        (None, None, false, true, true),
        (Some(0u32), Some(1u32), false, false, true),
        (Some(1), Some(0), false, true, false),
        (Some(0), Some(0), false, false, false),
        (Some(1), Some(1), false, true, true),
        (Some(2), None, false, false, true),
        (None, Some(2), false, true, false),
        (Some(1), Some(1), true, false, false),
    ] {
        station.verify_current().unwrap();
        unsafe {
            OpenClipboard(hwnd).unwrap();
            let _close = Close::new(None);
            EmptyClipboard().unwrap();
            publish(CF_UNICODETEXT, &bytes);
            for (name, value) in [
                ("CanIncludeInClipboardHistory", history),
                ("CanUploadToCloudClipboard", upload),
                (FMT_EXCLUDE, excluded.then_some(0)),
            ] {
                if let Some(value) = value {
                    let format = windows::Win32::System::DataExchange::RegisterClipboardFormatW(&HSTRING::from(name));
                    assert_ne!(format, 0);
                    publish(format, &value.to_le_bytes());
                }
            }
        }
        let flags = (history, upload, excluded);
        for collect_history in [true, false] {
            let (seq, record) = capture(dir.path(), "fixture.exe", true, false, "", &|_, _| None,
                None, Some(&hub), collect_history).unwrap();
            assert_eq!(record.and_then(|item| item.body_text).as_deref(),
                (collect_history && expect_history).then_some(text), "history {flags:?}");
            let mut received = raw.lock().unwrap();
            assert_eq!(received.len(), 1);
            let (observed, snapshot) = received.pop().unwrap();
            assert_eq!(observed, seq);
            assert_eq!(snapshot.exclude_monitor, !expect_upload, "upload {flags:?}");
            assert_eq!(snapshot.text.as_deref(), expect_upload.then_some(text), "payload {flags:?}");
            assert!(snapshot.sync_origin.is_none());
        }
        // An explicit local paste is independent of automatic collection.
        assert_eq!(lan_paste().unwrap().text.as_deref(), Some(text));
    }
}

#[test]
#[ignore = "requires create-only non-visible private window station; never accesses WinSta0 clipboard"]
fn clipboard_read_safety_private_station_native_capture() {
    assert_eq!(std::env::var("CLIPHOST_RUN_PRIVATE_CLIPBOARD_TESTS").as_deref(), Ok("1"), "Explicit isolated fixture authorization is required");
    let station = private_station::PrivateStation::create().expect("Private clipboard unavailable; refusing any clipboard access");
    // Destroy this test thread's TLS window before restoring its original
    // desktop, including on assertion failure. Production TLS drops on its owner.
    struct ReaderCleanup;
    impl Drop for ReaderCleanup { fn drop(&mut self) { release_reader_window(); } }
    let _reader_cleanup = ReaderCleanup;
    let fixture_root = std::env::var_os("CLIPHOST_PRIVATE_CLIPBOARD_TEST_ROOT").map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.tmp/rust-clipboard-lock-tests/native"));
    assert!(fixture_root.is_absolute() && fixture_root.components().any(|part| part.as_os_str() == ".tmp"),
        "Native fixture output must remain in an explicit repository .tmp directory");
    std::fs::create_dir_all(&fixture_root).unwrap();
    let owner = Owner::start(station.desktop, false);
    let started = Instant::now();
    let result = capture(&fixture_root, "owned-fixture.exe", true, false, "", &|_, _| None, None, None, true).unwrap();
    let lazy_ms = started.elapsed().as_millis();
    assert_eq!(result.1.unwrap().body_text.as_deref(), Some("owned fixture text"));
    assert_eq!(owner.rendered.load(Ordering::SeqCst), 0, "A completed text capture requested the unrelated delayed DIB");
    assert!(lazy_ms < 1000);
    assert_parallel_readers_exclude_each_other(station.desktop);

    // Negative control reproduces the former eager read: even after text is
    // available, GetClipboardData(DIB) synchronously asks the owner's UI thread.
    let started = Instant::now();
    open_clipboard_retry().unwrap();
    let close = Close::new(Some(CF_DIB));
    let bytes = unsafe { GetClipboardData(CF_DIB).ok().and_then(lock_bytes) }.unwrap();
    let negative_ms = started.elapsed().as_millis();
    assert!(negative_ms >= 10_000 && owner.rendered.load(Ordering::SeqCst) > 0);

    let old_probe = Arc::new(AtomicUsize::new(0));
    install_decode_probe(station.desktop, old_probe.clone());
    assert!(decode_image(bytes, dib_to_png).is_some());
    assert_eq!(old_probe.load(Ordering::SeqCst), 0, "Negative control unexpectedly released the clipboard before encoding");
    drop(close);
    let fixed_probe = Arc::new(AtomicUsize::new(0));
    install_decode_probe(station.desktop, fixed_probe.clone());
    assert!(Session::new(false, None).image_once().unwrap().0.is_some());
    assert!(fixed_probe.load(Ordering::SeqCst) > 0, "Production image decoding still held the clipboard open");
    DECODE_PROBE.with(|probe| *probe.borrow_mut() = None);
    let raw = Arc::new(std::sync::Mutex::new(None));
    let hub = CaptureHub::default();
    hub.set_raw_enabled(true);
    let received = raw.clone();
    hub.set_on_raw_snapshot(move |_, snapshot| {
        *received.lock().unwrap() = Some((snapshot.text.clone(), snapshot.png.is_some()));
    });
    let captured = capture(&fixture_root, "owned-fixture.exe", true, false, "", &|_, _| None, None, Some(&hub), true).unwrap();
    assert_eq!(captured.1.unwrap().kind, ClipKind::TextClipItem);
    assert_eq!(*raw.lock().unwrap(), Some((Some("owned fixture text".into()), true)),
        "History's earlier text selection suppressed the image required by raw sync");
    drop(owner);

    // Exercise the real IM order (40123), rather than mistaking a generic
    // text-first result for proof that a required WeCom image read was skipped.
    let image_owner = Owner::start_image_with_delayed_text(station.desktop);
    let started = Instant::now();
    let captured = capture(&fixture_root, "wxwork.exe", true, false, "", &|_, _| None, None, None, true).unwrap();
    let im_image_ms = started.elapsed().as_millis();
    assert_eq!(captured.1.unwrap().kind, ClipKind::ImageClipItem);
    assert_eq!(image_owner.rendered.load(Ordering::SeqCst), 0,
        "Successful IM image capture requested an unrelated delayed HTML or Unicode payload");
    assert!(im_image_ms < 1000);
    drop(image_owner);

    let excluded = Owner::start(station.desktop, true);
    assert!(capture(&fixture_root, "owned-fixture.exe", true, false, "", &|_, _| None, None, None, true).unwrap().1.is_none());
    assert_eq!(excluded.rendered.load(Ordering::SeqCst), 0, "An excluded copy triggered delayed content rendering");
    std::fs::write(fixture_root.join("result.json"), serde_json::to_vec_pretty(&serde_json::json!({
        "privateStation":station.name,"lazyCaptureMs":lazy_ms,"negativeEagerReadMs":negative_ms,
        "negativeEncodingClipboardAvailable":false,"fixedEncodingClipboardAvailable":true,"excludedRenderRequests":0,
        "rawSyncImagePreservedWithTextHistory":true,"distinctReaderWindowsExcludeParallelRead":true,
        "imImageFirstCaptureMs":im_image_ms,"imImageFirstUnrelatedRenderRequests":0,
    })).unwrap()).unwrap();
}

#[test]
fn registered_png_and_v5_profiles_survive_owned_windows_memory() {
    use crate::clipboard::dib_tests::{v5, with_profile};
    use image::ImageDecoder;
    use windows::Win32::Foundation::GlobalFree;

    // Only use memory allocated by the test. No clipboard access.
    fn copied(bytes: &[u8]) -> Vec<u8> {
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len() + 19).unwrap();
            let pointer = GlobalLock(memory);
            assert!(!pointer.is_null());
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), pointer.cast(), bytes.len());
            std::ptr::write_bytes(pointer.cast::<u8>().add(bytes.len()), 0xFB, 19);
            let _ = GlobalUnlock(memory);
            let result = lock_bytes(HANDLE(memory.0));
            let _ = GlobalFree(memory);
            result.unwrap()
        }
    }

    let icc = moxcms::ColorProfile::new_display_p3().encode().unwrap();
    let dib = with_profile(v5(1, 1, 0, &[9, 8, 7, 255], false), 0x4D42_4544, &icc);
    let encoded = dibv5_to_png(copied(&dib)).unwrap();
    let mut decoder = image::codecs::png::PngDecoder::new(std::io::Cursor::new(&encoded)).unwrap();
    assert_eq!(decoder.icc_profile().unwrap().as_deref(), Some(icc.as_slice()));
    let png = dib_png::registered(copied(&encoded)).unwrap();
    assert_eq!(png, encoded);
    let dir = tempfile::tempdir().unwrap();
    let item = item_from_snapshot(ClipboardSnapshot {
        png: Some(png), ..Default::default()
    }, dir.path(), "fixture.exe").unwrap();
    assert_eq!(std::fs::read(item.image_path.unwrap()).unwrap(), encoded);

    for length in [0, 8, 16, 33, encoded.len() - 12, encoded.len() - 1] {
        assert!(dib_png::registered(copied(&encoded[..length])).is_none());
    }
    let mut repeated = encoded.clone();
    repeated.splice(33..33, encoded[8..33].iter().copied());
    assert!(dib_png::registered(copied(&repeated)).is_none());
    let mut invalid = encoded;
    invalid[33..37].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(dib_png::registered(copied(&invalid)).is_none());
}

#[test]
#[ignore = "requires an isolated private window station"]
fn private_station_browser_image_metadata() {
    use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
    assert_eq!(std::env::var("CLIPHOST_RUN_PRIVATE_CLIPBOARD_TESTS").as_deref(), Ok("1"));
    let station = private_station::PrivateStation::create().expect("Private clipboard required");
    station.verify_current().unwrap();
    struct ReaderCleanup;
    impl Drop for ReaderCleanup { fn drop(&mut self) { release_reader_window(); } }
    let _cleanup = ReaderCleanup;
    let hwnd = reader_window().unwrap();
    let source = process_name_and_class(hwnd).0;
    assert!(!source.is_empty());
    let html = crate::cf_html::build_clipboard_html(r#"<img src="https://img.example/p3.jpg"/>"#, None);
    for blocked in [false, true] {
        station.verify_current().unwrap();
        let previous = clipboard_sequence();
        unsafe {
            OpenClipboard(hwnd).unwrap();
            let _close = Close::new(None);
            EmptyClipboard().unwrap();
            publish(RegisterClipboardFormatW(&HSTRING::from(FMT_HTML)), html.as_bytes());
            if blocked {
                publish(RegisterClipboardFormatW(&HSTRING::from("CanUploadToCloudClipboard")), &0u32.to_le_bytes());
            }
        }
        let seq = clipboard_sequence();
        let read = |sequence, source| read_browser_image_url(&mut Session::new(false, Some(sequence)), source);
        assert!(read(previous, &source).is_none());
        assert!(read(seq, "wrong-owner.exe").is_none());
        assert_eq!(read(seq, &source).as_ref().map(url::Url::as_str),
            (!blocked).then_some("https://img.example/p3.jpg"));
        let mut current = seq;
        assert!(browser_image_url(&mut current, &source).is_none(), "own writes must be excluded");
    }
}

#[test]
#[ignore = "requires a private non-interactive window station and an isolated test process"]
fn private_station_color_profile_capture() {
    use crate::clipboard::dib_tests::{v5, with_profile};
    use image::ImageDecoder;

    assert_eq!(std::env::var("CLIPHOST_RUN_PRIVATE_CLIPBOARD_TESTS").as_deref(), Ok("1"));
    let station = private_station::PrivateStation::create().expect("Private clipboard required");
    station.verify_current().unwrap();
    struct ReaderCleanup;
    impl Drop for ReaderCleanup { fn drop(&mut self) { release_reader_window(); } }
    let _cleanup = ReaderCleanup;
    let hwnd = reader_window().unwrap();
    let icc = moxcms::ColorProfile::new_display_p3().encode().unwrap();
    let dib = with_profile(v5(1, 1, 0, &[1, 2, 3, 255], false), 0x4D42_4544, &icc);
    let original = dibv5_to_png(with_profile(
        v5(1, 1, 0xFF00_0000, &[7, 8, 9, 64], false), 0x4D42_4544, &icc,
    )).unwrap();
    let mut padded = original.clone();
    padded.extend_from_slice(&[0xFB; 19]);
    for (registered, expected) in [
        (None, [1, 2, 3, 255]),
        (Some(padded.as_slice()), [7, 8, 9, 64]),
        (Some(&original[..33]), [1, 2, 3, 255]),
    ] {
        let dir = tempfile::tempdir().unwrap();
        station.verify_current().unwrap();
        unsafe {
            OpenClipboard(hwnd).unwrap();
            let _close = Close::new(None);
            EmptyClipboard().unwrap();
            publish(CF_DIBV5, &dib);
            if let Some(bytes) = registered {
                let format = windows::Win32::System::DataExchange::RegisterClipboardFormatW(&HSTRING::from(FMT_PNG));
                assert_ne!(format, 0);
                publish(format, bytes);
            }
        }
        station.verify_current().unwrap();
        let (_, item) = capture(dir.path(), "fixture.exe", true, false, "", &|_, _| None,
            None, None, true).unwrap();
        let saved = std::fs::read(item.unwrap().image_path.unwrap()).unwrap();
        let mut decoder = image::codecs::png::PngDecoder::new(std::io::Cursor::new(&saved)).unwrap();
        assert_eq!(decoder.icc_profile().unwrap().as_deref(), Some(icc.as_slice()));
        assert_eq!(image::load_from_memory(&saved).unwrap().to_rgba8().into_raw(), expected);
        if expected[3] == 64 {
            assert_eq!(saved.len(), original.len(), "clipboard allocation tail was included");
            assert_eq!(saved, original);
        }
    }
}

#[test]
#[ignore = "requires a private window station, never accesses WinSta0 clipboard"]
fn wecom_private_station_temp_image_bypasses_delayed_bitmap_and_pastes_pixels() {
    assert_eq!(std::env::var("CLIPHOST_RUN_PRIVATE_CLIPBOARD_TESTS").as_deref(), Ok("1"));
    let station = private_station::PrivateStation::create().expect("Private clipboard required");
    station.verify_current().unwrap();
    let desktop = station.desktop;
    // Destroy both TLS windows on their own thread before restoring the station.
    thread::spawn(move || {
        private_station::attach(desktop).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("企业微信图片.png");
        let png = bgra32_to_png_opaque(&[10, 20, 30, 255], 1, 1).unwrap();
        std::fs::write(&path, &png).unwrap();
        let owner = Owner::start_payload(desktop, false, false, Some(path.clone()));
        let hub = CaptureHub::default();
        hub.set_raw_enabled(true);
        let observed = Arc::new(AtomicUsize::new(0));
        let notified = observed.clone();
        hub.set_on_raw_snapshot(move |_, snapshot| {
            assert_eq!(snapshot.files.len(), 1);
            notified.fetch_add(1, Ordering::SeqCst);
        });
        let start = Instant::now();
        let (_, item) = capture(dir.path(), "wxwork.exe", true, false, "", &|_, _| None, None, Some(&hub), true).unwrap();
        let elapsed = start.elapsed();
        eprintln!("WeCom capture {elapsed:?}, delayed renders: {}", owner.rendered.load(Ordering::SeqCst));
        assert_eq!(owner.rendered.load(Ordering::SeqCst), 0);
        assert_eq!(observed.load(Ordering::SeqCst), 1);
        assert!(elapsed < Duration::from_secs(1));
        let item = item.unwrap();
        assert_eq!(item.kind, ClipKind::ImageClipItem);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(std::fs::read(item.image_path.as_ref().unwrap()).unwrap(), png);
        drop(owner);

        // Expired cache entries still fall back to real pixels. Do not
        // accidentally accept the text accompanying the image.
        let dib = encode_dib_from_bytes(&png).unwrap();
        unsafe {
            OpenClipboard(reader_window().unwrap()).unwrap();
            let _close = Close::new(None);
            EmptyClipboard().unwrap();
            publish_file_drop(&path);
            publish(CF_DIB, &dib);
            publish(CF_UNICODETEXT, &[65, 0, 0, 0]);
        }
        let (_, fallback) = capture(dir.path(), "wxwork.exe", true, false, "", &|_, _| None, None, None, true).unwrap();
        let fallback = fallback.unwrap();
        assert_eq!(fallback.kind, ClipKind::ImageClipItem);
        let bitmap = image::open(fallback.image_path.unwrap()).unwrap().to_rgba8();
        assert_eq!(bitmap.get_pixel(0, 0).0, [30, 20, 10, 255]);

        let prepared = crate::clipboard_payload::prepare_record_for_process(
            &item, false, false, false, "WXWork.exe",
        ).unwrap();
        std::fs::remove_file(item.image_path.unwrap()).unwrap();
        prepared.write().unwrap();
        let mut session = Session::new(false, None);
        let dib = session.standard(CF_DIB).unwrap().unwrap();
        assert_eq!(&dib[40..44], &[10, 20, 30, 255]);
        assert!(session.registered(FMT_PNG).unwrap().unwrap().starts_with(&png));
        assert!(session.standard(CF_HDROP).unwrap().is_none());
        assert!(session.registered(FMT_QQ).unwrap().is_none());
        assert!(session.copy(Some(CF_BITMAP), || unsafe { GetClipboardData(CF_BITMAP).is_ok() }).unwrap().unwrap());
    }).join().unwrap();
}

fn install_decode_probe(desktop: isize, available: Arc<AtomicUsize>) {
    DECODE_PROBE.with(|probe| *probe.borrow_mut() = Some(Box::new(move || {
        let available = available.clone();
        thread::spawn(move || {
            private_station::attach(desktop).unwrap();
            if unsafe { OpenClipboard(reader_window().unwrap()) }.is_ok() {
                available.fetch_add(1, Ordering::SeqCst);
                unsafe { let _ = CloseClipboard(); }
            }
        }).join().unwrap();
    })));
}

fn assert_parallel_readers_exclude_each_other(desktop: isize) {
    open_clipboard_retry().unwrap();
    let close = Close::new(None);
    let hwnd = reader_window().unwrap();
    assert_eq!(reader_window().unwrap(), hwnd, "Reader HWND changed between opens");
    assert_eq!(unsafe { windows::Win32::System::DataExchange::GetOpenClipboardWindow() }.unwrap(), hwnd);
    let (observed, receive) = mpsc::sync_channel(1);
    let (resume, released) = mpsc::sync_channel(1);
    let worker = thread::spawn(move || {
        private_station::attach(desktop).unwrap();
        let other = reader_window().unwrap();
        let opened = unsafe { OpenClipboard(other) }.is_ok();
        if opened { unsafe { CloseClipboard().unwrap(); } }
        observed.send((other.0 as isize, opened)).unwrap();
        released.recv_timeout(Duration::from_secs(5)).unwrap();
        open_clipboard_retry().unwrap();
        assert_eq!(reader_window().unwrap(), other);
        unsafe { CloseClipboard().unwrap(); }
    });
    let (other, opened) = receive.recv_timeout(Duration::from_secs(5)).unwrap();
    drop(close);
    resume.send(()).unwrap();
    worker.join().unwrap();
    assert_ne!(other, hwnd.0 as isize, "Different reader threads shared a window");
    assert!(!opened, "Parallel reader entered an already open clipboard scope");
}

struct Owner {
    hwnd: isize,
    rendered: Arc<AtomicUsize>,
    worker: Option<thread::JoinHandle<()>>,
}
struct OwnerState { rendered: Arc<AtomicUsize>, image_with_delayed_text: bool }
impl Owner {
    fn start(desktop: isize, exclude: bool) -> Self {
        Self::start_payload(desktop, exclude, false, None)
    }
    fn start_image_with_delayed_text(desktop: isize) -> Self {
        Self::start_payload(desktop, false, true, None)
    }
    fn start_payload(desktop: isize, exclude: bool, image_with_delayed_text: bool, file: Option<PathBuf>) -> Self {
        let rendered = Arc::new(AtomicUsize::new(0));
        let state = OwnerState { rendered: rendered.clone(), image_with_delayed_text };
        let (ready, receive) = mpsc::sync_channel(1);
        let worker = thread::spawn(move || unsafe {
            private_station::attach(desktop).unwrap();
            let state = Box::new(state);
            let class = HSTRING::from(format!("ClipHostDelayedFixture_{}", uuid::Uuid::new_v4().simple()));
            let instance = GetModuleHandleW(None).unwrap();
            let window_class = WNDCLASSW { lpfnWndProc: Some(owner_proc), hInstance: instance.into(), lpszClassName: windows::core::PCWSTR(class.as_ptr()), ..Default::default() };
            assert_ne!(RegisterClassW(&window_class), 0);
            let hwnd = CreateWindowExW(WINDOW_EX_STYLE::default(), &class, w!("owned clipboard fixture"),
                WINDOW_STYLE::default(), 0, 0, 0, 0, HWND_MESSAGE, None, instance, Some((&*state as *const OwnerState).cast())).unwrap();
            let png = image_with_delayed_text.then(|| bgra32_to_png_opaque(&[10, 20, 30, 255], 1, 1).unwrap());
            OpenClipboard(hwnd).unwrap();
            EmptyClipboard().unwrap();
            if let Some(png) = png {
                let format = windows::Win32::System::DataExchange::RegisterClipboardFormatW(&HSTRING::from(FMT_PNG));
                publish(format, &png);
                let html = windows::Win32::System::DataExchange::RegisterClipboardFormatW(&HSTRING::from(FMT_HTML));
                let _ = SetClipboardData(CF_UNICODETEXT, HANDLE::default());
                let _ = SetClipboardData(html, HANDLE::default());
            } else {
                publish(CF_UNICODETEXT, &"owned fixture text".encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<_>>());
                // NULL is the documented delayed-render advertisement (the generated
                // windows Result wrapper sees its NULL return as an error).
                let _ = SetClipboardData(CF_DIB, HANDLE::default());
            }
            if let Some(path) = file {
                publish_file_drop(&path);
            }
            if exclude {
                let format = windows::Win32::System::DataExchange::RegisterClipboardFormatW(&HSTRING::from(FMT_EXCLUDE));
                publish(format, &1u32.to_le_bytes());
            }
            CloseClipboard().unwrap();
            ready.send(hwnd.0 as isize).unwrap();
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).0 > 0 { DispatchMessageW(&message); }
            let _ = UnregisterClassW(&class, instance);
        });
        Self { hwnd: receive.recv_timeout(Duration::from_secs(10)).unwrap(), rendered, worker: Some(worker) }
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        unsafe { let _ = PostMessageW(HWND(self.hwnd as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0)); }
        if let Some(worker) = self.worker.take() { worker.join().unwrap(); }
    }
}
unsafe extern "system" fn owner_proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_NCCREATE {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*(l.0 as *const CREATESTRUCTW)).lpCreateParams as isize);
    }
    match message {
        WM_RENDERFORMAT => {
            let state = &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const OwnerState);
            state.rendered.fetch_add(1, Ordering::SeqCst);
            thread::sleep(Duration::from_secs(11));
            if state.image_with_delayed_text {
                let bytes = if w.0 as u32 == CF_UNICODETEXT {
                    "unneeded delayed text".encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<_>>()
                } else { b"<p>unneeded delayed HTML</p>\0".to_vec() };
                publish(w.0 as u32, &bytes);
                return LRESULT(0);
            }
            let mut dib = vec![0u8; 44];
            dib[0..4].copy_from_slice(&40u32.to_le_bytes());
            dib[4..8].copy_from_slice(&1i32.to_le_bytes());
            dib[8..12].copy_from_slice(&1i32.to_le_bytes());
            dib[12..14].copy_from_slice(&1u16.to_le_bytes());
            dib[14..16].copy_from_slice(&32u16.to_le_bytes());
            publish(w.0 as u32, &dib);
            LRESULT(0)
        }
        WM_CLOSE => { let _ = DestroyWindow(hwnd); LRESULT(0) }
        WM_DESTROY => { PostQuitMessage(0); LRESULT(0) }
        _ => DefWindowProcW(hwnd, message, w, l),
    }
}
unsafe fn publish_file_drop(path: &Path) {
    let mut drop_files = vec![0u8; 20];
    drop_files[..4].copy_from_slice(&20u32.to_le_bytes());
    drop_files[16..20].copy_from_slice(&1u32.to_le_bytes());
    drop_files.extend(path.to_str().unwrap().encode_utf16().chain([0, 0]).flat_map(u16::to_le_bytes));
    publish(CF_HDROP, &drop_files);
}

unsafe fn publish(format: u32, bytes: &[u8]) {
    let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
    let pointer = GlobalLock(memory);
    assert!(!pointer.is_null());
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), pointer.cast(), bytes.len());
    let _ = GlobalUnlock(memory);
    SetClipboardData(format, HANDLE(memory.0)).unwrap();
}
