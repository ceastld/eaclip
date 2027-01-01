use super::*;
use crate::host::macos_copy_notice::{test_fixture as notice_fixture, test_save as save_notice};

fn fixture() -> (tempfile::TempDir, HostState) {
    crate::clipboard::force_headless(true);
    let parent = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .join(".tmp");
    std::fs::create_dir_all(&parent).unwrap();
    let root = tempfile::Builder::new()
        .prefix("macos-list-paste-")
        .tempdir_in(parent)
        .unwrap();
    let host =
        HostState::open_isolated_visual(AppPaths::from_data_root(root.path().to_owned()), 29065)
            .unwrap();
    host.set_window_runtime_ready(true);
    host.set_clipboard_web_view_ready(true);
    {
        let mut inner = host.inner.lock();
        inner.host_hwnd = 100;
        inner.window_visible = true;
        inner.ui.clipboard_route = "/clipboard".into();
    }
    (root, host)
}

fn capture(
    host: &HostState,
    ids: &[String],
    favorite: bool,
    plain: bool,
) -> Result<(Selection, Vec<ClipRecord>), String> {
    Selection::capture(
        host,
        ids,
        favorite,
        plain,
        &host.capture_native_clipboard_action(None)?,
        Instant::now() + Duration::from_secs(10),
    )
}

mod panel_copy {
    use super::*;
    use crate::panel::{DETACHED_ORPHANS_FOLDER_ID as ORPHANS, ROOT_FOLDER_ID as ROOT};

    fn page(host: &HostState, folder: &str) {
        host.set_panel_web_view_ready(true);
        host.set_panel_hwnd(909);
        let mut inner = host.inner.lock();
        inner.window_visible = false;
        inner.ui.clipboard_route = "/gallery".into();
        inner.ui.panel_visible = true;
        inner.ui.panel_folder_id = Some(folder.into());
        inner.ui.panel_no_focus_session = true;
        inner.ui.panel_fake_focus = true;
        inner.last_non_host_fg = 0;
        inner.config.mask_sensitive_text = false;
    }

    fn text(value: &str, parent: Option<&str>) -> FavorRecord {
        FavorRecord::from_clip(&ClipRecord::new_text(value, "panel"), parent.map(String::from))
    }

    fn favorites_tab(host: &HostState) {
        let mut inner = host.inner.lock();
        inner.ui.clipboard_route = "/favorites?parentId=root".into();
        inner.config.mask_sensitive_text = false;
        inner.last_non_host_fg = 0;
    }

    #[test]
    fn macos_list_favorites_copy_checks_visible_paths_shared_edges_and_order() {
        let (_root, host) = fixture();
        favorites_tab(&host);
        let root = HostState::new_favor_folder("Root".into(), None);
        let folder = HostState::new_favor_folder("Folder".into(), Some(root.id.clone()));
        let other = HostState::new_favor_folder("Other".into(), None);
        let first = text("甲", Some(&folder.id));
        let shared = text("乙", Some(&other.id));
        let outside = text("丙", Some(&other.id));
        let mut action = text("never run", Some(&folder.id));
        action.kind = ClipKind::CmdClipItem;
        for row in [&root, &folder, &other, &first, &shared, &outside, &action] {
            host.store().lock().insert_favor(row).unwrap();
        }
        // The shared edge is explicit, the other children use ParentId.
        let mut saved = host.store().lock().get_favor(&folder.id).unwrap();
        saved.children = vec![shared.id.clone()];
        host.store().lock().save_favor(&saved).unwrap();
        let revision = host.favorite_drag_revision().unwrap();
        let path = |item: &FavorRecord| vec![root.id.clone(), folder.id.clone(), item.id.clone()];
        let ticket = host.capture_native_clipboard_action(None).unwrap();
        let read = |paths: &[Vec<String>]| Selection::list_favorites(&host, paths, &revision, &ticket);
        let paths = [path(&shared), path(&first)];
        let (selected, rows) = read(&paths).unwrap();
        assert_eq!(rows[0].body_text.as_deref(), Some("乙"));
        assert_eq!(rows[1].body_text.as_deref(), Some("甲"));
        assert_eq!(selected.ids, [shared.id.clone(), first.id.clone()]);
        selected.verify(&host).unwrap();
        assert!(capture(&host, &selected.ids, true, false).is_err());
        assert_eq!(host.inner.lock().native_reveal_in_flight, 1);
        drop(selected);
        for invalid in [
            path(&outside),
            path(&action),
            path(&first),
            vec![shared.id.clone()],
            vec![root.id.clone(), folder.id.clone()],
            vec![other.id.clone(), shared.id.clone()],
            vec![],
        ] {
            assert!(read(&[path(&first), invalid]).is_err());
        }
        assert!(read(&[vec![folder.id.clone(), first.id.clone()]]).is_err());
        assert!(read(&[vec![root.id.clone(), folder.id.clone()]]).is_err());
        assert!(read(&[vec![root.id.clone(), root.id.clone(), first.id.clone()]]).is_err());
        assert!(read(&[]).is_err());
        assert!(Selection::list_favorites(&host, &paths, "stale", &ticket).is_err());
        let (live, _) = read(&paths).unwrap();
        saved.children.clear();
        host.store().lock().save_favor(&saved).unwrap();
        assert!(live.verify(&host).is_err());
        drop(live);
        assert!(read(&paths).is_err());
        assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
    }

    #[test]
    fn macos_list_favorites_copy_binds_tab_mask_and_complete_batch_limit() {
        let (_root, host) = fixture();
        let mut paths = Vec::new();
        for i in 0..51 {
            let row = text(&format!("Favorite {i}"), None);
            host.store().lock().insert_favor(&row).unwrap();
            paths.push(vec![row.id]);
        }
        let revision = host.favorite_drag_revision().unwrap();
        let request = || host.capture_native_clipboard_action(None).unwrap();
        let read = |ticket: &NativeClipboardActionRequest| {
            Selection::list_favorites(&host, &paths[..50], &revision, ticket)
        };
        assert!(read(&request()).is_err()); // History cannot impersonate the tab.
        favorites_tab(&host);
        while host.take_chrome_task().is_some() {}
        host.enqueue_chrome(ChromeCommand::ClipboardNavKey { key: "Enter", shift: false });
        let queued = host.take_chrome_task().unwrap();
        let enter = host.capture_native_clipboard_action(Some(queued)).unwrap();
        assert!(read(&enter).is_err());
        assert!(Selection::list_favorites(&host, &paths, &revision, &request()).is_err());
        let initial = request();
        let (live, rows) = read(&initial).unwrap();
        assert_eq!(rows.len(), 50);
        assert_eq!(rows[49].body_text.as_deref(), Some("Favorite 49"));
        live.verify(&host).unwrap();
        host.inner.lock().config.mask_sensitive_text = true;
        assert!(!live.current(&host));
        drop(live);
        assert!(read(&request()).is_err());
        {
            let mut inner = host.inner.lock();
            inner.config.mask_sensitive_text = false;
            inner.macos_mask_epoch += 2;
        }
        assert!(read(&initial).is_err());
        let before = request();
        let (live, _) = read(&before).unwrap();
        host.retire_native_clipboard_list_input();
        assert!(!live.current(&host));
        drop(live);
        assert!(read(&before).is_err());
        let (live, _) = read(&request()).unwrap();
        host.inner.lock().window_visible = false;
        assert!(!live.current(&host));
        drop(live);
        assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_list_favorites_copy_private_board_rejects_paste_and_stale_writes() {
        let (_root, host) = fixture();
        favorites_tab(&host);
        host.set_input_runner(|_| panic!("copy cannot activate or send input"));
        let a = text("first", None);
        let b = text("second", None);
        for item in [&a, &b] {
            host.store().lock().insert_favor(item).unwrap();
        }
        let paths = [vec![b.id.clone()], vec![a.id.clone()]];
        let revision = host.favorite_drag_revision().unwrap();
        let plan = || {
            let ticket = host.capture_native_clipboard_action(None).unwrap();
            let (selection, rows) =
                Selection::list_favorites(&host, &paths, &revision, &ticket).unwrap();
            MacListPaste::prepare(&host, selection, &rows).unwrap()
        };
        let copy = plan();
        let version = copy.version;
        copy.copy_favorites(&host, version).unwrap();
        assert_eq!(host.favorite_drag_revision().unwrap(), revision);
        assert!(host.inner.lock().window_visible);
        for item in [&a, &b] {
            let key = crate::store::favor_usage_key(&item.id);
            assert_eq!(host.store().lock().get_usage(&key).unwrap().usage_count, 0);
        }
        assert!(plan().deliver(
            &host,
            &AtomicBool::new(false),
            || panic!("copy cannot acquire a paste destination"),
            |_, _, _| panic!("copy cannot paste"),
        ).is_err());
        let stale = plan();
        let version = stale.version + (1_i64 << 32);
        assert!(stale.copy_favorites(&host, version).is_err());
        let masked = plan();
        let version = masked.version;
        host.inner.lock().macos_mask_epoch += 2;
        assert!(masked.copy_favorites(&host, version).is_err());
        let moved = plan();
        let version = moved.version;
        host.retire_native_clipboard_list_input();
        assert!(moved.copy_favorites(&host, version).is_err());
        assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
    }

    fn capture_page(
        host: &HostState,
        ids: &[String],
        revision: &str,
    ) -> Result<(Selection, Vec<ClipRecord>), String> {
        Selection::panel(host, ids, revision, &host.capture_native_panel_action(None)?)
    }

    #[test]
    fn macos_panel_copy_binds_direct_members_shared_edges_and_selection_order() {
        let (_root, host) = fixture();
        let mut folder = HostState::new_favor_folder("Panel".into(), None);
        let other = HostState::new_favor_folder("Other".into(), None);
        let child = HostState::new_favor_folder("Child".into(), Some(folder.id.clone()));
        let mut plain = text("甲", Some(&folder.id));
        plain.execute_param = "never run this".into();
        let shared = text("乙", Some(&other.id));
        let sibling = text("丙", Some(&other.id));
        let nested = text("丁", Some(&child.id));
        let mut action = text("command", Some(&folder.id));
        action.kind = ClipKind::CmdClipItem;
        folder.children = vec![shared.id.clone()];
        for item in [&folder, &other, &child, &plain, &shared, &sibling, &nested, &action] {
            host.store().lock().insert_favor(item).unwrap();
        }
        // Older databases can have only the ParentId edge for some rows.
        let mut stored = host.store().lock().get_favor(&folder.id).unwrap();
        stored.children = vec![shared.id.clone()];
        host.store().lock().save_favor(&stored).unwrap();
        page(&host, &folder.id);
        let tree = host.favor_tree().unwrap();
        let revision = tree["dragRevision"].as_str().unwrap();
        assert_eq!(host.favorite_drag_revision().unwrap(), revision);
        assert!(tree["childrenById"][folder.id.as_str()]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id.as_str() == Some(plain.id.as_str())));
        let ids = [plain.id.clone(), shared.id.clone()];
        let (first, rows) = capture_page(&host, &ids, revision).unwrap();
        assert_eq!(rows[0].body_text.as_deref(), Some("甲"));
        assert_eq!(rows[1].body_text.as_deref(), Some("乙"));
        first.verify(&host).unwrap();
        let mut reversed = ids.clone();
        reversed.reverse();
        let (second, rows) = capture_page(&host, &reversed, revision).unwrap();
        assert!(!first.current(&host));
        assert_ne!(first.revision, second.revision);
        assert_eq!(rows[0].body_text.as_deref(), Some("乙"));
        assert_eq!(rows[1].body_text.as_deref(), Some("甲"));
        assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
        for invalid in [&sibling.id, &nested.id, &child.id, &action.id, &plain.id] {
            let bad = [plain.id.clone(), invalid.clone()];
            assert!(capture_page(&host, &bad, revision).is_err());
        }
        assert!(capture_page(&host, &[], revision).is_err());
        assert!(capture_page(&host, &ids, "old revision").is_err());
        let mut changed = host.store().lock().get_favor(&other.id).unwrap();
        changed.name = "Different tree".into();
        host.store().lock().save_favor(&changed).unwrap();
        assert!(capture_page(&host, &ids, revision).is_err());
    }

