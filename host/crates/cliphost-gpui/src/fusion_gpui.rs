// RaiShot 1da9dab, MIT. 只调整入口名，子命令沿用原参数。

pub(super) fn run() {
    if alinko_updater::desktop::run_helper(alinko_updater::Product::RaiShot) {
        return;
    }
    rustshot::install_worker_diagnostics();
    rustshot::finish_launch_feedback();
    rustshot::trace_worker_entry();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match rustshot::capture_result_dispatch(&args) {
        Ok(Some(code)) => std::process::exit(code),
        Ok(None) => {},
        Err(error) => { eprintln!("{error}"); std::process::exit(1); }
    }
    match rustshot::capture_copy_json_requested(&args) {
        Ok(true) => std::process::exit(rustshot::run_capture_copy_json()),
        Ok(false) => {}
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
    if args.first().is_some_and(|arg| arg == "--capture-standby") {
        if let Err(error) = rustshot::run_capture_standby(&args) {
            eprintln!("{} 快速截图进程：{error}", rustshot::brand::NAME);
            std::process::exit(1);
        }
        return;
    }
    if args.first().is_some_and(|arg| arg == "--tray-popup-standby") {
        if let Err(error) = rustshot::run_tray_popup_standby(&args) {
            eprintln!("{} 托盘弹层：{error}", rustshot::brand::NAME);
            std::process::exit(1);
        }
        return;
    }
    if args.first().is_some_and(|arg| arg == "--tray-popup-d3d-probe") {
        if let Err(error) = rustshot::run_tray_popup_d3d_probe(&args) {
            eprintln!("{} D3D 探测：{error}", rustshot::brand::NAME);
            std::process::exit(1);
        }
        return;
    }
    if args.first().is_some_and(|arg| arg == "--tray-popup-bench") {
        if let Err(error) = rustshot::run_tray_popup_bench(&args) {
            eprintln!("{} 托盘弹层测速：{error}", rustshot::brand::NAME);
            std::process::exit(1);
        }
        return;
    }
    if let Err(error) = rustshot::smoke_tests::check(&args) {
        eprintln!("{error}");
        std::process::exit(1);
    }
    let smoke = args
        .iter()
        .find(|arg| rustshot::smoke_tests::is_switch(arg));
    let full_screen = args.iter().any(|arg| arg == "--fullscreen");
    let all_screens = args.iter().any(|arg| arg == "--all-screens");
    let quick = match args.iter().position(|arg| arg == "--quick") {
        Some(index) => args
            .get(index + 1)
            .ok_or("--quick 缺少动作编码")
            .and_then(|value| {
                rustshot::quick_action::QuickRecipe::parse_code(value)
                    .map_err(|_| "--quick 动作编码无效")
            })
            .and_then(|recipe| match recipe {
                Some(recipe) => recipe.pack().map_err(|_| "--quick 动作编码无效"),
                None => Ok(0),
            }),
        None => Ok(0),
    };
    let quick = match quick {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{} GPUI：{error}", rustshot::brand::NAME);
            if smoke.is_none() {
                rustshot::report_error(error);
            }
            std::process::exit(1);
        }
    };
    let file_launch = rustshot::run_file_launch(&args);
    let result = if !matches!(file_launch.as_ref(), Ok(false)) {
        file_launch.map(|_| ())
    } else if let Some(flag) = smoke {
        run_smoke(flag, &args, full_screen, all_screens, quick)
    } else if let Some(index) = args.iter().position(|a| a == "--pin-record") {
        rustshot::run_pin_record(args.get(index + 1).map_or("", String::as_str))
    } else if let Some(mode) = args.iter().find(|a| {
        matches!(
            a.as_str(),
            "--pin-restore"
                | "--pin-file"
                | "--pin-clipboard"
                | "--pin-workspace"
                | "--pin-session-restore"
        )
    }) {
        rustshot::run_pin(mode)
    } else if args.iter().any(|a| a == "--settings" || a == "--history") {
        rustshot::run_auxiliary(args.iter().any(|a| a == "--settings"), &args)
    } else {
        rustshot::run_gpui_quick(full_screen, all_screens, false, quick)
    };
    if let Err(error) = result {
        eprintln!("{} GPUI：{error}", rustshot::brand::NAME);
        if smoke.is_none() {
            rustshot::report_error(&error.to_string());
        }
        std::process::exit(1);
    }
}

