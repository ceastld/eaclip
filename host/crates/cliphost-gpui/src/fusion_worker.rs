//! 在 Clip 单实例和数据初始化之前分派。工作进程绝不加载 Clip 数据或注册热键。
use cliphost_core::{fusion, HostState};
use rustshot::embedded_resident as resident;
use std::process::{Command, ExitCode};
use std::sync::{Arc, Mutex};

pub(super) fn dispatch() -> Option<ExitCode> {
    let mut args = std::env::args_os().skip(1);
    let arg = args.next()?;
    if arg == "--fusion-check" {
        return Some(if args.next().is_none() && check().is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        });
    }
    // 剪贴板图片识别沿用管道上的 Windows OCR 文件协议，失败只回非零退出码。
    if arg == "--ocr-file" {
        let Some(file) = args.next() else {
            return Some(ExitCode::FAILURE);
        };
        let valid = std::path::Path::new(&file).is_absolute()
            && file.to_str().is_some()
            && args.eq(["--ocr-provider", "windows"].map(std::ffi::OsString::from));
        return Some(if valid && rustshot::cli::run().is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        });
    }
    if arg != fusion::WORKER_ARG {
        return None;
    }
    let args: Result<Vec<_>, _> = args.map(|s| s.into_string()).collect();
    let Ok(args) = args else {
        return Some(ExitCode::FAILURE);
    };
    // A direct favorite receives only a verified PNG result, never clipboard output.
    match rustshot::capture_result_dispatch(&args) {
        Ok(Some(code)) => return Some(if code == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }),
        Ok(None) => {}
        Err(error) => {
            eprintln!("EaClip capture result: {error}");
            return Some(ExitCode::FAILURE);
        }
    }
    let result = rustshot::embedded::run(&args);
    Some(match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("EaClip: {err}");
            if args != ["--check"] {
                rustshot::report_error(&err.to_string());
            }
            ExitCode::FAILURE
        }
    })
}

fn check() -> Result<(), Box<dyn std::error::Error>> {
    if rustshot::embedded::WORKER_ARG != fusion::WORKER_ARG {
        return Err("截图工作进程协议不匹配".into());
    }
    let status = Command::new(std::env::current_exe()?)
        .args([fusion::WORKER_ARG, "--check"])
        .status()?;
    if !status.success() {
        return Err("截图工作进程自检失败".into());
    }
    Ok(())
}

/// Routing is installed once. The resident owns hooks, extra bindings and standby workers
/// only while capture is enabled. The main loop retains the sole strong service reference.
pub(super) fn attach(host: Arc<HostState>) -> Result<Arc<Mutex<Option<resident::Guard>>>, String> {
    cliphost_gpui::host_fusion_triggers::install(&host);
    fusion::install(fusion::Runtime {
        dispatch: resident::dispatch,
        dispatch_from_workspace: resident::dispatch_from_workspace,
        register_pin: resident::register_pin,
        capture_in_progress: resident::capture_in_progress,
    })?;
    let initial = host.capture_enabled().then(|| start(&host)).transpose()?;
    let service = Arc::new(Mutex::new(initial));
    let weak_service = Arc::downgrade(&service);
    let weak_host = Arc::downgrade(&host);
    host.install_capture_switch(Box::new(move |enabled, save| {
        let service = weak_service
            .upgrade()
            .ok_or_else(|| "宿主已退出".to_owned())?;
        let mut guard = service.lock().unwrap_or_else(|e| e.into_inner());
        if enabled {
            let host = weak_host.upgrade().ok_or_else(|| "宿主已退出".to_owned())?;
            let next = start(&host)?;
            save()?;
            *guard = Some(next);
        } else {
            if let Some(active) = guard.as_mut() {
                active.stop_if_idle(save)?;
            } else {
                save()?;
            }
            *guard = None;
        }
        Ok(())
    }))?;
    Ok(service)
}