    #[test]
    fn macos_panel_copy_supports_unfiled_favorites_without_a_folder_and_rejects_overflow() {
        let (_root, host) = fixture();
        let mut ids = Vec::new();
        for i in 0..51 {
            let row = text(&format!("item {i}"), None);
            host.store().lock().insert_favor(&row).unwrap();
            ids.push(row.id);
        }
        let revision = host.favorite_drag_revision().unwrap();
        for folder in [ROOT, ORPHANS] {
            page(&host, folder);
            let (selection, rows) = capture_page(&host, &ids[..50], &revision).unwrap();
            assert_eq!(rows.len(), 50);
            assert_eq!(rows[49].id, ids[49]);
            selection.verify(&host).unwrap();
            assert!(capture_page(&host, &ids, &revision).is_err());
        }
        let mut folder = HostState::new_favor_folder("Explicit edge".into(), None);
        folder.children = vec![ids[0].clone()];
        let child = text("child", Some(&folder.id));
        host.store().lock().insert_favor(&folder).unwrap();
        host.store().lock().insert_favor(&child).unwrap();
        let revision = host.favorite_drag_revision().unwrap();
        page(&host, ORPHANS);
        capture_page(&host, &ids[..1], &revision).unwrap();
        assert!(capture_page(&host, &[child.id], &revision).is_err());
        page(&host, ROOT);
        assert!(capture_page(&host, &ids[..1], &revision).is_err());
        let (checked, _) = capture_page(&host, &ids[1..2], &revision).unwrap();
        // Root ordering lives outside SQLite and must participate in the guard.
        let (path, mut favor) = {
            let inner = host.inner.lock();
            (inner.paths.configs.join("FavorConfig.json"), inner.extras.favor.clone())
        };
        favor.root_children = vec![folder.id];
        save_json(&path, &favor).unwrap();
        assert!(checked.verify(&host).is_err());
    }

