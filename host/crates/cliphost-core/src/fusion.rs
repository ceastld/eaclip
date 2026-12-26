//! 截图操作由当前映像的短生命周期子进程承载。这里是所有 UI 和全局触发器的共同边界。
use crate::{host::HostState, i18n::tr};
use std::process::Command;

pub const RELEASES_URL: &str = "https://github.com/ceastld/eaclip/releases?q=fusion-v";
pub const WORKER_ARG: &str = "--raishot-worker";
pub const ACTIONS: [&str; 9] = [
    "capture",
    "fullscreen",
    "all-screens",
    "record",
    "ocr",
    "pin",
    "pins",
    "history",
    "settings",
];

fn worker_args(action: &str) -> Result<&'static [&'static str], String> {
    match action {
        "capture" => Ok(&["--capture"]),
        "fullscreen" => Ok(&["--fullscreen"]),
        "all-screens" => Ok(&["--all-screens"]),
        "record" => Ok(&["--record"]),
        "ocr" => Ok(&["--ocr"]),
        "pin" => Ok(&["--pin-clipboard"]),
        "pins" => Ok(&["--settings", "--page", "pins"]),
        "history" => Ok(&["--history"]),
        "settings" => Ok(&["--settings", "--page", "settings"]),
        _ => Err(tr("不支持的截图操作", "Unknown capture action").into()),
    }
}

fn uses_screen(action: &str) -> bool {
    matches!(
        action,
        "capture" | "fullscreen" | "all-screens" | "record" | "ocr"
    )
}

fn start(action: &str, hide: &[isize]) -> Result<(), String> {
    if action == "updates" {
        return open::that_detached(RELEASES_URL).map_err(|err| err.to_string());
    }
    let args = worker_args(action)?;
    let mut command = Command::new(std::env::current_exe().map_err(|err| err.to_string())?);
    command.arg(WORKER_ARG).args(args);
    if !hide.is_empty() {
        command.env(
            "EACLIP_HIDE_BEFORE_CAPTURE",
            hide.iter()
                .map(isize::to_string)
                .collect::<Vec<_>>()
                .join(","),
        );
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let child = command.spawn().map_err(|err| err.to_string())?;
    #[cfg(windows)]
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(child.id());
    }
    drop(child);
    Ok(())
}

impl HostState {
    pub fn launch_fusion(&self, action: &str) -> Result<(), String> {
        if crate::clipboard::is_headless() {
            return Err(tr(
                "隔离预览不启动外部窗口",
                "Isolated previews cannot launch tools",
            )
            .into());
        }
        let handles = if uses_screen(action) {
            let handles = self.fusion_window_handles();
            self.window_hide();
            self.dismiss_native_window("main");
            self.dismiss_native_window("panel");
            Some(handles)
        } else {
            None
        };
        let result = start(action, handles.as_ref().map_or(&[][..], |h| &h[..]));
        if let Err(message) = &result {
            self.show_host_toast(
                message,
                "error",
                Some(tr("操作未完成", "Action failed")),
                Some(4000),
                None,
            );
        }
        result
    }
}

// 主进程的隐藏命令由 GPUI 事件循环异步完成。只在子进程等，避免阻塞绘制线程。
#[cfg(windows)]
pub fn wait_until_hidden() -> Result<(), String> {
    use std::time::{Duration, Instant};
    use windows::Win32::{
        Foundation::HWND, Graphics::Dwm::DwmFlush, UI::WindowsAndMessaging::IsWindowVisible,
    };
    let Ok(raw) = std::env::var("EACLIP_HIDE_BEFORE_CAPTURE") else {
        return Ok(());
    };
    let handles: Vec<_> = raw
        .split(',')
        .take(3)
        .filter_map(|s| s.parse::<isize>().ok())
        .filter(|h| *h != 0)
        .collect();
    let started = Instant::now();
    while handles
        .iter()
        .any(|h| unsafe { IsWindowVisible(HWND(*h as _)).as_bool() })
    {
        if started.elapsed() >= Duration::from_millis(1600) {
            return Err(tr(
                "窗口尚未隐藏，请重试截图",
                "Window still visible. Please try again.",
            )
            .into());
        }
        std::thread::sleep(Duration::from_millis(12));
    }
    unsafe {
        let _ = DwmFlush();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fusion_actions_are_distinct_and_unknown_input_cannot_start_capture() {
        use std::collections::HashSet;
        let args: HashSet<_> = ACTIONS
            .map(|id| worker_args(id).unwrap())
            .into_iter()
            .collect();
        assert_eq!(args.len(), ACTIONS.len());
        for unknown in ["", "--capture", "--exit", "pin --settings", "updates"] {
            assert!(worker_args(unknown).is_err());
        }
        assert!(uses_screen("record") && uses_screen("ocr"));
        assert!(!uses_screen("pin") && !uses_screen("history"));
        assert_eq!(
            worker_args("pins").unwrap(),
            ["--settings", "--page", "pins"]
        );
    }
}
