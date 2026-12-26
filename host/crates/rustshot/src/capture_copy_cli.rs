//! 独立单次截图的固定输出选项与完成回执，复用原选区和图像输出。
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex, OnceLock,
};

const FLAG: &str = "--capture-copy-json";
pub(crate) const CAPABILITIES_FLAG: &str = "--capture-copy-capabilities";
static ACTIVE: AtomicBool = AtomicBool::new(false);
static PROGRESS: OnceLock<Mutex<Progress>> = OnceLock::new();

#[derive(Clone, Debug, Default)]
struct Progress {
    configured: bool,
    image: bool,
    clipboard: bool,
    clipboard_last_completed: Option<&'static str>,
    history: bool,
    error: Option<String>,
}
impl Progress {
    fn fail(&mut self, error: &(dyn std::error::Error + 'static)) {
        // 退出过程的通用错误不能抹掉此前已确认的剪贴板变化。
        if let Some(partial) = error.downcast_ref::<crate::export::PartialImageWrite>() {
            self.clipboard_last_completed = Some(partial.last_completed);
        }
        self.error
            .get_or_insert_with(|| error.to_string().chars().take(512).collect());
    }

    fn completed(&self, worker_ok: bool) -> bool {
        worker_ok
            && self.configured
            && self.image
            && self.clipboard
            && self.history
            && self.error.is_none()
    }
    fn report(&self, worker_ok: bool) -> serde_json::Value {
        if self.completed(worker_ok) {
            return serde_json::json!({
                "completed":true,"imageProduced":true,"imageClipboardWritten":true,
                "imageHistoryAdded":true,"autoAdsorbEnabled":true,"pinned":false,
                "toolbarAfterPinShown":false
            });
        }
        let mut report = serde_json::json!({
            "completed":false,
            "status":if self.clipboard || self.history || self.clipboard_last_completed.is_some() {"partial"} else if self.error.is_some() || !worker_ok {"failed"} else {"cancelled"},
            "imageProduced":self.image,"imageClipboardWritten":self.clipboard,
            "imageHistoryAdded":self.history,"autoAdsorbEnabled":self.configured,
            "pinned":false,"toolbarAfterPinShown":false,
            "error":{"code":"capture_not_completed","effect_state":"unknown",
                "message":self.error.as_deref().unwrap_or("截图未完整完成；不自动重试。")}
        });
        if let Some(stage) = self.clipboard_last_completed {
            report["error"]["clipboard_last_completed"] = stage.into();
        }
        report
    }
}

pub(crate) fn requested(args: &[String]) -> Result<bool, &'static str> {
    if !args.iter().any(|arg| arg == FLAG) {
        return Ok(false);
    }
    if args.len() != 1 {
        return Err("--capture-copy-json必须单独使用");
    }
    Ok(true)
}
/// 由执行截图的同一个console CLI映像报告；不探测或启动另一个worker。
pub(crate) fn capabilities() -> serde_json::Value {
    serde_json::json!({"protocol":"raishot.capture-copy-json","version":1,"command":FLAG,"in_process":true})
}
pub(crate) fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}
fn update(change: impl FnOnce(&mut Progress)) {
    if !active() {
        return;
    }
    if let Some(state) = PROGRESS.get() {
        change(&mut state.lock().unwrap_or_else(|error| error.into_inner()));
    }
}
pub(crate) fn configured() {
    update(|progress| progress.configured = true);
}
pub(crate) fn image_ready() {
    update(|progress| progress.image = true);
}
pub(crate) fn clipboard_written() {
    update(|progress| progress.clipboard = true);
}
pub(crate) fn history_written() {
    update(|progress| {
        progress.image = true;
        progress.history = true;
    });
}
pub(crate) fn failed(error: &(dyn std::error::Error + 'static)) {
    update(|progress| progress.fail(error));
}

pub(crate) fn run() -> i32 {
    use std::io::Write;
    if PROGRESS.set(Mutex::new(Progress::default())).is_err() {
        eprintln!("独立截图入口只能在本进程中运行一次。");
        return 1;
    }
    // 固定框选、编辑后确认、仅复制图像；不从用户的capture动作读取贴图步骤。
    let recipe = crate::quick_action::QuickRecipe::default();
    let code = match recipe.pack() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("截图参数无效：{error}");
            return 1;
        }
    };
    ACTIVE.store(true, Ordering::Release);
    let result = crate::gpui_capture::run_quick(false, false, false, code);
    if let Err(error) = &result {
        failed(error.as_ref());
    }
    ACTIVE.store(false, Ordering::Release);
    let state = PROGRESS
        .get()
        .expect("已创建本次进度")
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let completed = state.completed(result.is_ok());
    let bytes = match serde_json::to_vec(&state.report(result.is_ok())) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("截图回执序列化失败：{error}");
            return 1;
        }
    };
    let mut stdout = std::io::stdout().lock();
    if stdout
        .write_all(&bytes)
        .and_then(|_| stdout.write_all(b"\n"))
        .and_then(|_| stdout.flush())
        .is_err()
    {
        return 1;
    }
    if completed {
        0
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_copy_cli_capabilities_bind_to_same_in_process_command() {
        let value = capabilities();
        assert_eq!(value["protocol"], "raishot.capture-copy-json");
        assert_eq!(value["version"], 1);
        assert_eq!(value["command"], FLAG);
        assert_eq!(value["in_process"], true);
        assert_eq!(
            requested(&[value["command"].as_str().unwrap().into()]),
            Ok(true)
        );
    }

    #[test]
    fn capture_copy_cli_rejects_mixed_modes_before_capture() {
        assert_eq!(requested(&[FLAG.into()]), Ok(true));
        assert_eq!(requested(&["--region".into()]), Ok(false));
        for args in [
            vec![FLAG.into(), "--region".into()],
            vec![FLAG.into(), FLAG.into()],
            vec!["--pin-file".into(), FLAG.into()],
        ] {
            assert!(requested(&args).is_err());
        }
    }
    #[test]
    fn capture_copy_cli_uses_existing_fixed_copy_recipe() {
        let recipe = crate::quick_action::QuickRecipe::default();
        assert_eq!(recipe.source, crate::quick_action::Source::Region);
        assert!(recipe.edit);
        assert_eq!(
            recipe.steps,
            [Some(crate::quick_action::Step::CopyImage), None, None]
        );
        assert_eq!(recipe.pack().unwrap(), 0xa5000018);
    }
    #[test]
    fn capture_copy_cli_requires_every_completed_stage() {
        let full = Progress {
            configured: true,
            image: true,
            clipboard: true,
            history: true,
            error: None,
            ..Default::default()
        };
        assert!(full.completed(true));
        assert!(!full.completed(false));
        for value in [
            Progress {
                configured: false,
                ..full.clone()
            },
            Progress {
                image: false,
                ..full.clone()
            },
            Progress {
                clipboard: false,
                ..full.clone()
            },
            Progress {
                history: false,
                ..full.clone()
            },
            Progress {
                error: Some("failure".into()),
                ..full.clone()
            },
        ] {
            assert!(!value.completed(true));
        }
    }
    #[test]
    fn capture_copy_cli_distinguishes_partial_publication_from_preparation_failure() {
        let ready = Progress {
            configured: true,
            image: true,
            ..Default::default()
        };
        let mut preparation = ready.clone();
        preparation.fail(&std::io::Error::other("clipboard busy"));
        let failed = preparation.report(true);
        assert_eq!(failed["status"], "failed");
        assert!(failed["error"].get("clipboard_last_completed").is_none());
        for stage in ["emptied", "png", "dibv5", "dib"] {
            let mut partial = ready.clone();
            partial.fail(&crate::export::PartialImageWrite {
                last_completed: stage,
                cause: "write rejected".into(),
            });
            partial.fail(&std::io::Error::other("worker stopped"));
            for worker_ok in [true, false] {
                let report = partial.report(worker_ok);
                assert!(!partial.completed(worker_ok));
                assert_eq!(report["completed"], false);
                assert_eq!(report["status"], "partial");
                assert_eq!(report["imageProduced"], true);
                assert_eq!(report["imageClipboardWritten"], false);
                assert_eq!(report["imageHistoryAdded"], false);
                assert_eq!(report["error"]["clipboard_last_completed"], stage);
                assert_eq!(report["error"]["message"], "write rejected");
                assert_eq!(report["error"]["effect_state"], "unknown");
            }
        }
    }

    #[test]
    fn capture_copy_cli_cancel_and_history_failure_are_not_success() {
        assert_eq!(Progress::default().report(true)["status"], "cancelled");
        let copied = Progress {
            configured: true,
            image: true,
            clipboard: true,
            history: false,
            error: Some("history failed".into()),
            ..Default::default()
        };
        let report = copied.report(true);
        assert_eq!(report["status"], "partial");
        assert_eq!(report["imageClipboardWritten"], true);
        assert_eq!(report["imageHistoryAdded"], false);
        assert_eq!(report["error"]["effect_state"], "unknown");
        assert!(!copied.completed(true));
    }
}
