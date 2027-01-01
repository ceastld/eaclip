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

fn panel_fixture(host: &HostState, folder: &str) {
    let mut inner = host.inner.lock();
    inner.panel_hwnd = 202;
    inner.panel_web_view_ready = true;
    inner.ui.panel_visible = true;
    inner.ui.panel_folder_id = Some(folder.into());
    inner.ui.panel_spa_overlay_open = true;
    // The independent panel does not own the hidden clipboard window.
    inner.window_visible = false;
    inner.clipboard_web_view_ready = false;
}

fn panel_plan(
    host: &HostState,
    board: &Board,
    version: i64,
    folder: &str,
    text: bool,
) -> Result<MacClipboardFavorite, String> {
    let selection = Selection::panel(
        host,
        host.capture_native_picker_window(202)?,
        folder,
        &host.favorite_drag_revision()?,
    )?;
    host.read_favorite_clipboard(FavoriteBoard::private(board.0), version, selection, text)
}

#[test]
fn macos_panel_clipboard_draft_waits_for_user_and_preserves_the_edited_text_once() {
    fn shared<T: Send + Sync>() {}
    shared::<MacClipboardFavorite>();
    let (_root, host, board) = fixture();
    let folder = host.favor_folder_create(&json!({"title":"Panel"})).unwrap();
    let id = folder["id"].as_str().unwrap();
    let wrong_window = host.capture_native_picker_window(101).unwrap();
    let version = board.set(&png(2), &[], false, None);
    let baseline = host.favorite_drag_revision().unwrap();
    panel_fixture(&host, id);
    assert!(Selection::panel(&host, wrong_window, id, &baseline).is_err());
    assert!(panel_plan(&host, &board, version, "wrong", true).is_err());
    assert!(host.macos_prepare_panel_clipboard(
        host.capture_native_picker_window(202).unwrap(), id, &baseline, version, true
    ).is_err(), "tests must never select the general pasteboard");
    // The protected text reader supplies the draft separately. Only its
    // confirmed edits may reach SQLite, never media from this private board.
    let draft = panel_plan(&host, &board, version, id, true).unwrap();
    assert_eq!((draft.kind(), draft.count()), ("text", 0));
    assert!(host.macos_commit_clipboard_favorite(draft).is_err());
    let draft = panel_plan(&host, &board, version, id, true).unwrap();
    assert!(host.macos_commit_panel_clipboard_text(&draft, "  ".into()).is_err());
    assert!(host.macos_commit_panel_clipboard_text(&draft, "a\0b".into()).is_err());
    assert!(host.macos_commit_panel_clipboard_text(&draft, "🦀".repeat(51201)).is_err());
    assert_eq!(host.favorite_drag_revision().unwrap(), baseline);
    let body = "  changed 甲 🦀\n第二行  ";
    let reply = host.macos_commit_panel_clipboard_text(&draft, body.into()).unwrap();
    assert!(host.macos_commit_panel_clipboard_text(&draft, "again".into()).is_err());
    let value = host.store().lock().get_favor(reply["createdIds"][0].as_str().unwrap()).unwrap();
    assert_eq!(value.kind, ClipKind::TextClipItem);
    assert_eq!(value.parent_id.as_deref(), Some(id));
    assert_eq!(value.body_text.as_deref(), Some(body));
    assert!(value.source_clip_id.is_none());
    assert!(host.store().lock().list_clips().unwrap().is_empty());
    assert!(published(&host).is_empty());
}

#[test]
fn macos_panel_clipboard_private_media_save_images_and_finder_references() {
    let (root, host, board) = fixture();
    let folder = host.favor_folder_create(&json!({"title":"Here"})).unwrap();
    let id = folder["id"].as_str().unwrap();
    panel_fixture(&host, id);
    let version = board.set(&png(5), &png(6), false, None);
    let checked = || host.macos_check_clipboard_favorite(panel_plan(&host, &board, version, id, false).unwrap()).unwrap();
    drop(checked());
    assert!(published(&host).is_empty());
    let images = checked();
    assert_eq!((images.kind(), images.count()), ("image", 2));
    assert!(host.macos_commit_panel_clipboard_text(&images, "wrong".into()).is_err());
    let result = host.macos_commit_clipboard_favorite(images).unwrap();
    assert_eq!(result["count"], 2);
    assert_eq!(json!(host.store().lock().get_favor(id).unwrap().children), result["createdIds"]);
    assert_eq!(published(&host).len(), 2);
    let detached = crate::panel::DETACHED_ORPHANS_FOLDER_ID;
    panel_fixture(&host, detached);
    let path = root.path().join("reference.jpg");
    fs::write(&path, b"file only").unwrap();
    let url = url::Url::from_file_path(&path).unwrap();
    let version = board.set(url.as_str().as_bytes(), &[], true, None);
    let plan = panel_plan(&host, &board, version, detached, false).unwrap();
    let checked = host.macos_check_clipboard_favorite(plan).unwrap();
    assert_eq!((checked.kind(), checked.count()), ("file", 1));
    let saved = host.macos_commit_clipboard_favorite(checked).unwrap();
    let row = host.store().lock().get_favor(saved["createdIds"][0].as_str().unwrap()).unwrap();
    assert!(row.parent_id.is_none());
    assert_eq!(row.file_paths, [path.to_str().unwrap()]);
    assert_eq!(published(&host).len(), 2);
    assert!(host.store().lock().list_clips().unwrap().is_empty());
    assert!(FavoriteBoard::private(board.0).current(version));
}

