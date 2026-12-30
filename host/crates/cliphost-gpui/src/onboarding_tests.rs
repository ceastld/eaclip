use super::*;

#[test]
fn new_profile_stays_pending_until_dismissal_even_after_background_bootstrap() {
    let root = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_data_root(root.path().into());
    paths.ensure().unwrap();
    prepare(&paths).unwrap();
    let marker = paths.configs.join(PENDING);
    assert!(marker.is_file());
    fs::write(&paths.db, []).unwrap();
    prepare(&paths).unwrap();
    assert!(marker.is_file());
    complete(&paths.configs).unwrap();
    complete(&paths.configs).unwrap();
    prepare(&paths).unwrap();
    assert!(!marker.exists());
}

#[test]
fn upgrade_legacy_database_and_config_only_profiles_are_not_new() {
    for existing in ["userdata.db", "Configs/GlobalConfig.json", "Configs/ClipConfig.json"] {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_root(root.path().into());
        paths.ensure().unwrap();
        fs::write(root.path().join(existing), b"existing").unwrap();
        prepare(&paths).unwrap();
        assert!(!paths.configs.join(PENDING).exists(), "{existing}");
    }
}

#[test]
fn recorder_normalizes_keys_and_protects_other_commands_and_windows_history() {
    let statuses = json!([
        {"configKey": TOGGLE, "chord": "Ctrl+Oem3"},
        {"configKey":"HotkeyQuickPaste", "chord": "Alt+Oem3"},
    ]);
    assert_eq!(validate_shortcut("Ctrl+`", &statuses).unwrap(), global_hotkey::DEFAULT_CLIP_TOGGLE);
    assert_eq!(validate_shortcut("alt+ctrl+v", &statuses).unwrap(), "Ctrl+Alt+V");
    for invalid in ["V", "Shift+V", "Win+V", "Alt+`", "Ctrl+bogus"] {
        assert!(validate_shortcut(invalid, &statuses).is_err(), "{invalid}");
    }
}

#[test]
fn practice_matches_the_history_list_for_each_click() {
    for (mode, single, double) in
        [(1, Some("paste"), None), (2, Some("copy"), Some("paste")), (3, None, Some("paste"))]
    {
        assert_eq!(history_click_action(mode, 1), single);
        assert_eq!(history_click_action(mode, 2), double);
        assert_eq!(history_click_action(mode, 3), None);
    }
}

#[test]
fn setup_saves_only_edits_and_recovers_when_hotkey_registration_fails() {
    // Keep the headless flag and OS service guards out of the shared test process.
    const CHILD: &str = "EACLIP_SETUP_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
            .env(CHILD, "1")
            .env("CLIPHOST_TAURI_HEADLESS", "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }

    let root = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_data_root(root.path().into());
    paths.ensure().unwrap();
    prepare(&paths).unwrap();
    cliphost_core::force_headless(true);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _guard = runtime.enter();
    let host = HostState::open(paths.clone(), 0).unwrap();
    assert!(pending(&host));
    let start = Choices::read(&host).unwrap();
    assert_eq!(start.shortcut, global_hotkey::DEFAULT_CLIP_TOGGLE);
    assert_eq!(start.dismiss, DismissBehavior::Hide);
    assert_eq!(host.config_get()["enableEdgeHide"], false);
    let mut draft = start.clone();
    draft.theme = "dark".into();
    draft.mode = 2;
    draft.dismiss = DismissBehavior::EdgeHide;
    draft.launch = !start.launch;
    #[cfg(all(windows, feature = "fusion"))]
    {
        assert!(start.capture);
        draft.capture = false;
    }
    draft.shortcut = "Ctrl+Alt+V".into();
    // Headless deliberately has no Win32 listener.
    assert_eq!(draft.save(&start, &host).unwrap_err().0, Step::Shortcut);
    assert_eq!(Choices::read(&host).unwrap(), start);
    draft.shortcut.clone_from(&start.shortcut);
    draft.save(&start, &host).unwrap();
    assert_eq!(Choices::read(&host).unwrap(), draft);
    #[cfg(all(windows, feature = "fusion"))]
    {
        let pages = super::super::settings_pages(&host);
        assert!(!pages.iter().any(|(id, _)| id.starts_with("shot-")));
        assert!(pages.iter().any(|(id, _)| id == "trigger"));
    }
    start.save(&start, &host).unwrap();
    assert_eq!(Choices::read(&host).unwrap(), draft);
    complete(&paths.configs).unwrap();
    host.flush_for_shutdown();
    drop(host);
    let reopened = HostState::open(paths, 0).unwrap();
    assert!(!pending(&reopened));
    assert_eq!(Choices::read(&reopened).unwrap(), draft);
    assert_eq!(reopened.config_get()["enableEdgeHide"], true);

    // An untouched guide must not undo a settings edit made in another window.
    reopened.settings_form_update(&json!({"configId":"clip","values":{"DismissBehavior":"fold"}})).unwrap();
    let mut paste_only = draft.clone();
    paste_only.mode = 3;
    paste_only.save(&draft, &reopened).unwrap();
    let folded = Choices::read(&reopened).unwrap();
    assert_eq!(folded.dismiss, DismissBehavior::Fold);
    assert_eq!(folded.mode, 3);
    assert_eq!(reopened.config_get()["enableEdgeHide"], false);
    let mut normal = folded.clone();
    normal.dismiss = DismissBehavior::Hide;
    #[cfg(all(windows, feature = "fusion"))]
    {
        assert!(!folded.capture);
        normal.capture = true;
    }
    normal.save(&folded, &reopened).unwrap();
    assert_eq!(Choices::read(&reopened).unwrap(), normal);
    #[cfg(all(windows, feature = "fusion"))]
    assert!(super::super::settings_pages(&reopened).iter().any(|(id, _)| id == "shot-gallery"));
    reopened.flush_for_shutdown();
}
