use super::*;
use std::fs;
#[cfg(target_os = "macos")]
use std::os::unix::fs::{symlink, PermissionsExt};

fn fixture() -> (tempfile::TempDir, HostState) {
    crate::clipboard::force_headless(true);
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .join(".tmp");
    fs::create_dir_all(&base).unwrap();
    let dir = tempfile::tempdir_in(base).unwrap();
    let host = HostState::open(AppPaths::from_data_root(dir.path().join("data")), 29065).unwrap();
    (dir, host)
}

fn formatted_records() -> [ClipRecord; 3] {
    let mut html = ClipRecord::new_text("Hello 你好", "source");
    html.kind = ClipKind::HtmlClipItem;
    html.html_source_url = Some("https://example.org/article".into());
    html.html_data = Some(crate::cf_html::build_clipboard_html(
        "<p><b>Hello</b> <i>你好</i></p>",
        html.html_source_url.as_deref(),
    ));
    let mut link = ClipRecord::new_text("https://example.org/page", "source");
    link.kind = ClipKind::LinkClipItem;
    let mut unsafe_html = ClipRecord::new_text("fallback", "source");
    unsafe_html.kind = ClipKind::HtmlClipItem;
    unsafe_html.html_data = Some("<img src='https://example.org/pic.png'>fallback".into());
    [html, link, unsafe_html]
}

