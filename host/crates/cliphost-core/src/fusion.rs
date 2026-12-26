//! 主窗口接收导航请求，后台截图线程独占原生消息泵和截图子进程。
use crate::{host::HostState, i18n::tr};
use std::sync::OnceLock;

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

pub struct Runtime {
    pub dispatch: fn(&str) -> Result<(), String>,
    pub register_pin: fn(u32),
}
static RUNTIME: OnceLock<Runtime> = OnceLock::new();

pub fn install(runtime: Runtime) -> Result<(), String> {
    RUNTIME.set(runtime).map_err(|_| "截图服务已启动".into())
}
pub(crate) fn register_pin(pid: u32) {
    if let Some(runtime) = RUNTIME.get() {
        (runtime.register_pin)(pid);
    }
}

/// Only known destinations may be requested from a worker. The host applies its
/// regular navigation and pending-save barrier even for external activations.
pub fn destination(action: &str) -> Option<&'static str> {
    match action {
        "history" | "gallery" => Some("shot-gallery"),
        "pins" => Some("shot-pins"),
        "settings" => Some("shot-capture"),
        "general" => Some("shot-general"),
        "help" => Some("shot-help"),
        "tools" => Some("shot-tools"),
        "quick-actions" => Some("shot-quick-actions"),
        "hotkeys" => Some("shot-hotkeys"),
        _ => None,
    }
}

impl HostState {
    pub fn open_capture_page(&self, page: &str) {
        if let Some(dest) = destination(page) {
            self.show_web_route(&format!("/main/settings/{dest}"));
        }
    }

    pub fn prepare_fusion_capture(&self) -> Result<(), String> {
        let handles = self.fusion_window_handles();
        self.window_hide();
        self.dismiss_native_window("main");
        self.dismiss_native_window("panel");
        wait_for_windows(&handles)
    }

    pub fn launch_fusion(&self, action: &str) -> Result<(), String> {
        if destination(action).is_some() {
            self.open_capture_page(action);
            return Ok(());
        }
        if crate::clipboard::is_headless() {
            return Err(tr(
                "隔离预览不启动外部窗口",
                "Isolated previews cannot launch tools",
            )
            .into());
        }
        let result = if action == "updates" {
            open::that_detached(RELEASES_URL).map_err(|err| err.to_string())
        } else if let Some(runtime) = RUNTIME.get() {
            (runtime.dispatch)(action)
        } else {
            Err(tr(
                "截图服务尚未就绪，请稍后重试。",
                "Capture is not ready yet. Try again shortly.",
            )
            .into())
        };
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

// Wait on the resident's background thread so the GPUI thread can retire both windows.
#[cfg(windows)]
fn wait_for_windows(handles: &[isize]) -> Result<(), String> {
    use std::time::{Duration, Instant};
    use windows::Win32::{
        Foundation::HWND, Graphics::Dwm::DwmFlush, UI::WindowsAndMessaging::IsWindowVisible,
    };
    let started = Instant::now();
    while handles
        .iter()
        .any(|h| *h != 0 && unsafe { IsWindowVisible(HWND(*h as _)).as_bool() })
    {
        if started.elapsed() >= Duration::from_millis(1600) {
            return Err(tr(
                "请先保存或取消修改，再重试截图。",
                "Apply or cancel pending changes before capturing.",
            )
            .into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    unsafe {
        let _ = DwmFlush();
    }
    Ok(())
}
#[cfg(not(windows))]
fn wait_for_windows(_: &[isize]) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fusion_routes_are_internal_and_distinct_from_capture_commands() {
        assert_eq!(destination("history"), destination("gallery"));
        assert_eq!(destination("pins"), Some("shot-pins"));
        assert_eq!(destination("settings"), Some("shot-capture"));
        assert_eq!(destination("general"), Some("shot-general"));
        assert_eq!(destination("tools"), Some("shot-tools"));
        assert_eq!(destination("quick-actions"), Some("shot-quick-actions"));
        for name in [
            "",
            "capture",
            "fullscreen",
            "pin",
            "record",
            "ocr",
            "quick:ocr-copy",
            "--exit",
            "../../data",
        ] {
            assert!(destination(name).is_none());
        }
    }
}
