use super::*;
use std::fs;

unsafe extern "C" {
    fn eaclip_favorite_fixture(
        scope: u64,
        first: *const u8,
        first_size: usize,
        second: *const u8,
        second_size: usize,
        files: bool,
        marker: *const c_char,
    ) -> i64;
}

struct Board(u64);

impl Board {
    fn set(&self, first: &[u8], second: &[u8], files: bool, marker: Option<&str>) -> i64 {
        let marker = marker.map(|s| CString::new(s).unwrap());
        let version = unsafe {
            eaclip_favorite_fixture(
                self.0,
                first.as_ptr(),
                first.len(),
                second.as_ptr(),
                second.len(),
                files,
                marker.as_ref().map_or(std::ptr::null(), |m| m.as_ptr()),
            )
        };
        assert!(version >= 0);
        version
    }

    fn prepare(
        &self,
        host: &HostState,
        version: i64,
        parent: Option<&str>,
    ) -> Result<MacClipboardFavorite, String> {
        host.capture_favorite_media(
            FavoriteBoard::private(self.0),
            parent,
            &host.favorite_drag_revision()?,
            version,
            &host.capture_native_clipboard_action(None)?,
        )
    }

    fn checked(
        &self,
        host: &HostState,
        version: i64,
        parent: Option<&str>,
    ) -> Result<MacClipboardFavorite, String> {
        host.macos_check_clipboard_favorite(self.prepare(host, version, parent)?)
    }
}

impl Drop for Board {
    fn drop(&mut self) {
        unsafe {
            eaclip_favorite_fixture(
                self.0,
                std::ptr::null(),
                0,
                std::ptr::null(),
                0,
                false,
                std::ptr::null(),
            );
        }
    }
}

fn fixture() -> (tempfile::TempDir, HostState, Board) {
    crate::clipboard::force_headless(true);
    let parent = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .join(".tmp");
    fs::create_dir_all(&parent).unwrap();
    let root = tempfile::tempdir_in(parent).unwrap();
    let host = HostState::open(AppPaths::from_data_root(root.path().join("data")), 29065).unwrap();
    {
        let mut inner = host.inner.lock();
        inner.host_hwnd = 101;
        inner.window_runtime_ready = true;
        inner.window_visible = true;
        inner.clipboard_web_view_ready = true;
        inner.ui.clipboard_route = "/favorites?view=all".into();
    }
    let scope = rand::random::<u64>().max(1);
    (root, host, Board(scope))
}

fn png(value: u8) -> Vec<u8> {
    let sample = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        3,
        2,
        image::Rgba([value, 90, 180, 199]),
    ));
    let mut data = std::io::Cursor::new(Vec::new());
    sample.write_to(&mut data, image::ImageFormat::Png).unwrap();
    data.into_inner()
}

fn published(host: &HostState) -> Vec<PathBuf> {
    fs::read_dir(&host.inner.lock().paths.image_library)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file())
        .collect()
}

#[test]
fn macos_favorite_clipboard_private_images_preserve_order_without_monitoring() {
    fn assert_send<T: Send>() {}
    assert_send::<MacClipboardFavorite>();
    let (_root, host, board) = fixture();
    let folder = host.favor_folder_create(&json!({"title":"here"})).unwrap();
    let parent = folder["id"].as_str().unwrap();
    let images = [png(1), png(2)];
    let version = board.set(&images[0], &images[1], false, None);
    let raw = board.prepare(&host, version, Some(parent)).unwrap();
    assert!(host.macos_commit_clipboard_favorite(raw).is_err());
    let plan = board.checked(&host, version, Some(parent)).unwrap();
    assert_eq!((plan.kind(), plan.count()), ("image", 2));
    assert!(published(&host).is_empty());
    drop(plan);
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
    assert!(published(&host).is_empty());
    let ready = board.checked(&host, version, Some(parent)).unwrap();
    let saved = host.macos_commit_clipboard_favorite(ready).unwrap();
    assert_eq!(saved["count"], 2);
    assert_eq!(published(&host).len(), 2);
    assert!(!crate::clipboard::macos_text_monitoring());
    let store = host.store();
    let db = store.lock();
    assert!(db.list_clips().unwrap().is_empty());
    let folder = db.get_favor(parent).unwrap();
    assert_eq!(json!(folder.children), saved["createdIds"]);
    for (child, bytes) in folder.children.iter().zip(images) {
        let row = db.get_favor(child).unwrap();
        assert_eq!(row.kind, ClipKind::ImageClipItem);
        assert!(row.source_clip_id.is_none());
        assert_eq!(fs::read(row.image_path.unwrap()).unwrap(), bytes);
    }
}