#[test]
fn macos_panel_clipboard_rejects_retired_folder_window_policy_and_replaced_contents() {
    let (_root, host, board) = fixture();
    let folder = host.favor_folder_create(&json!({"title":"Here"})).unwrap();
    let id = folder["id"].as_str().unwrap();
    panel_fixture(&host, id);
    let baseline = host.favorite_drag_revision().unwrap();
    let concealed = board.set(&png(7), &[], false, Some("org.nspasteboard.ConcealedType"));
    assert!(panel_plan(&host, &board, concealed, id, false).is_err());
    let version = board.set(&png(3), &[], false, None);
    assert!(panel_plan(&host, &board, concealed, id, true).is_err());
    for change in ["folder", "hide", "dialog", "window", "input", "mask", "presentation"] {
        panel_fixture(&host, id);
        let raw = panel_plan(&host, &board, version, id, false).unwrap();
        let plan = host.macos_check_clipboard_favorite(raw).unwrap();
        let result = plan.save(&host, || {
            let mut inner = host.inner.lock();
            match change {
                "folder" => inner.ui.panel_folder_id = Some("gone".into()),
                "hide" => inner.ui.panel_visible = false,
                "dialog" => inner.ui.panel_spa_overlay_open = false,
                "window" => inner.chrome_input_epochs[1].window += 1,
                "input" => inner.chrome_input_epochs[1].list += 1,
                "mask" => inner.macos_mask_epoch += 1,
                _ => inner.chrome_presentation_epochs[1] += 1,
            }
        });
        assert!(result.is_err(), "{change}");
        assert_eq!(host.favorite_drag_revision().unwrap(), baseline);
        assert!(published(&host).is_empty());
    }
    let draft = panel_plan(&host, &board, version, id, true).unwrap();
    let replacement = board.set(&png(8), &[], false, None);
    assert!(host.macos_commit_panel_clipboard_text(&draft, "expired".into()).is_err());
    let draft = panel_plan(&host, &board, replacement, id, true).unwrap();
    host.favor_folder_create(&json!({"title":"Changed"})).unwrap();
    assert!(host.macos_commit_panel_clipboard_text(&draft, "stale".into()).is_err());
    assert!(host.store().lock().get_favor(id).unwrap().children.is_empty());
    assert!(published(&host).is_empty());
}

#[test]
fn macos_collect_text_draft_opens_once_and_waits_for_confirmation() {
    let (_root, host, _board) = fixture();
    let title = "--workspace";
    let body = " 中文 \"原文\"\\\r\nA&B|/main/home ";
    assert!(host.macos_open_text_draft(title.into(), body.into()));
    assert!(!host.macos_open_text_draft("second".into(), "ignored".into()));
    host.show_web_route("/clipboard");
    host.show_web_route("/favorites");
    let route = host.take_pending_nav("clipboard").unwrap();
    let id = route.strip_prefix("/favorites/new?draftId=").unwrap();
    assert!(id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()));
    assert!(host.take_pending_nav("main").is_none());
    let draft = host.collect_get(&json!({"draftId":id})).unwrap();
    assert_eq!(draft["detail"]["bodyText"], body);
    assert_eq!(draft["detail"]["title"], title);
    assert_eq!(host.collect_drafts.lock().len(), 1);
    assert!(host.store().lock().list_favors().unwrap().is_empty());
    host.collect_discard(&json!({"draftId":id})).unwrap();
    assert!(host.collect_drafts.lock().is_empty());
    assert!(!host.macos_open_text_draft("invalid\0title".into(), String::new()));
    assert!(!host.macos_open_text_draft(String::new(), "x".repeat(128 * 1024 + 1)));
    assert!(host.macos_open_text_draft(String::new(), "订单 A".into()));
    let route = host.take_pending_nav("clipboard").unwrap();
    let id = route.strip_prefix("/favorites/new?draftId=").unwrap();
    let draft = host.collect_get(&json!({"draftId":id})).unwrap();
    assert_eq!(draft["detail"]["title"], "订单 A");
    assert!(host.store().lock().list_favors().unwrap().is_empty());
    let folder = host.favor_folder_create(&json!({"name": "收集"})).unwrap();
    let save = json!({
        "draftId": id, "parentId": folder["id"], "title": "已确认", "content": "订单 B"
    });
    host.collect_commit(&save).unwrap();
    assert!(host.collect_commit(&save).is_err());
    assert!(host.collect_drafts.lock().is_empty());
    let saved = host.store().lock().list_favors().unwrap();
    let items: Vec<_> = saved.iter().filter(|item| !item.is_folder).collect();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].name, "已确认");
    assert_eq!(items[0].body_text.as_deref(), Some("订单 B"));
    assert_eq!(items[0].parent_id.as_deref(), folder["id"].as_str());
    assert!(items[0].source_clip_id.is_none());
    assert!(host.store().lock().list_clips().unwrap().is_empty());
}

fn published(host: &HostState) -> Vec<PathBuf> {
    fs::read_dir(&host.inner.lock().paths.image_library)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file())
        .collect()
}

fn capture_plan(
    host: &HostState,
    folder: Option<&str>,
    current: fn(u64) -> bool,
) -> Result<MacFavoriteCapture, String> {
    assert!(host.acquire_native_context_menu(45, "clipboard"));
    MacFavoriteCapture::prepare(
        host,
        capture::Target::Page(folder),
        &host.favorite_drag_revision()?,
        &host.capture_native_clipboard_action(None)?,
        45,
        9,
        current,
    )
}

