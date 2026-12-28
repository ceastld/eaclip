use super::*;
use std::{
    ffi::OsString,
    fs,
    os::unix::{ffi::OsStringExt, fs::symlink},
};

fn fixture(favorites: bool) -> (tempfile::TempDir, HostState) {
    crate::clipboard::force_headless(true);
    // /var in the default macOS temp path may be a symlink.
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .join(".tmp");
    fs::create_dir_all(&base).unwrap();
    let root = tempfile::tempdir_in(base).unwrap();
    let host = HostState::open(AppPaths::from_data_root(root.path().join("data")), 29065).unwrap();
    {
        let mut inner = host.inner.lock();
        inner.host_hwnd = 101;
        inner.window_runtime_ready = true;
        inner.window_visible = true;
        inner.clipboard_web_view_ready = true;
        inner.ui.clipboard_route = if favorites {
            "/favorites?type=all"
        } else {
            "/clipboard"
        }
        .into();
    }
    host.set_clipboard_ui_runner(|_| panic!("a drop must not read or write the system clipboard"));
    host.set_shell_open_runner(|_| panic!("a drop must not open a file"));
    (root, host)
}

fn batch(root: &Path) -> [PathBuf; 2] {
    let dir = root.join("目录.app");
    let file = root.join("原图 #1.png");
    fs::create_dir(&dir).unwrap();
    // Not a valid image. The drop must store the original path without decoding.
    fs::write(&file, b"reference only").unwrap();
    [dir, file]
}

#[test]
fn macos_finder_drop_history_preserves_order_and_only_stores_references() {
    let (root, host) = fixture(false);
    let paths = batch(root.path());
    assert!(
        host.prepare_macos_finder_drop(&paths, None).is_err(),
        "headless entry must be closed"
    );
    assert!(FinderDrop::capture(&host, &paths, Some((None, "revision".into()))).is_err());
    for selected in [&paths[..], &paths[1..]] {
        let result = FinderDrop::capture(&host, selected, None)
            .unwrap()
            .save(&host, || {})
            .unwrap();
        assert_eq!(result["count"], 1);
        let row = host
            .store()
            .lock()
            .get_clip(result["createdIds"][0].as_str().unwrap())
            .unwrap();
        assert_eq!(row.kind, ClipKind::FileClipItem);
        assert!(row.image_path.is_none());
        let expected: Vec<_> = selected
            .iter()
            .map(|p| p.to_str().unwrap().to_owned())
            .collect();
        assert_eq!(row.file_paths, expected);
        assert_eq!(row.content_hash, crate::model::hash_files(&expected));
    }
}

#[test]
fn macos_finder_drop_favorites_bind_parent_and_revision() {
    let (root, host) = fixture(true);
    let paths = batch(root.path());
    let folder = host.favor_folder_create(&json!({"title":"here"})).unwrap();
    let id = folder["id"].as_str().unwrap();
    let destination = Some((Some(id.to_owned()), host.favorite_drag_revision().unwrap()));
    assert!(FinderDrop::capture(&host, &paths, None).is_err());
    let stale = FinderDrop::capture(&host, &paths, destination.clone()).unwrap();
    let saved = FinderDrop::capture(&host, &paths, destination)
        .unwrap()
        .save(&host, || {})
        .unwrap();
    assert_eq!(saved["count"], 2);
    assert!(stale.save(&host, || {}).is_err());
    let store = host.store();
    let db = store.lock();
    let parent = db.get_favor(id).unwrap();
    assert_eq!(json!(parent.children), saved["createdIds"]);
    for (child, path) in parent.children.iter().zip(paths) {
        let item = db.get_favor(child).unwrap();
        assert_eq!(item.parent_id.as_deref(), Some(id));
        assert_eq!(item.kind, ClipKind::FileClipItem);
        assert_eq!(item.file_paths, [path.to_str().unwrap()]);
        assert!(item.image_path.is_none());
    }
}

#[test]
fn macos_finder_drop_rejects_incomplete_links_and_unrepresentable_names() {
    let (root, host) = fixture(false);
    let [dir, file] = batch(root.path());
    let link = root.path().join("alias");
    symlink(&dir, &link).unwrap();
    assert!(FinderDrop::capture(&host, &[], None).is_err());
    assert!(FinderDrop::capture(&host, &vec![file.clone(); 51], None).is_err());
    for bad in [
        file.clone(),
        link,
        root.path().join("missing"),
        root.path().join("CloudStorage/private"),
        root.path().join("目录.app/../原图 #1.png"),
        root.path().join("原图 #1.png/."),
        root.path().join("原图 #1.png/"),
        PathBuf::from("https://example.invalid"),
        PathBuf::from(format!("file://{}", file.display())),
        root.path().join(OsString::from_vec(vec![0xff])),
    ] {
        assert!(FinderDrop::capture(&host, &[file.clone(), bad], None)
            .and_then(|drop| drop.save(&host, || panic!("must reject before inserting")))
            .is_err());
    }
    assert!(host.store().lock().list_clips().unwrap().is_empty());
}

#[test]
fn macos_finder_drop_rolls_back_replacements_and_retired_list_tickets() {
    for favorite in [false, true] {
        let (root, host) = fixture(favorite);
        let paths = batch(root.path());
        let destination = favorite.then(|| (None, host.favorite_drag_revision().unwrap()));
        let retired = FinderDrop::capture(&host, &paths, destination.clone()).unwrap();
        assert!(retired
            .save(&host, || host.retire_native_clipboard_list_input())
            .is_err());
        let replaced = FinderDrop::capture(&host, &paths, destination.clone()).unwrap();
        assert!(replaced
            .save(&host, || {
                fs::remove_file(&paths[1]).unwrap();
                fs::write(&paths[1], b"replacement").unwrap();
            })
            .is_err());
        assert!(host.store().lock().list_clips().unwrap().is_empty());
        if let Some((_, baseline)) = destination {
            assert_eq!(host.favorite_drag_revision().unwrap(), baseline);
        }
    }
}
