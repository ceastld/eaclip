use super::*;
use std::ffi::OsStr;
use std::{fs, os::unix::fs::symlink};

pub(super) fn fixture() -> (tempfile::TempDir, HostState) {
    crate::clipboard::force_headless(true);
    // /var is a symlink and dot directories must fail the real preview policy.
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .join("target");
    fs::create_dir_all(&base).unwrap();
    let root = tempfile::Builder::new()
        .prefix("macos-preview-")
        .tempdir_in(base)
        .unwrap();
    let host = HostState::open(AppPaths::from_data_root(root.path().join("data")), 29065).unwrap();
    host.set_window_runtime_ready(true);
    host.set_clipboard_web_view_ready(true);
    {
        let mut inner = host.inner.lock();
        inner.host_hwnd = 100;
        inner.window_visible = true;
        inner.last_non_host_fg = 42;
    }
    host.set_shell_open_runner(|_| panic!("reveal must not open a shell target"));
    host.set_clipboard_ui_runner(|_| panic!("reveal must not touch the clipboard"));
    (root, host)
}

pub(super) fn path_str(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

pub(super) fn files(host: &HostState, paths: Vec<String>) -> ClipRecord {
    let mut item = ClipRecord::new_text("https://example.invalid/", "finder-test");
    item.kind = ClipKind::FileClipItem;
    item.file_paths = paths;
    host.store().lock().insert_clip(&item, true).unwrap();
    item
}

fn reject(_: Command) -> Result<(), String> {
    panic!("invalid requests must not reach Finder")
}

pub(super) fn favorite_ref(host: &HostState, paths: Vec<String>, parent: Option<&str>) -> String {
    let row = FavorRecord::from_clip(&files(host, paths), parent.map(str::to_owned));
    host.store().lock().insert_favor(&row).unwrap();
    row.id
}

#[test]
fn macos_finder_favorites_select_files_or_open_one_checked_directory() {
    let (root, host) = fixture();
    host.inner.lock().config.mask_sensitive_text = false;
    let folder = root.path().join("项目 # $x");
    let file = folder.join("-a.command");
    fs::create_dir(&folder).unwrap();
    fs::write(&file, "data").unwrap();
    let one = favorite_ref(&host, vec![path_str(&file)], None);
    let directory = favorite_ref(&host, vec![path_str(&folder)], None);
    let many = favorite_ref(&host, vec![path_str(&folder), path_str(&file)], None);
    let library = host.inner.lock().paths.image_library.clone();
    fs::create_dir_all(&library).unwrap();
    let image = library.join("fixture.png");
    fs::write(&image, "metadata only").unwrap();
    let mut saved = FavorRecord::from_clip(&ClipRecord::new_text("", "fixture"), None);
    saved.kind = ClipKind::ImageClipItem;
    saved.image_path = Some(path_str(&image));
    host.store().lock().insert_favor(&saved).unwrap();
    let revision = host.favorite_drag_revision().unwrap();
    let mask = host.macos_finder_epoch().unwrap();
    let request = host.capture_native_reveal().unwrap();
    let origin = |folder_for| FinderOrigin::Favorite(
        &request, FavoriteMenu { revision: &revision, mask, folder_for },
    );
    let select = OsStr::new("-R");
    let bundle = OsStr::new("-b");
    let finder = OsStr::new("com.apple.finder");
    for (id, kind, args) in [
        (&one, None, vec![select, file.as_os_str()]),
        (&one, Some("File"), vec![bundle, finder, folder.as_os_str()]),
        (&directory, None, vec![select, folder.as_os_str()]),
        (&directory, Some("Directory"), vec![bundle, finder, folder.as_os_str()]),
        (&many, None, vec![select, folder.as_os_str(), file.as_os_str()]),
        (&saved.id, None, vec![select, image.as_os_str()]),
        (&saved.id, Some("Image"), vec![bundle, finder, library.as_os_str()]),
    ] {
        let mut called = false;
        host.dispatch_finder(Source::Favorite(id), origin(kind), || {}, |command| {
            called = true;
            assert_eq!(command.get_program(), OsStr::new("/usr/bin/open"));
            assert_eq!(command.get_args().collect::<Vec<_>>(), args);
            Ok(())
        }).unwrap();
        assert!(called);
    }
    for (id, kind) in [(&many, "Directory"), (&one, "Directory"), (&directory, "File"), (&saved.id, "File")] {
        assert!(host.dispatch_finder(Source::Favorite(id), origin(Some(kind)), || {}, reject).is_err());
    }
    assert!(host.macos_reveal_favorite(&one, &revision, mask, None, &request).is_err());
}

#[test]
fn macos_finder_favorites_reject_unsafe_references_and_partial_groups() {
    let (root, host) = fixture();
    host.inner.lock().config.mask_sensitive_text = false;
    let file = root.path().join("item");
    fs::write(&file, "local").unwrap();
    let alias = root.path().join("alias");
    symlink(&file, &alias).unwrap();
    let app = root.path().join("Fixture.APP");
    let inside = app.join("document");
    fs::create_dir(&app).unwrap();
    fs::write(&inside, "private").unwrap();
    let cloud = root.path().join("CloudStorage");
    fs::create_dir(&cloud).unwrap();
    let request = host.capture_native_reveal().unwrap();
    for (paths, folder_for) in [
        (vec![path_str(&file), path_str(&alias)], None),
        (vec![path_str(&file), path_str(&file)], None),
        (vec![path_str(&file), "https://example.invalid".into()], None),
        (vec![path_str(&file), path_str(&root.path().join("missing"))], None),
        (vec![path_str(&cloud)], Some("Directory")),
        (vec![format!("{}/", app.display())], Some("Directory")),
        (vec![path_str(&inside)], Some("File")),
        (vec![format!("file://{}", file.display())], Some("File")),
    ] {
        let id = favorite_ref(&host, paths, None);
        let menu = FavoriteMenu {
            revision: &host.favorite_drag_revision().unwrap(),
            mask: host.macos_finder_epoch().unwrap(),
            folder_for,
        };
        assert!(host.dispatch_finder(
            Source::Favorite(&id), FinderOrigin::Favorite(&request, menu), || {}, reject,
        ).is_err());
    }
}

#[test]
fn macos_finder_favorites_recheck_page_mask_tree_and_file_identity() {
    let (root, host) = fixture();
    host.inner.lock().config.mask_sensitive_text = false;
    let file = root.path().join("item");
    let next = root.path().join("replacement");
    fs::write(&file, "old").unwrap();
    fs::write(&next, "new").unwrap();
    let id = favorite_ref(&host, vec![path_str(&file)], None);
    let revision = host.favorite_drag_revision().unwrap();
    let request = host.capture_native_reveal().unwrap();
    let origin = FinderOrigin::Favorite(&request, FavoriteMenu {
        revision: &revision, mask: host.macos_finder_epoch().unwrap(), folder_for: Some("File"),
    });
    assert!(host.dispatch_finder(Source::Favorite(&id), origin, || {
        fs::rename(&next, &file).unwrap();
    }, reject).is_err());
    assert!(host.dispatch_finder(Source::Favorite(&id), origin, || {
        fs::write(&file, "modified").unwrap();
    }, reject).is_err());
    assert!(host.dispatch_finder(Source::Favorite(&id), origin, || {
        host.inner.lock().macos_mask_epoch += 2;
    }, reject).is_err());
    let menu = FavoriteMenu {
        revision: &revision, mask: host.macos_finder_epoch().unwrap(), folder_for: None,
    };
    let origin = FinderOrigin::Favorite(&request, menu);
    assert!(host.dispatch_finder(Source::Favorite(&id), origin, || {
        host.favor_folder_create(&json!({"title":"another"})).unwrap();
    }, reject).is_err());
    assert!(host.dispatch_finder(
        Source::Favorite(&id), origin, || panic!("stale menu read a file"), reject,
    ).is_err());
    let updated = host.favorite_drag_revision().unwrap();
    let origin = FinderOrigin::Favorite(&request, FavoriteMenu { revision: &updated, ..menu });
    assert!(host.dispatch_finder(Source::Favorite(&id), origin, || {
        host.inner.lock().ui.clipboard_route = "/another".into();
    }, reject).is_err());
}

#[test]
fn macos_finder_favorites_panel_binds_visible_folder_and_own_window() {
    let (root, host) = fixture();
    let panel = host.favor_folder_create(&json!({"title":"project"})).unwrap();
    let folder = panel["id"].as_str().unwrap();
    let file = root.path().join("document");
    fs::write(&file, "local").unwrap();
    let id = favorite_ref(&host, vec![path_str(&file)], Some(folder));
    let elsewhere = favorite_ref(&host, vec![path_str(&file)], None);
    {
        let mut inner = host.inner.lock();
        inner.panel_hwnd = 202;
        inner.panel_web_view_ready = true;
        inner.ui.panel_visible = true;
        inner.ui.panel_folder_id = Some(folder.into());
        inner.ui.panel_spa_overlay_open = false;
        inner.window_visible = false;
        inner.clipboard_web_view_ready = false;
        inner.config.mask_sensitive_text = false;
        inner.last_non_host_fg = 0;
    }
    let revision = host.favorite_drag_revision().unwrap();
    let mask = host.macos_finder_epoch().unwrap();
    let menu = FavoriteMenu { revision: &revision, mask, folder_for: Some("File") };
    let ticket = host.capture_native_panel_action(None).unwrap();
    let origin = FinderOrigin::Panel(&ticket, folder, menu);
    let mut ran = false;
    host.dispatch_finder(Source::Favorite(&id), origin, || {}, |cmd| {
        ran = true;
        assert_eq!(cmd.get_program(), OsStr::new("/usr/bin/open"));
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), [
            OsStr::new("-b"), OsStr::new("com.apple.finder"), root.path().as_os_str(),
        ]);
        Ok(())
    }).unwrap();
    assert!(ran);
    assert!(host.macos_reveal_panel_favorite(&id, folder, &revision, mask, None, &ticket).is_err());
    assert!(host.dispatch_finder(Source::Favorite(&elsewhere), origin, || {}, reject).is_err());
    assert!(host.dispatch_finder(
        Source::Favorite(&id), FinderOrigin::Panel(&ticket, "other", menu), || {}, reject,
    ).is_err());
    for retired in ["mask", "display", "folder", "hide"] {
        let ticket = host.capture_native_panel_action(None).unwrap();
        let origin = FinderOrigin::Panel(&ticket, folder, menu);
        let mut checked = false;
        assert!(host.dispatch_finder(Source::Favorite(&id), origin, || {
            checked = true;
            let mut inner = host.inner.lock();
            match retired {
                "mask" => inner.config.mask_sensitive_text = true,
                "display" => inner.chrome_presentation_epochs[1] += 1,
                "folder" => inner.ui.panel_folder_id = Some("gone".into()),
                _ => inner.ui.panel_visible = false,
            }
        }, reject).is_err());
        assert!(checked, "{retired}");
        let mut inner = host.inner.lock();
        inner.ui.panel_folder_id = Some(folder.into());
        inner.config.mask_sensitive_text = false;
    }
}

