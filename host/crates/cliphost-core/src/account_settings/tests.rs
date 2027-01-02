use super::*;
use crate::{alinko::Identity, paths::AppPaths};

fn identity(subject: &str) -> Identity {
    Identity {
        subject: subject.into(),
        display_name: "same".into(),
        expires_at: u64::MAX,
    }
}

fn computer(root: &Path) -> (HostState, watch::Sender<AccountState>) {
    crate::clipboard::force_headless(true);
    let host = HostState::open(AppPaths::from_data_root(root.into()), 28965).unwrap();
    let (account, tx) = Account::fixture(identity("a"));
    host.inner.lock().alinko = Some(account);
    (host, tx)
}

fn job(host: &HostState) -> Job {
    let sessions = host.alinko().unwrap().subscribe();
    let state = sessions.borrow().clone();
    Job::start(host, &state, sessions).unwrap()
}

fn edit(p: &Profile, changes: Value) -> Profile {
    let mut value = json!(p);
    value
        .as_object_mut()
        .unwrap()
        .extend(changes.as_object().unwrap().clone());
    serde_json::from_value(value).unwrap()
}

#[test]
fn only_portable_values_cross_the_boundary() {
    let root = tempfile::tempdir().unwrap();
    let (host, _tx) = computer(root.path());
    let default = host.portable_settings().unwrap();
    {
        let mut inner = host.inner.lock();
        inner.extras.global.window_background_image_path = "private-path".into();
        inner.extras.global.run_as_administrator = true;
        inner.extras.global.launch_at_startup = false;
        inner.config.black_list = "private-process".into();
        inner.config.text_process_expression = "private-expression".into();
        inner.config.max_item_size = 999;
        inner.config.use_win_v_shortcut = true;
        inner.config.mask_sensitive_text = true;
        inner.config.clip_list_phrase_folder_id = Some("private-folder".into());
        inner
            .config
            .image_menu
            .insert("private".into(), json!("private-command"));
    }
    assert_eq!(default, host.portable_settings().unwrap());
    let mut value = json!(default);
    assert_eq!(value.as_object().unwrap().len(), 27);
    value["runAsAdministrator"] = json!(true);
    assert!(serde_json::from_value::<Profile>(value).is_err());
    for bad in [
        json!({"schema":2}),
        json!({"fontSize":25}),
        json!({"idleSeconds":0}),
        json!({"hoverActions":["command"]}),
        json!({"hoverActions":["edit","edit"]}),
        json!({"background":"file:///private"}),
        json!({"language":"secret"}),
    ] {
        assert!(edit(&default, bad).validate().is_err());
    }
    host.inner.lock().extras.global.ui_color_scheme = "private-token".into();
    assert!(host.portable_settings().is_err());
}

#[test]
fn every_field_round_trips_without_replacing_device_values() {
    let mut global = crate::extra_settings::GlobalAppConfig {
        window_background_image_path: "local.png".into(),
        launch_at_startup: false,
        ..Default::default()
    };
    let mut clip = crate::dto::ClipConfigDto {
        max_item_size: 987,
        use_win_v_shortcut: true,
        mask_sensitive_text: true,
        ..Default::default()
    };
    let profile: Profile = serde_json::from_value(json!({
        "schema":1,"theme":"Dark","scheme":"jade","language":"en",
        "background":"#FF102030","foreground":"#FFABCDEF","fontSize":24,
        "density":"relaxed","appearance":"custom","chrome":"flush","layout":"standard",
        "showProcess":true,"showTime":true,"hoverActions":["pin","edit"],"tabMode":"icons",
        "separatePinned":true,"imagePreview":true,"previewHeight":640,"clearFilter":true,
        "rememberTab":true,"scrollToTop":false,"idleSeconds":86400,"executeMode":3,
        "numberPaste":false,"plainText":true,"pasteWithNewLine":true,"sortAfterPaste":true
    }))
    .unwrap();
    profile.apply(&mut global, &mut clip).unwrap();
    assert_eq!(Profile::read(&global, &clip).unwrap(), profile);
    assert_eq!(clip.ui_theme_mode, "dark");
    assert_eq!(clip.window_background_image.as_deref(), Some("local.png"));
    assert!(!global.launch_at_startup);
    assert_eq!(clip.max_item_size, 987);
    assert!(clip.use_win_v_shortcut && clip.mask_sensitive_text);
}

#[test]
fn new_computer_takes_cloud_then_merges_disjoint_edits_including_resets() {
    let root = tempfile::tempdir().unwrap();
    let (host, _tx) = computer(root.path());
    let defaults = host.portable_settings().unwrap();
    let base = edit(&defaults, json!({"fontSize":17,"language":"en"}));
    assert_eq!(base.merge(None, &defaults, false).unwrap(), base);
    let local = edit(
        &base,
        json!({"plainText":true,"fontSize":13,"language":"system"}),
    );
    let cloud = edit(&base, json!({"theme":"Light","language":"zh-CN"}));
    let expected = edit(&cloud, json!({"plainText":true,"fontSize":13}));
    assert_eq!(cloud.merge(Some(&base), &local, false).unwrap(), expected);
}