    #[test]
    fn macos_panel_copy_retires_masked_queued_closed_and_navigated_sessions() {
        let (_root, host) = fixture();
        let row = text("copy me", None);
        host.store().lock().insert_favor(&row).unwrap();
        let ids = [row.id];
        let revision = host.favorite_drag_revision().unwrap();
        page(&host, ROOT);
        let capture = |request: &NativePanelPasteRequest| {
            Selection::panel(&host, &ids, &revision, request)
        };
        let request = || host.capture_native_panel_action(None).unwrap();
        let old = request();
        let (accepted, _) = capture(&old).unwrap();
        host.inner.lock().config.mask_sensitive_text = true;
        let masked = request();
        assert!(capture(&masked).is_err() && !accepted.current(&host));
        {
            let mut inner = host.inner.lock();
            inner.config.mask_sensitive_text = false;
            inner.macos_mask_epoch += 2;
        }
        assert!(capture(&masked).is_err() && capture(&old).is_err());
        let before = request();
        let (accepted, _) = capture(&before).unwrap();
        let generation = host.inner.lock().chrome_presentation_epochs[1];
        assert!(host.apply_native_panel_page(generation, 909, true, "another-folder"));
        assert!(host.apply_native_panel_page(generation, 909, false, ROOT));
        assert!(!accepted.current(&host) && capture(&before).is_err());
        let before = request();
        host.apply_panel_hide();
        assert!(capture(&before).is_err());
        page(&host, ROOT);
        assert!(capture(&before).is_err());
        let (accepted, _) = capture(&request()).unwrap();
        host.set_panel_web_view_ready(false);
        host.set_panel_web_view_ready(true);
        assert!(!accepted.current(&host));
        while host.take_chrome_task().is_some() {}
        host.enqueue_chrome(ChromeCommand::PanelNavKey("Enter"));
        let task = host.take_chrome_task().unwrap();
        let queued = host.capture_native_panel_action(Some(task)).unwrap();
        assert!(capture(&queued).is_err());
        let (mut accepted, _) = capture(&request()).unwrap();
        accepted.deadline = Instant::now();
        assert!(!accepted.current(&host));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_drag_out_panel_owns_its_lease_and_projects_visible_members_in_order() {
        let (_root, host) = fixture();
        let mut folder = HostState::new_favor_folder("Panel".into(), None);
        let other = HostState::new_favor_folder("Other".into(), None);
        let first = text("甲", Some(&folder.id));
        let shared = text("乙", Some(&other.id));
        let hidden = text("丙", Some(&other.id));
        for item in [&folder, &other, &first, &shared, &hidden] {
            host.store().lock().insert_favor(item).unwrap();
        }
        folder = host.store().lock().get_favor(&folder.id).unwrap();
        folder.children = vec![shared.id.clone()];
        host.store().lock().save_favor(&folder).unwrap();
        page(&host, &folder.id);
        host.set_clipboard_ui_runner(|_| panic!("drag must not write to the clipboard"));
        let revision = host.favorite_drag_revision().unwrap();
        let ids = [shared.id.clone(), first.id.clone()];
        let lease = host.acquire_native_incoming_drag("panel", 909).unwrap();
        assert!(host.macos_drag_ticket().is_none(), "the clipboard is hidden");
        assert!(host.capture_macos_panel_source().unwrap().target.is_none());
        assert!(host.macos_panel_drag_ticket(lease, &other.id, &ids, &revision).is_none());
        assert!(host.macos_panel_drag_ticket(lease + 1, &folder.id, &ids, &revision).is_none());
        assert!(capture_page(&host, &ids, &revision).is_err(), "drag cannot authorize panel copy");
        let prepare = |ids: &[String], rev: &str| {
            let ticket = host.macos_panel_drag_ticket(lease, &folder.id, ids, rev).ok_or_else(retired)?;
            host.prepare_macos_panel_drag_out(ticket)
        };
        assert!(prepare(&ids, "obsolete").is_err());
        assert!(prepare(&[first.id.clone(), hidden.id], &revision).is_err());
        assert!(prepare(&[folder.id.clone()], &revision).is_err());
        assert!(prepare(&[first.id.clone(), first.id], &revision).is_err());
        let export = prepare(&ids, &revision).unwrap();
        assert!(export.verify());
        assert!(export.items()[0].iter().any(|(kind, bytes)| {
            *kind == c"public.utf8-plain-text" && bytes == "乙\r\n甲".as_bytes()
        }));
        assert_eq!(host.favorite_drag_revision().unwrap(), revision);
        assert!(host.release_native_incoming_drag(lease));
        assert!(!export.current() && !export.verify());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_drag_out_panel_rejects_retired_folders_masks_displays_and_records() {
        let (_root, host) = fixture();
        let mut row = text("original", None);
        host.store().lock().insert_favor(&row).unwrap();
        let ids = [row.id.clone()];
        page(&host, ORPHANS);
        let revision = host.favorite_drag_revision().unwrap();
        for reason in ["mask", "switched", "presentation", "new drag", "database"] {
            let lease = host.acquire_native_incoming_drag("panel", 909).unwrap();
            let ticket = || host.macos_panel_drag_ticket(lease, ORPHANS, &ids, &revision).unwrap();
            let export = host.prepare_macos_panel_drag_out(ticket()).unwrap();
            let pending = ticket();
            assert!(export.verify());
            match reason {
                "mask" => {
                    host.inner.lock().config.mask_sensitive_text = true;
                    assert!(host.macos_panel_drag_ticket(lease, ORPHANS, &ids, &revision).is_none());
                    let mut inner = host.inner.lock();
                    inner.config.mask_sensitive_text = false;
                    inner.macos_mask_epoch += 2;
                }
                "switched" => {
                    let generation = host.inner.lock().chrome_presentation_epochs[1];
                    assert!(host.apply_native_panel_page(generation, 909, false, "elsewhere"));
                    assert!(host.apply_native_panel_page(generation, 909, false, ORPHANS));
                }
                "presentation" => host.inner.lock().chrome_presentation_epochs[1] += 1,
                "new drag" => {
                    let next = host.acquire_native_incoming_drag("panel", 909).unwrap();
                    assert!(!host.release_native_incoming_drag(lease));
                    assert!(host.release_native_incoming_drag(next));
                }
                _ => {
                    row.body_text = Some("changed".into());
                    host.store().lock().save_favor(&row).unwrap();
                }
            }
            assert!(!export.verify(), "{reason}");
            assert!(host.prepare_macos_panel_drag_out(pending).is_err(), "{reason}");
            host.release_native_incoming_drag(lease);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_drag_out_panel_promises_copy_once_and_recheck_file_and_image_identity() {
        use std::fs;
        let (root, host) = fixture();
        page(&host, ORPHANS);
        let receiver = tempfile::tempdir_in(root.path().parent().unwrap()).unwrap();
        let path = receiver.path().join("note.txt");
        fs::write(&path, "original").unwrap();
        let mut file = text("file", None);
        file.kind = ClipKind::FileClipItem;
        file.file_paths = vec![path.to_string_lossy().into_owned()];
        let mut image = text("image", None);
        image.kind = ClipKind::ImageClipItem;
        let asset = host.inner.lock().paths.image_temp.join("drag.png");
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(5, 3).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let bytes = png.into_inner();
        fs::write(&asset, &bytes).unwrap();
        image.image_path = Some(asset.to_string_lossy().into_owned());
        host.store().lock().insert_favor(&file).unwrap();
        host.store().lock().insert_favor(&image).unwrap();
        let ids = [file.id, image.id];
        let revision = host.favorite_drag_revision().unwrap();
        let start = || {
            let lease = host.acquire_native_incoming_drag("panel", 909).unwrap();
            let ticket = host.macos_panel_drag_ticket(lease, ORPHANS, &ids, &revision).unwrap();
            let export = host.prepare_macos_panel_drag_out(ticket).unwrap();
            let out = receiver.path().join(export.promise_name(1).unwrap().to_str().unwrap());
            (lease, export, out)
        };
        let (lease, mut export, out) = start();
        assert!(export.verify());
        assert_eq!(export.items()[0][0].0, c"public.file-url");
        assert_eq!(export.items()[1][0].0, c"public.png");
        assert!(!out.exists() && export.accept_promises());
        assert!(host.release_native_incoming_drag(lease));
        export.write_promise(1, &out).unwrap();
        assert_eq!(fs::read(&out).unwrap(), bytes);
        assert!(export.write_promise(1, &out).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "original");
        let (lease, mut stale, out) = start();
        assert!(stale.accept_promises());
        assert!(host.release_native_incoming_drag(lease));
        fs::rename(&path, receiver.path().join("old")).unwrap();
        fs::write(&path, "original").unwrap();
        assert!(stale.write_promise(1, &out).is_err() && !out.exists());
        let (lease, mut changed, out) = start();
        fs::write(&asset, "changed").unwrap();
        assert!(!changed.verify());
        assert!(host.release_native_incoming_drag(lease));
        assert!(!changed.accept_promises() && !out.exists());
        assert_eq!(host.favorite_drag_revision().unwrap(), revision);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_panel_copy_private_board_does_not_paste_or_follow_a_new_page() {
        let (_root, host) = fixture();
        let a = text("first", None);
        let b = text("second", None);
        host.store().lock().insert_favor(&a).unwrap();
        host.store().lock().insert_favor(&b).unwrap();
        let ids = [b.id, a.id];
        page(&host, ROOT);
        host.panel_show(&json!({})).unwrap();
        assert_eq!(host.panel_native_snapshot()["folderId"], ORPHANS);
        let revision = host.favorite_drag_revision().unwrap();
        let generation = host.inner.lock().chrome_presentation_epochs[1];
        assert!(host.apply_native_panel_page(generation, 909, false, ROOT));
        let old = host.capture_native_panel_action(None).unwrap();
        assert!(host.apply_native_panel_page(generation, 909, true, ORPHANS));
        assert_eq!(host.panel_native_snapshot()["folderId"], ORPHANS);
        assert!(Selection::panel(&host, &ids, &revision, &old).is_err());
        assert!(host
            .macos_copy_panel_favorites(&ids, &revision, 0, &old)
            .is_err());
        let plan = || {
            let (selection, rows) = capture_page(&host, &ids, &revision).unwrap();
            MacListPaste::prepare(&host, selection, &rows).unwrap()
        };
        let prepared = plan();
        let version = prepared.version;
        prepared.copy_favorites(&host, version).unwrap();
        assert_eq!(host.favorite_drag_revision().unwrap(), revision);
        assert!(host.panel_native_snapshot()["visible"].as_bool().unwrap());
        let bad = plan();
        let wrong = bad.version + (1_i64 << 32);
        assert!(bad.copy_favorites(&host, wrong).is_err());
        assert!(plan()
            .deliver(
                &host,
                &AtomicBool::new(false),
                || panic!("copy must not begin paste"),
                |_, _, _| panic!(),
            )
            .is_err());
        let changed = plan();
        let version = changed.version;
        host.inner.lock().macos_mask_epoch += 2;
        assert!(changed.copy_favorites(&host, version).is_err());
        let closed = plan();
        let version = closed.version;
        host.apply_panel_hide();
        assert!(closed.copy_favorites(&host, version).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_panel_copy_private_board_preserves_managed_images_and_checked_file_urls() {
        use std::fs;
        let (root, host) = fixture();
        page(&host, ORPHANS);
        let path = root.path().join("example.txt");
        fs::write(&path, "file").unwrap();
        let mut file = text("file", None);
        file.kind = ClipKind::FileClipItem;
        file.file_paths = vec![path.to_string_lossy().into_owned()];
        let mut image = text("image", None);
        image.kind = ClipKind::ImageClipItem;
        let dir = host.inner.lock().paths.image_temp.clone();
        fs::create_dir_all(&dir).unwrap();
        let asset = dir.join("panel.png");
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(3, 2)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        fs::write(&asset, png.get_ref()).unwrap();
        image.image_path = Some(asset.to_string_lossy().into_owned());
        let words = text("words", None);
        for row in [&image, &words, &file] {
            host.store().lock().insert_favor(row).unwrap();
        }
        let ids = [image.id, words.id, file.id];
        let revision = host.favorite_drag_revision().unwrap();
        let plan = || {
            let (selection, rows) = capture_page(&host, &ids, &revision)?;
            MacListPaste::prepare(&host, selection, &rows)
        };
        let ok = plan().unwrap();
        let version = ok.version;
        ok.copy_favorites(&host, version).unwrap();
        let stale = plan().unwrap();
        let version = stale.version;
        fs::rename(&path, root.path().join("old.txt")).unwrap();
        fs::write(&path, "file").unwrap();
        assert!(stale.copy_favorites(&host, version).is_err());
        let changed = plan().unwrap();
        let version = changed.version;
        fs::write(&asset, "replacement").unwrap();
        assert!(changed.copy_favorites(&host, version).is_err());
        assert!(plan().is_err());
    }
}

#[cfg(target_os = "macos")]
mod outgoing {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    fn start(host: &HostState) -> u64 {
        let mut inner = host.inner.lock();
        inner.config.mask_sensitive_text = false;
        inner.config.plain_text_paste_by_default = false;
        inner.config.paste_with_new_line = false;
        inner.config.standard_paste = false;
        drop(inner);
        host.acquire_native_incoming_drag("clipboard", 100).unwrap()
    }

    fn history(host: &HostState, lease: u64, ids: &[String]) -> Result<MacDragExport, String> {
        let (_, shown) = host.macos_history_page(|| ());
        host.prepare_macos_drag_out(
            ids, shown.as_ref(), None, lease, host.macos_drag_ticket().unwrap(),
        )
    }

    #[test]
    fn macos_drag_out_preserves_text_rich_formats_order_and_mask_epoch() {
        let (_root, host) = fixture();
        let mut first = ClipRecord::new_text("甲", "fixture");
        first.kind = ClipKind::HtmlClipItem;
        first.html_data = Some("<b>甲</b>".into());
        let second = ClipRecord::new_text("乙", "fixture");
        let ids = [second.id.clone(), first.id.clone()];
        host.store().lock().insert_clips(&[first, second]).unwrap();
        let lease = start(&host);
        let export = history(&host, lease, &ids).unwrap();
        assert!(export.verify());
        assert_eq!(export.items().len(), 1);
        let parts = &export.items()[0];
        assert!(parts.iter().any(|(kind, bytes)| *kind == c"public.utf8-plain-text"
            && bytes == "乙\r\n甲".as_bytes()));
        assert!(parts.iter().any(|(kind, _)| *kind == c"public.html"));
        host.inner.lock().config.plain_text_paste_by_default = true;
        assert!(!export.verify());
        let plain = history(&host, lease, &ids).unwrap();
        assert_eq!(plain.items()[0].len(), 1);
        assert_eq!(plain.items()[0][0].0, c"public.utf8-plain-text");
        host.inner.lock().config.mask_sensitive_text = true;
        assert!(host.macos_drag_ticket().is_none() && !plain.verify());
        let mut inner = host.inner.lock();
        inner.config.mask_sensitive_text = false;
        inner.macos_mask_epoch += 2;
        drop(inner);
        assert!(!plain.verify());
        assert!(history(&host, lease, &[ids[0].clone(), ids[0].clone()]).is_err());
        assert!(host.release_native_incoming_drag(lease));
    }

    #[test]
    fn macos_drag_out_checks_files_as_one_batch_and_retires_on_replacement() {
        let (root, host) = fixture();
        let dir = root.path().join("folder");
        let file = root.path().join("a #1.txt");
        fs::create_dir(&dir).unwrap();
        fs::write(&file, "sample").unwrap();
        let mut files = ClipRecord::new_text("", "fixture");
        files.kind = ClipKind::FileClipItem;
        files.file_paths = vec![file.to_str().unwrap().into(), dir.to_str().unwrap().into()];
        let text = ClipRecord::new_text("text", "fixture");
        let ids = [files.id.clone(), text.id.clone()];
        host.store().lock().insert_clips(&[files, text]).unwrap();
        let lease = start(&host);
        let export = history(&host, lease, &ids[..1]).unwrap();
        assert!(export.verify());
        assert_eq!(export.items().len(), 2);
        for item in export.items() {
            assert_eq!(item.len(), 1);
            assert_eq!(item[0].0, c"public.file-url");
        }
        assert!(export.items()[0][0].1.ends_with(b"a%20%231.txt"));
        assert!(export.items()[1][0].1.ends_with(b"/folder"));
        fs::write(&file, "changed size").unwrap();
        assert!(!export.verify());
        let next = history(&host, lease, &ids[..1]).unwrap();
        let old = root.path().join("old.txt");
        fs::rename(&file, &old).unwrap();
        symlink(&old, &file).unwrap();
        assert!(!next.verify());
        assert!(history(&host, lease, &ids[..1]).is_err());
        fs::remove_file(&file).unwrap();
        fs::rename(&old, &file).unwrap();
        assert!(history(&host, lease, &ids).is_err());
        let last = history(&host, lease, &ids[..1]).unwrap();
        host.release_native_incoming_drag(lease);
        assert!(!last.verify());
    }

    #[test]
    fn macos_drag_out_mixed_promises_follow_selection_and_publish_exact_images_once() {
        let (root, host) = fixture();
        let local = tempfile::tempdir_in(root.path().parent().unwrap()).unwrap();
        let a = local.path().join("a 甲.txt");
        let b = local.path().join("b.txt");
        fs::write(&a, "one").unwrap();
        fs::write(&b, "two").unwrap();
        let mut files = ClipRecord::new_text("", "fixture");
        files.kind = ClipKind::FileClipItem;
        files.file_paths = vec![a.to_str().unwrap().into(), b.to_str().unwrap().into()];
        let image = |name: &str, format| {
            let path = host.inner.lock().paths.image_temp.join(name);
            let mut buffer = std::io::Cursor::new(Vec::new());
            image::DynamicImage::new_rgb8(5, 7).write_to(&mut buffer, format).unwrap();
            let bytes = buffer.into_inner();
            fs::write(&path, &bytes).unwrap();
            let mut row = ClipRecord::new_text("", "fixture");
            row.kind = ClipKind::ImageClipItem;
            row.image_path = Some(path.to_str().unwrap().into());
            row.content_hash = crate::model::sha256_hex(&bytes);
            (row, bytes)
        };
        let (png, original_png) = image("drag.png", image::ImageFormat::Png);
        let (jpeg, original_jpeg) = image("drag.jpg", image::ImageFormat::Jpeg);
        let ids = [png.id.clone(), files.id.clone(), jpeg.id.clone()];
        host.store().lock().insert_clips(&[jpeg, files, png]).unwrap();
        let lease = start(&host);
        let mut export = history(&host, lease, &ids).unwrap();
        assert_eq!(export.items().len(), 4);
        assert_eq!(export.items()[0].len(), 1);
        assert_eq!(export.items()[0][0].0, c"public.png");
        assert_eq!(export.items()[1][0].0, c"public.file-url");
        assert!(export.items()[1][0].1.ends_with(b"a%20%E7%94%B2.txt"));
        assert!(export.items()[2][0].1.ends_with(b"b.txt"));
        assert_eq!(export.items()[3].len(), 1);
        assert_eq!(export.items()[3][0].0, c"public.jpeg");
        assert!(export.promise_name(1).is_none() && export.promise_name(2).is_none());
        let destination = |index| local.path().join(export.promise_name(index).unwrap().to_str().unwrap());
        let first = destination(0);
        let last = destination(3);
        assert!(first.file_name().unwrap().to_str().unwrap().starts_with("EaClip-01-"));
        assert!(last.file_name().unwrap().to_str().unwrap().starts_with("EaClip-04-"));
        assert_eq!(last.extension().unwrap(), "jpg");
        assert!(export.verify() && export.accept_promises());
        assert!(!export.accept_promises());
        assert!(host.release_native_incoming_drag(lease));
        assert!(!export.current() && !first.exists() && !last.exists());
        // Receivers may request the items out of order, after mouse-up.
        export.write_promise(3, &last).unwrap();
        export.write_promise(0, &first).unwrap();
        assert_eq!(fs::read(&first).unwrap(), original_png);
        assert_eq!(fs::read(&last).unwrap(), original_jpeg);
        fs::remove_file(&first).unwrap();
        assert!(export.write_promise(0, &first).is_err() && !first.exists());
        assert_eq!(fs::read_to_string(a).unwrap(), "one");
        assert_eq!(fs::read_to_string(b).unwrap(), "two");
    }

    #[test]
    fn macos_drag_out_mixed_promises_reject_cancel_mask_replacement_and_unsafe_targets() {
        let (root, host) = fixture();
        let local = tempfile::tempdir_in(root.path().parent().unwrap()).unwrap();
        let source = local.path().join("source.txt");
        let target = local.path().join("target");
        fs::write(&source, "original").unwrap();
        fs::create_dir(&target).unwrap();
        let mut files = ClipRecord::new_text("", "fixture");
        files.kind = ClipKind::FileClipItem;
        files.file_paths = vec![source.to_str().unwrap().into()];
        let path = host.inner.lock().paths.image_temp.join("drag.png");
        let mut buffer = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(4, 3).write_to(&mut buffer, image::ImageFormat::Png).unwrap();
        let bytes = buffer.into_inner();
        fs::write(&path, &bytes).unwrap();
        let mut row = ClipRecord::new_text("", "fixture");
        row.kind = ClipKind::ImageClipItem;
        row.image_path = Some(path.to_str().unwrap().into());
        row.content_hash = crate::model::sha256_hex(&bytes);
        let ids = [files.id.clone(), row.id.clone()];
        host.store().lock().insert_clips(&[files, row]).unwrap();
        let offer = |accept: bool| {
            let lease = start(&host);
            let mut export = history(&host, lease, &ids).unwrap();
            let leaf = export.promise_name(1).unwrap().to_str().unwrap().to_owned();
            assert!(export.verify());
            if accept {
                assert!(export.accept_promises());
            }
            assert!(host.release_native_incoming_drag(lease));
            (export, leaf)
        };
        let (mut cancelled, name) = offer(false);
        assert!(!cancelled.accept_promises());
        assert!(cancelled.write_promise(1, &target.join(name)).is_err());
        let (mut conflict, name) = offer(true);
        let existing = target.join(name);
        fs::write(&existing, "untouched").unwrap();
        assert!(conflict.write_promise(1, &existing).is_err());
        assert_eq!(fs::read_to_string(&existing).unwrap(), "untouched");
        fs::remove_file(existing).unwrap();
        let (mut renamed, _) = offer(true);
        assert!(renamed.write_promise(1, &target.join("other.png")).is_err());
        let (mut private, name) = offer(true);
        assert!(private.write_promise(1, &path.with_file_name(name)).is_err());
        let (mut linked, name) = offer(true);
        let link = local.path().join("linked");
        symlink(&target, &link).unwrap();
        assert!(linked.write_promise(1, &link.join(name)).is_err());
        let (mut masked, name) = offer(true);
        host.inner.lock().macos_mask_epoch += 2;
        assert!(masked.write_promise(1, &target.join(name)).is_err());
        let (mut replaced, name) = offer(true);
        fs::rename(&source, local.path().join("old")).unwrap();
        fs::write(&source, "original").unwrap();
        assert!(replaced.write_promise(1, &target.join(name)).is_err());
        let (mut changed, name) = offer(true);
        let later = ClipRecord::new_text("later", "fixture");
        host.store().lock().insert_clip(&later, true).unwrap();
        assert!(changed.write_promise(1, &target.join(name)).is_err());
        assert_eq!(fs::read(path).unwrap(), bytes);
        assert_eq!(fs::read_dir(target).unwrap().count(), 0);
    }

    #[test]
    fn macos_drag_out_binds_favorite_revision_history_page_and_image_bytes() {
        let (_root, host) = fixture();
        let path = host.inner.lock().paths.image_temp.join("drag.png");
        let mut file = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(4, 3)
            .write_to(&mut file, image::ImageFormat::Png).unwrap();
        let png = file.into_inner();
        fs::write(&path, &png).unwrap();
        let mut image = ClipRecord::new_text("", "fixture");
        image.kind = ClipKind::ImageClipItem;
        image.image_path = Some(path.to_str().unwrap().to_owned());
        image.content_hash = crate::model::sha256_hex(&png);
        host.store().lock().insert_clip(&image, true).unwrap();
        let favorite = FavorRecord::from_clip(&image, None);
        host.store().lock().insert_favor(&favorite).unwrap();
        let lease = start(&host);
        let ids = [image.id.clone()];
        let export = history(&host, lease, &ids).unwrap();
        assert_eq!(export.items()[0], vec![(c"public.png", png.clone())]);
        let (_, old_page) = host.macos_history_page(|| ());
        let revision = host.favorite_drag_revision().unwrap();
        let prepare = |rev: &str| host.prepare_macos_drag_out(
            std::slice::from_ref(&favorite.id), None, Some(rev), lease, host.macos_drag_ticket().unwrap(),
        );
        assert!(prepare("invalid").is_err());
        let saved = prepare(&revision).unwrap();
        assert!(saved.verify());
        assert_eq!(saved.items()[0], vec![(c"public.png", png)]);
        fs::write(&path, "replaced").unwrap();
        assert!(!saved.verify());
        assert!(history(&host, lease, &ids).is_err());
        let later = ClipRecord::new_text("later", "fixture");
        host.store().lock().insert_clip(&later, true).unwrap();
        assert!(host.prepare_macos_drag_out(
            &[later.id], old_page.as_ref(), None, lease, host.macos_drag_ticket().unwrap(),
        ).is_err());
        let selected = ClipRecord::new_text("selection", "fixture");
        host.store().lock().insert_clip(&selected, true).unwrap();
        let current = history(&host, lease, std::slice::from_ref(&selected.id)).unwrap();
        host.store().lock().delete_clip(&selected.id).unwrap();
        assert!(!current.verify());
    }
}

#[test]
fn macos_notice_paste_binds_card_policy_revision_epoch_and_idle_output() {
    static EPOCH: AtomicU64 = AtomicU64::new(7);
    fn current(epoch: u64) -> bool {
        EPOCH.load(Ordering::Acquire) == epoch
    }
    let (_root, host, mut rx) = notice_fixture();
    host.config_update(&json!({"showCopyMessage":true}))
        .unwrap();
    host.inner.lock().window_visible = false;
    let mut rich = ClipRecord::new_text("first", "fixture");
    rich.kind = ClipKind::HtmlClipItem;
    rich.html_data = Some("<b>first</b>".into());
    let mut saved = save_notice(&host, &rich);
    let card = Arc::new(rx.try_recv().unwrap());
    save_notice(&host, &ClipRecord::new_text("second", "fixture"));
    let other = Arc::new(rx.try_recv().unwrap());
    let capture = |at, epoch| Selection::notice(&host, card.clone(), at, epoch, current);
    assert!(capture(Instant::now() - Duration::from_secs(1), 7).is_err());
    assert!(capture(Instant::now() + Duration::from_secs(1), 7).is_err());
    assert!(capture(Instant::now(), 6).is_err());
    let (selection, rows) = capture(Instant::now(), 7).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, saved.id);
    assert_eq!(rows[0].html_data, rich.html_data);
    let hidden = host.inner.lock().deferred_hidden.clone();
    hidden.lock().insert(saved.id.clone());
    assert!(!selection.current(&host));
    hidden.lock().remove(&saved.id);
    host.inner.lock().qp.overlay_visible = true;
    assert!(!selection.current(&host));
    host.inner.lock().qp.overlay_visible = false;
    host.inner.lock().fifo = Some(vec![saved.id.clone()]);
    assert!(!selection.current(&host));
    host.inner.lock().fifo = None;
    host.inner.lock().spa_overlay_open = true;
    assert!(!selection.current(&host));
    host.inner.lock().spa_overlay_open = false;
    assert!(selection.current(&host));
    EPOCH.store(9, Ordering::Release);
    assert!(!selection.current(&host));
    assert!(capture(Instant::now(), 7).is_err());
    assert!(capture(Instant::now(), 9).is_ok());
    saved.html_data = Some("<i>first</i>".into());
    host.store().lock().save_clip(&saved).unwrap();
    assert!(capture(Instant::now(), 9).is_err());
    assert!(!card.paste_attempted());
    host.set_clip_monitor_live(false);
    host.set_clip_monitor_live(true);
    assert!(Selection::notice(&host, other, Instant::now(), 9, current).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_notice_paste_private_board_checks_target_version_and_single_press() {
    use std::cell::Cell;
    static EPOCH: AtomicU64 = AtomicU64::new(0);
    let (_root, host, mut rx) = notice_fixture();
    host.config_update(&json!({"showCopyMessage":true}))
        .unwrap();
    for mode in 0..8 {
        let text = format!("private-notice-{mode}");
        save_notice(&host, &ClipRecord::new_text(&text, "fixture"));
        let card = Arc::new(rx.try_recv().unwrap());
        let capture = || {
            Selection::notice(&host, card.clone(), Instant::now(), 5, |epoch| {
                EPOCH.load(Ordering::Acquire) == epoch
            })
        };
        EPOCH.store(5, Ordering::Release);
        if mode == 0 {
            // The public entry must stay inert in a headless run. All actual
            // publication checks below target a private board and fake AX.
            let absent = unsafe { MacPasteTarget::from_raw(std::ptr::null_mut()) };
            assert!(host
                .macos_paste_notice(card.clone(), absent, 0, Instant::now(), 5, |_| true)
                .is_err());
            assert!(!card.paste_attempted());
        }
        let (selection, rows) = capture().unwrap();
        let mut plan = MacListPaste::prepare(&host, selection, &rows).unwrap();
        let version = plan.version;
        if mode == 1 {
            plan.version += 1_i64 << 32;
        }
        let checks = Cell::new(0);
        let presses = Cell::new(0);
        let result = plan.deliver(
            &host,
            &AtomicBool::new(false),
            || if mode == 2 { Err(retired()) } else { Ok(()) },
            |actual, press, gate| {
                if !press {
                    assert_eq!(actual, version);
                    checks.set(checks.get() + 1);
                    if mode == 3 {
                        return Err(retired());
                    }
                    if mode == 4 {
                        EPOCH.store(7, Ordering::Release);
                    }
                } else {
                    assert_ne!(actual, version);
                    assert!(card.paste_attempted());
                    if mode == 5 {
                        return Err(retired());
                    }
                    if mode == 6 {
                        EPOCH.store(7, Ordering::Release);
                    }
                    if !gate() {
                        return Err(retired());
                    }
                    presses.set(presses.get() + 1);
                    if mode == 7 {
                        return Err(retired());
                    }
                }
                Ok(())
            },
        );
        assert_eq!(checks.get(), if matches!(mode, 1 | 2) { 0 } else { 1 });
        assert_eq!(presses.get(), if matches!(mode, 0 | 7) { 1 } else { 0 });
        assert_eq!(result.is_ok(), mode == 0);
        assert_eq!(card.paste_attempted(), mode == 0 || mode >= 5);
        if mode >= 5 {
            let error = result.unwrap_err();
            assert!(!error.contains(&text));
            assert!(error.starts_with("请勿重复粘贴") || error.starts_with("Do not paste again"));
        }
        if card.paste_attempted() {
            EPOCH.store(5, Ordering::Release);
            assert!(capture().is_err());
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_notice_paste_private_board_rechecks_files_before_write_and_press() {
    let (root, host, mut rx) = notice_fixture();
    host.config_update(&json!({"showCopyMessage":true}))
        .unwrap();
    for before_write in [true, false] {
        let path = root.path().join(format!("ref-{before_write}.txt"));
        std::fs::write(&path, b"original").unwrap();
        let mut file = ClipRecord::new_text(format!("ref-{before_write}"), "fixture");
        file.kind = ClipKind::FileClipItem;
        file.file_paths = vec![path.to_str().unwrap().to_owned()];
        save_notice(&host, &file);
        let card = Arc::new(rx.try_recv().unwrap());
        let (selection, rows) =
            Selection::notice(&host, card.clone(), Instant::now(), 1, |_| true).unwrap();
        let plan = MacListPaste::prepare(&host, selection, &rows).unwrap();
        if before_write {
            std::fs::rename(&path, root.path().join("old.txt")).unwrap();
            std::fs::write(&path, b"replacement").unwrap();
        }
        let result = plan.deliver(
            &host,
            &AtomicBool::new(false),
            || {
                assert!(!before_write);
                Ok(())
            },
            |_, press, gate| {
                if press {
                    std::fs::write(&path, b"changed while querying target").unwrap();
                    assert!(!gate());
                    return Err(retired());
                }
                Ok(())
            },
        );
        assert!(result.is_err());
        assert_eq!(card.paste_attempted(), !before_write);
    }
    // A managed image has an expected digest even before the user clicks.
    // A different, equally decodable PNG under its old name cannot be used.
    let folder = host.inner.lock().paths.image_temp.clone();
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("notice.png");
    let write_png = |w| {
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(w, 2)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        std::fs::write(&path, png.get_ref()).unwrap();
        crate::model::sha256_hex(png.get_ref())
    };
    let mut image = ClipRecord::new_text("", "fixture");
    image.kind = ClipKind::ImageClipItem;
    image.image_path = Some(path.to_str().unwrap().to_owned());
    image.content_hash = write_png(2);
    save_notice(&host, &image);
    let card = Arc::new(rx.try_recv().unwrap());
    assert_ne!(write_png(3), image.content_hash);
    let (selection, rows) =
        Selection::notice(&host, card.clone(), Instant::now(), 1, |_| true).unwrap();
    assert!(MacListPaste::prepare(&host, selection, &rows).is_err());
    assert!(!card.paste_attempted());
}

#[test]
fn macos_list_shortcut_rejects_changed_rows_busy_store_and_replaced_connection() {
    let (_root, host) = fixture();
    let (_other_root, other) = fixture();
    let mut row = ClipRecord::new_text("original", "fixture");
    let second = ClipRecord::new_text("second", "fixture");
    let ids = [row.id.clone(), second.id.clone()];
    host.store()
        .lock()
        .insert_clips(&[row.clone(), second])
        .unwrap();
    let (displayed, stamp) =
        host.macos_history_page(|| host.store().lock().get_clip(&ids[0]).unwrap());
    let shown = stamp.unwrap();
    assert!(shown.current(&host));
    assert!(!shown.current(&other));
    {
        let store = host.store();
        let _busy = store.lock();
        assert!(!shown.current(&host));
    }
    assert!(!shown.matches(&capture(&host, &ids, false, false).unwrap().0));
    assert!(!shown.matches(&capture(&host, &ids[..1], false, true).unwrap().0));
    assert!(shown.matches(&capture(&host, &ids[..1], false, false).unwrap().0));
    row.body_text = Some("edited under the same ID".into());
    host.store().lock().save_clip(&row).unwrap();
    assert_eq!(displayed.body_text.as_deref(), Some("original"));
    assert!(!shown.current(&host));
    let (selection, _) = capture(&host, &ids[..1], false, false).unwrap();
    assert!(!shown.matches(&selection));
    assert!(host
        .macos_history_page(|| ())
        .1
        .unwrap()
        .matches(&selection));
    let (_, race) = host.macos_history_page(|| {
        row.body_text = Some("changed while loading".into());
        host.store().lock().save_clip(&row).unwrap();
    });
    assert!(race.is_none());
}

#[test]
fn macos_list_enter_requires_every_rendered_id_in_order_on_the_same_page() {
    let (_root, host) = fixture();
    let a = ClipRecord::new_text("first", "fixture");
    let mut b = ClipRecord::new_text("second", "fixture");
    host.store()
        .lock()
        .insert_clips(&[a.clone(), b.clone()])
        .unwrap();
    let ids = [b.id.clone(), a.id.clone()];
    let (_, stamp) = host.macos_history_page(|| ());
    let stamp = stamp.unwrap();
    let (both, _) = capture(&host, &ids, false, false).unwrap();
    assert!(stamp.matches_enter(&both, &ids));
    assert!(!stamp.matches(&both));
    assert!(!stamp.matches_enter(&both, &[a.id.clone(), b.id.clone()]));
    assert!(!stamp.matches_enter(&both, &[b.id.clone(), b.id.clone()]));
    assert!(!stamp.matches_enter(&both, &ids[..1]));
    assert!(!stamp.matches_enter(&both, &[]));
    let (plain, _) = capture(&host, &ids, false, true).unwrap();
    assert!(!stamp.matches_enter(&plain, &ids));
    let (one, _) = capture(&host, &ids[..1], false, false).unwrap();
    assert!(stamp.matches_enter(&one, &ids[..1]));
    assert!(!stamp.matches_enter(&one, &ids));

    b.body_text = Some("changed under the same ID".into());
    host.store().lock().save_clip(&b).unwrap();
    assert!(!stamp.matches_enter(&both, &ids));
    let (reloaded, _) = capture(&host, &ids, false, false).unwrap();
    assert!(!stamp.matches_enter(&reloaded, &ids));
    let (_, fresh) = host.macos_history_page(|| ());
    assert!(fresh.unwrap().matches_enter(&reloaded, &ids));
}

#[test]
fn macos_list_shortcut_binds_search_results_before_first_paint() {
    let (_root, host) = fixture();
    let mut item = ClipRecord::new_text("matching preview", "fixture");
    host.store().lock().insert_clip(&item, true).unwrap();
    let ids = [item.id.clone()];
    for query in ["", "matching"] {
        let (result, stamp) = host.macos_history_page(|| {
            host.search_items(&serde_json::json!({
                "webSessionId": "history-shortcut", "query": query, "take": 10
            }))
        });
        let shown = result.unwrap();
        assert_eq!(shown["items"][0]["id"], ids[0]);
        let stamp = stamp.unwrap();
        assert!(stamp.matches(&capture(&host, &ids, false, false).unwrap().0));
        // Edits between the worker reply and the first UI frame must not
        // authorize a replacement under the same ID.
        item.body_text.as_mut().unwrap().push('!');
        host.store().lock().save_clip(&item).unwrap();
        assert!(!stamp.current(&host));
        assert!(!stamp.matches(&capture(&host, &ids, false, false).unwrap().0));
    }
}

#[test]
fn macos_list_paste_admits_only_complete_copyable_batches() {
    let mut ids: Vec<_> = (0..50).map(|id| id.to_string()).collect();
    assert!(validate_batch(&ids, false).is_ok());
    assert!(validate_batch(&ids, true).is_err());
    ids.push("50".into());
    assert!(validate_batch(&ids, false).is_err());
    assert!(validate_batch(&[], false).is_err());
    assert!(validate_batch(&["a".into(), "a".into()], false).is_err());
    let mut item = ClipRecord::new_text("test", "fixture");
    for kind in [
        ClipKind::CmdClipItem,
        ClipKind::StepClipItem,
        ClipKind::ActionClipItem,
        ClipKind::FavoriteClipItem,
    ] {
        item.kind = kind;
        assert!(validate_item(&item, false).is_err());
        assert!(validate_item(&item, true).is_err());
    }
    item.kind = ClipKind::FileClipItem;
    assert!(validate_item(&item, false).is_err());
    item.file_paths = vec!["test".into()];
    assert!(validate_item(&item, false).is_ok());
    assert!(validate_item(&item, true).is_err());
    item.kind = ClipKind::ImageClipItem;
    item.image_path = Some("test".into());
    assert!(validate_item(&item, false).is_ok());
    assert!(validate_item(&item, true).is_err());
    item.kind = ClipKind::HtmlClipItem;
    item.body_text = None;
    item.html_data = Some("<strong>text</strong>".into());
    assert!(validate_item(&item, true).is_ok());
    item.storage_revision = Some("core2:unprojected".into());
    assert!(validate_item(&item, false).is_err());
}

#[test]
fn macos_history_text_projection_uses_only_bodies_in_selection_order() {
    let first = ClipRecord::new_text("  甲\nA<&> ", "fixture");
    let mut second = ClipRecord::new_text("乙", "fixture");
    second.kind = ClipKind::HtmlClipItem;
    second.html_data = Some(r#"<a href="https://invalid/">hidden</a>"#.into());
    let mut image = ClipRecord::new_text("/private/photo.png", "fixture");
    image.kind = ClipKind::ImageClipItem;
    image.image_path = image.body_text.clone();
    let mut file = ClipRecord::new_text("not a body", "fixture");
    file.kind = ClipKind::FileClipItem;
    file.file_paths = vec!["/private/private.txt".into()];
    let mut link = ClipRecord::new_text("https://example.invalid/", "fixture");
    link.kind = ClipKind::LinkClipItem;
    link.title = Some("/private/not-body".into());
    let mut legacy = ClipRecord::new_text("", "fixture");
    legacy.kind = ClipKind::QQRichTextItem;
    legacy.html_data = Some(r#"<b>丙</b>"#.into());
    let rows = [
        first.clone(),
        image.clone(),
        second,
        file.clone(),
        legacy,
        link,
        ClipRecord::new_text("乙", "fixture"),
    ];
    assert_eq!(
        join_history_text(&rows, true).unwrap(),
        "  甲\nA<&> \r\n乙\r\n丙\r\nhttps://example.invalid/\r\n乙"
    );
    let mut reverse = rows;
    reverse.reverse();
    assert_eq!(
        join_history_text(&reverse, true).unwrap(),
        "乙\r\nhttps://example.invalid/\r\n丙\r\n乙\r\n  甲\nA<&> "
    );
    assert_eq!(
        join_history_text(&[file.clone(), first.clone()], true).unwrap(),
        "  甲\nA<&> "
    );
    assert!(join_history_text(&[file.clone(), image], true).is_err());
    assert!(join_history_text(&[first.clone()], true).is_err());
    for text in ["", "\0", "a\0b"] {
        assert!(
            join_history_text(&[file.clone(), ClipRecord::new_text(text, "fixture")], true).is_err()
        );
    }
    let mut action = first;
    action.kind = ClipKind::ActionClipItem;
    assert!(join_history_text(&[file, action], true).is_err());
}

#[test]
fn macos_history_text_budget_includes_the_join_separator() {
    let mut file = ClipRecord::new_text("ignored", "fixture");
    file.kind = ClipKind::FileClipItem;
    let mut large = ClipRecord::new_text("", "fixture");
    large.body_text = Some("x".repeat(MAX_LIST_TEXT_BYTES - 3));
    let mut rows = [large, file, ClipRecord::new_text("z", "fixture")];
    assert_eq!(
        join_history_text(&rows, true).unwrap().len(),
        MAX_LIST_TEXT_BYTES
    );
    rows[2].body_text = Some("yz".into());
    assert!(join_history_text(&rows, true).is_err());
}

fn mixed_history_fixture(host: &HostState) -> [String; 4] {
    // No fixture file or image exists. Reading either path would fail.
    let mut image = ClipRecord::new_text("image note", "fixture");
    image.kind = ClipKind::ImageClipItem;
    image.image_path = Some("/nonexistent/missing.png".into());
    let mut file = ClipRecord::new_text("file note", "fixture");
    file.kind = ClipKind::FileClipItem;
    file.file_paths = (0..51)
        .map(|i| format!("/nonexistent/missing-{i}.txt"))
        .collect();
    let rows = [
        ClipRecord::new_text("甲", "test"),
        image,
        ClipRecord::new_text("乙", "test"),
        file,
    ];
    host.store().lock().insert_clips(&rows).unwrap();
    rows.each_ref().map(|row| row.id.clone())
}

#[test]
fn macos_history_text_retires_changed_hidden_missing_or_reordered_records() {
    let (_root, host) = fixture();
    let (_other_root, other) = fixture();
    let mut ids = mixed_history_fixture(&host);
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    let read = |ids: &[String], page| {
        Selection::capture_history_text(
            &host,
            ids,
            page,
            HistoryText::Mixed,
            &ticket,
            Instant::now() + Duration::from_secs(10),
        )
    };
    let stamp = || host.macos_history_page(|| ()).1.unwrap();
    let shown = stamp();
    assert!(read(&ids, other.macos_history_page(|| ()).1.unwrap()).is_err());
    assert!(read(&[ids[0].clone(), "missing".into()], shown.clone()).is_err());
    assert!(read(
        &[ids[0].clone(), ids[1].clone(), ids[0].clone()],
        shown.clone()
    )
    .is_err());
    assert!(read(&[ids[0].clone(), ids[2].clone()], shown.clone()).is_err());
    assert!(read(&[ids[1].clone(), ids[3].clone()], shown.clone()).is_err());
    assert!(capture(&host, &ids, false, true).is_err());
    let (before, body) = read(&ids, shown.clone()).unwrap();
    assert_eq!(body, "甲\r\n乙");
    ids.reverse();
    let (mut selection, body) = read(&ids, shown.clone()).unwrap();
    assert_eq!(body, "乙\r\n甲");
    assert_ne!(before.revision, selection.revision);
    assert!(!before.current(&host));
    assert_eq!(selection.ids, ids);
    assert!(selection.plain && selection.opts.plain_text);
    selection.ids.swap(0, 2);
    assert!(selection.verify(&host).is_err());
    selection.ids.swap(0, 2);
    selection.verify(&host).unwrap();
    for id in &ids {
        let (visible, _) = read(&ids, shown.clone()).unwrap();
        host.inner.lock().deferred_hidden.lock().insert(id.clone());
        assert!(visible.verify(&host).is_err());
        assert!(read(&ids, shown.clone()).is_err());
        host.inner.lock().deferred_hidden.lock().remove(id);
    }
    for id in &ids {
        let page = stamp();
        let (live, _) = read(&ids, page.clone()).unwrap();
        let mut item = host.store().lock().get_clip(id).unwrap();
        item.title = Some("changed under same id".into());
        host.store().lock().save_clip(&item).unwrap();
        assert!(live.verify(&host).is_err());
        assert!(read(&ids, page).is_err());
    }
    host.retire_native_clipboard_list_input();
    assert!(read(&ids, stamp()).is_err());
    drop((before, selection));
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_history_text_private_copy_and_paste_recheck_skipped_media_and_board() {
    use std::cell::Cell;
    let (_root, host) = fixture();
    let ids = mixed_history_fixture(&host);
    host.inner.lock().config.paste_with_new_line = true;
    host.inner.lock().config.standard_paste = true;
    host.inner.lock().config.plain_text_paste_by_default = true;
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    let page = || host.macos_history_page(|| ()).1.unwrap();
    assert!(host
        .macos_prepare_history_text(&ids, page(), 0, &ticket)
        .is_err());
    // The ordinary preference still keeps non-text items and must check them.
    assert!(prepare(&host, &ids).is_err());
    let plan = || {
        MacListPaste::prepare_history_text(&host, &ids, page(), HistoryText::Mixed, &ticket).unwrap()
    };
    let copy = plan();
    assert!(host.macos_list_action_ready(Some(&copy)));
    assert!(copy.matches_history_text(&ids, copy.version));
    assert!(!copy.matches_history_text(&ids, copy.version + (1i64 << 32)));
    assert!(!copy.matches_history(&ids, copy.version));
    assert!(!copy.matches_text_result(&ids, false, copy.version));
    let mut reordered = ids.clone();
    reordered.swap(1, 3);
    assert!(!copy.matches_history_text(&reordered, copy.version));
    copy.copy_history(&host).unwrap();
    assert_eq!(
        host.store().lock().get_clip(&ids[0]).unwrap().usage_count,
        0
    );
    let mut stale = plan();
    stale.version += 1i64 << 32;
    assert!(stale.copy_history(&host).is_err());
    let changed = plan();
    let mut skipped = host.store().lock().get_clip(&ids[1]).unwrap();
    skipped.image_path = Some("/nonexistent/changed.png".into());
    host.store().lock().save_clip(&skipped).unwrap();
    assert!(changed.copy_history(&host).is_err());
    for change in [true, false] {
        let paste = plan();
        let presses = Cell::new(0);
        let result = paste.deliver(
            &host,
            &AtomicBool::new(false),
            || Ok(()),
            |_, press, gate| {
                if !press && change {
                    let mut file = host.store().lock().get_clip(&ids[3]).unwrap();
                    file.file_paths.clear();
                    file.file_paths.push("/nonexistent/replaced.txt".into());
                    host.store().lock().save_clip(&file).unwrap();
                }
                if press {
                    assert!(gate());
                    presses.set(presses.get() + 1);
                }
                Ok(())
            },
        );
        assert_eq!(result.is_ok(), !change);
        assert_eq!(presses.get(), usize::from(!change));
    }
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

fn large_mixed_fixture(host: &HostState, count: usize) -> (Vec<String>, Vec<String>) {
    host.inner.lock().config.mask_sensitive_text = false;
    let time = Utc::now();
    let text: Vec<_> = (0..count - 2).map(|n| match n {
        0 | 12 => " 甲\n🦀 ".to_owned(),
        _ => format!("row {n}"),
    }).collect();
    let mut rows: Vec<_> = text.iter().enumerate().map(|(n, body)| {
        let mut row = ClipRecord::new_text(body, "fixture");
        row.create_time = time;
        row.sub_index = n as i32;
        row
    }).collect();
    // No media path exists. Neither the note nor the path may be copied.
    let mut image = ClipRecord::new_text("image note", "fixture");
    image.kind = ClipKind::ImageClipItem;
    image.image_path = Some("/nonexistent/subset.png".into());
    let mut file = ClipRecord::new_text("file note", "fixture");
    file.kind = ClipKind::FileClipItem;
    file.file_paths = vec!["/nonexistent/subset.txt".into()];
    rows.rotate_left(17);
    rows.insert(1, image);
    rows.push(file);
    host.store().lock().insert_clips(&rows).unwrap();
    (rows.into_iter().map(|row| row.id).collect(), text)
}

#[test]
fn macos_history_subset_copy_orders_text_and_rechecks_omitted_media() {
    let (_root, host) = fixture();
    let (ids, text) = large_mixed_fixture(&host, 501);
    let page = host.macos_history_page(|| ()).1.unwrap();
    let read = |order| Selection::capture_history_text(
        &host, &ids, page.clone(), HistoryText::SubsetCopy { texts: text.len(), order },
        &host.capture_native_clipboard_action(None)?, Instant::now() + Duration::from_secs(10),
    );
    for order in [None, Some(MacHistoryOrder::OldestFirst), Some(MacHistoryOrder::NewestFirst)] {
        let (selection, body) = read(order).unwrap();
        let mut expected = text.clone();
        match order {
            None => expected.rotate_left(17),
            Some(MacHistoryOrder::OldestFirst) => {}
            Some(MacHistoryOrder::NewestFirst) => expected.reverse(),
        }
        assert_eq!(body, expected.join("\r\n"));
        assert_eq!(selection.ids, ids);
        assert!(selection.copy_only_text() && selection.plain && !selection.favorite);
        assert!(!page.matches_enter(&selection, &ids));
        selection.verify(&host).unwrap();
    }
    let (live, _) = read(None).unwrap();
    let last = ids.last().unwrap();
    let mut file = host.store().lock().get_clip(last).unwrap();
    file.file_paths = vec!["/nonexistent/replaced.txt".into()];
    host.store().lock().save_clip(&file).unwrap();
    assert!(live.verify(&host).is_err());
    drop(live);
    assert!(read(None).is_err());
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[test]
fn macos_history_subset_copy_requires_explicit_unmasked_complete_selection() {
    let (_root, host) = fixture();
    let (ids, text) = large_mixed_fixture(&host, 51);
    let page = host.macos_history_page(|| ()).1.unwrap();
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    let read = |ids: &[String], projection| Selection::capture_history_text(
        &host, ids, page.clone(), projection, &ticket, Instant::now() + Duration::from_secs(10),
    );
    let subset = |texts| HistoryText::SubsetCopy { texts, order: None };
    let projection = subset(text.len());
    assert!(capture(&host, &ids, false, false).is_err());
    assert!(read(&ids, HistoryText::Mixed).is_err());
    assert!(read(&ids, HistoryText::TimeCopy(MacHistoryOrder::NewestFirst)).is_err());
    assert!(read(&ids[..50], projection).is_err());
    for count in [0, text.len() - 1, text.len() + 1, ids.len()] {
        assert!(read(&ids, subset(count)).is_err());
    }
    for bad in ["", "missing", ids[1].as_str()] {
        let mut invalid = ids.clone();
        invalid[50] = bad.to_owned();
        assert!(read(&invalid, projection).is_err());
    }
    let (live, _) = read(&ids, projection).unwrap();
    host.inner.lock().deferred_hidden.lock().insert(ids[1].clone());
    assert!(!live.current(&host));
    host.inner.lock().deferred_hidden.lock().remove(&ids[1]);
    host.inner.lock().config.mask_sensitive_text = true;
    assert!(live.verify(&host).is_err());
    drop(live);
    assert!(read(&ids, projection).is_err());
    {
        let mut inner = host.inner.lock();
        inner.config.mask_sensitive_text = false;
        inner.macos_mask_epoch += 2;
    }
    assert!(read(&ids, projection).is_err());
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_history_subset_copy_private_board_never_activates_or_pastes() {
    let (_root, host) = fixture();
    let (ids, text) = large_mixed_fixture(&host, 51);
    let plan = || {
        let page = host.macos_history_page(|| ()).1.unwrap();
        MacListPaste::prepare_history_text(
            &host, &ids, page,
            HistoryText::SubsetCopy { texts: text.len(), order: Some(MacHistoryOrder::NewestFirst) },
            &host.capture_native_clipboard_action(None).unwrap(),
        ).unwrap()
    };
    let copy = plan();
    assert!(host.macos_list_action_ready(Some(&copy)));
    assert!(!copy.matches_history_text(&ids, copy.version));
    assert!(!copy.matches_history(&ids, copy.version));
    copy.copy_history(&host).unwrap();
    assert_eq!(host.store().lock().get_clip(&ids[0]).unwrap().usage_count, 0);
    assert!(plan().deliver(
        &host, &AtomicBool::new(false),
        || panic!("copy cannot activate a destination"),
        |_, _, _| panic!("copy cannot paste"),
    ).is_err());
    let mut stale = plan();
    stale.version += 1i64 << 32;
    assert!(stale.copy_history(&host).is_err());
    let masked = plan();
    host.inner.lock().macos_mask_epoch += 2;
    assert!(masked.copy_history(&host).is_err());
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

fn time_copy_fixture(host: &HostState) -> (Vec<String>, Vec<String>) {
    let start = Utc::now() - chrono::Duration::minutes(1);
    let rows: Vec<_> = (0..51)
        .map(|n| {
            let text = match n {
                0 | 12 => "  甲\n🦀 ".to_string(),
                _ => format!("row {n}"),
            };
            let mut row = ClipRecord::new_text(&text, "fixture");
            row.create_time = start + chrono::Duration::seconds(n / 2);
            row.sub_index = (n % 2) as i32;
            row.is_top = n == 28;
            row
        })
        .collect();
    let mut ids = rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>();
    ids.rotate_left(20);
    host.store().lock().insert_clips(&rows).unwrap();
    let expected = rows.into_iter().map(|row| row.body_text.unwrap()).collect();
    (ids, expected)
}

#[test]
fn macos_history_time_copy_orders_complete_text_without_expanding_paste() {
    let (_root, host) = fixture();
    let (ids, mut expected) = time_copy_fixture(&host);
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    let shown = host.macos_history_page(|| ()).1.unwrap();
    let read = |ids: &[String], order| {
        Selection::capture_history_text(
            &host, ids, shown.clone(), HistoryText::TimeCopy(order), &ticket,
            Instant::now() + Duration::from_secs(10),
        )
    };
    assert!(capture(&host, &ids, false, false).is_err());
    assert!(capture(&host, &ids, false, true).is_err());
    assert!(!MacHistoryOrder::text_copy_count(50));
    assert!(MacHistoryOrder::text_copy_count(51));
    for order in [MacHistoryOrder::OldestFirst, MacHistoryOrder::NewestFirst] {
        let (selection, body) = read(&ids, order).unwrap();
        assert_eq!(body, expected.join("\r\n"));
        assert_eq!(selection.ids, ids);
        assert!(selection.copy_only_text() && selection.plain && !selection.favorite);
        assert!(!shown.matches_enter(&selection, &ids));
        selection.verify(&host).unwrap();
        expected.reverse();
    }
    let order = MacHistoryOrder::OldestFirst;
    assert!(read(&ids[..50], order).is_err());
    for bad in ["", "missing", ids[0].as_str()] {
        let mut invalid = ids.clone();
        invalid[50] = bad.to_owned();
        assert!(read(&invalid, order).is_err());
    }
    let (live, _) = read(&ids, order).unwrap();
    host.inner.lock().deferred_hidden.lock().insert(ids[50].clone());
    assert!(live.verify(&host).is_err());
    host.inner.lock().deferred_hidden.lock().remove(&ids[50]);
    let mut row = host.store().lock().get_clip(&ids[50]).unwrap();
    row.body_text = Some("changed".into());
    host.store().lock().save_clip(&row).unwrap();
    assert!(live.verify(&host).is_err());
    assert!(read(&ids, order).is_err());
    drop(live);
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[test]
fn macos_history_time_copy_reads_beyond_one_page_and_rechecks_the_last_row() {
    let (_root, host) = fixture();
    let timestamp = Utc::now();
    let mut expected: Vec<_> = (0..501).map(|n| format!("第 {n} 条")).collect();
    let rows: Vec<_> = expected.iter().enumerate().map(|(n, body)| {
        let mut row = ClipRecord::new_text(body, "fixture");
        row.create_time = timestamp;
        row.sub_index = n as i32;
        row.is_top = n == 150;
        row
    }).collect();
    host.store().lock().insert_clips(&rows).unwrap();

    // Use the same incremental reads as the list. A 500-row query cap
    // must not become a selection cap once more records are loaded.
    let fetch = |skip: usize| host.search_items(&json!({
        "webSessionId": "time-copy", "skip": skip, "take": 100,
    })).unwrap();
    let (mut page, shown) = host.macos_history_page(|| fetch(0));
    let shown = shown.unwrap();
    let mut ids = Vec::new();
    for batch in 0..6 {
        let items = page["items"].as_array().unwrap();
        assert_eq!(items.len(), if batch == 5 { 1 } else { 100 });
        ids.extend(items.iter().map(|item| item["id"].as_str().unwrap().to_owned()));
        assert_eq!(page["nextSkip"].as_u64(), Some(ids.len() as u64));
        assert_eq!(page["hasMore"], batch < 5);
        if batch < 5 {
            page = fetch(ids.len());
        }
    }
    assert_eq!(ids.len(), 501);
    ids.swap(0, 300);
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    let read = |order| Selection::capture_history_text(
        &host, &ids, shown.clone(), HistoryText::TimeCopy(order), &ticket,
        Instant::now() + Duration::from_secs(10),
    );
    assert!(capture(&host, &ids, false, false).is_err());
    for order in [MacHistoryOrder::OldestFirst, MacHistoryOrder::NewestFirst] {
        let (selection, body) = read(order).unwrap();
        assert!(host.macos_history_output_idle());
        assert_eq!(selection.ids, ids);
        assert_eq!(body, expected.join("\r\n"));
        selection.verify(&host).unwrap();
        expected.reverse();
    }
    let (pending, _) = read(MacHistoryOrder::OldestFirst).unwrap();
    let mut last = host.store().lock().get_clip(&ids[500]).unwrap();
    last.body_text = Some("edited after loading".into());
    host.store().lock().save_clip(&last).unwrap();
    assert!(pending.verify(&host).is_err());
    assert!(read(MacHistoryOrder::NewestFirst).is_err());
    drop(pending);
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[test]
fn macos_history_time_copy_never_skips_media_empty_or_oversized_text() {
    let first = ClipRecord::new_text("visible", "fixture");
    let mut bad = ClipRecord::new_text("description", "fixture");
    for kind in [ClipKind::FileClipItem, ClipKind::ImageClipItem, ClipKind::ActionClipItem] {
        bad.kind = kind;
        assert!(join_history_text(&[first.clone(), bad.clone()], false).is_err());
    }
    for text in ["", "a\0b"] {
        let bad = ClipRecord::new_text(text, "fixture");
        assert!(join_history_text(&[first.clone(), bad], false).is_err());
    }
    let mut large = ClipRecord::new_text("", "fixture");
    large.body_text = Some("x".repeat(MAX_LIST_TEXT_BYTES - "visible".len() - 1));
    assert!(join_history_text(&[first, large], false).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_history_time_copy_private_board_never_returns_to_an_app() {
    let (_root, host) = fixture();
    let (ids, _) = time_copy_fixture(&host);
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    let plan = || {
        let page = host.macos_history_page(|| ()).1.unwrap();
        MacListPaste::prepare_history_text(
            &host, &ids, page, HistoryText::TimeCopy(MacHistoryOrder::NewestFirst), &ticket,
        ).unwrap()
    };
    let copy = plan();
    // The prepared copy holds its own presentation. The toolbar rechecks
    // both conditions before commit and must not disqualify that hold.
    assert!(!host.macos_list_action_ready(None));
    assert!(host.macos_list_action_ready(Some(&copy)));
    assert!(host.macos_history_output_idle());
    assert!(!copy.matches_history_text(&ids, copy.version));
    assert!(!copy.matches_history(&ids, copy.version));
    copy.copy_history(&host).unwrap();
    assert_eq!(host.store().lock().get_clip(&ids[0]).unwrap().usage_count, 0);
    let mut stale = plan();
    stale.version += 1i64 << 32;
    assert!(stale.copy_history(&host).is_err());
    assert!(plan().deliver(
        &host,
        &AtomicBool::new(false),
        || panic!("copy cannot activate a destination"),
        |_, _, _| panic!("copy cannot send a keystroke"),
    ).is_err());
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[test]
fn macos_history_order_uses_copy_time_and_subindex_without_changing_selection() {
    use MacHistoryOrder::*;
    let (_root, host) = fixture();
    let mut early = ClipRecord::new_text("early", "fixture");
    let mut second = ClipRecord::new_text("second", "fixture");
    let mut first = ClipRecord::new_text("first", "fixture");
    let mut last = ClipRecord::new_text("last", "fixture");
    early.create_time = first.create_time - chrono::Duration::seconds(2);
    last.create_time = first.create_time + chrono::Duration::seconds(2);
    last.is_top = true;
    second.create_time = first.create_time;
    second.sub_index = 1;
    first.sub_index = 0;
    let selected = [second, early, last, first];
    let ids = selected.each_ref().map(|row| row.id.clone());
    host.store().lock().insert_clips(&selected).unwrap();
    for (order, expected) in [(OldestFirst, [1, 3, 0, 2]), (NewestFirst, [2, 0, 3, 1])] {
        let (scope, rows) = capture(&host, &ids, false, false).unwrap();
        let ordered = order.arrange(rows).unwrap();
        assert_eq!(
            ordered.iter().map(|r| &r.id).collect::<Vec<_>>(),
            expected.map(|i| &ids[i])
        );
        assert_eq!(scope.ids, ids);
        scope.verify(&host).unwrap();
    }
    assert!(OldestFirst.arrange(vec![selected[0].clone()]).is_err());
    assert!(NewestFirst.arrange(vec![selected[0].clone(); 51]).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_history_order_rechecks_its_own_hold_but_rejects_competing_ui() {
    let (_root, host) = fixture();
    let (_other_root, other) = fixture();
    let rows = [
        ClipRecord::new_text("a", "test"),
        ClipRecord::new_text("b", "test"),
    ];
    let ids = rows.each_ref().map(|row| row.id.clone());
    host.store().lock().insert_clips(&rows).unwrap();
    assert!(host.macos_list_action_ready(None));
    let batch = prepare(&host, &ids).unwrap();
    assert!(!host.macos_list_action_ready(None));
    assert!(host.macos_list_action_ready(Some(&batch)));
    assert!(!other.macos_list_action_ready(Some(&batch)));
    let other_hold = host.capture_native_reveal().unwrap();
    assert!(!host.macos_list_action_ready(Some(&batch)));
    drop(other_hold);
    for flag in 0..5 {
        {
            let mut inner = host.inner.lock();
            inner.spa_modal_open = flag == 0;
            inner.spa_overlay_open = flag == 1;
            inner.has_open_host_overlay = flag == 2;
            inner.is_layout_busy = flag == 3;
            inner.move_interaction_active = flag == 4;
        }
        assert!(!host.macos_list_action_ready(Some(&batch)));
    }
    host.inner.lock().move_interaction_active = false;
    assert!(host.macos_list_action_ready(Some(&batch)));
    host.retire_native_clipboard_list_input();
    assert!(!host.macos_list_action_ready(Some(&batch)));
    drop(batch);
    assert!(host.macos_list_action_ready(None));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_history_order_private_copy_checks_board_and_records_without_paste_usage() {
    let (_root, host) = fixture();
    // Even the longest configured return delay does not enter copy-only.
    host.inner.lock().config.default_paste_delay = 2_000;
    let rows = [
        ClipRecord::new_text("alpha", "test"),
        ClipRecord::new_text("beta", "test"),
    ];
    let ids = rows.each_ref().map(|row| row.id.clone());
    host.store().lock().insert_clips(&rows).unwrap();
    let plan = || {
        let (selection, rows) = capture(&host, &ids, false, false).unwrap();
        let ordered = MacHistoryOrder::NewestFirst.arrange(rows).unwrap();
        MacListPaste::prepare(&host, selection, &ordered).unwrap()
    };
    let prepared = plan();
    assert!(prepared.matches_history(&ids, prepared.version));
    assert!(!prepared.matches_history(&[ids[1].clone(), ids[0].clone()], prepared.version));
    assert!(!prepared.matches_history(&ids, prepared.version + 1));
    prepared.copy_history(&host).unwrap();
    assert_eq!(
        host.store().lock().get_clip(&ids[0]).unwrap().usage_count,
        0
    );
    let mut changed = plan();
    changed.version += 1i64 << 32;
    assert!(changed.copy_history(&host).is_err());
    let stale = plan();
    host.retire_native_clipboard_list_input();
    assert!(stale.copy_history(&host).is_err());
    let edited = plan();
    let mut row = host.store().lock().get_clip(&ids[1]).unwrap();
    row.body_text = Some("other".into());
    host.store().lock().save_clip(&row).unwrap();
    assert!(edited.copy_history(&host).is_err());
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[test]
fn macos_list_paste_keeps_selection_order_and_retires_replaced_or_edited_rows() {
    let (_root, host) = fixture();
    let (_other, other) = fixture();
    let one = ClipRecord::new_text("a", "fixture");
    let mut two = ClipRecord::new_text("b", "fixture");
    two.kind = ClipKind::HtmlClipItem;
    two.html_data = Some("<b>b</b>".into());
    let ids = [two.id.clone(), one.id.clone()];
    host.store().lock().insert_clips(&[one, two]).unwrap();
    assert!(capture(&host, &[ids[1].clone(), "missing".into()], false, false).is_err());
    let (first, rows) = capture(&host, &ids, false, false).unwrap();
    assert_eq!(rows[0].id, ids[0]);
    assert_eq!(rows[1].id, ids[1]);
    assert!(!first.current(&other));
    let (current, _) = capture(&host, &ids, false, true).unwrap();
    assert!(!first.current(&host));
    assert!(current.opts.plain_text);
    assert_eq!(host.inner.lock().native_reveal_in_flight, 2);
    drop(first);
    current.verify(&host).unwrap();
    let store = host.store();
    {
        let _busy = store.lock();
        assert!(!current.current(&host));
    }
    {
        let _busy = host.inner.lock();
        assert!(!current.current(&host));
    }
    let mut row = store.lock().get_clip(&ids[0]).unwrap();
    row.html_data = Some("<i>b</i>".into());
    store.lock().save_clip(&row).unwrap();
    assert_ne!(current.read().unwrap().1, current.revision);
    assert!(!current.current(&host));
    assert!(current.verify(&host).is_err());
    drop(current);
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[tokio::test]
async fn macos_list_paste_delay_honors_zero_and_limits_without_holding_locks() {
    let (_root, host) = fixture();
    let row = ClipRecord::new_text("delay", "fixture");
    host.store().lock().insert_clip(&row, true).unwrap();
    let ids = [row.id];
    assert_eq!(
        capture(&host, &ids, false, false).unwrap().0.opts.delay_ms,
        0
    );
    for (requested, expected) in [
        (i32::MIN, 0),
        (0, 0),
        (50, 50),
        (275, 275),
        (i32::MAX, 2000),
    ] {
        host.inner.lock().config.default_paste_delay = requested;
        let plan = capture(&host, &ids, false, true).unwrap().0;
        let mut waited = Duration::ZERO;
        plan.wait_after_activation(
            &host,
            || true,
            |part| {
                assert!(!part.is_zero() && part <= Duration::from_millis(100));
                assert!(host.inner.try_lock().is_some());
                assert!(host.clipboard_operation.try_lock().is_some());
                assert!(host.settings_operation.try_lock().is_some());
                assert!(plan.store.try_lock().is_some());
                waited += part;
                std::future::ready(())
            },
        )
        .await
        .unwrap();
        assert_eq!(waited, Duration::from_millis(expected));
        assert_eq!(
            host.store().lock().get_clip(&ids[0]).unwrap().usage_count,
            0
        );
    }
}

#[tokio::test]
async fn macos_list_paste_delay_retires_changed_target_page_row_policy_and_deadline() {
    use std::cell::Cell;
    let (_root, host) = fixture();
    let row = ClipRecord::new_text("original", "fixture");
    host.store().lock().insert_clip(&row, true).unwrap();
    let ids = [row.id];
    for mode in 0..7 {
        host.inner.lock().config.default_paste_delay = 250;
        let mut plan = capture(&host, &ids, false, false).unwrap().0;
        if mode == 0 {
            plan.deadline = Instant::now() + Duration::from_millis(100);
        }
        let active = Cell::new(mode != 1);
        let mut pauses = 0;
        let result = plan
            .wait_after_activation(
                &host,
                || active.get(),
                |_| {
                    pauses += 1;
                    if pauses == 1 {
                        match mode {
                            // AppKit invalidates the original foreground target or board.
                            2 => active.set(false),
                            3 => host.retire_native_clipboard_list_input(),
                            4 => host.inner.lock().config.default_paste_delay = 0,
                            5 => host.inner.lock().fifo_generation += 1,
                            6 => {
                                let mut item = host.store().lock().get_clip(&ids[0]).unwrap();
                                item.body_text = Some("edited".into());
                                host.store().lock().save_clip(&item).unwrap();
                            }
                            _ => panic!("invalidated requests must not wait"),
                        }
                    }
                    std::future::ready(())
                },
            )
            .await;
        assert!(result.is_err());
        if mode <= 2 {
            assert_eq!(pauses, usize::from(mode == 2));
        }
        assert_eq!(
            host.store().lock().get_clip(&ids[0]).unwrap().usage_count,
            0
        );
    }
}

#[test]
fn macos_list_paste_rechecks_window_settings_hidden_rows_queue_and_deadline() {
    let (_root, host) = fixture();
    let row = ClipRecord::new_text("visible", "fixture");
    host.store().lock().insert_clip(&row, true).unwrap();
    let ids = [row.id];
    let (mut plan, _) = capture(&host, &ids, false, false).unwrap();
    host.inner
        .lock()
        .deferred_hidden
        .lock()
        .insert(ids[0].clone());
    assert!(!plan.current(&host));
    host.inner.lock().deferred_hidden.lock().remove(&ids[0]);
    host.inner.lock().config.standard_paste = !plan.opts.standard_paste;
    assert!(!plan.current(&host));
    host.inner.lock().config.standard_paste = plan.opts.standard_paste;
    host.inner.lock().fifo = Some(ids.to_vec());
    assert!(!host.macos_history_output_idle());
    assert!(!plan.current(&host));
    host.inner.lock().fifo = None;
    host.inner.lock().qp.overlay_visible = true;
    assert!(!host.macos_history_output_idle());
    host.inner.lock().qp.overlay_visible = false;
    host.inner.lock().qp.commit_in_flight = true;
    assert!(!host.macos_history_output_idle());
    host.inner.lock().qp.commit_in_flight = false;
    assert!(host.macos_history_output_idle());
    host.inner.lock().fifo_generation += 1;
    assert!(!plan.current(&host));
    let (next, _) = capture(&host, &ids, false, false).unwrap();
    host.inner.lock().window_visible = false;
    assert!(!next.current(&host));
    host.inner.lock().window_visible = true;
    plan = capture(&host, &ids, false, false).unwrap().0;
    assert!(plan.current(&host));
    plan.deadline = Instant::now();
    assert!(!plan.current(&host));
}

#[test]
fn macos_text_action_paste_history_binds_order_hidden_rows_and_full_revision() {
    let (_root, host) = fixture();
    let first = ClipRecord::new_text("one\n\nend", "fixture");
    let mut second = ClipRecord::new_text("two", "fixture");
    second.kind = ClipKind::HtmlClipItem;
    second.html_data = Some("<b>two</b>".into());
    let ids = [second.id.clone(), first.id.clone()];
    host.store().lock().insert_clips(&[first, second]).unwrap();
    let rule = "builtin:RemoveEmptyLine";
    let token =
        crate::text_actions_ui::rule_token(&crate::text_actions::macos::builtin(rule).unwrap());
    let preview = |ids: &[String]| {
        host.prepare_macos_text_action(
            ids,
            false,
            rule,
            &token,
            25,
            &host.capture_native_clipboard_action(None).unwrap(),
        )
        .unwrap()
    };
    let claim =
        |plan| Selection::text_result(&host, plan, Instant::now() + Duration::from_secs(10));
    let reviewed = preview(&ids);
    assert_eq!(reviewed.input(), "two\none\n\nend");
    assert_eq!(reviewed.output(), "two\none\nend");
    let (selected, version) = claim(reviewed).unwrap();
    assert_eq!(version, 25);
    assert_eq!(selected.ids, ids);
    assert_eq!(selected.revision, selected.read().unwrap().1);
    selected.verify(&host).unwrap();
    let (reversed, _) = claim(preview(&[ids[1].clone(), ids[0].clone()])).unwrap();
    assert_ne!(reversed.revision, selected.revision);
    assert!(!selected.current(&host));
    drop(selected);
    let pending = preview(&ids);
    host.inner
        .lock()
        .deferred_hidden
        .lock()
        .insert(ids[1].clone());
    assert!(!reversed.current(&host));
    assert!(claim(pending).is_err());
    host.inner.lock().deferred_hidden.lock().remove(&ids[1]);
    drop(reversed);
    let pending = preview(&ids);
    let mut row = host.store().lock().get_clip(&ids[0]).unwrap();
    row.html_data = Some("<i>two</i>".into());
    host.store().lock().save_clip(&row).unwrap();
    assert!(claim(pending).is_err());
    let pending = preview(&ids);
    host.retire_native_clipboard_list_input();
    assert!(claim(pending).is_err());
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[test]
fn macos_text_action_paste_binds_one_hold_to_sidebar_page_and_rule() {
    let (_root, host) = fixture();
    let item = FavorRecord::from_clip(&ClipRecord::new_text("target", "fixture"), None);
    let ids = [item.id.clone()];
    host.store().lock().insert_favor(&item).unwrap();
    let rule = host
        .macos_text_action_upsert(&json!({
            "type":"Pair", "data":{"Prefix":"[", "Suffix":"]"}
        }))
        .unwrap();
    let capture_result = || {
        let preview = host
            .prepare_macos_text_action(
                &ids,
                true,
                "0",
                rule["ruleToken"].as_str().unwrap(),
                77,
                &host.capture_native_clipboard_action(None).unwrap(),
            )
            .unwrap();
        assert_eq!(preview.output(), "[target]");
        Selection::text_result(&host, preview, Instant::now() + Duration::from_secs(10)).unwrap()
    };
    let (sidebar, version) = capture_result();
    assert_eq!(version, 77);
    assert_eq!(host.inner.lock().native_reveal_in_flight, 1);
    sidebar.verify(&host).unwrap();
    host.inner.lock().ui.clipboard_route = "/favorites?parentId=root".into();
    assert!(!sidebar.current(&host));
    drop(sidebar);
    let (page, _) = capture_result();
    assert_eq!(host.inner.lock().native_reveal_in_flight, 1);
    page.verify(&host).unwrap();
    host.macos_text_action_delete(&json!({
        "id":"0", "expectedRuleToken":rule["ruleToken"],
    }))
    .unwrap();
    assert!(!page.current(&host));
    drop(page);
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_text_action_paste_private_board_checks_order_target_cancel_and_final_gate() {
    use std::cell::Cell;
    let (_root, host) = fixture();
    let first = ClipRecord::new_text("  a\n\nb", "fixture");
    let mut second = ClipRecord::new_text("second", "fixture");
    second.kind = ClipKind::HtmlClipItem;
    second.html_data = Some("<b>second</b>".into());
    let ids = [second.id.clone(), first.id.clone()];
    host.store().lock().insert_clips(&[first, second]).unwrap();
    host.inner.lock().config.paste_with_new_line = true;
    host.inner.lock().config.standard_paste = true;
    let rule = host
        .macos_text_action_upsert(&json!({
            "type":"Pair", "data":{"Prefix":"(", "Suffix":")"}
        }))
        .unwrap();
    let preview = || {
        host.prepare_macos_text_action(
            &ids,
            false,
            "0",
            rule["ruleToken"].as_str().unwrap(),
            42,
            &host.capture_native_clipboard_action(None).unwrap(),
        )
        .unwrap()
    };
    // The public path must never use an isolated host's system pasteboard.
    assert!(host.macos_prepare_text_paste(preview()).is_err());
    for mode in 0..7 {
        let reviewed = preview();
        assert_eq!(reviewed.output(), "(second\n  a\n\nb)");
        let (selection, _) =
            Selection::text_result(&host, reviewed, Instant::now() + Duration::from_secs(10))
                .unwrap();
        let mut plan = MacListPaste::prepare_text_result(&host, selection).unwrap();
        let version = plan.version;
        assert!(host.macos_list_action_ready(Some(&plan)));
        assert!(plan.matches_text_result(&ids, false, version));
        assert!(!plan.matches_history(&ids, version));
        assert!(!plan.matches_text_result(&ids, true, version));
        assert!(!plan.matches_text_result(&ids, false, version + (1_i64 << 32)));
        assert!(!plan.matches_text_result(&[ids[1].clone(), ids[0].clone()], false, version));
        if mode == 1 {
            plan.version += 1_i64 << 32;
        }
        let cancelled = AtomicBool::new(mode == 2);
        let presses = Cell::new(0);
        let result = plan.deliver(
            &host,
            &cancelled,
            || if mode == 3 { Err(retired()) } else { Ok(()) },
            |observed, press, gate| {
                if !press {
                    assert_eq!(observed, version);
                    if mode == 4 {
                        return Err(retired());
                    }
                } else {
                    assert_ne!(observed, version);
                    if mode == 5 {
                        cancelled.store(true, Ordering::Release);
                    }
                    if mode == 6 {
                        // The final AX response races a change to the actual rule.
                        host.inner.lock().text_actions.clear();
                    }
                    if !gate() {
                        return Err(retired());
                    }
                    presses.set(presses.get() + 1);
                }
                Ok(())
            },
        );
        assert_eq!(result.is_ok(), mode == 0);
        assert_eq!(presses.get(), usize::from(mode == 0));
        assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
    }
}

#[test]
fn macos_list_paste_favorites_bind_sidebar_or_page_and_never_execute() {
    let (_root, host) = fixture();
    let mut favorite = FavorRecord::from_clip(&ClipRecord::new_text("text", "fixture"), None);
    favorite.execute_param = "must never be invoked".into();
    let ids = [favorite.id.clone()];
    host.store().lock().insert_favor(&favorite).unwrap();
    let (sidebar, rows) = capture(&host, &ids, true, true).unwrap();
    assert_eq!(rows[0].body_text.as_deref(), Some("text"));
    host.inner.lock().ui.clipboard_route = "/favorites?parentId=root".into();
    assert!(!sidebar.current(&host));
    let (page, _) = capture(&host, &ids, true, false).unwrap();
    page.verify(&host).unwrap();
    let mut row = host.store().lock().get_favor(&ids[0]).unwrap();
    row.kind = ClipKind::CmdClipItem;
    host.store().lock().save_favor(&row).unwrap();
    assert!(page.verify(&host).is_err());
    assert!(capture(&host, &ids, true, false).is_err());
    let folder = host.favor_folder_create(&json!({"title":"group"})).unwrap();
    assert!(capture(
        &host,
        &[folder["id"].as_str().unwrap().to_owned()],
        true,
        false
    )
    .is_err());
}

#[cfg(target_os = "macos")]
fn prepare(host: &HostState, ids: &[String]) -> Result<MacListPaste, String> {
    let (selection, rows) = capture(host, ids, false, false)?;
    MacListPaste::prepare(host, selection, &rows)
}

#[cfg(target_os = "macos")]
#[test]
fn macos_ceabox_paste_checks_displayed_revision_window_and_board_without_fallback() {
    use crate::ceabox::{clip_item, favor_item, CeaBoxSource};
    let (_root, host) = fixture();
    host.ceabox_set_hwnd(700);
    host.ceabox_show(CeaBoxSource::All, None);
    let mut text = ClipRecord::new_text("example", "fixture");
    text.kind = ClipKind::HtmlClipItem;
    text.html_data = Some("<b>example</b>".into());
    host.store().lock().insert_clip(&text, true).unwrap();
    let stored = host.store().lock().get_clip(&text.id).unwrap();
    let item = clip_item(&stored);
    let version = (1i64 << 32) + 35;
    let capture =
        |request, v| Selection::search(&host, request, v, Instant::now() + Duration::from_secs(10));
    let ticket = host.search_paste_fixture(&item, version);
    assert!(host
        .macos_prepare_search_paste(ticket.clone(), version)
        .is_err());
    assert!(capture(ticket, 35).is_err());
    let stale = host.search_paste_fixture(&item, version);
    host.ceabox_retire_execution();
    assert!(capture(stale, version).is_err());
    let hidden = host.search_paste_fixture(&item, version);
    host.inner
        .lock()
        .deferred_hidden
        .lock()
        .insert(text.id.clone());
    assert!(capture(hidden, version).is_err());
    host.inner.lock().deferred_hidden.lock().clear();
    let changed = host.search_paste_fixture(&item, version);
    let mut edit = stored;
    edit.html_data = Some("<i>example</i>".into());
    host.store().lock().save_clip(&edit).unwrap();
    assert!(capture(changed, version).is_err());
    let favor = FavorRecord::from_clip(&edit, None);
    host.store().lock().insert_favor(&favor).unwrap();
    let saved = host.store().lock().get_favor(&favor.id).unwrap();
    let visible = favor_item(&saved, String::new());
    let request = host.search_paste_fixture(&visible, version);
    let (selection, rows) = capture(request.clone(), version).unwrap();
    assert_eq!(rows[0].body_text, favor.body_text);
    assert!(capture(request.clone(), version).is_err());
    assert!(host
        .execute_native_ceabox(&request, &visible.target)
        .is_err());
    assert!(selection.current(&host));
    host.ceabox_hide();
    assert!(!selection.current(&host));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_ceabox_paste_private_board_retires_before_delivery_or_press() {
    use crate::ceabox::{clip_item, CeaBoxSource};
    use std::cell::Cell;
    let (_root, host) = fixture();
    host.ceabox_set_hwnd(700);
    host.ceabox_show(CeaBoxSource::All, None);
    host.inner.lock().window_visible = false; // independent of the main list
    let row = ClipRecord::new_text("fixture", "app");
    host.store().lock().insert_clip(&row, true).unwrap();
    for mode in 0..5 {
        let item = clip_item(&host.store().lock().get_clip(&row.id).unwrap());
        let request = host.search_paste_fixture(&item, 7);
        let (selection, rows) =
            Selection::search(&host, request, 7, Instant::now() + Duration::from_secs(10)).unwrap();
        let plan = MacListPaste::prepare(&host, selection, &rows).unwrap();
        if mode == 1 {
            host.ceabox_retire_execution();
        }
        let cancelled = AtomicBool::new(mode == 2);
        let presses = Cell::new(0);
        let result = plan.deliver(
            &host,
            &cancelled,
            || Ok(()),
            |_, press, gate| {
                if (!press && mode == 3) || (press && mode == 4) {
                    host.ceabox_retire_execution();
                }
                if !gate() {
                    return Err(retired());
                }
                if press {
                    presses.set(presses.get() + 1);
                }
                Ok(())
            },
        );
        assert_eq!(result.is_ok(), mode == 0);
        assert_eq!(presses.get(), usize::from(mode == 0));
    }
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn macos_list_paste_private_board_only_press_once_after_version_and_final_guards() {
    use std::cell::Cell;
    fn transferable<T: Send>() {}
    transferable::<MacListPaste>();
    let (_root, host) = fixture();
    let row = ClipRecord::new_text("private board", "fixture");
    host.store().lock().insert_clip(&row, true).unwrap();
    host.inner.lock().config.default_paste_delay = 150;
    let ids = [row.id];
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    assert!(host
        .macos_prepare_list_paste(&ids, false, false, 0, &ticket)
        .is_err());
    for mode in 0..8 {
        let mut plan = prepare(&host, &ids).unwrap();
        let version = plan.version;
        let mut waited = Duration::ZERO;
        plan.wait_after_activation(
            &host,
            || true,
            |slice| {
                waited += slice;
                std::future::ready(())
            },
        )
        .await
        .unwrap();
        assert_eq!(waited, Duration::from_millis(150));
        if mode == 1 {
            plan.version += 1i64 << 32;
        }
        let cancelled = AtomicBool::new(mode == 2);
        let attempts = Cell::new(0);
        let presses = Cell::new(0);
        let result = plan.deliver(
            &host,
            &cancelled,
            || {
                assert_ne!(mode, 2);
                if mode == 7 {
                    return Err(retired());
                }
                Ok(())
            },
            |actual, press, gate| {
                if press {
                    assert_ne!(actual, version);
                    if mode == 4 {
                        cancelled.store(true, Ordering::Release);
                    }
                    if mode == 5 {
                        host.inner.lock().fifo_generation += 1;
                    }
                    if mode == 6 {
                        // Simulate editing the row during the final AX query.
                        let mut item = host.store().lock().get_clip(&ids[0]).unwrap();
                        item.body_text = Some("updated".into());
                        host.store().lock().save_clip(&item).unwrap();
                    }
                    if !gate() {
                        return Err(retired());
                    }
                    presses.set(presses.get() + 1);
                } else {
                    assert_eq!(actual, version);
                    attempts.set(attempts.get() + 1);
                    if mode == 3 {
                        cancelled.store(true, Ordering::Release);
                    }
                }
                Ok(())
            },
        );
        assert_eq!(result.is_ok(), mode == 0);
        assert_eq!(presses.get(), if mode == 0 { 1 } else { 0 });
        assert_eq!(
            attempts.get(),
            if matches!(mode, 1 | 2 | 7) { 0 } else { 1 }
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_list_paste_private_board_pins_managed_images_and_file_urls() {
    let (root, host) = fixture();
    let path = root.path().join("reference.txt");
    std::fs::write(&path, b"file reference").unwrap();
    let mut file = ClipRecord::new_text("reference", "fixture");
    file.kind = ClipKind::FileClipItem;
    file.file_paths = vec![path.to_str().unwrap().to_owned()];
    let library = host.inner.lock().paths.image_library.clone();
    std::fs::create_dir_all(&library).unwrap();
    let image_path = library.join("sample.png");
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(2, 2)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    std::fs::write(&image_path, png.get_ref()).unwrap();
    let mut image = ClipRecord::new_text("picture", "fixture");
    image.kind = ClipKind::ImageClipItem;
    image.image_path = Some(image_path.to_str().unwrap().to_owned());
    image.content_hash = crate::model::sha256_hex(png.get_ref());
    let mut rich = ClipRecord::new_text("words", "fixture");
    rich.kind = ClipKind::HtmlClipItem;
    rich.html_data = Some("<b>words</b>".into());
    let ids = [file.id.clone(), rich.id.clone(), image.id.clone()];
    host.store()
        .lock()
        .insert_clips(&[file, rich, image])
        .unwrap();
    assert!(capture(&host, &ids, false, true).is_err());
    let plan = prepare(&host, &ids).unwrap();
    assert!(host.macos_list_paste_current(&plan));
    std::fs::rename(&path, root.path().join("original.txt")).unwrap();
    std::fs::write(&path, b"replacement").unwrap();
    assert!(plan
        .deliver(
            &host,
            &AtomicBool::new(false),
            || panic!("must not start AX"),
            |_, _, _| panic!()
        )
        .is_err());
    std::fs::write(&image_path, b"changed").unwrap();
    assert!(prepare(&host, &ids).is_err());
}