#[test]
fn macos_file_preview_menu_rejects_a_filtered_group_without_touching_files() {
    let (_root, host) = fixture();
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    let path = "/Users/example/does-not-exist.txt";
    let item = files(&host, vec![path.into()]);
    let group = files(&host, vec![path.into(), "/Users/example/second.mov".into()]);
    assert!(host.macos_can_preview_history_file(&item.id, path, &ticket));
    assert!(!host.macos_can_preview_history_file(&group.id, path, &ticket));
    assert!(!host.macos_can_preview_history_file(&item.id, "/Users/example/second.mov", &ticket));
    host.window_hide();
    assert!(!host.macos_can_preview_history_file(&item.id, path, &ticket));
}

#[test]
fn macos_hover_files_reject_filters_stale_cards_menus_and_mask_transitions() {
    let (root, host) = fixture();
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    let mut paths = (0..11)
        .map(|i| path_str(&root.path().join(format!("missing-{i}.txt"))))
        .collect::<Vec<_>>();
    let selected = root.path().join("last.txt");
    paths.push(path_str(&selected));
    let row = files(&host, paths.clone());
    let capture = |count, shown: &[String]| {
        host.macos_hover_files(&row.id, false, count, shown, false, &ticket)
    };
    assert!(capture(1, &paths[11..]).is_err());
    assert!(capture(12, &paths[..9]).is_err());
    assert!(capture(12, &paths[1..11]).is_err());
    // Names resolve without even one of the files present.
    let group = capture(12, &paths[..10]).unwrap();
    assert_eq!(group.paths(), paths);
    fs::write(&selected, "chosen only").unwrap();
    assert!(
        matches!(host.preview_group_member(&group, 11), Ok(FileContents::Text(t)) if t == "chosen only")
    );
    assert!(host.macos_preview_hover_file(&group, 11).is_err()); // isolation still wins
    group.retire_hover();
    assert!(host.preview_group_member(&group, 11).is_err());
    let group = capture(12, &paths[..10]).unwrap();
    assert!(host.acquire_native_context_menu(7001, "clipboard"));
    assert!(host.preview_group_member(&group, 11).is_err());
    assert!(capture(12, &paths[..10]).is_err());
    assert!(host.release_native_context_menu(7001));
    // Opening the menu retires the old list epoch even after it closes.
    assert!(capture(12, &paths[..10]).is_err());
    assert!(host.preview_group_member(&group, 11).is_err());
    let next = host.capture_native_clipboard_action(None).unwrap();
    let capture_current = || host.macos_hover_files(&row.id, false, 12, &paths[..10], false, &next);
    let group = capture_current().unwrap();
    assert!(matches!(host.preview_group_member(&group, 11), Ok(FileContents::Text(_))));
    host.inner.lock().config.mask_sensitive_text = true;
    assert!(host.preview_group_member(&group, 11).is_err());
    assert!(capture_current().is_err());
}

