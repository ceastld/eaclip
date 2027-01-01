//! CI-only, isolated rendering of the same GPUI settings home as the Mac app.
//! No NativeHost, event hooks, clipboard, app menu, network listeners or login.

#[cfg(not(all(target_os = "macos", debug_assertions, feature = "fusion")))]
fn main() {
    eprintln!("macos_workspace_visual requires a macOS Debug fusion build.");
    std::process::exit(2);
}

#[cfg(all(target_os = "macos", debug_assertions, feature = "fusion"))]
fn main() -> anyhow::Result<()> {
    use anyhow::{ensure, Context as _};
    use cliphost_core::{
        extra_settings::GlobalAppConfig,
        i18n::{self, LanguageMode},
        AppPaths, AppStore, ClipRecord, HostState,
    };
    use cliphost_gpui::{
        macos_capture_feature as capture,
        preview::{DesignTokens, TOKENS_JSON},
        settings::SettingsWindow,
        DesignAssets,
    };
    use gpui::{Application, Timer};
    use serde_json::json;
    use std::{cell::Cell, env, fs, path::Path, rc::Rc, sync::Arc, time::Duration};

    let args: Vec<_> = env::args().skip(1).collect();
    ensure!(
        env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
            && env::var("EACLIP_MAC_WORKSPACE_VISUAL").as_deref() == Ok("1")
            && args.len() == 3
            && matches!(
                args[0].as_str(),
                "--workspace-fixture"
                    | "--clipboard-only-fixture"
                    | "--list-fixture"
                    | "--source-fixture"
                    | "--gallery-fixture"
                    | "--resize-fixture"
                    | "--panel-fixture"
                    | "--panel-smoke"
                    | "--flow-fixture"
                    | "--shot-gallery-fixture"
                    | "--shot-pins-fixture"
                    | "--shot-save-fixture"
                    | "--shot-record-fixture"
                    | "--shot-capture-fixture"
            )
            && matches!(args[1].as_str(), "light" | "dark")
            && uuid::Uuid::parse_str(&args[2])?.to_string() == args[2],
        "Use scripts/macos_demo/history.swift on a Mac CI runner."
    );
    let dark = args[1] == "dark";
    let clipboard_only = args[0] == "--clipboard-only-fixture";
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .context("Missing repository root")?;
    let tmp = repo.join(".tmp");
    fs::create_dir_all(&tmp)?;
    ensure!(
        tmp.canonicalize()? == tmp,
        "Expected a local repository .tmp"
    );
    // Refuse previous data or reports. No arbitrary paths can be supplied.
    let root = tmp.join(format!("macos-workspace-{}", args[2]));
    fs::create_dir(&root)?;
    let report = root.join("ready.json");
    cliphost_core::force_headless(true);
    env::set_var(cliphost_core::DATA_ROOT_ENV, &root);
    env::set_var("CLIPHOST_GPUI_ISOLATED", "1");
    env::set_var("CLIPHOST_UI_RENDERER", "gpui");
    env::set_var("RUSTSHOT_DATA_DIR", root.join("capture"));
    env::set_var("RUSTSHOT_QA_NO_RESIDENT_NOTIFY", "1");
    i18n::set_language(LanguageMode::Chinese);
    cliphost_gpui::macos_language::sync_capture();
    let paths = AppPaths::from_data_root(root);
    fs::create_dir(&paths.configs)?;
    if clipboard_only {
        fs::write(
            paths.configs.join("FeatureSettings.json"),
            br#"{"CaptureEnabled":false}"#,
        )?;
    }
    let config = GlobalAppConfig {
        ui_theme_mode: args[1].clone(),
        ui_language: "zh-CN".into(),
        launch_at_startup: false,
        window_background_frosted_glass: false,
        ..GlobalAppConfig::default()
    };
    fs::write(
        paths.configs.join("GlobalConfig.json"),
        serde_json::to_vec(&config)?,
    )?;
    let mut notice_ids = Vec::new();
    {
        let store = AppStore::open(&paths.db)?;
        for text in ["青屿设计周", "海岸艺术中心", "开幕导览 10:00"] {
            let item = ClipRecord::new_text(text, "EaClip 演示");
            notice_ids.push(item.id.clone());
            store.insert_clip(&item, true)?;
        }
        ensure!(store.counts()? == (3, 0), "Invalid workspace fixture data");
        if args[0] == "--list-fixture" {
            for text in ["3截图文件", "展位说明"] {
                let clip = ClipRecord::new_text(text, "EaClip 演示");
                store.insert_favor(&cliphost_core::FavorRecord::from_clip(&clip, None))?;
            }
            ensure!(store.list_favors()?.len() == 2, "Invalid favorites fixture");
        }
    }
    let host = Arc::new(HostState::open_isolated_visual(paths, 29065).map_err(anyhow::Error::msg)?);
    let isolated = |host: &HostState| {
        cliphost_core::is_headless()
            && host.window_state_dto()["isMonitorPaused"] == true
            && host.main_host_state_dto()["verbRpcListenerReady"] == false
            && host.alinko().is_none()
            && host.ui_language() == LanguageMode::Chinese
    };
    ensure!(
        isolated(&host) && host.capture_enabled() != clipboard_only,
        "Unexpected workspace host state"
    );
    let tokens = DesignTokens::from_json(TOKENS_JSON).map_err(anyhow::Error::msg)?;
    if matches!(args[0].as_str(), "--panel-fixture" | "--panel-smoke") {
        ensure!(!dark, "Use the light panel fixture");
        let smoke = args[0] == "--panel-smoke";
        Application::new().with_assets(DesignAssets).run(move |cx| {
            capture::install(&host, Rc::new(Cell::new(false)), |_, _| {}, cx);
            cx.activate(true);
            cx.spawn(async move |cx| {
                let (width, height) = cliphost_gpui::panel::exercise_mac_panel(
                    host.clone(), tokens, smoke, cx,
                ).await;
                assert!(isolated(&host));
                if !smoke {
                    fs::write(&report, json!({
                        "fixture": "panel", "session": args[2], "isolated": true,
                        "pid": std::process::id(), "width": width, "height": height,
                        "language": i18n::displayed_language().wire_name(), "theme": args[1],
                    }).to_string()).unwrap();
                    Timer::after(Duration::from_secs(10)).await;
                }
                cx.update(|app| app.quit()).ok();
            }).detach();
        });
        return Ok(());
    }
    if matches!(
        args[0].as_str(),
        "--list-fixture" | "--source-fixture" | "--gallery-fixture"
    ) {
        ensure!(
            args[0] == "--list-fixture" || !dark,
            "List snapshots use the light theme"
        );
        let snapshot = (args[0] != "--list-fixture").then(|| list_search::Snapshot {
            gallery: args[0] == "--gallery-fixture",
            session: args[2].clone(),
            report,
        });
        list_search::exercise(tokens, host, notice_ids, snapshot);
        return Ok(());
    }
    Application::new().with_assets(DesignAssets).run(move |cx| {
        let pending = Rc::new(Cell::new(false));
        // Use the production switch and profile writer, but never install
        // menus, register shortcuts or touch a system pasteboard in this fixture.
        capture::install(
            &host,
            pending.clone(),
            |host, _| {
                assert_eq!(capture::enabled(), host.capture_enabled());
            },
            cx,
        );
        assert_eq!(capture::enabled(), !clipboard_only);
        let mut handle = None;
        SettingsWindow::show(
            &mut handle,
            host.clone(),
            tokens,
            dark,
            Some("home".into()),
            cx,
        )
        .expect("Create the isolated production workspace");
        let handle = handle.expect("Missing workspace handle");
        cx.spawn(async move |cx| {
            if clipboard_only {
                capture::set_enabled(host.clone(), true, cx)
                    .await
                    .expect("Enable capture");
                let active = capture::epoch();
                pending.set(true);
                assert!(capture::set_enabled(host.clone(), false, cx).await.is_err());
                assert!(capture::current(active) && host.capture_enabled());
                pending.set(false);
                capture::set_enabled(host.clone(), false, cx)
                    .await
                    .expect("Disable capture");
                assert!(!capture::current(active) && !host.capture_enabled());
            }
            Timer::after(Duration::from_millis(1600)).await;
            let flow = args[0] == "--flow-fixture";
            if flow {
                // Light shows the edited draft. Dark shows the saved action
                // in the list. Both use the private in-memory runner.
                for stage in 0..=u8::from(dark) {
                    handle.update(cx, |view, window, cx| {
                        view.verify_capture_flow(stage, window, cx);
                    }).expect("Render capture action");
                    Timer::after(Duration::from_millis(450)).await;
                }
            }
            let pages: &[&str] = match args[0].as_str() {
                "--shot-gallery-fixture" => &["shot-gallery"],
                "--shot-pins-fixture" => &["shot-pins"],
                "--shot-save-fixture" => &["shot-save"],
                "--shot-record-fixture" => &["shot-record"],
                "--shot-capture-fixture" => &["shot-capture"],
                "--resize-fixture" => &["shot-gallery", "shot-pins", "shot-gallery",
                    "shot-capture", "shot-save", "shot-record", "home"],
                _ => &[],
            };
            for &page in pages {
                let mut ready = false;
                for _ in 0..100 {
                    ready = handle.update(cx, |view, window, cx| {
                        view.check_media_page(page, window, cx)
                    }).expect("Open the embedded Mac workspace page");
                    if ready { break; }
                    Timer::after(Duration::from_millis(80)).await;
                }
                assert!(ready, "Mac workspace page did not settle on {page}");
                Timer::after(Duration::from_millis(280)).await;
            }
            if args[0] == "--resize-fixture" {
                println!("GPUI workspace retained the library, pins, capture and output pages and returned home.");
                for stage in 0..3 {
                    handle.update(cx, |view, window, cx| {
                        view.verify_capture_flow(stage, window, cx);
                    }).expect("Exercise capture actions");
                    Timer::after(Duration::from_millis(240)).await;
                }
                println!("GPUI capture actions saved and dispatched the reviewed steps once and rejected retired or disabled rows.");
                let expected = handle.update(cx, |_, window, _| {
                    assert!(cliphost_gpui::macos_window::tool_window_resizable(window));
                    let mut target = window.viewport_size();
                    target.width += gpui::px(12.);
                    target.height += gpui::px(8.);
                    window.resize(target);
                    target
                }).expect("Resize the isolated workspace");
                for _ in 0..80 {
                    Timer::after(Duration::from_millis(50)).await;
                    let resized = handle.update(cx, |view, window, app| {
                        window.viewport_size() == expected
                            && view.diagnostics(app)["homePageRetained"] == true
                            && cliphost_gpui::macos_window::tool_window_resizable(window)
                    }).unwrap();
                    if resized {
                        println!("GPUI workspace resized with the shared title bar and retained its home page.");
                        cx.update(|app| app.quit()).unwrap();
                        return;
                    }
                }
                panic!("Workspace resize did not settle at {expected:?}");
            }
            let ready = handle
                .update(cx, |view, window, cx| {
                    let info = view.diagnostics(cx);
                    let size = window.viewport_size();
                    json!({
                        "fixture": "macos-workspace",
                        "session": args[2], "pid": std::process::id(),
                        "language": i18n::displayed_language().wire_name(), "theme": args[1],
                        "isolated": isolated(&host),
                        "capture": host.capture_enabled(), "flow": flow,
                        "active": info["activeCategory"],
                        "home": info["homePageRetained"],
                        "pages": info["sidebarPages"],
                        "width": f32::from(size.width), "height": f32::from(size.height),
                    })
                })
                .expect("Read the actual workspace state");
            fs::write(&report, ready.to_string()).expect("Report the isolated workspace");
            Timer::after(Duration::from_secs(10)).await;
            cx.update(|app| app.quit()).ok();
        })
        .detach();
    });
    Ok(())
}

#[cfg(all(target_os = "macos", debug_assertions, feature = "fusion"))]
#[path = "macos_visual/list_search.rs"]
mod list_search;