#[test]
fn pause_logout_and_account_change_revoke_pending_jobs() {
    let root = tempfile::tempdir().unwrap();
    let (host, tx) = computer(root.path());
    let local = host.portable_settings().unwrap();
    let incoming = Snapshot {
        version: 1,
        settings: Some(edit(&local, json!({"fontSize":20}))),
    };
    assert_ne!(host.account_settings_status()["enabled"], true);
    assert!(host.account_settings_command("a", "sync").is_err());
    host.account_settings_command("a", "enable").unwrap();
    let first = job(&host);
    host.account_settings_command("a", "disable").unwrap();
    host.account_settings_command("a", "enable").unwrap();
    assert!(first.finish(&local, incoming.clone()).is_err());
    let second = job(&host);
    tx.send_replace(AccountState::SignedOut(None));
    assert!(second.finish(&local, incoming.clone()).is_err());
    tx.send_replace(AccountState::SignedIn(identity("a")));
    assert!(second.finish(&local, incoming.clone()).is_err());
    tx.send_replace(AccountState::SignedIn(identity("b")));
    assert!(second.finish(&local, incoming).is_err());
    assert_eq!(host.account_settings_status()["boundToOther"], true);
    assert!(host.account_settings_command("b", "enable").is_err());
    assert_eq!(host.portable_settings().unwrap(), local);
}

#[test]
fn in_flight_edits_survive_and_paused_restore_never_publishes() {
    let root = tempfile::tempdir().unwrap();
    let (host, _tx) = computer(root.path());
    let local = host.portable_settings().unwrap();
    host.account_settings_command("a", "enable").unwrap();
    let pending = job(&host);
    host.config_update(&json!({"clipListFontSizePx":16}))
        .unwrap();
    let current = host.portable_settings().unwrap();
    let remote = edit(
        &local,
        json!({"fontSize":19,"theme":"Dark","plainText":true}),
    );
    pending
        .finish(
            &local,
            Snapshot {
                version: 1,
                settings: Some(remote.clone()),
            },
        )
        .unwrap();
    assert_eq!(
        host.portable_settings().unwrap(),
        edit(&remote, json!({"fontSize":16}))
    );
    assert!(host.account_settings_command("a", "restore").is_err());
    host.account_settings_command("a", "disable").unwrap();
    host.account_settings_command("a", "restore").unwrap();
    assert_eq!(host.portable_settings().unwrap(), current);
    assert_eq!(host.account_settings_status()["enabled"], false);
    assert_eq!(host.account_settings_status()["canRestore"], false);
}

#[test]
fn broken_local_state_and_failed_writes_do_not_replace_preferences() {
    let root = tempfile::tempdir().unwrap();
    let (host, _tx) = computer(root.path());
    let local = host.portable_settings().unwrap();
    host.account_settings_command("a", "enable").unwrap();
    let pending = job(&host);
    let file = host.account_settings.file.clone();
    let before = std::fs::read(&file).unwrap();
    let path = host.inner.lock().paths.configs.join("ClipConfig.json");
    std::fs::write(path, b"not-json").unwrap();
    let snapshot = Snapshot {
        version: 1,
        settings: Some(edit(&local, json!({"fontSize":21}))),
    };
    assert!(pending.finish(&local, snapshot).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), before);
    assert_eq!(host.portable_settings().unwrap(), local);
    std::fs::write(&file, b"invalid").unwrap();
    let runtime = Runtime::load(root.path());
    assert!(runtime.status.lock().unreadable);
    assert_eq!(std::fs::read(&file).unwrap(), b"invalid");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Node.js 22 and ALINKO_FAVORITES_DIR"]
async fn two_computers_restore_restart_and_sync_without_favorites() {
    let (_server, port, token) = super::super::account_favorites::tests::service_fixture();
    let client = client::Client {
        http: reqwest::Client::builder().no_proxy().build().unwrap(),
        token,
        origin: format!("http://127.0.0.1:{port}"),
    };
    let one = tempfile::tempdir().unwrap();
    let two = tempfile::tempdir().unwrap();
    let (a, _ta) = computer(one.path());
    let (b, _tb) = computer(two.path());
    a.config_update(
        &json!({"clipListFontSizePx":18,"uiThemeMode":"dark","clipListAppearanceSlot":"custom",
        "clipListCustomAppearance":{"showTime":true, "hoverActions":["pin","primary"]}}),
    )
    .unwrap();
    b.settings_form_update(
        &json!({"configId":"clip","values":{"BlackList":"private.exe","MaskSensitiveText":true}}),
    )
    .unwrap();
    for host in [&a, &b] {
        host.account_settings_command("a", "enable").unwrap();
        job(host).transfer(&client).await.unwrap();
        assert_ne!(host.account_favorites_status()["enabled"], true);
    }
    assert_eq!(
        a.portable_settings().unwrap(),
        b.portable_settings().unwrap()
    );
    assert_eq!(job(&b).base.unwrap().version, 1);
    assert!(b
        .drain_push_events()
        .iter()
        .any(|(name, v)| name == "clipConfigChanged" && v["clipListFontSizePx"] == 18));
    drop(b);
    let (b, _tb) = computer(two.path());
    assert_eq!(
        a.portable_settings().unwrap(),
        b.portable_settings().unwrap()
    );
    assert_eq!(b.inner.lock().config.black_list, "private.exe");
    assert!(b.inner.lock().config.mask_sensitive_text);
    a.config_update(&json!({"clipListFontSizePx":21})).unwrap();
    b.settings_form_update(&json!({"configId":"clip","values":{"PlainTextPasteByDefault":true}}))
        .unwrap();
    for host in [&a, &b, &a] {
        job(host).transfer(&client).await.unwrap();
    }
    assert_eq!(job(&a).base.unwrap().version, 3);
    assert_eq!(
        a.portable_settings().unwrap(),
        b.portable_settings().unwrap()
    );
    assert_eq!(b.inner.lock().config.clip_list_font_size_px, 21);
    assert!(a.inner.lock().config.plain_text_paste_by_default);
}