#[test]
fn macos_hover_files_reveal_one_original_member_in_history_and_favorites() {
    let (root, host) = fixture();
    let selected = root.path().join("课程 #1 (A).pdf");
    let folder = root.path().join("Projects");
    fs::write(&selected, b"sample").unwrap();
    fs::create_dir(&folder).unwrap();
    // No readable preview type. The first ten names are deliberately missing.
    let mut paths = (0..10)
        .map(|i| path_str(&root.path().join(format!("missing-{i}.pdf"))))
        .collect::<Vec<_>>();
    paths.extend([path_str(&selected), path_str(&folder)]);
    let row = files(&host, paths.clone());
    let favorite = FavorRecord::from_clip(&row, None);
    host.store().lock().insert_favor(&favorite).unwrap();
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    for (id, saved, shown) in [
        (&row.id, false, &paths[..10]),
        (&favorite.id, true, paths.as_slice()),
    ] {
        let group = host.macos_hover_files(id, saved, 12, shown, false, &ticket).unwrap();
        assert!(host.macos_hover_reveal_member(&group, 10).is_err()); // isolation
        assert!(host.preview_group_member(&group, 10).is_err());
        assert!(host.reveal_hover_with(&group, 12, || {}, reject).is_err());
        assert!(host.reveal_hover_with(&group, 0, || {}, reject).is_err());
        for (index, expected) in [(10, &selected), (11, &folder)] {
            let mut calls = 0;
            host.reveal_hover_with(&group, index, || {}, |command| {
                calls += 1;
                assert_eq!(command.get_program(), OsStr::new("/usr/bin/open"));
                assert_eq!(command.get_args().collect::<Vec<_>>(), [OsStr::new("-R"), expected.as_os_str()]);
                Ok(())
            }).unwrap();
            assert_eq!(calls, 1);
            assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
        }
    }
}

