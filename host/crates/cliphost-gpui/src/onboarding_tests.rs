use super::*;

#[test]
fn only_the_quicker_distribution_opts_out_of_the_tray() {
    let root = tempfile::tempdir().unwrap();
    let manifest = root.path().join("build-info.json");
    assert!(!quicker_package(&manifest));
    for (contents, quicker) in [
        ("invalid", false),
        (r#"{"packageName":"cea.cliphost.rust","launcherVersion":"1.0.0.0"}"#, false),
        (r#"{"distribution":"unknown"}"#, false),
        (r#"{"packageName":"cea.cliphost.rust","distribution":"quicker"}"#, true),
    ] {
        fs::write(&manifest, contents).unwrap();
        assert_eq!(quicker_package(&manifest), quicker, "{contents}");
    }
}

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
    #[cfg(all(windows, feature = "fusion"))]
    assert!(!claim_capture_intro(&paths.configs).unwrap());
}

#[test]
fn upgrade_legacy_database_and_config_only_profiles_are_not_new() {
    for existing in ["userdata.db", "Configs/GlobalConfig.json", "Configs/ClipConfig.json"] {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_root(root.path().into());
        paths.ensure().unwrap();
        fs::write(root.path().join(existing), b"existing").unwrap();
        prepare_profile(&paths, || panic!("existing profiles must not use package defaults")).unwrap();
        assert!(!paths.configs.join(PENDING).exists(), "{existing}");
        #[cfg(all(windows, feature = "fusion"))]
        {
            // Starting in the background does not consume an existing user's tip.
            prepare(&paths).unwrap();
            assert!(claim_capture_intro(&paths.configs).unwrap());
            prepare(&paths).unwrap();
            assert!(!claim_capture_intro(&paths.configs).unwrap());
        }
    }
}

#[test]
fn quicker_tray_default_survives_background_start_and_skip_but_never_resets_a_choice() {
    if !in_isolated_setup_process() { return; }
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _guard = runtime.enter();
    for (quicker, expected) in [(true, false), (false, true)] {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_root(root.path().into());
        paths.ensure().unwrap();
        prepare_profile(&paths, || quicker).unwrap();
        let host = HostState::open_for_launch(paths.clone(), 0, true).unwrap();
        assert!(pending(&host));
        assert_eq!(host.show_tray_icon(), expected);
        host.flush_for_shutdown();
        drop(host);

        // Setup may be shown in a later session, even after switching packages.
        prepare_profile(&paths, || !quicker).unwrap();
        let host = HostState::open(paths.clone(), 0).unwrap();
        let original = Choices::read(&host).unwrap();
        assert_eq!(original.show_tray_icon, expected);
        complete(&paths.configs).unwrap();
        host.flush_for_shutdown();
        drop(host);

        prepare_profile(&paths, || !quicker).unwrap();
        let host = HostState::open(paths.clone(), 0).unwrap();
        assert!(!pending(&host));
        assert_eq!(host.show_tray_icon(), expected);
        let mut draft = original.clone();
        draft.show_tray_icon = !expected;
        draft.save(&original, &host).unwrap();
        assert_eq!(host.show_tray_icon(), !expected);
        // An unchanged guide must not undo an edit from Workspace.
        original.save(&original, &host).unwrap();
        host.flush_for_shutdown();
        drop(host);

        prepare_profile(&paths, || quicker).unwrap();
        let host = HostState::open(paths, 0).unwrap();
        assert_eq!(Choices::read(&host).unwrap().show_tray_icon, !expected);
        host.flush_for_shutdown();
    }
}

#[test]
fn tray_save_failure_returns_to_open_and_hide_for_retry() {
    if !in_isolated_setup_process() { return; }
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _guard = runtime.enter();
    let root = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_data_root(root.path().into());
    paths.ensure().unwrap();
    prepare_profile(&paths, || true).unwrap();
    let host = HostState::open(paths.clone(), 0).unwrap();
    let original = Choices::read(&host).unwrap();
    let mut draft = original.clone();
    draft.show_tray_icon = true;

    let file = paths.data_root.join("clip-host-ui-preferences.json");
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    assert_eq!(draft.save(&original, &host).unwrap_err().0, Step::Shortcut);
    assert!(!host.show_tray_icon());
    fs::remove_dir(&file).unwrap();
    draft.save(&original, &host).unwrap();
    assert!(host.show_tray_icon());
    host.flush_for_shutdown();
}

#[test]
fn quicker_preserves_existing_window_preferences_even_without_a_database() {
    let root = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_data_root(root.path().into());
    paths.ensure().unwrap();
    let file = paths.data_root.join("clip-host-ui-preferences.json");
    let prefs = br#"{"showTrayIcon":true,"closeBehavior":"ExitApplication"}"#;
    fs::write(&file, prefs).unwrap();
    prepare_profile(&paths, || true).unwrap();
    assert_eq!(fs::read(file).unwrap(), prefs);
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
fn practice_uses_only_examples_available_with_the_current_capture_choice() {
    assert_eq!(Sample::entries(false), [Sample::Meeting, Sample::Room]);
    assert_eq!(Sample::entries(true), [Sample::Meeting, Sample::Screenshot]);
    for entry in [Sample::Meeting, Sample::Room, Sample::Screenshot] {
        let pasted = Some(Trial::Pasted(entry));
        assert_eq!(Trial::click(entry, 1, 1), pasted);
        assert_eq!(Trial::click(entry, 1, 2), None);
        let copied = Trial::click(entry, 2, 1);
        assert_eq!(copied, Some(Trial::Copied(entry)));
        assert_eq!(copied.and_then(Trial::paste), pasted);
        let selected = Trial::click(entry, 3, 1);
        assert_eq!(selected, Some(Trial::Selected(entry)));
        assert_eq!(selected.and_then(Trial::paste), None);
        for mode in [2, 3] {
            assert_eq!(Trial::click(entry, mode, 2), pasted);
            assert_eq!(Trial::click(entry, mode, 3), None);
        }
    }
}

fn in_isolated_setup_process() -> bool {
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
        return false;
    }
    cliphost_core::force_headless(true);
    true
}

#[cfg(all(windows, feature = "fusion"))]
#[test]
fn capture_intro_only_notifies_existing_enabled_profiles_once() {
    if !in_isolated_setup_process() { return; }
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _guard = runtime.enter();
    for (existing, enabled) in [(false, true), (true, false), (true, true)] {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_root(root.path().into());
        paths.ensure().unwrap();
        if existing {
            fs::write(paths.configs.join("GlobalConfig.json"), b"{}").unwrap();
        }
        prepare(&paths).unwrap();
        let host = HostState::open(paths.clone(), 0).unwrap();
        complete(&paths.configs).unwrap();
        host.set_capture_enabled(enabled).unwrap();
        assert!(host.take_toast_push().is_none());
        show_capture_intro_once(&host);
        let toast = host.take_toast_push();
        assert_eq!(toast.is_some(), existing && enabled);
        if let Some(toast) = toast {
            assert_eq!(toast["kind"], "info");
            assert_eq!(toast["durationMs"], 6000);
            assert!(toast["message"].as_str().unwrap().contains(tr("工作台", "Workspace")));
        }
        host.set_capture_enabled(true).unwrap();
        show_capture_intro_once(&host);
        assert!(host.take_toast_push().is_none());
        host.flush_for_shutdown();
    }
}

#[test]
fn setup_saves_only_edits_and_recovers_when_hotkey_registration_fails() {
    if !in_isolated_setup_process() { return; }
    let root = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_data_root(root.path().into());
    paths.ensure().unwrap();
    prepare(&paths).unwrap();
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
