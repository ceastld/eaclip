use super::*;

pub(in crate::host) fn fixture() -> (tempfile::TempDir, HostState, Receiver<MacCopyNotice>) {
    crate::clipboard::force_headless(true);
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .join(".tmp");
    std::fs::create_dir_all(&base).unwrap();
    let root = tempfile::Builder::new()
        .prefix("macos-notice-")
        .tempdir_in(base)
        .unwrap();
    let host = HostState::open(AppPaths::from_data_root(root.path().to_owned()), 29065).unwrap();
    assert!(!host.inner.lock().config.show_copy_message);
    let receiver = host.macos_copy_notices();
    host.set_clip_monitor_live(true);
    {
        let mut inner = host.inner.lock();
        inner.macos_notices.test_session = Some(9);
        inner.config.copy_toast_placement = "TopRight".into();
    }
    (root, host, receiver)
}

fn send(host: &HostState, item: &ClipRecord) {
    let capture = host.inner.lock().capture.clone();
    if let Some(send) = capture.prepare_macos_notice() {
        send(item);
    }
}

pub(in crate::host) fn save(host: &HostState, item: &ClipRecord) -> ClipRecord {
    let saved = host
        .store()
        .lock()
        .persist_capture(item, true, |_| false)
        .unwrap();
    send(host, &saved);
    saved
}

fn enable(host: &HostState) {
    host.config_update(&json!({"showCopyMessage":true}))
        .unwrap();
}

#[test]
fn macos_notice_folder_is_a_private_unmasked_file_or_image_capability() {
    let (root, host, mut rx) = fixture();
    enable(&host);
    let path = root
        .path()
        .join("private-name.txt")
        .to_string_lossy()
        .into_owned();
    save(&host, &ClipRecord::new_text(&path, "fixture"));
    assert!(!rx.try_recv().unwrap().can_reveal_folder());

    // The card is created without even requiring the file to exist. It
    // carries a count, never a derived path or a display-name command.
    let mut row = ClipRecord::new_text("", "fixture");
    row.kind = ClipKind::FileClipItem;
    row.file_paths = vec![path];
    let row = save(&host, &row);
    let visible = rx.try_recv().unwrap();
    assert!(visible.can_reveal_folder());
    assert!(!visible.summary.contains("private-name"));
    visible.cancel();
    assert!(!visible.can_reveal_folder());
    send(&host, &row);
    let mut expired = rx.try_recv().unwrap();
    expired.expires = Instant::now();
    assert!(!expired.can_reveal_folder());

    host.config_update(&json!({"maskSensitiveText":true}))
        .unwrap();
    send(&host, &row);
    let hidden = rx.try_recv().unwrap();
    assert!(hidden.masked && !hidden.can_reveal_folder());
    host.config_update(&json!({"maskSensitiveText":false}))
        .unwrap();
    assert!(!hidden.can_reveal_folder());
}

#[cfg(target_os = "macos")]
fn reject_folder(_: std::process::Command) -> Result<(), String> {
    panic!("stale card dispatched a Finder command")
}