#[test]
fn macos_hover_files_reveal_rejects_retired_cards_changed_rows_and_replaced_targets() {
    let (root, host) = fixture();
    let chosen = root.path().join("chosen.txt");
    let other = root.path().join("other.md");
    let linked = root.path().join("alias.txt");
    fs::write(&chosen, "original").unwrap();
    fs::write(&other, "sibling").unwrap();
    symlink(&other, &linked).unwrap();
    let paths = vec![path_str(&other), path_str(&chosen), path_str(&linked)];
    let row = files(&host, paths.clone());
    let mut favorite = FavorRecord::from_clip(&row, None);
    host.store().lock().insert_favor(&favorite).unwrap();
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    let card = |masked| host.macos_hover_files(&row.id, false, 3, &paths, masked, &ticket).unwrap();
    let group = card(false);
    assert!(host.reveal_hover_with(&group, 2, || {}, reject).is_err());
    assert!(host.reveal_hover_with(&group, 1, || {
        fs::rename(&chosen, root.path().join("old")).unwrap();
        fs::write(&chosen, "original").unwrap();
    }, reject).is_err());
    assert!(host.reveal_hover_with(&group, 1, || fs::write(&chosen, "changed size").unwrap(), reject).is_err());
    assert!(host.reveal_hover_with(&group, 1, || group.retire_hover(), reject).is_err());
    let group = host.macos_hover_files(&favorite.id, true, 3, &paths, false, &ticket).unwrap();
    assert!(host.reveal_hover_with(&group, 1, || {
        favorite.file_paths.swap(0, 2); // chosen path and index did not change
        host.store().lock().save_favor(&favorite).unwrap();
    }, reject).is_err());
    let group = card(false);
    assert!(host.reveal_hover_with(&group, 1, || host.inner.lock().macos_mask_epoch += 2, reject).is_err());
    host.inner.lock().config.mask_sensitive_text = true;
    assert!(host.reveal_hover_with(&card(true), 1, || {}, reject).is_err());
    host.inner.lock().config.mask_sensitive_text = false;
    let group = card(false);
    assert!(host.reveal_hover_with(&group, 1, || { host.window_hide(); }, reject).is_err());
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[test]
fn macos_hover_panel_files_require_an_explicit_choice_and_retire_with_the_card() {
    let (root, host) = fixture();
    let folder = crate::panel::DETACHED_ORPHANS_FOLDER_ID;
    let note = root.path().join("文档.md");
    let paths = vec![path_str(&root.path().join("missing.txt")), path_str(&note)];
    let id = favorite_ref(&host, paths.clone(), None);
    {
        let mut inner = host.inner.lock();
        inner.panel_hwnd = 303;
        inner.panel_web_view_ready = true;
        inner.ui.panel_visible = true;
        inner.ui.panel_folder_id = Some(folder.into());
        inner.ui.panel_spa_overlay_open = false;
        inner.window_visible = false;
        inner.clipboard_web_view_ready = false;
        inner.config.mask_sensitive_text = false;
    }
    let revision = host.favorite_drag_revision().unwrap();
    let ticket = host.capture_macos_panel_hover(folder, &id, &revision).unwrap();
    let group = host.macos_hover_files(&id, true, 2, &paths, false, &ticket).unwrap();
    assert_eq!(group.paths(), paths);
    assert!(host.macos_hover_files(&id, false, 2, &paths, false, &ticket).is_err());
    // Neither file existed when the card opened. Only read the clicked one.
    fs::write(&note, "only after click").unwrap();
    assert!(matches!(host.preview_group_member(&group, 1), Ok(FileContents::Text(t)) if t == "only after click"));
    host.reveal_hover_with(&group, 1, || {}, |cmd| {
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), [OsStr::new("-R"), note.as_os_str()]);
        Ok(())
    }).unwrap();
    assert!(host.reveal_hover_with(&group, 1, || ticket.retire(), reject).is_err());
    assert!(host.preview_group_member(&group, 1).is_err());
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[test]
fn macos_hover_files_bind_single_and_favorite_rows_before_explicit_read() {
    let (root, host) = fixture();
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    let note = root.path().join("clicked.md");
    fs::write(&note, "local note").unwrap();
    let paths = vec![path_str(&note)];
    let row = files(&host, paths.clone());
    let single = host
        .macos_hover_files(&row.id, false, 1, &paths, false, &ticket)
        .unwrap();
    assert!(host.preview_group_member(&single, 1).is_err());
    assert!(
        matches!(host.preview_group_member(&single, 0), Ok(FileContents::Text(t)) if t == "local note")
    );
    let mut item = FavorRecord::from_clip(&row, None);
    item.file_paths.push(path_str(&root.path().join("gone.md")));
    host.store().lock().insert_favor(&item).unwrap();
    let group = host
        .macos_hover_files(&item.id, true, 2, &item.file_paths, false, &ticket)
        .unwrap();
    assert!(host
        .macos_hover_files(&item.id, true, 2, &paths, false, &ticket)
        .is_err());
    item.file_paths.swap(0, 1);
    host.store().lock().save_favor(&item).unwrap();
    assert!(host.preview_group_member(&group, 0).is_err());
    fs::remove_file(&note).unwrap();
    symlink(root.path().join("hidden.md"), &note).unwrap();
    assert!(host.preview_group_member(&single, 0).is_err());
    host.window_hide();
    assert!(host
        .macos_hover_files(&row.id, false, 1, &paths, false, &ticket)
        .is_err());
}

