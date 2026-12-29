use super::*;
use std::fs;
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
    let plan = host.macos_plan_favorites_export(directory).unwrap();
    assert!(!plan.is_import());
    assert_eq!(
        (plan.folders, plan.texts, plan.images, plan.skipped),
        (1, 1, 1, 1)
    );
    let file = plan.path().to_owned();
    let size = plan.bytes;
    assert!(!file.exists());
    host.macos_commit_favorites_transfer(plan, &AtomicBool::new(false))
        .unwrap();
    let meta = file.metadata().unwrap();
    assert_eq!(meta.len(), size as u64);
    assert_eq!(meta.permissions().mode() & 0o077, 0);
    file
}

#[test]
fn macos_transfer_native_preview_roundtrips_into_a_new_folder_and_notifies_once() {
    fn send<T: Send>() {}
    send::<MacFavoriteTransfer>();
    let (tmp, source) = fixture();
    let original = seed(&source);
    let file = export(&source, tmp.path());
    let (_dest_root, dest) = fixture();
    let home = dest.inner.lock().paths.image_library.clone();
    let baseline = dest.favorite_drag_revision().unwrap();
    let plan = dest.macos_plan_favorites_import(&file).unwrap();
    assert!(plan.is_import());
    assert_eq!(
        (plan.folders, plan.texts, plan.images, plan.skipped),
        (1, 1, 1, 0)
    );
    assert_eq!(dest.favorite_drag_revision().unwrap(), baseline);
    let _ = dest.drain_push_events();
    dest.macos_commit_favorites_transfer(plan, &AtomicBool::new(false))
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
        let plan = dest.macos_plan_favorites_import(&file).unwrap();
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
    assert!(dest.macos_plan_favorites_import(&file).is_err());
}

#[test]
fn macos_transfer_native_never_overwrites_or_publishes_a_changed_snapshot() {
    let (dir, host) = fixture();
    let image = seed(&host);
    let path = dir.path().join("output");
    fs::create_dir(&path).unwrap();
    let plan = host.macos_plan_favorites_export(&path).unwrap();
    let other = plan.path().to_owned();
    let cancelled = AtomicBool::new(false);
    assert!(plan
        .commit(&host, &cancelled, || fs::write(&other, b"keep").unwrap())
        .is_err());
    assert_eq!(fs::read(&other).unwrap(), b"keep");
    let plan = host.macos_plan_favorites_export(&path).unwrap();
    assert!(plan
        .commit(&host, &cancelled, || cancelled
            .store(true, Ordering::Release))
        .is_err());
    let plan = host.macos_plan_favorites_export(&path).unwrap();
    host.favor_folder_create(&json!({"title":"new"})).unwrap();
    assert!(host
        .macos_commit_favorites_transfer(plan, &AtomicBool::new(false))
        .is_err());
    let plan = host.macos_plan_favorites_export(&path).unwrap();
    fs::write(&image, b"replaced").unwrap();
    assert!(host
        .macos_commit_favorites_transfer(plan, &AtomicBool::new(false))
        .is_err());
    assert_eq!(files(&path), [other]);
}

#[test]
fn macos_transfer_native_rejects_links_wrong_hosts_and_stale_destinations() {
    let (dir, host) = fixture();
    seed(&host);
    let file = export(&host, dir.path());
    let (tmp, other) = fixture();
    let cancel = AtomicBool::new(false);
    let link = tmp.path().join("linked.eaclip-favorites");
    symlink(&file, &link).unwrap();
    assert!(other.macos_plan_favorites_import(&link).is_err());
    let target = tmp.path().join("folder");
    fs::create_dir(&target).unwrap();
    let shortcut = tmp.path().join("alias");
    symlink(&target, &shortcut).unwrap();
    assert!(host.macos_plan_favorites_export(&shortcut).is_err());
    let cloud = tmp.path().join("CloudStorage");
    fs::create_dir(&cloud).unwrap();
    assert!(host.macos_plan_favorites_export(&cloud).is_err());
    let plan = host.macos_plan_favorites_export(&target).unwrap();
    fs::rename(&target, tmp.path().join("previous")).unwrap();
    fs::create_dir(&target).unwrap();
    assert!(host.macos_commit_favorites_transfer(plan, &cancel).is_err());
    assert!(files(&target).is_empty());
    let plan = other.macos_plan_favorites_import(&file).unwrap();
    assert!(host.macos_commit_favorites_transfer(plan, &cancel).is_err());
    let plan = other.macos_plan_favorites_import(&file).unwrap();
    other
        .favor_folder_create(&json!({"title":"another"}))
        .unwrap();
    assert!(other
        .macos_commit_favorites_transfer(plan, &cancel)
        .is_err());
    assert_eq!(other.store().lock().list_favors().unwrap().len(), 1);
}