fn sidebar_plan(
    host: &HostState,
    source: &str,
    group: &str,
    session: &Arc<()>,
) -> Result<MacFavoriteCapture, String> {
    assert!(host.acquire_native_context_menu(46, "clipboard"));
    MacFavoriteCapture::prepare(
        host,
        capture::Target::Sidebar {
            source,
            group,
            session: Arc::downgrade(session),
        },
        &host.favorite_drag_revision()?,
        &host.capture_native_clipboard_action(None)?,
        46,
        9,
        |epoch| epoch == 9,
    )
}

fn show_sidebar(host: &HostState, source: &str) {
    let mut inner = host.inner.lock();
    inner.ui.clipboard_route = "/clipboard?type=all".into();
    inner.config.clip_list_phrase_column = true;
    inner.config.clip_list_phrase_folder_id = Some(source.to_owned());
}

#[test]
fn macos_favorite_capture_sidebar_respects_tab_configured_source_and_explicit_root() {
    let (_root, host, board) = fixture();
    let folder = host
        .favor_folder_create(&json!({"title":"侧栏来源"}))
        .unwrap();
    let source = folder["id"].as_str().unwrap();
    let tab = host
        .favor_folder_create(&json!({"title":"子分类","parentId":source}))
        .unwrap();
    let group = tab["id"].as_str().unwrap();
    let version = board.set(&png(2), &[], false, Some("org.nspasteboard.ConcealedType"));
    for (configured, selected, destination) in [
        (source, group, Some(group)),
        (source, "", Some(source)),
        ("", source, Some(source)),
        ("", "", None),
    ] {
        show_sidebar(&host, configured);
        let session = Arc::new(());
        let plan = sidebar_plan(&host, configured, selected, &session).unwrap();
        let bytes = png(17);
        let saved = plan.save(&host, bytes.clone(), || {}).unwrap();
        assert!(host.release_native_context_menu(46));
        let id = saved["createdIds"][0].as_str().unwrap();
        let store = host.store();
        let db = store.lock();
        let row = db.get_favor(id).unwrap();
        assert_eq!(row.parent_id.as_deref(), destination);
        assert!(row.source_clip_id.is_none());
        assert_eq!(fs::read(row.image_path.unwrap()).unwrap(), bytes);
        if let Some(parent) = destination {
            assert!(db
                .get_favor(parent)
                .unwrap()
                .children
                .iter()
                .any(|child| child == id));
        }
        assert!(db.list_clips().unwrap().is_empty());
    }
    assert!(FavoriteBoard::private(board.0).current(version));
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[test]
fn macos_favorite_capture_sidebar_rejects_other_routes_and_unrelated_folders() {
    let (_root, host, _board) = fixture();
    let folder = host
        .favor_folder_create(&json!({"title":"侧栏来源"}))
        .unwrap();
    let source = folder["id"].as_str().unwrap();
    let other = host.favor_folder_create(&json!({"title":"无关"})).unwrap();
    let tab = host
        .favor_folder_create(&json!({"title":"子分类","parentId":source}))
        .unwrap();
    let group = tab["id"].as_str().unwrap();
    let session = Arc::new(());
    show_sidebar(&host, source);
    assert!(capture_plan(&host, Some(source), |_| true).is_err());
    assert!(Selection::capture(
        &host,
        Some(source),
        &host.favorite_drag_revision().unwrap(),
        &host.capture_native_clipboard_action(None).unwrap(),
    )
    .is_err());
    assert!(sidebar_plan(&host, source, other["id"].as_str().unwrap(), &session).is_err());
    assert!(sidebar_plan(&host, source, "missing", &session).is_err());
    assert!(sidebar_plan(&host, "", "", &session).is_err());
    show_sidebar(&host, "");
    assert!(sidebar_plan(&host, "", group, &session).is_err());
    host.inner.lock().config.clip_list_phrase_folder_id = None;
    assert!(sidebar_plan(&host, "", "", &session).is_err());
    show_sidebar(&host, source);
    for route in [
        "/favorites",
        "/gallery",
        "/clipboard/gallery",
        "/clipboardX",
        "",
    ] {
        host.inner.lock().ui.clipboard_route = route.into();
        assert!(
            sidebar_plan(&host, source, group, &session).is_err(),
            "{route}"
        );
    }
    assert!(published(&host).is_empty());
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[test]
fn macos_favorite_capture_sidebar_rechecks_projection_route_and_config_before_commit() {
    let (_root, host, _board) = fixture();
    let folder = host
        .favor_folder_create(&json!({"title":"侧栏来源"}))
        .unwrap();
    let source = folder["id"].as_str().unwrap();
    let tab = host
        .favor_folder_create(&json!({"title":"子分类","parentId":source}))
        .unwrap();
    let group = tab["id"].as_str().unwrap();
    show_sidebar(&host, source);
    let before = host.favorite_drag_revision().unwrap();
    let session = Arc::new(());
    drop(sidebar_plan(&host, source, group, &session).unwrap());
    assert!(published(&host).is_empty());
    let plan = sidebar_plan(&host, source, group, &session).unwrap();
    assert!(plan
        .save(&host, png(4), || {
            assert_eq!(published(&host).len(), 1);
            drop(session);
        })
        .is_err());
    let current = Arc::new(());
    let prepare = || sidebar_plan(&host, source, group, &current).unwrap();
    assert!(prepare()
        .save(&host, png(5), || {
            host.inner.lock().config.clip_list_phrase_column = false;
        })
        .is_err());
    show_sidebar(&host, source);
    assert!(prepare()
        .save(&host, png(6), || {
            host.inner.lock().config.clip_list_phrase_folder_id = Some(String::new());
        })
        .is_err());
    show_sidebar(&host, source);
    let plan = prepare();
    for route in ["/gallery", "/clipboard?type=all"] {
        host.chrome_web_action(&json!({
            "kind":"clipboardHostChrome", "sourceHostWindow":"clipboard", "route":route
        }));
    }
    assert!(plan.save(&host, png(7), || panic!()).is_err());
    assert_eq!(host.favorite_drag_revision().unwrap(), before);
    let stale = prepare();
    host.favor_delete(&json!({"id":group})).unwrap();
    assert!(stale.save(&host, png(8), || panic!()).is_err());
    let pending = sidebar_plan(&host, source, "", &current).unwrap();
    let journal = host
        .inner
        .lock()
        .paths
        .data_root
        .join("clip-host-favorite-drag-journal.json");
    fs::write(&journal, b"pending recovery").unwrap();
    assert!(pending.save(&host, png(9), || panic!()).is_err());
    assert_eq!(fs::read(&journal).unwrap(), b"pending recovery");
    assert!(published(&host).is_empty());
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[test]
fn macos_favorite_capture_saves_png_to_folder_or_explicit_root_without_history() {
    fn assert_send<T: Send>() {}
    assert_send::<MacFavoriteCapture>();
    let (_root, host, board) = fixture();
    let folder = host
        .favor_folder_create(&json!({"title":"工作截图"}))
        .unwrap();
    let parent = folder["id"].as_str().unwrap();
    let board_contents = png(9);
    for (value, target) in [(5, Some(parent)), (11, None)] {
        let capture = capture_plan(&host, target, |g| g == 9).unwrap();
        assert_eq!(host.inner.lock().native_reveal_in_flight, 1);
        assert!(host.hide_snapshot().has_open_host_overlay);
        // Changes to a protected private board have no bearing on the PNG.
        let version = board.set(
            &board_contents,
            &[],
            false,
            Some("org.nspasteboard.ConcealedType"),
        );
        let data = png(value);
        let saved = capture.save(&host, data.clone(), || {}).unwrap();
        assert!(FavoriteBoard::private(board.0).current(version));
        assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
        assert!(host.release_native_context_menu(45));
        assert_eq!(saved["count"], 1);
        let child = saved["createdIds"][0].as_str().unwrap();
        let store = host.store();
        let db = store.lock();
        let row = db.get_favor(child).unwrap();
        assert_eq!(row.parent_id.as_deref(), target);
        assert_eq!(row.kind, ClipKind::ImageClipItem);
        assert!(row.name.starts_with("截图 ") || row.name.starts_with("Screenshot "));
        assert!(row.source_clip_id.is_none() && row.file_paths.is_empty());
        assert_eq!(fs::read(row.image_path.unwrap()).unwrap(), data);
        assert_eq!(
            db.get_favor(parent)
                .unwrap()
                .children
                .iter()
                .any(|s| s == child),
            target.is_some()
        );
        assert!(db.list_clips().unwrap().is_empty());
    }
    assert_eq!(published(&host).len(), 2);
}

#[test]
fn macos_favorite_capture_cancel_invalid_png_and_isolated_runtime_leave_no_assets() {
    let (_root, host, _board) = fixture();
    let prepare = || capture_plan(&host, None, |_| true).unwrap();
    let pending = prepare();
    let revision = host.favorite_drag_revision().unwrap();
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    assert!(host
        .macos_prepare_favorite_capture(None, &revision, &ticket, 45, 9, |_| true)
        .is_err());
    drop(pending);
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
    assert!(host
        .macos_commit_favorite_capture(prepare(), png(8))
        .is_err());
    let mut broken = png(2);
    // Retain a valid envelope but break the compressed pixel stream.
    let idat = broken.windows(4).position(|tag| tag == b"IDAT").unwrap();
    broken[idat + 4] = 0;
    assert!(crate::invocation::favorite_png_dimensions(&broken).is_ok());
    let mut huge = png(4);
    huge[16..20].copy_from_slice(&10_000u32.to_be_bytes());
    huge[20..24].copy_from_slice(&10_000u32.to_be_bytes());
    for invalid in [
        Vec::new(),
        animation(),
        broken,
        huge,
        [png(1), png(2)].concat(),
    ] {
        assert!(prepare().save(&host, invalid, || panic!()).is_err());
    }
    let ready = prepare();
    host.inner.lock().macos_isolated_core = true;
    assert!(ready.save(&host, png(5), || panic!()).is_err());
    assert!(published(&host).is_empty());
    assert!(host.store().lock().list_favors().unwrap().is_empty());
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[test]
fn macos_favorite_capture_rechecks_epoch_page_and_lease_at_commit() {
    use std::sync::atomic::{AtomicU64, Ordering};
    static ACTIVE: AtomicU64 = AtomicU64::new(9);
    let (_root, host, _board) = fixture();
    let prepare = || capture_plan(&host, None, |g| g == ACTIVE.load(Ordering::Acquire));
    let revision = host.favorite_drag_revision().unwrap();
    assert!(prepare()
        .unwrap()
        .save(&host, png(4), || host.retire_native_clipboard_list_input())
        .is_err());
    assert!(prepare()
        .unwrap()
        .save(&host, png(5), || assert!(
            host.release_native_context_menu(45)
        ))
        .is_err());
    assert!(prepare()
        .unwrap()
        .save(&host, png(7), || {
            assert_eq!(published(&host).len(), 1);
            ACTIVE.store(17, Ordering::Release); // Off then on again.
        })
        .is_err());
    assert!(prepare().is_err());
    assert_eq!(host.favorite_drag_revision().unwrap(), revision);
    assert!(published(&host).is_empty());
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[test]
fn macos_favorite_capture_deleted_or_changed_folder_never_falls_back_to_root() {
    let (_root, host, _board) = fixture();
    // The first favorites folder is protected by the normal delete command.
    // Use a second folder so the test exercises a real deletion and recreation.
    let home = host.favor_folder_create(&json!({"title":"主页"})).unwrap();
    let params = json!({"title":"暂存", "parentId":home["id"]});
    let folder = host.favor_folder_create(&params).unwrap();
    let parent = folder["id"].as_str().unwrap();
    let prepare = |id: &str| capture_plan(&host, Some(id), |_| true);
    assert!(prepare("").is_err());
    assert!(prepare(crate::panel::ROOT_FOLDER_ID).is_err());
    assert!(prepare(crate::panel::DETACHED_ORPHANS_FOLDER_ID).is_err());
    assert!(prepare("missing").is_err());
    let selected = prepare(parent).unwrap();
    host.favor_delete(&json!({"id":parent})).unwrap();
    assert!(host
        .store()
        .lock()
        .get_favor(home["id"].as_str().unwrap())
        .is_ok());
    assert!(host.store().lock().get_favor(parent).is_err());
    let other = host.favor_folder_create(&params).unwrap();
    assert_ne!(other["id"], parent);
    assert!(selected.save(&host, png(1), || panic!()).is_err());
    assert!(prepare(parent).is_err());
    let stale = prepare(other["id"].as_str().unwrap()).unwrap();
    host.favor_folder_create(&json!({"title":"changed"}))
        .unwrap();
    assert!(stale.save(&host, png(2), || panic!()).is_err());
    assert!(host
        .store()
        .lock()
        .list_favors()
        .unwrap()
        .iter()
        .all(|item| item.is_folder));
    assert!(published(&host).is_empty());
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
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

fn local_image_plan(
    host: &HostState,
    path: &Path,
    parent: Option<&str>,
) -> Result<MacClipboardFavorite, String> {
    // Fixtures live below .tmp. Exercise the real pin, decode, destination and
    // transaction without a dialog, a user folder or a general pasteboard.
    host.prepare_local_image(
        path,
        parent,
        &host.favorite_drag_revision()?,
        &host.capture_native_clipboard_action(None)?,
    )
}

fn animation() -> Vec<u8> {
    let mut data = Vec::new();
    let mut writer = image::codecs::gif::GifEncoder::new(&mut data);
    writer
        .set_repeat(image::codecs::gif::Repeat::Infinite)
        .unwrap();
    for value in [0, 255] {
        let frame = image::RgbaImage::from_pixel(3, 2, image::Rgba([value, 0, 0, 255]));
        writer.encode_frame(image::Frame::new(frame)).unwrap();
    }
    drop(writer);
    data
}

#[test]
fn macos_history_image_preserves_png_jpeg_and_animated_gif_without_replacing_the_file_row() {
    fn worker<T: Send>() {}
    worker::<MacHistoryImageOffer>();
    worker::<MacHistoryImage>();
    let (root, host, _board) = fixture();
    host.inner.lock().ui.clipboard_route = "/clipboard".into();
    let mut jpeg = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(3, 2)
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .unwrap();
    for (ext, stored, data) in [
        ("PNG", "png", png(35)),
        ("jpeg", "jpg", jpeg.into_inner()),
        ("gif", "gif", animation()),
    ] {
        let path = root.path().join(format!("原始文件-name.{ext}"));
        let row = history_image_row(&host, &path);
        // Menu preparation does not even require the file to exist. The
        // private fixture only bypasses the production isolation/.tmp gate.
        let offer = history_offer(&host, &row).unwrap();
        fs::write(&path, &data).unwrap();
        let plan = offer.load(&host, Instant::now()).unwrap();
        let (preview, format, width, height, size) = plan.preview();
        assert_eq!((format, width, height, size), (stored, 3, 2, data.len()));
        assert_eq!(
            image::guess_format(preview).unwrap(),
            image::ImageFormat::Png
        );
        assert_eq!(host.inner.lock().native_reveal_in_flight, 1);
        plan.save(&host, || {}).unwrap();
        assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
        fs::remove_file(&path).unwrap();
        let original = host.store().lock().get_clip(&row.id).unwrap();
        assert_eq!(original.kind, ClipKind::FileClipItem);
        assert_eq!(original.file_paths, row.file_paths);
        let digest = crate::model::sha256_hex(&data);
        let saved = host
            .store()
            .lock()
            .list_clips()
            .unwrap()
            .into_iter()
            .find(|other| other.kind == ClipKind::ImageClipItem && other.content_hash == digest)
            .unwrap();
        assert_ne!(saved.id, row.id);
        assert!(saved.file_paths.is_empty() && saved.title.is_none() && saved.body_text.is_none());
        let managed = Path::new(saved.image_path.as_deref().unwrap());
        assert_eq!(
            managed.parent(),
            Some(host.inner.lock().paths.image_temp.as_path())
        );
        assert_eq!(managed.extension().unwrap().to_str(), Some(stored));
        assert!(!managed
            .file_name()
            .unwrap()
            .to_string_lossy()
            .contains("name"));
        assert_eq!(
            host.read_macos_managed_image(&saved, Some(&digest))
                .unwrap(),
            data
        );
        assert!(host.release_native_context_menu(86));
    }
    assert!(host.inner.lock().cleanup_pending);
}

fn history_group() -> (
    tempfile::TempDir,
    tempfile::TempDir,
    HostState,
    Board,
    ClipRecord,
) {
    let (data, host, board) = fixture();
    host.inner.lock().ui.clipboard_route = "/clipboard".into();
    assert!(host.acquire_native_context_menu(86, "clipboard"));
    // The synthetic source must live outside the isolated hidden data root.
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .join("target");
    fs::create_dir_all(&base).unwrap();
    let root = tempfile::Builder::new()
        .prefix("history-group-")
        .tempdir_in(base)
        .unwrap();
    let mut paths = (0..12)
        .map(|i| {
            root.path()
                .join(format!("{i}.txt"))
                .to_string_lossy()
                .into_owned()
        })
        .collect::<Vec<_>>();
    for (i, file) in [(1, "a.png"), (11, "b.gif")] {
        paths[i] = root.path().join(file).to_string_lossy().into_owned();
    }
    let row = crate::clipboard::file_drop_record(&paths, "Finder");
    host.store().lock().insert_clip(&row, true).unwrap();
    (data, root, host, board, row)
}

fn group_offer(host: &HostState, row: &ClipRecord) -> Result<MacHistoryImageOffer, String> {
    MacHistoryImageOffer::capture_group(
        host,
        &row.id,
        &row.file_paths,
        86,
        &host.capture_native_clipboard_action(None)?,
    )
}

#[test]
fn macos_history_image_group_requires_explicit_indices_and_reads_only_the_choice() {
    let (_data, _root, host, _board, row) = history_group();
    let offer = || group_offer(&host, &row).unwrap();
    let snapshot = offer();
    let (paths, choices, batch) = snapshot.group_choices().unwrap();
    assert_eq!(paths, row.file_paths);
    assert_eq!(choices, [1, 11]);
    assert!(batch);
    let mut truncated = row.clone();
    truncated.file_paths.truncate(10);
    assert!(group_offer(&host, &truncated).is_err());
    assert!(snapshot.load(&host, Instant::now()).is_err());
    let data = animation();
    fs::write(&row.file_paths[11], &data).unwrap();
    for bad in [&[][..], &[0], &[12], &[11, 11], &[11, 1], &[1, 11]] {
        assert!(offer().load_selection(&host, Instant::now(), bad).is_err());
    }
    // The earlier image is still absent. A single explicit choice must work.
    let plan = offer()
        .load_selection(&host, Instant::now(), &[11])
        .unwrap();
    assert_eq!(plan.image_count(), 1);
    assert_eq!(plan.preview().1, "gif");
    plan.save(&host, || {}).unwrap();
    assert_eq!(host.store().lock().counts().unwrap(), (2, 0));
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[test]
fn macos_history_image_group_reviews_in_order_and_saves_exact_originals() {
    let (_data, _root, host, _board, row) = history_group();
    let original = [png(42), animation()];
    for (i, data) in [1, 11].into_iter().zip(&original) {
        fs::write(&row.file_paths[i], data).unwrap();
    }
    let plan = group_offer(&host, &row)
        .unwrap()
        .load_selection(&host, Instant::now(), &[1, 11])
        .unwrap();
    assert_eq!(plan.image_count(), 2);
    let (sheet, _, width, height, bytes) = plan.preview();
    assert_eq!((width, height), (640, 420));
    assert_eq!(bytes, original[0].len() + original[1].len());
    assert!(sheet.len() < 2 * 1024 * 1024);
    let pixels = image::load_from_memory(sheet).unwrap().into_rgba8();
    assert_eq!(pixels.get_pixel(160, 210)[0], 42);
    assert_eq!(pixels.get_pixel(480, 210)[3], 255);
    plan.save(&host, || {}).unwrap();
    let mut rows = host.store().lock().list_clips().unwrap();
    assert_eq!(rows.len(), 3);
    rows.retain(|item| item.kind == ClipKind::ImageClipItem);
    assert_eq!(rows.len(), 2);
    for (item, data) in rows.iter().zip(original) {
        assert_eq!(host.read_macos_managed_image(item, None).unwrap(), data);
    }
    assert_eq!(
        host.store().lock().get_clip(&row.id).unwrap().file_paths,
        row.file_paths
    );
}

#[test]
fn macos_history_image_group_rolls_back_every_asset_on_replacement_or_retirement() {
    let (_data, _root, host, _board, row) = history_group();
    let library = host.inner.lock().paths.image_temp.clone();
    fs::write(&row.file_paths[1], png(9)).unwrap();
    fs::write(&row.file_paths[11], animation()).unwrap();
    let plan = || {
        group_offer(&host, &row)
            .unwrap()
            .load_selection(&host, Instant::now(), &[1, 11])
    };
    let limit = host.inner.lock().config.max_item_size;
    host.inner.lock().config.max_item_size = 2;
    assert!(plan().is_err());
    host.inner.lock().config.max_item_size = limit;
    assert!(plan()
        .unwrap()
        .save(&host, || {
            assert_eq!(fs::read_dir(&library).unwrap().count(), 2);
            fs::write(&row.file_paths[1], png(52)).unwrap();
        })
        .is_err());
    assert!(plan()
        .unwrap()
        .save(&host, || host.retire_native_clipboard_list_input())
        .is_err());
    assert_eq!(host.store().lock().counts().unwrap(), (1, 0));
    assert_eq!(fs::read_dir(&library).unwrap().count(), 0);
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

fn history_image_row(host: &HostState, file: &Path) -> ClipRecord {
    let row = crate::clipboard::file_drop_record(&[file.to_string_lossy().into_owned()], "Finder");
    host.store().lock().insert_clip(&row, true).unwrap();
    row
}

fn history_offer(host: &HostState, row: &ClipRecord) -> Result<MacHistoryImageOffer, String> {
    assert!(host.acquire_native_context_menu(86, "clipboard"));
    MacHistoryImageOffer::capture(
        host,
        &row.id,
        &row.file_paths[0],
        86,
        &host.capture_native_clipboard_action(None)?,
    )
}

#[test]
fn macos_history_image_rejects_stale_menu_masked_hidden_and_deleted_sources() {
    let (root, host, _board) = fixture();
    let file = root.path().join("private.png");
    fs::write(&file, png(1)).unwrap();
    let row = history_image_row(&host, &file);
    assert!(history_offer(&host, &row).is_err()); // Favorites
    host.inner.lock().ui.clipboard_route = "/clipboard".into();
    let offer = || history_offer(&host, &row).unwrap();
    let plan = || offer().load(&host, Instant::now()).unwrap();
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    assert!(host
        .macos_history_image_offer(&row.id, &row.file_paths[0], 86, &ticket)
        .is_none());
    assert!(offer().prepare(&host, Instant::now()).is_err()); // headless
    assert!(offer()
        .load(&host, Instant::now() - Duration::from_secs(6))
        .is_err());
    let expired = offer();
    host.release_native_context_menu(86);
    assert!(expired.load(&host, Instant::now()).is_err());
    let masked = plan();
    host.inner.lock().config.mask_sensitive_text = true;
    assert!(!masked.current(&host));
    assert!(history_offer(&host, &row).is_err());
    host.inner.lock().config.mask_sensitive_text = false;
    host.inner.lock().macos_mask_epoch += 2;
    assert!(masked.save(&host, || panic!()).is_err());
    let hidden = plan();
    host.inner
        .lock()
        .deferred_hidden
        .lock()
        .insert(row.id.clone());
    assert!(hidden.save(&host, || panic!()).is_err());
    host.inner.lock().deferred_hidden.lock().remove(&row.id);
    let edited = plan();
    let mut changed = row.clone();
    changed.title = Some("revised".into());
    host.store().lock().save_clip(&changed).unwrap();
    assert!(edited.save(&host, || panic!()).is_err());
    let deleted = plan();
    host.store().lock().delete_clip(&row.id).unwrap();
    assert!(deleted.save(&host, || panic!()).is_err());
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
    assert!(fs::read_dir(&host.inner.lock().paths.image_temp)
        .unwrap()
        .next()
        .is_none());
}

#[test]
fn macos_history_image_confirmation_rechecks_file_identity_capacity_and_rollback() {
    let (root, host, _board) = fixture();
    host.inner.lock().ui.clipboard_route = "/clipboard".into();
    let directory = host.inner.lock().paths.image_temp.clone();
    let file = root.path().join("local.png");
    fs::write(&file, png(8)).unwrap();
    let row = history_image_row(&host, &file);
    let prepare = || {
        history_offer(&host, &row)
            .unwrap()
            .load(&host, Instant::now())
    };
    drop(prepare().unwrap());
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
    let changed = prepare().unwrap();
    fs::write(&file, png(9)).unwrap();
    assert!(changed.save(&host, || panic!()).is_err());
    let replacement = root.path().join("new.png");
    fs::write(&replacement, png(9)).unwrap();
    assert!(prepare()
        .unwrap()
        .save(&host, || {
            assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
            fs::rename(&replacement, &file).unwrap();
        })
        .is_err());
    assert!(prepare()
        .unwrap()
        .save(&host, || host.retire_native_clipboard_list_input())
        .is_err());
    let pending = prepare().unwrap();
    host.inner.lock().config.max_item_size = 1;
    assert!(pending.save(&host, || panic!()).is_err());
    assert!(prepare().is_err());
    assert!(fs::read_dir(&directory).unwrap().next().is_none());
    assert_eq!(host.store().lock().counts().unwrap(), (1, 0));
    let mut pinned = row.clone();
    pinned.is_top = true;
    host.store().lock().save_clip(&pinned).unwrap();
    prepare().unwrap().save(&host, || {}).unwrap();
    assert_eq!(host.store().lock().counts().unwrap(), (1, 1));
}

#[test]
fn macos_favorite_image_preserves_originals_after_move_in_root_and_folder() {
    let (root, host, _board) = fixture();
    let folder = host.favor_folder_create(&json!({"title":"album"})).unwrap();
    let id = folder["id"].as_str().unwrap();
    let gif = animation();
    let mut jpeg = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(800, 400)
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .unwrap();
    for (extension, expected, bytes, parent) in [
        ("PNG", "png", png(11), None),
        ("jpeg", "jpg", jpeg.into_inner(), Some(id)),
        ("Gif", "gif", gif.clone(), Some(id)),
    ] {
        let file = root.path().join(format!("private-name.{extension}"));
        fs::write(&file, &bytes).unwrap();
        let plan = local_image_plan(&host, &file, parent).unwrap();
        assert_eq!((plan.kind(), plan.count()), ("image", 1));
        let (preview, ext, width, height, size) = plan.local_image_preview().unwrap();
        assert_eq!((ext, size), (expected, bytes.len()));
        assert_eq!(
            image::guess_format(preview).unwrap(),
            image::ImageFormat::Png
        );
        let thumb = image::load_from_memory(preview).unwrap().into_rgba8();
        if expected == "jpg" {
            assert_eq!((width, height), (800, 400));
            assert_eq!(thumb.dimensions(), (512, 256));
        } else {
            assert_eq!((width, height), (3, 2));
            let first = if expected == "gif" {
                [0, 0, 0, 255]
            } else {
                [11, 90, 180, 199]
            };
            assert_eq!(thumb.get_pixel(0, 0).0, first);
        }
        let saved = plan.save(&host, || {}).unwrap();
        fs::remove_file(file).unwrap();
        let child = saved["createdIds"][0].as_str().unwrap();
        let store = host.store();
        let db = store.lock();
        let row = db.get_favor(child).unwrap();
        assert_eq!(row.kind, ClipKind::ImageClipItem);
        assert_eq!(row.parent_id.as_deref(), parent);
        assert!(row.source_clip_id.is_none() && row.file_paths.is_empty());
        assert!(!json!(row).to_string().contains("private-name"));
        let copy = PathBuf::from(row.image_path.unwrap());
        assert_eq!(copy.extension().unwrap(), expected);
        assert_eq!(fs::read(copy).unwrap(), bytes);
        if let Some(id) = parent {
            assert!(db
                .get_favor(id)
                .unwrap()
                .children
                .iter()
                .any(|s| s == child));
        }
        assert!(db.list_clips().unwrap().is_empty());
    }
    assert_eq!(published(&host).len(), 3);
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
    // Exercise the account attachment projection locally after removing
    // the original Finder paths. No network client is constructed.
    let paths = host.inner.lock().paths.clone();
    let bundle = crate::webdav_favorites::export_favorites(
        &host.store().lock(),
        &paths,
        &crate::webdav_favorites::Limits::account(),
    )
    .unwrap();
    assert!(bundle.issues.is_empty());
    assert_eq!(bundle.blobs.len(), 3);
    assert!(bundle.blobs.values().any(|bytes| bytes == &gif));
    assert!(!json!(bundle.entries).to_string().contains("private-name"));
}

#[test]
fn macos_favorite_image_cancel_replacement_and_stale_requests_leave_no_assets() {
    let (root, host, _board) = fixture();
    let file = root.path().join("original.png");
    fs::write(&file, png(1)).unwrap();
    let before = host.favorite_drag_revision().unwrap();
    let prepare = || local_image_plan(&host, &file, None).unwrap();
    let pending = prepare();
    assert!(published(&host).is_empty());
    drop(pending);
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
    let mut expired = prepare();
    expired.selection.expires = Instant::now();
    assert!(expired.save(&host, || panic!()).is_err());
    let edited = prepare();
    fs::write(&file, b"edited").unwrap();
    assert!(edited.save(&host, || panic!()).is_err());
    fs::write(&file, png(2)).unwrap();
    let replacement = root.path().join("replacement.png");
    fs::write(&replacement, png(2)).unwrap();
    assert!(prepare()
        .save(&host, || {
            assert_eq!(published(&host).len(), 1);
            fs::rename(&replacement, &file).unwrap();
        })
        .is_err());
    assert!(prepare()
        .save(&host, || host.retire_native_clipboard_list_input())
        .is_err());
    assert_eq!(host.favorite_drag_revision().unwrap(), before);
    let stale = prepare();
    host.favor_folder_create(&json!({"title":"other"})).unwrap();
    let after = host.favorite_drag_revision().unwrap();
    assert!(stale.save(&host, || panic!()).is_err());
    assert_eq!(host.favorite_drag_revision().unwrap(), after);
    assert!(published(&host).is_empty());
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}

#[test]
fn macos_favorite_image_rejects_links_mismatches_limits_and_isolation() {
    let (root, host, _board) = fixture();
    let file = root.path().join("source.png");
    fs::write(&file, png(3)).unwrap();
    let revision = host.favorite_drag_revision().unwrap();
    let ticket = host.capture_native_clipboard_action(None).unwrap();
    assert!(host
        .macos_prepare_favorite_image(&file, None, &revision, &ticket)
        .is_err());
    assert!(host
        .macos_commit_clipboard_favorite(local_image_plan(&host, &file, None).unwrap())
        .is_err());
    let ready = local_image_plan(&host, &file, None).unwrap();
    host.inner.lock().macos_isolated_core = true;
    assert!(ready.save(&host, || panic!()).is_err());
    assert!(local_image_plan(&host, &file, None).is_err());
    host.inner.lock().macos_isolated_core = false;
    let link = root.path().join("alias.png");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    let hard = root.path().join("hard.png");
    fs::hard_link(&file, &hard).unwrap();
    let cloud = root.path().join("CloudStorage");
    fs::create_dir(&cloud).unwrap();
    let cloud = cloud.join("blocked.png");
    fs::write(&cloud, png(4)).unwrap();
    let huge = root.path().join("large.png");
    File::create(&huge)
        .unwrap()
        .set_len(crate::clipboard_sync::MAX_IMAGE_BYTES as u64 + 1)
        .unwrap();
    for rejected in [link, hard, cloud, huge] {
        assert!(local_image_plan(&host, &rejected, None).is_err());
    }
    let mut damaged = animation();
    damaged.pop();
    for (name, bytes) in [
        ("mismatch.jpg", png(1)),
        ("bad.gif", damaged),
        ("broken.png", b"broken".to_vec()),
        ("image.txt", png(2)),
    ] {
        let path = root.path().join(name);
        fs::write(&path, bytes).unwrap();
        assert!(local_image_plan(&host, &path, None).is_err());
    }
    assert!(published(&host).is_empty());
    assert_eq!(host.favorite_drag_revision().unwrap(), revision);
    assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
}