#[test]
fn macos_file_preview_group_checks_full_history_prefix_and_reads_only_clicked_member() {
    let (root, host) = fixture();
    let lease = 1001;
    assert!(host.acquire_native_context_menu(lease, "clipboard"));
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    let text = root.path().join("note.md");
    fs::write(&text, "explicit only").unwrap();
    let mut paths: Vec<String> = (0..10)
        .map(|i| path_str(&root.path().join(format!("missing-{i}.txt"))))
        .collect();
    paths.push(path_str(&text));
    paths.push(path_str(&root.path().join("CloudStorage/not-local.txt")));
    let row = files(&host, paths.clone());
    let capture = |count, shown: &[String]| {
        host.macos_preview_file_group(&row.id, false, count, shown, lease, &ticket)
    };
    assert!(capture(10, &paths[..10]).is_err());
    assert!(capture(12, &paths[1..11]).is_err());
    assert!(capture(12, &paths[..2]).is_err());
    assert!(capture(MAX_GROUP_FILES + 1, &paths[..10]).is_err());
    let group = capture(12, &paths[..10]).unwrap();
    assert_eq!(group.paths(), paths);
    assert!(
        matches!(host.preview_group_member(&group, 10), Ok(FileContents::Text(s)) if s == "explicit only")
    );
    for i in [0, 11, 12, usize::MAX] {
        assert!(host.preview_group_member(&group, i).is_err());
    }
    assert_eq!(
        host.store().lock().get_clip(&row.id).unwrap().file_paths,
        paths
    );
    // The public read remains disabled in tests/headless mode.
    assert!(host.macos_preview_group_member(group, 10).is_err());
    let group = capture(12, &paths[..10]).unwrap();
    assert!(host.release_native_context_menu(lease));
    assert!(host.preview_group_member(&group, 10).is_err());
    assert!(capture(12, &paths[..10]).is_err());
}

#[test]
fn macos_file_preview_group_rechecks_favorite_order_links_and_page() {
    let (root, host) = fixture();
    let lease = 1002;
    assert!(host.acquire_native_context_menu(lease, "clipboard"));
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    let image = root.path().join("photo.bmp");
    image::RgbImage::new(3, 2).save(&image).unwrap();
    let link = root.path().join("alias.bmp");
    symlink(&image, &link).unwrap();
    let movie = root.path().join("movie.mp4");
    fs::write(&movie, b"only pin, never play").unwrap();
    let paths = vec![path_str(&link), path_str(&image), path_str(&movie)];
    let row = files(&host, paths.clone());
    let mut item = FavorRecord::from_clip(&row, None);
    host.store().lock().insert_favor(&item).unwrap();
    let group = host
        .macos_preview_file_group(&item.id, true, 3, &paths, lease, &ticket)
        .unwrap();
    assert!(host.preview_group_member(&group, 0).is_err());
    assert!(
        matches!(host.preview_group_member(&group, 1), Ok(FileContents::Image(bytes))
        if matches!(image::guess_format(&bytes), Ok(image::ImageFormat::Png)))
    );
    assert!(matches!(
        host.preview_group_member(&group, 2),
        Ok(FileContents::Video(_))
    ));
    // The chosen index still resolves to the same path. Swapping two
    // siblings is enough to revoke the previously displayed group.
    item.file_paths.swap(0, 2);
    host.store().lock().save_favor(&item).unwrap();
    assert!(host.preview_group_member(&group, 1).is_err());
    let current = host
        .macos_preview_file_group(&item.id, true, 3, &item.file_paths, lease, &ticket)
        .unwrap();
    host.window_hide();
    assert!(host.preview_group_member(&current, 1).is_err());
}

#[test]
fn macos_file_preview_pins_single_history_and_favorite_snapshots_before_reading() {
    let (root, host) = fixture();
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    let html = root.path().join("example.html");
    let value = "<img src='about:blank'>示例";
    fs::write(&html, value).unwrap();
    let path = path_str(&html);
    let row = files(&host, vec![path.clone()]);
    let favorite = FavorRecord::from_clip(&row, None);
    host.store().lock().insert_favor(&favorite).unwrap();
    for (id, personal) in [(&row.id, false), (&favorite.id, true)] {
        assert!(host
            .macos_text_preview(id, personal, &path, &ticket)
            .is_err());
        let (_, text) = host
            .with_preview(
                id,
                personal,
                &path,
                &ticket,
                PreviewKind::Text,
                preview_text,
            )
            .unwrap();
        assert_eq!(text, value);
        assert!(host
            .with_preview::<()>(
                id,
                personal,
                &path,
                &ticket,
                PreviewKind::Image,
                |_, _| panic!("never decode the wrong type")
            )
            .is_err());
    }
    let bmp = root.path().join("fixture.bmp");
    image::RgbImage::new(2, 3).save(&bmp).unwrap();
    let image_path = path_str(&bmp);
    let picture = files(&host, vec![image_path.clone()]);
    assert!(host
        .macos_image_preview(&picture.id, false, &image_path, &ticket)
        .is_err());
    let (_, png) = host
        .with_preview(
            &picture.id,
            false,
            &image_path,
            &ticket,
            PreviewKind::Image,
            preview_image,
        )
        .unwrap();
    assert_eq!(image::guess_format(&png).unwrap(), image::ImageFormat::Png);
    assert!(host
        .with_preview(
            &row.id,
            false,
            &path,
            &ticket,
            PreviewKind::Text,
            |name, pin| {
                let text = preview_text(name, pin)?;
                host.window_hide();
                Ok(text)
            }
        )
        .is_err());
}