// 编译期关闭调用路径，避免把每个测试窗口和它的异步回调都带进常规发布包。
fn run_smoke(
    flag: &str,
    args: &[String],
    full_screen: bool,
    all_screens: bool,
    quick: u32,
) -> rustshot::Result<()> {
    if !rustshot::smoke_tests::ENABLED {
        return Err("此构建不含冒烟测试".into());
    }
    match flag {
        "--smoke" => rustshot::run_gpui_quick(full_screen, all_screens, true, quick),
        "--pin-smoke" => rustshot::run_pin(flag),
        "--long-clip-preview" => {
            let path = args
                .iter()
                .skip_while(|a| a.as_str() != flag)
                .nth(1)
                .ok_or("缺少预览图片路径")?;
            rustshot::run_long_clip_preview(std::path::Path::new(path))
        }
        "--pin-workspace-overlap-smoke" => rustshot::run_pin_workspace_overlap_smoke(),
        "--pin-workspace-idle-smoke" => rustshot::run_pin_workspace_idle_smoke(),
        "--pin-presentation-smoke" => rustshot::run_pin_presentation_smoke(),
        "--watermark-toolbar-smoke" => rustshot::run_watermark_toolbar_smoke(),
        "--watermark-long-memory-smoke" => rustshot::run_watermark_long_memory_smoke(),
        "--spotlight-smoke" => rustshot::run_spotlight_smoke(),
        "--radius-handle-smoke" => rustshot::run_radius_handle_smoke(),
        "--parameter-smoke" => rustshot::run_parameter_smoke(),
        "--fast-capture-smoke" => rustshot::run_fast_capture_smoke(),
        "--long-capture-smoke" => rustshot::run_long_capture_smoke(),
        "--long-workflow-smoke" => rustshot::run_long_workflow_smoke(),
        "--long-editor-smoke" => rustshot::run_long_editor_smoke(),
        "--long-memory-smoke" => rustshot::run_long_memory_smoke(),
        "--long-preview-stability-smoke" => rustshot::run_long_preview_stability_smoke(),
        "--long-preview-background-smoke" => rustshot::run_long_preview_background_smoke(),
        "--long-runtime-memory-smoke" => rustshot::run_long_runtime_memory_smoke(),
        "--long-dxgi-memory-smoke" => rustshot::run_long_dxgi_memory_smoke(),
        "--long-pipeline-smoke" => rustshot::run_long_pipeline_smoke(),
        "--long-auto-smoke" => rustshot::run_long_auto_smoke(),
        "--long-region-smoke" => rustshot::run_long_region_smoke(),
        "--long-browser-smoke" => rustshot::run_long_browser_smoke(),
        "--long-browser-stress-smoke" => rustshot::run_long_browser_stress_smoke(),
        "--long-browser-ui-auto-smoke" => rustshot::run_long_browser_ui_auto_smoke(),
        "--long-browser-nested-smoke" => rustshot::run_long_browser_nested_smoke(),
        "--long-browser-native-stress-smoke" => rustshot::run_long_browser_native_stress_smoke(),
        "--recording-ui-smoke" => rustshot::run_recording_ui_smoke(),
        "--image-preview-smoke" => rustshot::run_image_preview_smoke(),
        "--qr-smoke" => rustshot::run_qr_smoke(),
        "--path-resource-smoke" => rustshot::run_path_resource_smoke(),
        "--startup-surface-smoke" => rustshot::run_startup_surface_smoke(),
        "--startup-probe" => rustshot::run_startup_probe(),
        "--customization-smoke" => rustshot::run_customization_smoke(),
        "--save-smoke" => rustshot::run_save_smoke(),
        "--selection-finish-smoke" => rustshot::run_selection_finish_smoke(),
        "--vector-aa-smoke" => rustshot::run_vector_aa_smoke(),
        "--rotation-smoke" => rustshot::run_rotation_smoke(),
        _ => Err(format!("未知冒烟测试参数 {flag}").into()),
    }
}