#[test]
fn macos_transfer_native_rich_plan_roundtrips_and_reports_fallbacks() {
    let (dir, host) = fixture();
    let records = formatted_records();
    for clip in &records {
        host.store()
            .lock()
            .insert_favor(&FavorRecord::from_clip(clip, None))
            .unwrap();
    }
    let plan = host.plan_favorites_export(dir.path()).unwrap();
    assert_eq!(
        (
            plan.texts,
            plan.links,
            plan.rich_texts,
            plan.flattened,
            plan.skipped
        ),
        (3, 1, 1, 1, 0)
    );
    let file = plan.path().to_owned();
    assert!(!file.exists());
    host.commit_favorites_transfer(plan, &AtomicBool::new(false))
        .unwrap();
    let (_dest_dir, dest) = fixture();
    let plan = dest.plan_favorites_import(&file).unwrap();
    assert_eq!(
        (plan.texts, plan.links, plan.rich_texts, plan.flattened),
        (3, 1, 1, 0)
    );
    assert!(dest.store().lock().list_favors().unwrap().is_empty());
    dest.commit_favorites_transfer(plan, &AtomicBool::new(false))
        .unwrap();
    let rows = dest.store().lock().list_favors().unwrap();
    assert_eq!(rows.len(), 4);
    let rich = rows
        .iter()
        .find(|r| r.kind == ClipKind::HtmlClipItem)
        .unwrap();
    assert_eq!(rich.html_data, records[0].html_data);
    assert_eq!(rich.html_source_url, records[0].html_source_url);
    assert!(rows
        .iter()
        .any(|r| r.kind == ClipKind::LinkClipItem && r.body_text == records[1].body_text));
    let plain = rows
        .iter()
        .find(|r| r.body_text == records[2].body_text)
        .unwrap();
    assert_eq!(plain.kind, ClipKind::TextClipItem);
    assert!(plain.html_data.is_none() && plain.html_source_url.is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_selected_export_history_keeps_portable_rich_text_and_links() {
    let (dir, host) = fixture();
    let ticket = page(&host, false);
    let _held = host.capture_macos_menu_reveal(ticket.clone()).unwrap();
    let records = formatted_records();
    for item in &records {
        host.store().lock().insert_clip(item, true).unwrap();
    }
    let ids = records.map(|r| r.id);
    let plan = host
        .macos_prepare_selection_export(&ids, false, &ticket)
        .unwrap();
    assert_eq!((plan.rich_texts, plan.links, plan.flattened), (1, 1, 1));
    let bound = plan.with_directory(dir.path()).unwrap();
    let path = host
        .macos_commit_selection_export(bound, dir.path(), &AtomicBool::new(false))
        .unwrap();
    let package = Package::decode(&fs::read(path).unwrap()).unwrap();
    assert_eq!(package.formats(), (1, 1));
    let items = package.materialize(|_| unreachable!()).unwrap();
    assert_eq!(items[1].kind, ClipKind::HtmlClipItem);
    assert_eq!(items[2].kind, ClipKind::LinkClipItem);
    assert_eq!(items[3].kind, ClipKind::TextClipItem);
    assert!(host.store().lock().list_favors().unwrap().is_empty());
}

#[cfg(target_os = "macos")]
fn page(host: &HostState, favorite: bool) -> NativeClipboardActionRequest {
    {
        let mut inner = host.inner.lock();
        inner.host_hwnd = 107;
        inner.window_runtime_ready = true;
        inner.window_visible = true;
        inner.clipboard_web_view_ready = true;
        inner.ui.clipboard_route = if favorite {
            "/favorites?view=all"
        } else {
            "/clipboard"
        }
        .into();
    }
    host.capture_native_clipboard_action(None).unwrap()
}

#[cfg(target_os = "macos")]
#[test]
fn macos_selected_export_history_uses_the_selection_order_without_source_mutation() {
    fn send<T: Send>() {}
    send::<MacSelectionExport>();
    let (dir, host) = fixture();
    let ticket = page(&host, false);
    let _held = host.capture_macos_menu_reveal(ticket.clone()).unwrap();
    let records =
        ["first", "second", "do not export"].map(|s| ClipRecord::new_text(s, "private-source"));
    for record in &records {
        host.store().lock().insert_clip(record, true).unwrap();
    }
    let ids = [records[1].id.clone(), records[0].id.clone()];
    let plan = host
        .macos_prepare_selection_export(&ids, false, &ticket)
        .unwrap();
    assert_eq!((plan.folders, plan.texts, plan.skipped), (0, 2, 0));
    let location = dir.path().join(plan.file_name());
    let bound = plan.with_directory(dir.path()).unwrap();
    assert_eq!(bound.path(), location);
    assert!(!location.exists());
    let path = host
        .macos_commit_selection_export(bound, dir.path(), &AtomicBool::new(false))
        .unwrap();
    assert_eq!(location, path);
    let bytes = fs::read(path).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains("do not export") && !text.contains("private-source"));
    let archive = Package::decode(&bytes).unwrap();
    let rows = archive.materialize(|_| unreachable!()).unwrap();
    let order: Vec<_> = rows[0]
        .children
        .iter()
        .map(|id| {
            rows.iter()
                .find(|r| r.id == *id)
                .unwrap()
                .body_text
                .as_deref()
                .unwrap()
        })
        .collect();
    assert_eq!(order, ["second", "first"]);
    let store = host.store();
    let db = store.lock();
    assert!(db.list_favors().unwrap().is_empty());
    assert_eq!(db.list_clips().unwrap().len(), 3);
    assert_eq!(
        db.get_clip(&ids[0]).unwrap().usage_count,
        records[1].usage_count
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_selected_export_rechecks_page_revision_visibility_and_directory() {
    let (dir, host) = fixture();
    let mut record = ClipRecord::new_text("history", "source");
    host.store().lock().insert_clip(&record, true).unwrap();
    let ids = std::slice::from_ref(&record.id);
    let ticket = page(&host, false);
    let _held = host.capture_macos_menu_reveal(ticket.clone()).unwrap();
    let folder = dir.path().join("output");
    fs::create_dir(&folder).unwrap();
    assert!(host
        .macos_prepare_selection_export(&[], false, &ticket)
        .is_err());
    for len in [2, 51] {
        assert!(host
            .macos_prepare_selection_export(&vec![record.id.clone(); len], false, &ticket)
            .is_err());
    }
    for mode in 0..6 {
        let plan = host
            .macos_prepare_selection_export(ids, false, &ticket)
            .unwrap()
            .with_directory(&folder)
            .unwrap();
        let cancel = AtomicBool::new(false);
        match mode {
            0 => {
                host.inner
                    .lock()
                    .deferred_hidden
                    .lock()
                    .insert(record.id.clone());
            }
            1 => {
                record.body_text = Some("edited".into());
                host.store().lock().save_clip(&record).unwrap();
            }
            2 => {
                fs::rename(&folder, dir.path().join("old")).unwrap();
                fs::create_dir(&folder).unwrap();
            }
            3 => cancel.store(true, Ordering::Release),
            4 => {
                assert!(host
                    .macos_commit_selection_export(plan, dir.path(), &cancel)
                    .is_err());
                continue;
            }
            _ => host.inner.lock().window_visible = false,
        }
        assert!(
            host.macos_commit_selection_export(plan, &folder, &cancel)
                .is_err(),
            "mode {mode}"
        );
        host.inner.lock().deferred_hidden.lock().remove(&record.id);
        assert!(files(&folder).is_empty());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_selected_export_folder_skips_actions_but_never_exports_unselected_siblings() {
    let (dir, host) = fixture();
    seed(&host);
    let rows = host.store().lock().list_favors().unwrap();
    let folder = rows.iter().find(|r| r.is_folder).unwrap();
    let mut action = FavorRecord::from_clip(
        &ClipRecord::new_text("do not run", ""),
        Some(folder.id.clone()),
    );
    action.kind = ClipKind::ActionClipItem;
    host.store().lock().insert_favor(&action).unwrap();
    let ticket = page(&host, true);
    let _held = host.capture_macos_menu_reveal(ticket.clone()).unwrap();
    let ids = std::slice::from_ref(&folder.id);
    assert!(host
        .macos_prepare_selection_export(&[action.id], true, &ticket)
        .is_err());
    let plan = host
        .macos_prepare_selection_export(ids, true, &ticket)
        .unwrap();
    assert_eq!(
        (plan.folders, plan.texts, plan.images, plan.skipped),
        (1, 1, 1, 1)
    );
    let plan = plan.with_directory(dir.path()).unwrap();
    let path = host
        .macos_commit_selection_export(plan, dir.path(), &AtomicBool::new(false))
        .unwrap();
    let bytes = fs::read(path).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains("external") && !text.contains("do not run"));
    assert_eq!(Package::decode(&bytes).unwrap().counts(), (1, 1, 1));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_selected_export_history_images_require_the_original_encoded_bytes() {
    let (dir, host) = fixture();
    let image = seed(&host);
    let ticket = page(&host, false);
    let _held = host.capture_macos_menu_reveal(ticket.clone()).unwrap();
    let mut clip = ClipRecord::new_text("", "fixture");
    clip.kind = ClipKind::ImageClipItem;
    clip.image_path = Some(image.to_str().unwrap().to_owned());
    clip.body_text = None;
    clip.content_hash = crate::model::sha256_hex(&fs::read(&image).unwrap());
    host.store().lock().insert_clip(&clip, true).unwrap();
    let ids = std::slice::from_ref(&clip.id);
    let plan = host
        .macos_prepare_selection_export(ids, false, &ticket)
        .unwrap()
        .with_directory(dir.path())
        .unwrap();
    assert_eq!(plan.images, 1);
    let file = host
        .macos_commit_selection_export(plan, dir.path(), &AtomicBool::new(false))
        .unwrap();
    let bytes = fs::read(file).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("seed.png"));
    let plan = host
        .macos_prepare_selection_export(ids, false, &ticket)
        .unwrap()
        .with_directory(dir.path())
        .unwrap();
    let mut other = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image::RgbaImage::new(3, 1))
        .write_to(&mut other, image::ImageFormat::Png)
        .unwrap();
    fs::write(&image, other.into_inner()).unwrap();
    assert!(host
        .macos_commit_selection_export(plan, dir.path(), &AtomicBool::new(false))
        .is_err());
    assert!(host
        .macos_prepare_selection_export(ids, false, &ticket)
        .is_err());
}

fn seed(host: &HostState) -> PathBuf {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        2,
        3,
        image::Rgba([30, 60, 160, 255]),
    ))
    .write_to(&mut bytes, image::ImageFormat::Png)
    .unwrap();
    let path = host.inner.lock().paths.image_library.join("seed.png");
    fs::write(&path, bytes.into_inner()).unwrap();
    let title = host
        .favor_folder_create(&json!({"title":"原目录"}))
        .unwrap();
    let owner = title["id"].as_str().unwrap().to_owned();
    let db = host.store();
    let text = FavorRecord::from_clip(
        &ClipRecord::new_text("original text", "fixture"),
        Some(owner.clone()),
    );
    db.lock().insert_favor(&text).unwrap();
    let mut image =
        FavorRecord::from_clip(&ClipRecord::new_text("picture", "fixture"), Some(owner));
    image.kind = ClipKind::ImageClipItem;
    image.image_path = Some(path.to_str().unwrap().to_owned());
    image.body_text = None;
    db.lock().insert_favor(&image).unwrap();
    let mut file = FavorRecord::from_clip(&ClipRecord::new_text("external", "fixture"), None);
    file.kind = ClipKind::FileClipItem;
    file.file_paths = vec![path.to_str().unwrap().to_owned()];
    db.lock().insert_favor(&file).unwrap();
    path
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut files = fs::read_dir(dir)
        .unwrap()
        .map(|f| f.unwrap().path())
        .collect::<Vec<_>>();
    files.sort();
    files
}

fn export(host: &HostState, directory: &Path) -> PathBuf {
    let plan = host.plan_favorites_export(directory).unwrap();
    assert!(!plan.is_import());
    assert_eq!(
        (plan.folders, plan.texts, plan.images, plan.skipped),
        (1, 1, 1, 1)
    );
    let file = plan.path().to_owned();
    let size = plan.bytes;
    assert!(!file.exists());
    host.commit_favorites_transfer(plan, &AtomicBool::new(false))
        .unwrap();
    let meta = file.metadata().unwrap();
    assert_eq!(meta.len(), size as u64);
    #[cfg(target_os = "macos")]
    assert_eq!(meta.permissions().mode() & 0o077, 0);
    file
}

#[test]
fn macos_transfer_native_preview_roundtrips_into_a_new_folder_and_notifies_once() {
    fn send<T: Send>() {}
    send::<LocalFavoriteTransfer>();
    let (tmp, source) = fixture();
    let original = seed(&source);
    let file = export(&source, tmp.path());
    let (_dest_root, dest) = fixture();
    let home = dest.inner.lock().paths.image_library.clone();
    let baseline = dest.favorite_drag_revision().unwrap();
    let plan = dest.plan_favorites_import(&file).unwrap();
    assert!(plan.is_import());
    assert_eq!(
        (plan.folders, plan.texts, plan.images, plan.skipped),
        (1, 1, 1, 0)
    );
    assert_eq!(dest.favorite_drag_revision().unwrap(), baseline);
    let _ = dest.drain_push_events();
    dest.commit_favorites_transfer(plan, &AtomicBool::new(false))
        .unwrap();
    let rows = dest.store().lock().list_favors().unwrap();
    assert_eq!(rows.len(), 4);
    let root = rows.iter().find(|r| r.parent_id.is_none()).unwrap();
    assert!(root.is_folder);
    assert_eq!(root.children.len(), 1);
    let folder = rows.iter().find(|r| r.id == root.children[0]).unwrap();
    assert_eq!(folder.name, "原目录");
    assert_eq!(folder.children.len(), 2);
    let image = rows
        .iter()
        .find(|r| r.kind == ClipKind::ImageClipItem)
        .unwrap();
    let path = Path::new(image.image_path.as_deref().unwrap());
    assert!(path.starts_with(&home));
    assert_eq!(fs::read(path).unwrap(), fs::read(original).unwrap());
    assert_eq!(
        dest.drain_push_events()
            .iter()
            .filter(|(key, _)| key == "favoritesChanged")
            .count(),
        1
    );
    assert!(dest.store().lock().list_clips().unwrap().is_empty());
    assert_eq!(source.store().lock().list_favors().unwrap().len(), 4);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_transfer_native_rolls_back_assets_and_rows_on_cancel_or_replacement() {
    let (dir, source) = fixture();
    seed(&source);
    let file = export(&source, dir.path());
    let (_tmp, dest) = fixture();
    let baseline = dest.favorite_drag_revision().unwrap();
    let library = dest.inner.lock().paths.image_library.clone();
    let files_before = files(&library);
    for mode in 0..3 {
        let plan = dest.plan_favorites_import(&file).unwrap();
        let cancelled = AtomicBool::new(false);
        let called = std::cell::Cell::new(false);
        let result = plan.commit(&dest, &cancelled, || {
            called.set(true);
            assert_eq!(files(&library).len(), files_before.len() + 1);
            match mode {
                0 => cancelled.store(true, Ordering::Release),
                1 => {
                    let moved = dir.path().join("moved");
                    fs::rename(&file, &moved).unwrap();
                    fs::copy(&moved, &file).unwrap();
                }
                _ => fs::write(&file, b"changed").unwrap(),
            }
        });
        assert!(called.get() && result.is_err());
        assert_eq!(files(&library), files_before);
        assert_eq!(dest.favorite_drag_revision().unwrap(), baseline);
    }
    assert!(dest.plan_favorites_import(&file).is_err());
}

#[test]
fn macos_transfer_native_never_overwrites_or_publishes_a_changed_snapshot() {
    let (dir, host) = fixture();
    let image = seed(&host);
    let path = dir.path().join("output");
    fs::create_dir(&path).unwrap();
    let plan = host.plan_favorites_export(&path).unwrap();
    let other = plan.path().to_owned();
    let cancelled = AtomicBool::new(false);
    assert!(plan
        .commit(&host, &cancelled, || fs::write(&other, b"keep").unwrap())
        .is_err());
    assert_eq!(fs::read(&other).unwrap(), b"keep");
    let plan = host.plan_favorites_export(&path).unwrap();
    assert!(plan
        .commit(&host, &cancelled, || cancelled
            .store(true, Ordering::Release))
        .is_err());
    let plan = host.plan_favorites_export(&path).unwrap();
    host.favor_folder_create(&json!({"title":"new"})).unwrap();
    assert!(host
        .commit_favorites_transfer(plan, &AtomicBool::new(false))
        .is_err());
    let plan = host.plan_favorites_export(&path).unwrap();
    fs::write(&image, b"replaced").unwrap();
    assert!(host
        .commit_favorites_transfer(plan, &AtomicBool::new(false))
        .is_err());
    assert_eq!(files(&path), [other]);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_transfer_native_rejects_links_wrong_hosts_and_stale_destinations() {
    let (dir, host) = fixture();
    seed(&host);
    let file = export(&host, dir.path());
    let (tmp, other) = fixture();
    let cancel = AtomicBool::new(false);
    let link = tmp.path().join("linked.eaclip-favorites");
    symlink(&file, &link).unwrap();
    assert!(other.plan_favorites_import(&link).is_err());
    let target = tmp.path().join("folder");
    fs::create_dir(&target).unwrap();
    let shortcut = tmp.path().join("alias");
    symlink(&target, &shortcut).unwrap();
    assert!(host.plan_favorites_export(&shortcut).is_err());
    let cloud = tmp.path().join("CloudStorage");
    fs::create_dir(&cloud).unwrap();
    assert!(host.plan_favorites_export(&cloud).is_err());
    let plan = host.plan_favorites_export(&target).unwrap();
    fs::rename(&target, tmp.path().join("previous")).unwrap();
    fs::create_dir(&target).unwrap();
    assert!(host.commit_favorites_transfer(plan, &cancel).is_err());
    assert!(files(&target).is_empty());
    let plan = other.plan_favorites_import(&file).unwrap();
    assert!(host.commit_favorites_transfer(plan, &cancel).is_err());
    let plan = other.plan_favorites_import(&file).unwrap();
    other
        .favor_folder_create(&json!({"title":"another"}))
        .unwrap();
    assert!(other.commit_favorites_transfer(plan, &cancel).is_err());
    assert_eq!(other.store().lock().list_favors().unwrap().len(), 1);
}

#[cfg(windows)]
#[test]
fn windows_transfer_holds_the_preview_and_rolls_back_new_assets_on_cancel() {
    let (dir, source) = fixture();
    seed(&source);
    let file = export(&source, dir.path());
    let (_tmp, dest) = fixture();
    let library = dest.inner.lock().paths.image_library.clone();
    let files_before = files(&library);
    let baseline = dest.favorite_drag_revision().unwrap();
    let plan = dest.plan_favorites_import(&file).unwrap();
    assert!(fs::rename(&file, dir.path().join("replaced")).is_err());
    assert!(fs::write(&file, b"changed").is_err());
    let cancelled = AtomicBool::new(false);
    let result = plan.commit(&dest, &cancelled, || {
        let added = files(&library)
            .into_iter()
            .find(|p| !files_before.contains(p))
            .unwrap();
        assert!(fs::write(added, b"other").is_err());
        cancelled.store(true, Ordering::Release);
    });
    assert!(cancelled.load(Ordering::Acquire) && result.is_err());
    assert_eq!(files(&library), files_before);
    assert_eq!(dest.favorite_drag_revision().unwrap(), baseline);
    fs::write(&file, b"changed").unwrap();
    assert!(dest.plan_favorites_import(&file).is_err());
}

#[cfg(windows)]
#[test]
fn windows_transfer_rejects_extra_links_unmanaged_paths_and_stale_targets() {
    let (dir, source) = fixture();
    let image = seed(&source);
    let preview = source.plan_favorites_export(dir.path()).unwrap();
    let pins = preview.check_source().unwrap();
    assert_eq!(pins.len(), 1);
    assert!(fs::write(&image, b"replacement").is_err());
    drop(pins);
    drop(preview);
    let file = export(&source, dir.path());
    let (other, dest) = fixture();
    let library = source.inner.lock().paths.image_library.clone();
    assert_eq!(asset_path("seed.png", &library).unwrap(), image);
    assert_eq!(
        asset_path(url::Url::from_file_path(&image).unwrap().as_str(), &library).unwrap(),
        image
    );
    for raw in [
        r"..\seed.png",
        r"\\server\share\x",
        "seed.png:stream",
        file.to_str().unwrap(),
    ] {
        assert!(asset_path(raw, &library).is_err());
    }
    let link = other.path().join("linked.eaclip-favorites");
    fs::hard_link(&file, &link).unwrap();
    assert!(dest.plan_favorites_import(&link).is_err());
    fs::remove_file(&link).unwrap();
    let cloud = other.path().join("OneDrive");
    fs::create_dir(&cloud).unwrap();
    assert!(source.plan_favorites_export(&cloud).is_err());
    let plan = dest.plan_favorites_import(&file).unwrap();
    let cancel = AtomicBool::new(false);
    assert!(source.commit_favorites_transfer(plan, &cancel).is_err());
    let plan = dest.plan_favorites_import(&file).unwrap();
    dest.favor_folder_create(&json!({"title":"another"}))
        .unwrap();
    assert!(dest.commit_favorites_transfer(plan, &cancel).is_err());
    assert_eq!(dest.store().lock().list_favors().unwrap().len(), 1);
}
