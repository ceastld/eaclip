use super::*;

fn open(f: &Fixture, category: &str) -> Value {
    f.host
        .set_shell_open_runner(|_| panic!("copy must not open files or links"));
    {
        let mut inner = f.host.inner.lock();
        inner.host_hwnd = 101;
        inner.config.mask_sensitive_text = false;
        inner.ui.panel_visible = false;
        inner.extras.menu_global.visible_categories = "favor,clipboard".into();
    }
    let state = f.host.macos_list_menu_fixture(category);
    f.host.set_super_menu_hwnd(200);
    assert_eq!(state["action"], category);
    state
}

fn click(f: &Fixture, state: &Value) -> NativeSuperMenuRequest {
    let session = state["sessionId"].as_str().unwrap();
    let generation = state["generation"].as_i64().unwrap() as i32;
    let request = f
        .host
        .capture_native_super_menu_action(session, generation, 200)
        .unwrap();
    assert!(request.target.is_none());
    assert!(f
        .host
        .capture_super_menu_paste(session, generation, 200)
        .is_err());
    request
}

fn favorite(kind: ClipKind, body: &str) -> FavorRecord {
    let mut item = FavorRecord::from_clip(&ClipRecord::new_text(body, "fixture"), None);
    item.kind = kind;
    item
}

fn command_id<'a>(state: &'a Value, item: &FavorRecord) -> &'a str {
    state["root"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["payload"]["favorId"] == item.id)
        .unwrap()["id"]
        .as_str()
        .unwrap()
}

#[test]
fn macos_super_menu_private_board_copies_favorites_without_input_or_shell() {
    let f = fixture();
    let mut html = favorite(ClipKind::HtmlClipItem, "bold");
    html.html_data = Some("<strong>bold</strong>".into());
    let mut image = favorite(ClipKind::ImageClipItem, "photo");
    let dir = f.host.inner.lock().paths.image_temp.clone();
    std::fs::create_dir_all(&dir).unwrap();
    let asset = dir.join("menu.png");
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(2, 3)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    std::fs::write(&asset, png.get_ref()).unwrap();
    image.image_path = Some(asset.to_string_lossy().into_owned());
    let mut files = favorite(ClipKind::FileClipItem, "documents");
    for name in ["first.txt", "second.txt"] {
        let path = f._root.path().join(name);
        std::fs::write(&path, name).unwrap();
        files.file_paths.push(path.to_string_lossy().into_owned());
    }
    let rows = [
        favorite(ClipKind::TextClipItem, "中文 text"),
        favorite(ClipKind::LinkClipItem, "https://example.invalid/"),
        favorite(ClipKind::QQRichTextItem, "rich text"),
        html,
        image,
        files,
    ];
    for row in &rows {
        f.host.store().lock().insert_favor(row).unwrap();
    }
    let state = open(&f, "favor");
    let folder = root_role(&state, "favor-folder");
    assert!(f
        .host
        .menu_invoke_native(&folder, &json!({}), &click(&f, &state))
        .is_err());
    for row in &rows {
        let node = command_id(&state, row);
        let request = click(&f, &state);
        let params = json!({"favorId": f.folder, "targetWindowHandle": 43});
        let reply = f.host.menu_invoke_native(node, &params, &request).unwrap();
        assert_eq!(reply["closeMenu"], true);
        assert!(f
            .host
            .menu_invoke_native(node, &params, &request.clone())
            .is_err());
    }
    assert_eq!(f.inputs.load(Ordering::SeqCst), 0);
}

#[test]
fn macos_super_menu_private_board_history_refuses_replay_and_category_changes() {
    let f = fixture();
    let state = open(&f, "favor");
    let stale = click(&f, &state);
    assert!(f
        .host
        .macos_super_menu_copy_history(&f.clip, &click(&f, &state))
        .is_err());
    let history = open(&f, "clipboard");
    assert!(f
        .host
        .macos_super_menu_copy_history(&f.clip, &stale)
        .is_err());
    let request = click(&f, &history);
    f.host
        .macos_super_menu_copy_history(&f.clip, &request)
        .unwrap();
    assert!(f
        .host
        .macos_super_menu_copy_history(&f.clip, &request)
        .is_err());
    let mut changed = click(&f, &history);
    changed.menu_copy.as_mut().unwrap().version = Some(i64::MAX);
    assert!(f
        .host
        .macos_super_menu_copy_history(&f.clip, &changed)
        .is_err());
    assert_eq!(f.inputs.load(Ordering::SeqCst), 0);
}

#[test]
fn macos_super_menu_copy_rechecks_record_mask_window_and_click_age() {
    let f = fixture();
    let row = favorite(ClipKind::TextClipItem, "first");
    f.host.store().lock().insert_favor(&row).unwrap();
    for reason in ["database", "mask", "window", "expired", "closed"] {
        let state = open(&f, "favor");
        let node = command_id(&state, &row);
        let mut request = click(&f, &state);
        match reason {
            "database" => {
                f.host
                    .favor_update(&json!({"id": row.id, "bodyText": "replaced"}))
                    .unwrap();
            }
            "mask" => f.host.inner.lock().macos_mask_epoch += 2,
            "window" => f.host.set_super_menu_hwnd(201),
            "expired" => request.menu_copy.as_mut().unwrap().clicked -= Duration::from_secs(11),
            _ => {
                f.host.menu_close_session(&request.session_id);
            }
        }
        assert!(
            f.host
                .menu_invoke_native(node, &json!({}), &request)
                .is_err(),
            "{reason}"
        );
    }
    assert_eq!(f.inputs.load(Ordering::SeqCst), 0);
}
