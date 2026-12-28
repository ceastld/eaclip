use super::*;
use std::ffi::OsStr;
use std::{fs, os::unix::fs::symlink};

fn fixture() -> (tempfile::TempDir, HostState) {
    crate::clipboard::force_headless(true);
    // macOS's default /var temp directory is a symlink.
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .join(".tmp");
    fs::create_dir_all(&base).unwrap();
    let root = tempfile::tempdir_in(base).unwrap();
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

fn path_str(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

fn files(host: &HostState, paths: Vec<String>) -> ClipRecord {
    let mut item = ClipRecord::new_text("https://example.invalid/", "finder-test");
    item.kind = ClipKind::FileClipItem;
    item.file_paths = paths;
    host.store().lock().insert_clip(&item, true).unwrap();
    item
}

fn reject(_: Command) -> Result<(), String> {
    panic!("invalid requests must not reach Finder")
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
        json!({"id":row.id,"target":"folder"}),
        json!({"ids":[row.id],"target":"file"}),
    ] {
        assert!(Source::history(&malformed).is_err());
    }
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