#[test]
fn macos_file_preview_refuses_private_oversized_or_replaced_sources() {
    let (root, host) = fixture();
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    for name in [".hidden.txt", "credentials.json", "client.key.txt"] {
        let path = root.path().join(name);
        fs::write(&path, b"synthetic").unwrap();
        let expected = path_str(&path);
        let row = files(&host, vec![expected.clone()]);
        assert!(host
            .with_preview::<()>(
                &row.id,
                false,
                &expected,
                &ticket,
                PreviewKind::Text,
                |_, _| panic!("never read protected names")
            )
            .is_err());
    }
    let path = root.path().join("sample.txt");
    let alternate = root.path().join("alt.txt");
    fs::write(&path, b"original").unwrap();
    fs::write(&alternate, b"replaced").unwrap();
    let expected = path_str(&path);
    let row = files(&host, vec![expected.clone()]);
    let pin = macos_local_paths::pin_paths(&row.file_paths, Some(false))
        .unwrap()
        .pop()
        .unwrap();
    fs::rename(alternate, &path).unwrap();
    assert!(preview_text(&path, &pin).is_err());
    fs::File::create(&path)
        .unwrap()
        .set_len((decode::TEXT_LIMIT + 1) as u64)
        .unwrap();
    assert!(host
        .with_preview(
            &row.id,
            false,
            &expected,
            &ticket,
            PreviewKind::Text,
            preview_text
        )
        .is_err());
}

#[test]
fn macos_video_source_binds_exact_history_and_favorite_paths_without_opening_a_player() {
    let (root, host) = fixture();
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    for ext in ["Mp4", "MOV", "m4v"] {
        let path = root.path().join(format!("本地 clip #{ext}.{ext}"));
        fs::write(&path, b"metadata only").unwrap();
        let expected = path_str(&path);
        let row = files(&host, vec![expected.clone()]);
        let favorite = FavorRecord::from_clip(&row, None);
        host.store().lock().insert_favor(&favorite).unwrap();
        for (id, is_favorite) in [(&row.id, false), (&favorite.id, true)] {
            assert!(host
                .macos_video_source(id, is_favorite, &expected, &ticket)
                .is_err());
            let pin = host
                .pin_video_source(id, is_favorite, &expected, &ticket, || {})
                .unwrap();
            let a = pin.metadata().unwrap();
            let b = fs::metadata(&path).unwrap();
            assert_eq!((a.dev(), a.ino(), a.len()), (b.dev(), b.ino(), b.len()));
            let wrong_case = expected.replace("clip", "Clip");
            for stale in [
                wrong_case,
                expected.replace("clip", "./clip"),
                String::new(),
            ] {
                assert!(host
                    .pin_video_source(id, is_favorite, &stale, &ticket, || panic!(
                        "never pin a substituted path"
                    ))
                    .is_err());
            }
        }
    }
}

#[test]
fn macos_video_source_rejects_links_cloud_directories_mixed_rows_and_nonvideo_types() {
    let (root, host) = fixture();
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    let file = root.path().join("local.mp4");
    let directory = root.path().join("folder.mp4");
    let link = root.path().join("alias.mov");
    let bad = root.path().join("clip.mp4.txt");
    let control = root.path().join("invisible\nname.mp4");
    let empty = root.path().join("empty.m4v");
    fs::write(&file, b"local").unwrap();
    fs::create_dir(&directory).unwrap();
    symlink(&file, &link).unwrap();
    fs::write(&bad, b"other").unwrap();
    fs::write(&control, b"synthetic").unwrap();
    fs::write(&empty, []).unwrap();
    let cloud = root.path().join("CloudStorage");
    fs::create_dir(&cloud).unwrap();
    fs::write(cloud.join("video.mp4"), b"synthetic").unwrap();
    let reject = |id: &str, favorite, path: &str| {
        assert!(host
            .pin_video_source(id, favorite, path, &ticket, || panic!(
                "ineligible sources must not reach preview"
            ))
            .is_err());
    };
    for path in [
        path_str(&directory),
        path_str(&link),
        path_str(&empty),
        path_str(&bad),
        path_str(&control),
        path_str(&cloud.join("video.mp4")),
        path_str(&directory.join("../local.mp4")),
        format!("file://{}", file.display()),
        "https://example.invalid/video.mp4".into(),
        "relative.mp4".into(),
        path_str(&root.path().join("missing.mov")),
    ] {
        let row = files(&host, vec![path.clone()]);
        reject(&row.id, false, &path);
    }
    let local = path_str(&file);
    let multi = files(&host, vec![local.clone(), path_str(&bad)]);
    reject(&multi.id, false, &local);
    let mut row = ClipRecord::new_text(local.clone(), "fixture");
    row.kind = ClipKind::LinkClipItem;
    row.file_paths = vec![local.clone()];
    host.store().lock().insert_clip(&row, true).unwrap();
    reject(&row.id, false, &local);
    let row = files(&host, vec![local.clone()]);
    let mut folder = FavorRecord::from_clip(&row, None);
    folder.is_folder = true;
    host.store().lock().insert_favor(&folder).unwrap();
    reject(&folder.id, true, &local);
    fs::hard_link(&file, root.path().join("hard-link.mp4")).unwrap();
    reject(&row.id, false, &local);
}