#[cfg(target_os = "macos")]
fn assert_folder(command: std::process::Command, path: &Path) -> Result<(), String> {
    use std::ffi::OsStr;
    assert_eq!(command.get_program(), OsStr::new("/usr/bin/open"));
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        [
            OsStr::new("-b"),
            OsStr::new("com.apple.finder"),
            path.as_os_str()
        ]
    );
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn macos_notice_folder_uses_the_original_first_parent_once_without_a_list_window() {
    let (root, host, mut rx) = fixture();
    enable(&host);
    let folder = root.path().join("资料 # $x");
    std::fs::create_dir(&folder).unwrap();
    let other = root.path().join("other folder");
    std::fs::create_dir(&other).unwrap();
    let path = folder.join("-first.command");
    std::fs::write(&path, b"file").unwrap();
    let mut file = ClipRecord::new_text("", "fixture");
    file.kind = ClipKind::FileClipItem;
    file.file_paths = vec![
        path.to_string_lossy().into_owned(),
        other.to_string_lossy().into_owned(),
    ];
    save(&host, &file);
    let card = rx.try_recv().unwrap();
    save(&host, &ClipRecord::new_text("new clipboard value", "fixture"));
    assert!(card.can_reveal_folder());
    // Public actions are blocked under test/headless. The callback below
    // inspects the literal command without launching any application.
    assert!(host
        .macos_notice_reveal_folder(&card, Instant::now())
        .is_err());
    let expired = Instant::now() - Duration::from_secs(6);
    assert!(host
        .reveal_notice_folder_with(&card, expired, || {}, reject_folder)
        .is_err());
    assert_eq!(
        host.reveal_notice_folder_with(&card, Instant::now(), || {}, |_| Err("mock failure".into())),
        Err("mock failure".into())
    );
    assert!(card.can_reveal_folder());
    host.reveal_notice_folder_with(&card, Instant::now(), || {}, |cmd| assert_folder(cmd, &folder))
        .unwrap();
    assert!(!card.can_reveal_folder());
    assert!(host
        .reveal_notice_folder_with(&card, Instant::now(), || {}, reject_folder)
        .is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_notice_folder_rejects_dismissal_mask_changes_replacements_and_partial_sets() {
    use std::fs;
    for case in 0..8 {
        let (root, host, mut rx) = fixture();
        enable(&host);
        let folder = root.path().join("first parent");
        fs::create_dir(&folder).unwrap();
        let first = folder.join("one");
        let second = root.path().join("two");
        fs::write(&first, b"one").unwrap();
        fs::write(&second, b"two").unwrap();
        let mut file = ClipRecord::new_text("", "fixture");
        file.kind = ClipKind::FileClipItem;
        file.file_paths = vec![
            first.to_string_lossy().into_owned(),
            second.to_string_lossy().into_owned(),
        ];
        let row = save(&host, &file);
        let card = rx.try_recv().unwrap();
        let mut pinned = false;
        let result = host.reveal_notice_folder_with(
            &card,
            Instant::now(),
            || {
                pinned = true;
                match case {
                    0 => card.cancel(),
                    1 => {
                        for masked in [true, false] {
                            host.config_update(&json!({"maskSensitiveText":masked})).unwrap();
                        }
                    }
                    2 => {
                        host.inner.lock().deferred_hidden.lock().insert(row.id.clone());
                    }
                    3 => {
                        let store = host.store();
                        let mut changed = store.lock().get_clip(&row.id).unwrap();
                        changed.title = Some("Different revision".into());
                        store.lock().save_clip(&changed).unwrap();
                    }
                    4 => {
                        fs::rename(&second, root.path().join("old")).unwrap();
                        fs::write(&second, b"replacement").unwrap();
                    }
                    5 => {
                        let moved = root.path().join("before");
                        fs::rename(&folder, &moved).unwrap();
                        fs::create_dir(&folder).unwrap();
                        fs::hard_link(moved.join("one"), &first).unwrap();
                    }
                    6 => fs::remove_file(&second).unwrap(),
                    7 => fs::write(&first, b"changed in place").unwrap(),
                    _ => unreachable!(),
                }
            },
            reject_folder,
        );
        assert!(pinned && result.is_err(), "case {case}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_notice_folder_rechecks_managed_image_digest_and_file_identity() {
    let (_root, host, mut rx) = fixture();
    enable(&host);
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(2, 2)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let folder = host.inner.lock().paths.image_temp.clone();
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("notice.png");
    std::fs::write(&path, png.get_ref()).unwrap();
    let mut image = ClipRecord::new_text("", "fixture");
    image.kind = ClipKind::ImageClipItem;
    image.image_path = Some(path.to_string_lossy().into_owned());
    image.content_hash = crate::model::sha256_hex(png.get_ref());
    let saved = save(&host, &image);
    let card = rx.try_recv().unwrap();
    assert!(card.image && card.can_reveal_folder());
    host.reveal_notice_folder_with(&card, Instant::now(), || {}, |cmd| assert_folder(cmd, &folder))
        .unwrap();
    send(&host, &saved);
    let card = rx.try_recv().unwrap();
    assert!(host
        .reveal_notice_folder_with(&card, Instant::now(), || {
            std::fs::rename(&path, folder.join("before.png")).unwrap();
            std::fs::write(&path, png.get_ref()).unwrap();
        }, reject_folder)
        .is_err());
    send(&host, &saved);
    let card = rx.try_recv().unwrap();
    std::fs::write(&path, b"wrong image").unwrap();
    assert!(host
        .reveal_notice_folder_with(&card, Instant::now(), || {}, reject_folder)
        .is_err());
}

#[test]
fn macos_notice_color_requires_complete_unmasked_plain_body() {
    let (_root, host, mut rx) = fixture();
    enable(&host);
    let raw = "  #ff00ff80 ";
    save(&host, &ClipRecord::new_text(raw, "fixture"));
    let mut card = rx.try_recv().unwrap();
    assert_eq!(card.color_candidate(), Some(raw));
    card.summary = "#ffffff".into();
    assert_eq!(card.color_candidate(), None);
    card.summary = raw.into();
    card.cancel();
    assert_eq!(card.color_candidate(), None);

    let candidate = |item: &ClipRecord| notice_color(item, &labels(item, false).1);
    let limit = format!("#abc{}", "é".repeat(58));
    assert_eq!(limit.len(), 120);
    assert_eq!(
        candidate(&ClipRecord::new_text(&limit, "fixture")),
        Some(limit.clone())
    );
    for text in [
        "",
        "#aaa\n",
        "red\t",
        "#ccc\u{202e}",
        &format!("{limit} "),
        &"x".repeat(121),
    ] {
        assert_eq!(candidate(&ClipRecord::new_text(text, "fixture")), None);
    }
    let plain = ClipRecord::new_text("red", "fixture");
    for kind in [
        ClipKind::HtmlClipItem,
        ClipKind::LinkClipItem,
        ClipKind::QQRichTextItem,
    ] {
        let mut other = plain.clone();
        other.kind = kind;
        assert_eq!(candidate(&other), None);
    }
    let mut rich = plain.clone();
    rich.html_data = Some("<b>red</b>".into());
    assert_eq!(candidate(&rich), None);
    let mut fallback = plain.clone();
    fallback.title = fallback.body_text.take();
    assert_eq!(candidate(&fallback), None);

    host.config_update(&json!({"maskSensitiveText":true}))
        .unwrap();
    save(&host, &plain);
    let mut hidden = rx.try_recv().unwrap();
    hidden.summary = "red".into();
    hidden.masked = false;
    assert_eq!(hidden.color_candidate(), None);
    assert!(!hidden.paste_current(&host, &host.inner.lock()));
}

#[test]
fn macos_notice_policy_is_bound_before_a_waiting_capture_persists() {
    let (_root, host, mut rx) = fixture();
    let store = host.store();
    let capture = host.inner.lock().capture.clone();
    let (observed, ready) = std::sync::mpsc::channel();
    let notifications = Arc::new(AtomicUsize::new(0));
    let fired = notifications.clone();
    capture.set_on_new_item_factory(move || {
        // The policy and FIFO notification are bound to this exact event.
        observed.send(()).unwrap();
        let fired = fired.clone();
        Box::new(move || {
            fired.fetch_add(1, Ordering::Relaxed);
        })
    });
    for step in 0..6 {
        if step == 1 {
            host.config_update(&json!({"maskSensitiveText":true}))
                .unwrap();
        }
        let item = ClipRecord::new_text(format!("private-{step}"), "fixture");
        let id = item.id.clone();
        let worker_store = store.clone();
        let worker_hub = capture.clone();
        let busy = store.lock();
        let worker = std::thread::spawn(move || {
            crate::clipboard::persist_monitored_capture(
                &worker_store,
                &worker_hub,
                &item,
                true,
                &HashSet::new(),
            );
        });
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        match step {
            0 => enable(&host), // observed while disabled
            1 => {
                host.config_update(&json!({"maskSensitiveText":false}))
                    .unwrap();
            }
            2 => {
                host.config_update(&json!({"showCopyMessage":false}))
                    .unwrap();
                enable(&host);
            }
            3 => {
                host.set_clip_monitor_live(false);
                host.set_clip_monitor_live(true);
            }
            4 => host.inner.lock().macos_notices.test_session = Some(10),
            _ => {}
        }
        drop(busy);
        worker.join().unwrap();
        assert!(store.lock().get_clip(&id).is_ok());
        assert_eq!(notifications.load(Ordering::Relaxed), step + 1);
        if step < 5 {
            assert!(rx.try_recv().is_err());
        } else {
            assert_eq!(rx.try_recv().unwrap().summary, "private-5");
        }
    }
}

#[test]
fn macos_notice_private_opt_in_bounded_receiver_and_replacement() {
    fn shareable<T: Send + Sync>() {}
    shareable::<MacCopyNotice>();
    let (_root, host, mut rx) = fixture();
    save(&host, &ClipRecord::new_text("disabled", "fixture"));
    assert!(rx.try_recv().is_err());
    enable(&host);
    host.drain_push_events();
    let _ = host.take_toast_push();
    for i in 0..CAPACITY + 2 {
        save(
            &host,
            &ClipRecord::new_text(format!("private-{i}"), "fixture"),
        );
    }
    assert_eq!(rx.len(), CAPACITY);
    let card = rx.try_recv().unwrap();
    assert_eq!(card.summary, "private-0");
    assert_eq!(card.placement, "top-right");
    assert!(host.macos_notice_current(&card));
    assert!(host.take_toast_push().is_none());
    assert!(!host
        .drain_push_events()
        .iter()
        .any(|e| e.1.to_string().contains("private-")));
    let mut next = host.macos_copy_notices();
    assert!(!host.macos_notice_current(&card));
    assert!(!host.macos_notice_current(&rx.try_recv().unwrap()));
    save(&host, &ClipRecord::new_text("next", "fixture"));
    let fresh = next.try_recv().unwrap();
    assert!(host.macos_notice_current(&fresh));
    drop(next);
    assert!(!host.macos_notice_current(&fresh));
}

#[test]
fn macos_notice_masking_suppresses_text_and_paths_and_retires_previous_cards() {
    let (root, host, mut rx) = fixture();
    enable(&host);
    let raw = "保密文本".repeat(100);
    save(&host, &ClipRecord::new_text(&raw, "fixture"));
    let card = rx.try_recv().unwrap();
    assert!(card.pinnable && !card.masked && card.summary.chars().count() <= 120);
    assert_eq!(host.macos_notice_text(&card).unwrap(), raw);
    host.config_update(&json!({"maskSensitiveText":true}))
        .unwrap();
    assert!(!host.macos_notice_current(&card));
    save(&host, &ClipRecord::new_text(&raw, "fixture"));
    let hidden = rx.try_recv().unwrap();
    assert!(hidden.masked && !hidden.pinnable);
    assert!(!hidden.summary.contains("保密"));
    assert!(!host
        .macos_notice_text(&hidden)
        .unwrap_err()
        .contains("保密"));
    host.config_update(&json!({"maskSensitiveText":false}))
        .unwrap();
    assert!(!host.macos_notice_current(&card) && !host.macos_notice_current(&hidden));
    let mut file = ClipRecord::new_text("private-file-name", "fixture");
    file.kind = ClipKind::FileClipItem;
    file.file_paths = vec![root
        .path()
        .join("private-file-name")
        .to_string_lossy()
        .into_owned()];
    save(&host, &file);
    let files = rx.try_recv().unwrap();
    assert!(!files.pinnable && !files.image);
    assert!(!format!("{}{}", files.title, files.summary).contains("private-file-name"));
    assert!(host.macos_notice_text(&files).is_err());
    for kind in [
        ClipKind::ActionClipItem,
        ClipKind::StepClipItem,
        ClipKind::CmdClipItem,
        ClipKind::FavoriteClipItem,
    ] {
        let mut command = ClipRecord::new_text("private command", "fixture");
        command.kind = kind;
        assert!(!supported(&command));
        send(&host, &command);
    }
    assert!(rx.try_recv().is_err());
}

#[test]
fn macos_notice_expires_on_cancel_pause_reenable_expiry_and_hidden_rows() {
    let (_root, host, mut rx) = fixture();
    enable(&host);
    let item = ClipRecord::new_text("one", "fixture");
    save(&host, &item);
    let next = |rx: &mut Receiver<MacCopyNotice>| {
        send(&host, &item);
        let card = rx.try_recv().unwrap();
        assert!(host.macos_notice_current(&card));
        card
    };
    let first = rx.try_recv().unwrap();
    first.cancel();
    assert!(!host.macos_notice_current(&first));
    let mut card = next(&mut rx);
    card.expires = Instant::now();
    assert!(!host.macos_notice_current(&card));
    let card = next(&mut rx);
    host.set_clip_monitor_live(false);
    host.set_clip_monitor_live(true);
    assert!(!host.macos_notice_current(&card));
    let card = next(&mut rx);
    host.inner.lock().macos_notices.test_session = Some(10);
    assert!(!host.macos_notice_current(&card));
    host.inner.lock().macos_notices.test_session = None;
    send(&host, &item);
    assert!(rx.try_recv().is_err());
    host.inner.lock().macos_notices.test_session = Some(11);
    let card = next(&mut rx);
    host.config_update(&json!({"showCopyMessage":false}))
        .unwrap();
    enable(&host);
    assert!(!host.macos_notice_current(&card));
    let card = next(&mut rx);
    host.inner
        .lock()
        .deferred_hidden
        .lock()
        .insert(item.id.clone());
    assert!(!host.macos_notice_current(&card));
    host.inner.lock().deferred_hidden.lock().remove(&item.id);
    host.delete_item(&json!({"id":item.id})).unwrap();
    assert!(!host.macos_notice_current(&card));
}

#[test]
fn macos_notice_link_opens_the_selected_original_once_after_another_copy() {
    let (_root, host, mut rx) = fixture();
    enable(&host);
    let mut first = ClipRecord::new_text("HTTPS://EXAMPLE.ORG:443/a", "fixture");
    first.kind = ClipKind::LinkClipItem;
    first.title = Some("https://example.org/unrelated-title".into());
    save(&host, &first);
    let card = rx.try_recv().unwrap();
    save(
        &host,
        &ClipRecord::new_text("http://example.org/b", "fixture"),
    );
    let second = rx.try_recv().unwrap();
    assert_eq!(card.summary, "HTTPS://EXAMPLE.ORG:443/a");
    assert_eq!(card.link_address(), Some("https://example.org/a"));
    assert_eq!(second.link_address(), Some("http://example.org/b"));
    let store = host.store();
    let mut opened = Vec::new();
    card.dispatch_link(&host, Instant::now(), |address| {
        assert!(host.inner.try_lock().is_some() && store.try_lock().is_some());
        // Even a synchronous re-entry by the opener cannot dispatch twice.
        assert!(card
            .dispatch_link(&host, Instant::now(), |_| panic!("replay"))
            .is_err());
        opened.push(address.to_owned());
        Ok(())
    })
    .unwrap();
    assert!(card
        .dispatch_link(&host, Instant::now(), |_| panic!("replay"))
        .is_err());
    assert_eq!(opened, ["https://example.org/a"]);
    assert!(host.macos_notice_current(&second));
    assert_eq!(
        host.macos_notice_text(&card).unwrap(),
        first.body_text.unwrap()
    );
}

#[test]
fn macos_notice_link_rejects_rich_partial_and_masked_sources() {
    let (_root, host, mut rx) = fixture();
    enable(&host);
    let url = "https://example.org/";
    for text in [
        format!("{url}{}", "x".repeat(120)),
        format!("{url}{}", "中".repeat(20)), // too long after percent encoding
        format!(" {url}"),
        format!("{url}\n"),
        format!("{url} {url}"),
        format!("{url}?access_token=demo"),
        "https://user@example.org/".into(),
        "file:///tmp/example".into(),
        "ordinary text".into(),
    ] {
        let mut item = ClipRecord::new_text(text, "fixture");
        item.title = Some(url.into());
        let (_, summary) = labels(&item, false);
        assert!(notice_address(&item, &summary).is_none());
    }
    let mut rich = ClipRecord::new_text(url, "fixture");
    rich.kind = ClipKind::HtmlClipItem;
    rich.html_data = Some(format!(r#"<a href="{url}other">{url}</a>"#));
    save(&host, &rich);
    let card = rx.try_recv().unwrap();
    assert!(card.link_address().is_none());
    assert!(card
        .dispatch_link(&host, Instant::now(), |_| panic!("rich"))
        .is_err());
    host.config_update(&json!({"maskSensitiveText":true}))
        .unwrap();
    save(&host, &ClipRecord::new_text(url, "fixture"));
    let hidden = rx.try_recv().unwrap();
    assert!(hidden.masked && hidden.address.is_none() && !hidden.summary.contains(url));
    assert!(hidden
        .dispatch_link(&host, Instant::now(), |_| panic!("masked"))
        .is_err());
}

#[test]
fn macos_notice_link_rechecks_expiry_revision_privacy_and_retry() {
    let (_root, host, mut rx) = fixture();
    enable(&host);
    let item = save(
        &host,
        &ClipRecord::new_text("https://example.org/a", "fixture"),
    );
    let card = rx.try_recv().unwrap();
    let never = |_: &str| -> Result<(), String> { panic!("invalid notice dispatched") };
    assert!(card
        .dispatch_link(&host, Instant::now() - Duration::from_secs(6), never)
        .is_err());
    let store = host.store();
    {
        let _busy = store.lock();
        assert!(card.dispatch_link(&host, Instant::now(), never).is_err());
    }
    assert_eq!(
        card.dispatch_link(&host, Instant::now(), |_| Err("mock failure".into())),
        Err("mock failure".into())
    );
    card.dispatch_link(&host, Instant::now(), |_| Ok(()))
        .unwrap();
    let next = || send(&host, &item);
    next();
    let mut expired = rx.try_recv().unwrap();
    expired.expires = Instant::now();
    assert!(expired.dispatch_link(&host, Instant::now(), never).is_err());
    next();
    let cancelled = rx.try_recv().unwrap();
    cancelled.cancel();
    assert!(cancelled
        .dispatch_link(&host, Instant::now(), never)
        .is_err());
    next();
    let private = rx.try_recv().unwrap();
    for masked in [true, false] {
        host.config_update(&json!({"maskSensitiveText":masked}))
            .unwrap();
    }
    assert!(private.dispatch_link(&host, Instant::now(), never).is_err());
    next();
    let stale = rx.try_recv().unwrap();
    // Keep the original URL. Even a title-only edit invalidates its version.
    let mut edited = store.lock().get_clip(&item.id).unwrap();
    edited.title = Some("Changed".into());
    store.lock().save_clip(&edited).unwrap();
    assert!(stale.dispatch_link(&host, Instant::now(), never).is_err());
    assert!(!host.macos_notice_current(&stale));
}

#[test]
fn macos_notice_edit_opens_the_chosen_revision_after_another_copy() {
    let (_root, host, mut rx) = fixture();
    enable(&host);
    let mut rich = ClipRecord::new_text("甲", "fixture");
    rich.kind = ClipKind::HtmlClipItem;
    rich.html_data = Some("<b>甲</b>".into());
    let original = save(&host, &rich);
    let first = rx.try_recv().unwrap();
    let next = save(&host, &ClipRecord::new_text("乙", "fixture"));
    let second = rx.try_recv().unwrap();
    let snapshot = host.macos_notice_edit_detail(&first).unwrap();
    assert_eq!(snapshot["id"], original.id);
    assert_eq!(snapshot["htmlData"], "<b>甲</b>");
    assert_eq!(snapshot, host.detail(&json!({"id":original.id})).unwrap());
    assert_eq!(
        host.macos_notice_edit_detail(&second).unwrap()["id"],
        next.id
    );
    assert!(!snapshot["revision"].as_str().unwrap().is_empty());
    host.patch_item(&json!({
        "id":original.id, "title":"标题", "expectedRevision":snapshot["revision"]
    }))
    .unwrap();
    assert!(!host.macos_notice_current(&first));
    assert!(host.macos_notice_edit_detail(&first).is_err());
    assert_eq!(
        host.detail(&json!({"id":original.id})).unwrap()["htmlData"],
        "<b>甲</b>"
    );
    assert_eq!(
        host.macos_notice_edit_detail(&second).unwrap()["bodyText"],
        "乙"
    );
    assert!(host
        .patch_item(&json!({
            "id":original.id, "title":"过期修改", "expectedRevision":snapshot["revision"]
        }))
        .is_err());
}

#[test]
fn macos_notice_edit_rejects_masked_stale_and_retired_cards() {
    let (_root, host, mut rx) = fixture();
    enable(&host);
    let mut row = save(&host, &ClipRecord::new_text("private body", "fixture"));
    let old = rx.try_recv().unwrap();
    row.title = Some("changed".into());
    host.store().lock().save_clip(&row).unwrap();
    assert!(host.macos_notice_edit_detail(&old).is_err());
    send(&host, &row);
    let mut expired = rx.try_recv().unwrap();
    expired.expires = Instant::now();
    assert!(host.macos_notice_edit_detail(&expired).is_err());
    send(&host, &row);
    let visible = rx.try_recv().unwrap();
    let prepared = host.macos_notice_edit_detail(&visible).unwrap();
    assert_eq!(prepared["title"], "changed");
    host.config_update(&json!({"maskSensitiveText":true}))
        .unwrap();
    assert!(!host.macos_notice_current(&visible));
    send(&host, &row);
    let mut masked = rx.try_recv().unwrap();
    masked.masked = false; // The immutable observation policy is authoritative.
    let error = host.macos_notice_edit_detail(&masked).unwrap_err();
    assert!(!error.contains("private body"));
    host.config_update(&json!({"maskSensitiveText":false}))
        .unwrap();
    assert!(host.macos_notice_edit_detail(&masked).is_err());
    send(&host, &row);
    let removed = rx.try_recv().unwrap();
    host.inner.lock().deferred_hidden.lock().insert(row.id);
    assert!(host.macos_notice_edit_detail(&removed).is_err());
}

#[test]
fn macos_notice_deduplication_binds_real_saved_row_and_full_rich_revision() {
    let (_root, host, mut rx) = fixture();
    enable(&host);
    let first = save(&host, &ClipRecord::new_text("Hello\r\n", "fixture"));
    let old = rx.try_recv().unwrap();
    let incoming = ClipRecord::new_text("Hello", "fixture");
    let merged = host
        .store()
        .lock()
        .persist_capture(&incoming, false, |_| false)
        .unwrap();
    assert_eq!(first.id, merged.id);
    send(&host, &merged);
    let current = rx.try_recv().unwrap();
    assert!(!host.macos_notice_current(&old));
    assert_eq!(current.live.id, first.id);
    assert_eq!(host.macos_notice_text(&current).unwrap(), "Hello\r\n");
    let mut rich = ClipRecord::new_text("same", "fixture");
    rich.kind = ClipKind::HtmlClipItem;
    rich.html_data = Some("<b>same</b>".into());
    save(&host, &rich);
    let card = rx.try_recv().unwrap();
    rich.html_data = Some("<i>same</i>".into());
    host.store().lock().save_clip(&rich).unwrap();
    assert!(host.macos_notice_text(&card).is_err());
    assert!(host.macos_notice_favorite(&card).is_err());
}

#[test]
fn macos_notice_favorite_rechecks_in_transaction_and_preserves_rich_content_once() {
    let (_root, host, mut rx) = fixture();
    enable(&host);
    let mut rich = ClipRecord::new_text("text", "fixture");
    rich.kind = ClipKind::HtmlClipItem;
    rich.html_data = Some("<b>text</b>".into());
    save(&host, &rich);
    let card = rx.try_recv().unwrap();
    assert!(host.save_notice_favorite(&card, || card.cancel()).is_err());
    assert!(host.store().lock().list_favors().unwrap().is_empty());
    send(&host, &rich);
    let card = rx.try_recv().unwrap();
    host.macos_notice_favorite(&card).unwrap();
    assert!(host.macos_notice_favorite(&card).is_err());
    let saved = host.store().lock().list_favors().unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].source_clip_id.as_deref(), Some(rich.id.as_str()));
    assert_eq!(saved[0].html_data, rich.html_data);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_notice_favorite_rolls_back_on_file_replacement_before_commit() {
    let (root, host, mut rx) = fixture();
    enable(&host);
    let original = root.path().join("file.txt");
    std::fs::write(&original, b"one").unwrap();
    let mut file = ClipRecord::new_text("", "fixture");
    file.kind = ClipKind::FileClipItem;
    file.file_paths = vec![original.to_string_lossy().into_owned()];
    save(&host, &file);
    let card = rx.try_recv().unwrap();
    let result = host.save_notice_favorite(&card, || {
        std::fs::rename(&original, root.path().join("old.txt")).unwrap();
        std::fs::write(&original, b"replacement").unwrap();
    });
    assert!(result.is_err());
    assert_eq!(std::fs::read(&original).unwrap(), b"replacement");
    assert!(host.store().lock().list_favors().unwrap().is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_notice_private_board_rechecks_click_version_and_cancellation() {
    let (_root, host, mut rx) = fixture();
    enable(&host);
    let item = ClipRecord::new_text("fixture", "fixture");
    save(&host, &item);
    let card = rx.try_recv().unwrap();
    assert!(host.macos_notice_copy(&card, 0).is_err());
    for step in 0..3 {
        let (payload, version, pins) = host.prepare_notice_copy(&card).unwrap();
        let expected = if step == 1 {
            version + (1_i64 << 32)
        } else {
            version
        };
        if step == 2 {
            card.cancel();
        }
        assert_eq!(
            host.publish_notice_copy(&card, expected, payload, &pins)
                .is_ok(),
            step == 0
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_notice_masks_and_verifies_managed_image_and_pins_batched_files() {
    let (root, host, mut rx) = fixture();
    enable(&host);
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(2, 2)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let folder = host.inner.lock().paths.image_temp.clone();
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("private-notice.png");
    std::fs::write(&path, png.get_ref()).unwrap();
    let mut image = ClipRecord::new_text("", "fixture");
    image.kind = ClipKind::ImageClipItem;
    image.image_path = Some(path.to_string_lossy().into_owned());
    image.content_hash = crate::model::sha256_hex(png.get_ref());
    save(&host, &image);
    let card = rx.try_recv().unwrap();
    assert!(card.pinnable && card.image);
    assert_eq!(&host.macos_notice_preview(&card).unwrap(), png.get_ref());
    host.config_update(&json!({"maskSensitiveText":true}))
        .unwrap();
    send(&host, &image);
    let masked = rx.try_recv().unwrap();
    assert!(masked.masked && !masked.pinnable);
    assert!(host.macos_notice_preview(&masked).is_err());
    host.macos_notice_favorite(&masked).unwrap();
    let saved = host.store().lock().list_favors().unwrap();
    assert_ne!(saved[0].image_path, image.image_path);
    // A cancelled insert must roll back both the favorite and the retained
    // asset, including when the card is masked.
    send(&host, &image);
    let cancelled = rx.try_recv().unwrap();
    let count = || std::fs::read_dir(folder.parent().unwrap()).unwrap().count();
    let before = count();
    assert!(host
        .save_notice_favorite(&cancelled, || cancelled.cancel())
        .is_err());
    assert_eq!(before, count());
    assert_eq!(host.store().lock().list_favors().unwrap().len(), 1);
    send(&host, &image);
    let masked = rx.try_recv().unwrap();
    std::fs::write(&path, b"replacement").unwrap();
    assert!(host.prepare_notice_copy(&masked).is_err());
    let mut file = ClipRecord::new_text("", "fixture");
    file.kind = ClipKind::FileClipItem;
    let original = root.path().join("file.txt");
    std::fs::write(&original, b"one").unwrap();
    file.file_paths = vec![
        original.to_string_lossy().into_owned(),
        folder.to_string_lossy().into_owned(),
    ];
    save(&host, &file);
    let card = rx.try_recv().unwrap();
    let (payload, version, pins) = host.prepare_notice_copy(&card).unwrap();
    std::fs::rename(&original, root.path().join("old.txt")).unwrap();
    std::fs::write(&original, b"new").unwrap();
    assert!(host
        .publish_notice_copy(&card, version, payload, &pins)
        .is_err());
}