#[test]
fn macos_favorite_clipboard_private_markers_blacklist_and_partial_batches_fail_closed() {
    let (_root, host, board) = fixture();
    let bytes = png(4);
    let baseline = host.favorite_drag_revision().unwrap();
    assert!(host
        .macos_prepare_clipboard_favorite(
            None,
            &baseline,
            123,
            &host.capture_native_clipboard_action(None).unwrap(),
        )
        .is_err());
    for marker in [
        "org.nspasteboard.ConcealedType",
        "org.nspasteboard.TransientType",
        "org.nspasteboard.AutoGeneratedType",
        "com.apple.is-remote-clipboard",
        "com.agilebits.onepassword",
    ] {
        let version = board.set(&bytes, &bytes, false, Some(marker));
        assert!(board.prepare(&host, version, None).is_err(), "{marker}");
    }
    let version = board.set(&bytes, &bytes, false, Some("org.nspasteboard.source"));
    host.inner.lock().config.black_list = "org.example.Source".into();
    assert!(board.prepare(&host, version, None).is_err());
    let version = board.set(&bytes, b"broken", false, None);
    assert!(board.checked(&host, version, None).is_err());
    assert_eq!(host.favorite_drag_revision().unwrap(), baseline);
    assert!(published(&host).is_empty());
}