#[test]
fn macos_video_source_rechecks_ticket_row_visibility_identity_and_size_after_pin() {
    let (root, host) = fixture();
    let path = root.path().join("clip.mp4");
    let next = root.path().join("other.mp4");
    fs::write(&path, b"original").unwrap();
    fs::write(&next, b"replaced").unwrap();
    let local = path_str(&path);
    let row = files(&host, vec![local.clone()]);
    let mut favorite = FavorRecord::from_clip(&row, None);
    host.store().lock().insert_favor(&favorite).unwrap();
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    let favorite_id = favorite.id.clone();
    assert!(host
        .pin_video_source(&favorite_id, true, &local, &ticket, || {
            favorite.file_paths = vec![path_str(&next)];
            host.store().lock().save_favor(&favorite).unwrap();
        })
        .is_err());
    assert!(host
        .pin_video_source(&row.id, false, &local, &ticket, || {
            fs::rename(&next, &path).unwrap();
        })
        .is_err());
    assert!(host
        .pin_video_source(&row.id, false, &local, &ticket, || {
            fs::write(&path, b"new length").unwrap();
        })
        .is_err());
    assert!(host
        .pin_video_source(&row.id, false, &local, &ticket, || {
            host.inner
                .lock()
                .deferred_hidden
                .lock()
                .insert(row.id.clone());
        })
        .is_err());
    host.inner.lock().deferred_hidden.lock().clear();
    assert!(host
        .pin_video_source(&row.id, false, &local, &ticket, || {
            host.window_hide();
            host.request_show();
        })
        .is_err());
    assert!(host
        .pin_video_source(&row.id, false, &local, &ticket, || panic!(
            "a retired page must not resolve its file"
        ))
        .is_err());
}