fn start(host: &Arc<HostState>) -> Result<resident::Guard, String> {
    let routing = Arc::downgrade(host);
    let capture = routing.clone();
    let feedback = routing.clone();
    resident::start(
        move |name| {
            if let Some(host) = routing.upgrade() {
                host.open_capture_page(name);
            }
        },
        move |from_workspace| {
            capture
                .upgrade()
                .ok_or_else(|| "宿主已退出".to_string())?
                .prepare_fusion_capture(from_workspace)
        },
        move |message, failed| {
            if let Some(host) = feedback.upgrade() {
                host.show_host_toast(
                    message,
                    if failed { "error" } else { "success" },
                    None,
                    Some(if failed { 4800 } else { 2300 }),
                    None,
                );
            }
        },
    )
}

/// 跟热键验收一样，只在单独的测试进程、空配置下启动真实的消息线程。
#[cfg(test)]
#[test]
#[ignore = "requires an isolated Windows process"]
fn fusion_resident_round_trip() {
    use rustshot::embedded_resident as resident;
    use std::{sync::mpsc, time::Duration};
    assert_eq!(
        std::env::var("CLIPHOST_RUN_RESIDENT_TEST").as_deref(),
        Ok("1")
    );
    let root = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::channel();
    let (capture_tx, capture_rx) = mpsc::channel();
    // 该用例使用 --exact 单独运行，在创建事件线程之前设置配置路径。
    unsafe {
        std::env::set_var("RUSTSHOT_DATA_DIR", root.path());
        std::env::set_var("RUSTSHOT_QA_NO_RESIDENT_NOTIFY", "1");
        std::env::set_var("RUSTSHOT_CAPTURE_STANDBY", "0");
    }
    let mut guard = resident::start(
        move |page| {
            let _ = tx.send(page);
        },
        move |from_workspace| {
            let _ = capture_tx.send(from_workspace);
            // 验证真实消息队列，但不要冻结测试机桌面或启动截图进程。
            Err("Intercepted test capture".into())
        },
        |_, _| {},
    )
    .unwrap();
    let recipes = resident::quick_actions();
    assert!(recipes.iter().any(|(id, _)| id == "pin"));
    assert!(recipes.iter().any(|(id, _)| id == "copy-save"));
    assert!(recipes.iter().any(|(id, _)| id == "table-copy"));
    assert!(!recipes.iter().any(|(id, _)| matches!(id.as_str(), "ocr-copy" | "capture")));
    assert!(resident::dispatch("quick:missing").is_err());
    for (action, page) in [
        ("history", "gallery"),
        ("pins", "pins"),
        ("settings", "settings"),
    ] {
        resident::dispatch(action).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(4)).unwrap(), page);
        assert!(fusion::destination(page).is_some());
    }
    assert!(capture_rx.try_recv().is_err());
    resident::dispatch("capture").unwrap();
    resident::dispatch_from_workspace("capture").unwrap();
    // 收起重复菜单后，固定命令与旧动作 ID 仍可分别执行。
    resident::dispatch("ocr").unwrap();
    resident::dispatch("quick:ocr-copy").unwrap();
    resident::dispatch("quick:copy-save").unwrap();
    resident::dispatch_from_workspace("record").unwrap();
    for expected in [false, true, false, false, false, true] {
        assert_eq!(
            capture_rx.recv_timeout(Duration::from_secs(4)).unwrap(),
            expected
        );
    }
    assert!(guard.stop_if_idle(|| Err("save failed".into())).is_err());
    resident::dispatch("history").unwrap();
    assert_eq!(rx.recv_timeout(Duration::from_secs(4)).unwrap(), "gallery");
    guard.stop_if_idle(|| Ok(())).unwrap();
    drop(guard);
    assert!(resident::dispatch("history").is_err());
    let mut restored = resident::start(|_| {}, |_| Err("Intercepted".into()), |_, _| {}).unwrap();
    restored.stop_if_idle(|| Ok(())).unwrap();
}