#[test]
fn macos_favorite_clipboard_rechecks_version_folder_and_page_before_commit() {
    let (_root, host, board) = fixture();
    let bytes = png(7);
    let baseline = host.favorite_drag_revision().unwrap();
    let previous = board.set(&bytes, &[], false, None);
    let version = board.set(&bytes, &bytes, false, None);
    assert!(board.prepare(&host, previous, None).is_err());
    let plan = board.checked(&host, version, None).unwrap();
    assert!(plan
        .save(&host, || {
            assert_eq!(published(&host).len(), 2);
            board.set(&bytes, &[], false, None);
        })
        .is_err());
    assert_eq!(host.favorite_drag_revision().unwrap(), baseline);
    assert!(published(&host).is_empty());
    let version = board.set(&bytes, &[], false, None);
    let plan = board.checked(&host, version, None).unwrap();
    assert!(plan
        .save(&host, || host.retire_native_clipboard_list_input())
        .is_err());
    assert_eq!(host.favorite_drag_revision().unwrap(), baseline);
    let plan = board.checked(&host, version, None).unwrap();
    host.favor_folder_create(&json!({"title":"another"}))
        .unwrap();
    let revised = host.favorite_drag_revision().unwrap();
    assert_ne!(revised, baseline);
    assert!(host.macos_commit_clipboard_favorite(plan).is_err());
    assert_eq!(host.favorite_drag_revision().unwrap(), revised);
    assert!(published(&host).is_empty());
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[test]
fn macos_favorite_clipboard_private_finder_pins_paths_and_rolls_back_replacements() {
    let (root, host, board) = fixture();
    let file = root.path().join("图片 #1.png");
    let folder = root.path().join("folder");
    fs::write(&file, b"not image data").unwrap();
    fs::create_dir(&folder).unwrap();
    let url = |path: &Path| url::Url::from_file_path(path).unwrap().to_string();
    let version = board.set(url(&file).as_bytes(), url(&folder).as_bytes(), true, None);
    let baseline = host.favorite_drag_revision().unwrap();
    let plan = board.checked(&host, version, None).unwrap();
    assert_eq!((plan.kind(), plan.count()), ("file", 2));
    assert!(plan
        .save(&host, || {
            fs::remove_file(&file).unwrap();
            fs::write(&file, b"replacement").unwrap();
        })
        .is_err());
    assert_eq!(host.favorite_drag_revision().unwrap(), baseline);
    let version = board.set(url(&file).as_bytes(), url(&folder).as_bytes(), true, None);
    let plan = board.checked(&host, version, None).unwrap();
    let result = host.macos_commit_clipboard_favorite(plan).unwrap();
    assert_eq!(result["count"], 2);
    for (id, expected) in result["createdIds"]
        .as_array()
        .unwrap()
        .iter()
        .zip([file, folder])
    {
        let item = host.store().lock().get_favor(id.as_str().unwrap()).unwrap();
        assert_eq!(item.kind, ClipKind::FileClipItem);
        assert_eq!(item.file_paths, [expected.to_str().unwrap()]);
        assert!(item.image_path.is_none());
    }
    assert!(host.store().lock().list_clips().unwrap().is_empty());
    assert!(published(&host).is_empty());
}

#[test]
fn macos_favorite_clipboard_rollback_keeps_replacement_and_rejects_redirected_library() {
    let (root, host, board) = fixture();
    let bytes = png(9);
    let baseline = host.favorite_drag_revision().unwrap();
    let version = board.set(&bytes, &bytes, false, None);
    let plan = board.checked(&host, version, None).unwrap();
    assert!(plan
        .save(&host, || {
            let path = published(&host).pop().unwrap();
            fs::remove_file(&path).unwrap();
            fs::write(path, b"other file").unwrap();
        })
        .is_err());
    let remaining = published(&host);
    assert_eq!(remaining.len(), 1);
    assert_eq!(fs::read(&remaining[0]).unwrap(), b"other file");
    let library = host.inner.lock().paths.image_library.clone();
    let saved = root.path().join("real-library");
    fs::rename(&library, &saved).unwrap();
    std::os::unix::fs::symlink(&saved, &library).unwrap();
    let plan = board.checked(&host, version, None).unwrap();
    assert!(host.macos_commit_clipboard_favorite(plan).is_err());
    assert_eq!(host.favorite_drag_revision().unwrap(), baseline);
    assert_eq!(
        fs::read_dir(saved)
            .unwrap()
            .filter(|item| item.as_ref().unwrap().path().is_file())
            .count(),
        1
    );
}

#[test]
fn macos_favorite_clipboard_rejects_private_or_nonlocal_file_batches_and_retired_pages() {
    let (root, host, board) = fixture();
    let file = root.path().join("ordinary.txt");
    fs::write(&file, b"fixture").unwrap();
    let path = url::Url::from_file_path(&file).unwrap().to_string();
    let version = board.set(
        path.as_bytes(),
        &[],
        true,
        Some("org.nspasteboard.ConcealedType"),
    );
    assert!(board.prepare(&host, version, None).is_err());
    let link = root.path().join("alias.txt");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    for second in [
        url::Url::from_file_path(link).unwrap().to_string(),
        url::Url::from_file_path(root.path().join("CloudStorage/other"))
            .unwrap()
            .to_string(),
        "file://remote/unavailable".to_owned(),
        path.clone(),
    ] {
        let version = board.set(path.as_bytes(), second.as_bytes(), true, None);
        assert!(board.checked(&host, version, None).is_err());
    }
    let version = board.set(path.as_bytes(), &[], true, None);
    let mut plan = board.checked(&host, version, None).unwrap();
    plan.selection.expires = Instant::now();
    assert!(host.macos_commit_clipboard_favorite(plan).is_err());
    let plan = board.checked(&host, version, None).unwrap();
    host.inner.lock().ui.clipboard_route = "/clipboard".into();
    assert!(host.macos_commit_clipboard_favorite(plan).is_err());
    assert!(board.prepare(&host, version, None).is_err());
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}