#[test]
fn macos_finder_routes_record_only_to_reveal_with_literal_paths() {
    let (root, host) = fixture();
    let file = root.path().join("-a $x;# 测试.command");
    let dir = root.path().join("Example.app");
    fs::write(&file, b"fixture").unwrap();
    fs::create_dir(&dir).unwrap();
    let row = files(&host, vec![path_str(&file), path_str(&dir)]);
    let favorite = FavorRecord::from_clip(&row, None);
    host.store().lock().insert_favor(&favorite).unwrap();
    let params = json!({"id":row.id,"target":"file"});
    let history = host.capture_native_reveal().unwrap();
    assert!(history.target.is_none());
    let page = host.capture_native_clipboard_action(None).unwrap();
    let request = host.capture_macos_favorite_reveal(page).unwrap();
    assert!(host.hide_snapshot().spa_modal_open);
    // Public routes refuse to launch a process even with valid synthetic rows.
    assert!(host.reveal_item_native(&params, &history).is_err());
    assert!(host.reveal_favorite_native(&favorite.id, &request).is_err());
    for (source, ticket) in [
        (Source::history(&params).unwrap(), &history),
        (Source::Favorite(&favorite.id), &request),
    ] {
        let mut calls = 0;
        host.reveal_with_finder(
            source,
            ticket,
            || {},
            |command| {
                calls += 1;
                assert_eq!(command.get_program(), OsStr::new("/usr/bin/open"));
                assert_eq!(
                    command.get_args().collect::<Vec<_>>(),
                    [OsStr::new("-R"), file.as_os_str(), dir.as_os_str()]
                );
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(calls, 1);
    }
    drop((history, request));
    assert!(!host.hide_snapshot().spa_modal_open);
    for malformed in [
        json!({"path":file,"target":"file"}),
        json!({"id":row.id,"path":file,"target":"file"}),
        json!({"id":row.id,"path":file,"target":"folder"}),
        json!({"id":row.id,"target":"open"}),
        json!({"ids":[row.id],"target":"file"}),
    ] {
        assert!(Source::history(&malformed).is_err());
    }
}

#[test]
fn macos_finder_history_folder_opens_directory_itself_and_keeps_bundle_barrier() {
    let (root, host) = fixture();
    let folder = root.path().join("项目 目录");
    let next = root.path().join("other.md");
    let bundle = root.path().join("Blocked.app");
    fs::create_dir(&folder).unwrap();
    fs::create_dir(&bundle).unwrap();
    fs::write(&next, "ok").unwrap();
    let ticket = host.capture_native_reveal().unwrap();
    for paths in [vec![path_str(&folder)], vec![path_str(&folder), path_str(&next)]] {
        let entry = files(&host, paths);
        host.reveal_with_finder(Source::ContainingFolder(&entry.id), &ticket, || {}, |cmd| {
            assert_eq!(cmd.get_args().collect::<Vec<_>>(), [
                OsStr::new("-b"), OsStr::new("com.apple.finder"), folder.as_os_str(),
            ]);
            Ok(())
        }).unwrap();
    }
    let package = files(&host, vec![path_str(&bundle)]);
    assert!(host.reveal_with_finder(Source::ContainingFolder(&package.id), &ticket, || {}, reject).is_err());
    let entry = files(&host, vec![path_str(&folder)]);
    assert!(host.reveal_with_finder(Source::ContainingFolder(&entry.id), &ticket, || {
        fs::rename(&folder, root.path().join("before")).unwrap();
        fs::create_dir(&folder).unwrap();
    }, reject).is_err());
}

#[test]
fn macos_finder_opens_only_the_first_checked_parent_and_rejects_replacements() {
    let (root, host) = fixture();
    let folder = root.path().join("资料 # $x");
    fs::create_dir(&folder).unwrap();
    let file = folder.join("-a.command");
    fs::write(&file, b"original").unwrap();
    let other = root.path().join("second");
    fs::write(&other, b"item").unwrap();
    let row = files(&host, vec![path_str(&file), path_str(&other)]);
    let params = json!({"id":row.id,"target":"folder"});
    let page = host.capture_native_clipboard_action(None).unwrap();
    let ticket = host.capture_macos_menu_reveal(page).unwrap();
    assert!(host.reveal_item_native(&params, &ticket).is_err());
    host.reveal_with_finder(
        Source::history(&params).unwrap(),
        &ticket,
        || {},
        |command| {
            assert_eq!(command.get_program(), OsStr::new("/usr/bin/open"));
            assert_eq!(
                command.get_args().collect::<Vec<_>>(),
                [
                    OsStr::new("-b"),
                    OsStr::new("com.apple.finder"),
                    folder.as_os_str()
                ]
            );
            Ok(())
        },
    )
    .unwrap();
    // Preserve the same file identity across a parent replacement.
    let moved = root.path().join("before");
    assert!(host
        .reveal_with_finder(
            Source::history(&params).unwrap(),
            &ticket,
            || {
                fs::rename(&folder, &moved).unwrap();
                fs::create_dir(&folder).unwrap();
                fs::hard_link(moved.join("-a.command"), &file).unwrap();
            },
            reject,
        )
        .is_err());
    let package = root.path().join("Example.App");
    fs::create_dir(&package).unwrap();
    let child = package.join("Contents");
    fs::create_dir(&child).unwrap();
    let nested = files(&host, vec![path_str(&child)]);
    assert!(host
        .reveal_with_finder(Source::ContainingFolder(&nested.id), &ticket, || {}, reject)
        .is_err());
}

#[test]
fn macos_finder_rejects_retired_ticket_changed_row_or_replaced_file() {
    let (root, host) = fixture();
    let file = root.path().join("before");
    let other = root.path().join("other");
    fs::write(&file, b"original").unwrap();
    fs::write(&other, b"other").unwrap();
    let row = files(&host, vec![path_str(&file)]);
    let favorite = FavorRecord::from_clip(&row, None);
    host.store().lock().insert_favor(&favorite).unwrap();
    let ticket = host.capture_native_reveal().unwrap();
    assert!(host
        .reveal_with_finder(
            Source::Favorite(&favorite.id),
            &ticket,
            || {
                let mut changed = favorite.clone();
                changed.file_paths = vec![path_str(&other)];
                host.store().lock().save_favor(&changed).unwrap();
            },
            reject
        )
        .is_err());
    assert!(host
        .reveal_with_finder(
            Source::History(&row.id),
            &ticket,
            || {
                fs::rename(&other, &file).unwrap();
            },
            reject
        )
        .is_err());
    let page = host.capture_native_clipboard_action(None).unwrap();
    let error = host
        .reveal_with_finder(
            Source::History(&row.id),
            &ticket,
            || {
                host.window_hide();
                host.request_show();
            },
            reject,
        )
        .unwrap_err();
    assert!(error.contains("会话已失效"), "{error}");
    assert!(host.capture_macos_favorite_reveal(page).is_err());
    drop(ticket);
    assert!(!host.hide_snapshot().spa_modal_open);
}

#[test]
fn macos_finder_never_reveals_partial_or_nonlocal_records() {
    let (root, host) = fixture();
    let good = root.path().join("local");
    let link = root.path().join("symlink");
    fs::write(&good, b"fixture").unwrap();
    symlink(&good, &link).unwrap();
    let request = host.capture_native_reveal().unwrap();
    for invalid in [
        "https://example.invalid".to_string(),
        format!("file://{}", good.display()),
        path_str(&root.path().join("missing")),
        path_str(&root.path().join("child/../local")),
        path_str(&link),
        "-a".into(),
    ] {
        let row = files(&host, vec![path_str(&good), invalid]);
        assert!(host
            .reveal_with_finder(Source::ContainingFolder(&row.id), &request, || {}, reject)
            .is_err());
        assert!(host
            .reveal_with_finder(Source::History(&row.id), &request, || {}, reject)
            .is_err());
    }
    let row = files(&host, vec![path_str(&good); MAX_FILES + 1]);
    assert!(host
        .reveal_with_finder(Source::History(&row.id), &request, || {}, reject)
        .is_err());
    let mut link_record = ClipRecord::new_text(path_str(&good), "finder-test");
    link_record.kind = ClipKind::LinkClipItem;
    link_record.file_paths = vec![path_str(&good)];
    host.store().lock().insert_clip(&link_record, true).unwrap();
    assert!(host
        .reveal_with_finder(Source::History(&link_record.id), &request, || {}, reject)
        .is_err());
}

#[test]
fn macos_finder_reveals_only_managed_image_files() {
    let (root, host) = fixture();
    let library = host.inner.lock().paths.image_library.clone();
    let inside = library.join("fixture.png");
    let outside = root.path().join("other.png");
    fs::create_dir_all(&library).unwrap();
    fs::write(&inside, b"metadata only").unwrap();
    fs::write(&outside, b"outside").unwrap();
    let mut row = ClipRecord::new_text("", "finder-test");
    row.kind = ClipKind::ImageClipItem;
    row.image_path = Some(path_str(&inside));
    row.file_paths = vec![path_str(&outside)];
    host.store().lock().insert_clip(&row, true).unwrap();
    let ticket = host.capture_native_reveal().unwrap();
    host.reveal_with_finder(
        Source::History(&row.id),
        &ticket,
        || {},
        |command| {
            assert_eq!(
                command.get_args().collect::<Vec<_>>(),
                [OsStr::new("-R"), inside.as_os_str()]
            );
            Ok(())
        },
    )
    .unwrap();
    for invalid in [
        outside,
        library.join("Temp"),
        library.join("../Image/fixture.png"),
    ] {
        let mut favorite = FavorRecord::from_clip(&row, None);
        favorite.image_path = Some(path_str(&invalid));
        host.store().lock().insert_favor(&favorite).unwrap();
        assert!(host
            .reveal_with_finder(Source::Favorite(&favorite.id), &ticket, || {}, reject)
            .is_err());
    }
}
