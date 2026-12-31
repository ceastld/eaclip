//! 嵌入宿主的原生事件线程。复用注册、预热与贴图管理，托盘图标和主窗口归宿主。
use crate::{hotkey::HotkeyTarget, preferences::Preferences, quick_action_store::QuickActionStore};
use std::{
    collections::HashMap,
    os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HANDLE, HWND, LPARAM, WAIT_TIMEOUT, WPARAM},
    System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
    UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW, WM_APP,
    },
};

pub(crate) const ACTION: u32 = WM_APP + 0x310;
pub(crate) const NAVIGATE: u32 = WM_APP + 0x311;
/// 来源随单条请求排队，不能在热键和窗口按钮之间共享“下次隐藏”标记。
pub(crate) const WORKSPACE_CAPTURE: u32 = WM_APP + 0x312;
pub(crate) const STOP_IF_IDLE: u32 = WM_APP + 0x313;
pub(crate) const CLOSE_PINS: usize = 0x100;
pub(crate) const HIDE_PINS: usize = 0x101;
pub(crate) const SHOW_PINS: usize = 0x102;
pub(crate) const RECORD: usize = 3;

fn action_key(target: HotkeyTarget) -> &'static str {
    match target {
        HotkeyTarget::Capture => "capture",
        HotkeyTarget::CurrentScreen => "fullscreen",
        HotkeyTarget::AllScreens => "all-screens",
        HotkeyTarget::ClipboardPin => "pin",
        HotkeyTarget::PinWorkspace => "pins",
        HotkeyTarget::PinFile => "pin-file",
        HotkeyTarget::PinRestore => "pin-restore",
        HotkeyTarget::PinNextGroup => "pin-next",
        HotkeyTarget::PinPreviousGroup => "pin-previous",
        HotkeyTarget::PinToggleGroup => "pin-toggle",
        HotkeyTarget::PinInteract => "pin-interact",
        HotkeyTarget::History => "history",
        HotkeyTarget::Settings => "settings",
    }
}

const PAGES: [&str; 6] = [
    "gallery",
    "pins",
    "general",
    "help",
    "quick-actions",
    "settings",
];

fn canonical_page(name: &str) -> &str {
    match name {
        "history" => "gallery",
        _ => name,
    }
}

#[derive(Default)]
struct Snapshot {
    labels: HashMap<String, String>,
    actions: QuickActionStore,
}

// The event loop offers an idle slot. Dropping the reply without sending cancels
// shutdown, including a failed settings write or a host timeout.
type StopRequest = mpsc::SyncSender<Option<mpsc::Sender<()>>>;

/// Published from the resident's own accepted request / worker state. The
/// process handle makes a failed cold launch observable even without a
/// standby timer, and the deadline bounds a stuck preparation.
struct PendingCaptureActivity {
    started: Instant,
    worker: Option<(u32, OwnedHandle)>,
}

impl PendingCaptureActivity {
    fn active_at(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) < Duration::from_secs(15)
            && self.worker.as_ref().is_none_or(|(_, process)| running(process))
    }
}

struct Session {
    hwnd: AtomicUsize,
    stopping: AtomicBool,
    ready: mpsc::Sender<Result<(), String>>,
    navigate: Box<dyn Fn(&'static str) + Send + Sync>,
    before_capture: Box<dyn Fn(bool) -> Result<(), String> + Send + Sync>,
    capture_pending: Mutex<Option<PendingCaptureActivity>>,
    notify: Box<dyn Fn(&str, bool) + Send + Sync>,
    bindings: Mutex<Snapshot>,
    stop_request: Mutex<Option<StopRequest>>,
    // 宿主图片交接保留 Child，另持进程句柄，原进程结束后不再按数字 PID 认领。
    extra_pins: Mutex<HashMap<u32, OwnedHandle>>,
}

static SESSION: Mutex<Option<Arc<Session>>> = Mutex::new(None);

fn session() -> Option<Arc<Session>> {
    SESSION.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn missing() -> String {
    tr!("截图服务未运行。", "Screen capture service is unavailable.").to_string()
}

/// 在宿主消息循环结束时释放，停止待命进程并回收该实例创建的会话。
pub struct Guard {
    session: Arc<Session>,
    worker: Option<JoinHandle<()>>,
}

impl Guard {
    /// A user switching off capture must never terminate an active recording or pin.
    /// Keep the event loop idle until the preference is durably saved.
    pub fn stop_if_idle(
        &mut self,
        save: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        if self.worker.as_ref().is_none_or(JoinHandle::is_finished) {
            return save();
        }
        let (request, reply) = mpsc::sync_channel(0);
        *self
            .session
            .stop_request
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(request);
        let hwnd = HWND(self.session.hwnd.load(Ordering::Acquire) as _);
        post(hwnd, STOP_IF_IDLE, 0)?;
        let confirm = reply
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| missing())?
            .ok_or_else(|| {
                tr!(
                    "请先结束截图或录屏，并关闭贴图后再试。",
                    "Finish capturing or recording and close any pins before trying again."
                )
                .to_owned()
            })?;
        save()?;
        let _ = confirm.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        Ok(())
    }
}

pub(crate) fn confirm_stop(idle: bool) -> bool {
    let Some(state) = session() else { return false };
    let Some(request) = state
        .stop_request
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
    else {
        return false;
    };
    // Serialize with clipboard pins registered from outside this event loop.
    let mut pins = state.extra_pins.lock().unwrap_or_else(|e| e.into_inner());
    pins.retain(|_, process| running(process));
    let idle = idle && pins.is_empty();
    let (confirm, decision) = mpsc::channel();
    if request.send(idle.then_some(confirm)).is_err() || !idle || decision.recv().is_err() {
        return false;
    }
    state.stopping.store(true, Ordering::SeqCst);
    true
}

impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            // 超时退出可能先于 HWND 就绪。双方在 SeqCst 顺序下至少有一方会负责停止。
            self.session.stopping.store(true, Ordering::SeqCst);
            let hwnd = self.session.hwnd.load(Ordering::SeqCst);
            if hwnd != 0 {
                let _ = post(HWND(hwnd as _), crate::ui::EXIT_MESSAGE, 0);
            }
            let _ = worker.join();
        }
        let mut slot = SESSION.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|s| Arc::ptr_eq(s, &self.session)) {
            *slot = None;
        }
    }
}

/// 只为真实的主宿主调用一次。回调在事件线程中执行，主窗口绘制必须由宿主投递回 UI 线程。
/// before_capture 收到 true 时才由主窗口内的操作发起，可先收起该窗口。
pub fn start(
    navigate: impl Fn(&'static str) + Send + Sync + 'static,
    before_capture: impl Fn(bool) -> Result<(), String> + Send + Sync + 'static,
    notify: impl Fn(&str, bool) + Send + Sync + 'static,
) -> Result<Guard, String> {
    let (ready, started) = mpsc::channel();
    let state = Arc::new(Session {
        hwnd: AtomicUsize::new(0),
        stopping: AtomicBool::new(false),
        ready,
        navigate: Box::new(navigate),
        before_capture: Box::new(before_capture),
        capture_pending: Mutex::default(),
        notify: Box::new(notify),
        bindings: Mutex::default(),
        stop_request: Mutex::default(),
        extra_pins: Mutex::default(),
    });
    {
        let mut slot = SESSION.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return Err(tr!("截图服务已启动。", "Capture service already started.").into());
        }
        *slot = Some(state.clone());
    }
    let mut guard = Guard {
        session: state.clone(),
        worker: None,
    };
    guard.worker = Some(
        std::thread::Builder::new()
            .name("capture-events".into())
            .spawn(move || {
                let result =
                    std::panic::catch_unwind(|| crate::ui::run().map_err(|e| e.to_string()))
                        .unwrap_or_else(|_| {
                            Err(tr!("截图服务异常退出。", "Capture service failed.").into())
                        });
                let was_ready = state.hwnd.swap(0, Ordering::AcqRel) != 0;
                if !was_ready {
                    let _ = state.ready.send(Err(result.err().unwrap_or_else(missing)));
                } else if let Err(error) = result {
                    (state.notify)(&error, true);
                }
            })
            .map_err(|e| e.to_string())?,
    );
    started
        .recv_timeout(Duration::from_secs(15))
        .map_err(|_| missing())??;
    Ok(guard)
}

pub(crate) fn ready(hwnd: HWND) -> bool {
    let Some(s) = session() else { return false };
    s.hwnd.store(hwnd.0 as usize, Ordering::SeqCst);
    !s.stopping.load(Ordering::SeqCst) && s.ready.send(Ok(())).is_ok()
}

fn post(hwnd: HWND, message: u32, value: usize) -> Result<(), String> {
    if hwnd.0.is_null() {
        return Err(missing());
    }
    unsafe {
        PostMessageW(Some(hwnd), message, WPARAM(value), LPARAM(0)).map_err(|e| e.to_string())
    }
}

/// 主窗口和工作进程共用的白名单导航。工作进程不能创建第二套主界面。
pub(crate) fn request_page(page: &str) -> Result<(), String> {
    let route = canonical_page(page);
    let index = PAGES
        .iter()
        .position(|&name| name == route)
        .ok_or_else(|| tr!("未知主窗口页面", "Unknown page").to_string())?;
    let hwnd = if let Some(s) = session() {
        HWND(s.hwnd.load(Ordering::Acquire) as _)
    } else {
        unsafe {
            let hwnd =
                FindWindowW(crate::brand::RESIDENT_WINDOW_CLASS, None).map_err(|_| missing())?;
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid != 0 {
                let _ = AllowSetForegroundWindow(pid);
            }
            hwnd
        }
    };
    post(hwnd, NAVIGATE, index)
}

pub(crate) fn navigate(index: usize) {
    if let (Some(s), Some(&page)) = (session(), PAGES.get(index)) {
        (s.navigate)(page);
    }
}

pub(crate) fn open_page(name: &'static str) {
    if let Some(s) = session() {
        (s.navigate)(name);
    }
}

pub(crate) fn before_capture(from_workspace: bool) -> Result<(), String> {
    let state = session().ok_or_else(missing)?;
    *state.capture_pending.lock().unwrap_or_else(|e| e.into_inner()) =
        Some(PendingCaptureActivity { started: Instant::now(), worker: None });
    let result = (state.before_capture)(from_workspace);
    if result.is_err() {
        *state.capture_pending.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    result
}

pub(crate) fn publish_capture_pending(worker: Option<&std::process::Child>, waiting: bool) {
    let Some(state) = session() else { return; };
    let mut pending = state.capture_pending.lock().unwrap_or_else(|e| e.into_inner());
    if worker.is_none() && !waiting {
        *pending = None;
        return;
    }
    let activity = pending.get_or_insert_with(|| PendingCaptureActivity { started: Instant::now(), worker: None });
    if let Some(worker) = worker {
        if activity.worker.as_ref().is_none_or(|(id, _)| *id != worker.id()) {
            activity.worker = worker.as_handle().try_clone_to_owned().ok().map(|handle| (worker.id(), handle));
        }
    } else {
        activity.worker = None;
    }
}

pub(crate) fn notify(text: &str, error: bool) {
    if let Some(s) = session() {
        (s.notify)(text, error);
    }
}

pub(crate) fn published(preferences: &Preferences, actions: &QuickActionStore) {
    let Some(s) = session() else { return };
    let mut labels = HashMap::new();
    for target in HotkeyTarget::ALL {
        if preferences.trigger_for(target).is_some() {
            labels.insert(
                action_key(target).to_owned(),
                preferences.hotkey_label_for(target),
            );
        }
    }
    for action in actions.actions.iter().filter(|a| a.enabled) {
        if let Some(key) = action.hotkey {
            labels.insert(format!("quick:{}", action.id), key.label());
        }
    }
    *s.bindings.lock().unwrap_or_else(|e| e.into_inner()) = Snapshot {
        labels,
        actions: actions.clone(),
    };
}

/// 按运行中的注册快照呈现，避免在托盘菜单打开期间读取磁盘。
pub fn shortcut_label(action: &str) -> Option<String> {
    let s = session()?;
    let snapshot = s.bindings.lock().unwrap_or_else(|e| e.into_inner());
    snapshot
        .labels
        .get(if action == "gallery" {
            "history"
        } else {
            action
        })
        .cloned()
}

pub fn quick_actions() -> Vec<(String, String)> {
    let Some(s) = session() else {
        return Vec::new();
    };
    let snapshot = s.bindings.lock().unwrap_or_else(|e| e.into_inner());
    snapshot
        .actions
        .actions
        .iter()
        .filter(|a| a.enabled && a.in_tray && !a.uses_main_entry())
        .map(|a| (a.id.clone(), a.label().to_owned()))
        .collect()
}

/// 与热键共享同一队列。成功只代表受理，截图或保存的最终结果由工作窗口反馈。
pub fn dispatch(action: &str) -> Result<(), String> {
    dispatch_with_message(action, crate::ui::CAPTURE_MESSAGE)
}

/// 限主窗口内的显式操作。热键、托盘和其他浮窗使用 dispatch。
pub fn dispatch_from_workspace(action: &str) -> Result<(), String> {
    dispatch_with_message(action, WORKSPACE_CAPTURE)
}

fn dispatch_with_message(action: &str, capture_message: u32) -> Result<(), String> {
    let state = session().ok_or_else(missing)?;
    let hwnd = HWND(state.hwnd.load(Ordering::Acquire) as _);
    if PAGES.contains(&canonical_page(action)) {
        return request_page(action);
    }
    if let Some(index) = HotkeyTarget::ALL
        .iter()
        .position(|&t| action_key(t) == action || t.id() == action)
    {
        if let Some(parameter) = crate::ui::capture_command_parameter(HotkeyTarget::ALL[index]) {
            return post(hwnd, capture_message, parameter);
        }
        return post(hwnd, ACTION, index);
    }
    let parameter = match action {
        "pin-close-all" => return post(hwnd, ACTION, CLOSE_PINS),
        "pin-hide-all" => return post(hwnd, ACTION, HIDE_PINS),
        "pin-show-all" => return post(hwnd, ACTION, SHOW_PINS),
        "record" => RECORD,
        "ocr" => (crate::embedded::ocr_recipe().map_err(|e| e.to_string())? as usize) << 32,
        _ => {
            let id = action
                .strip_prefix("quick:")
                .ok_or_else(|| tr!("未知截图操作", "Unknown capture action").to_string())?;
            let snapshot = state.bindings.lock().unwrap_or_else(|e| e.into_inner());
            let recipe = snapshot.actions.resolve(id).map_err(|e| e.to_string())?;
            (recipe.pack().map_err(|e| e.to_string())? as usize) << 32
        }
    };
    post(hwnd, capture_message, parameter)
}

/// The selector owns this named handle until its surface is retired.
pub fn capture_in_progress() -> bool {
    if session().is_some_and(|state| {
        state.hwnd.load(Ordering::Acquire) != 0
            && state.capture_pending.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
                .is_some_and(|pending| pending.active_at(Instant::now()))
    }) {
        return true;
    }
    use windows::Win32::{Foundation::CloseHandle, System::Threading::{OpenMutexW, SYNCHRONIZATION_ACCESS_RIGHTS}};
    match unsafe { OpenMutexW(SYNCHRONIZATION_ACCESS_RIGHTS(0x00100000), false, crate::brand::CAPTURE_MUTEX) } {
        Ok(handle) => { unsafe { let _ = CloseHandle(handle); } true }
        Err(_) => false,
    }
}

pub fn register_pin(pid: u32) {
    let Some(s) = session() else { return };
    if pid == 0 || pid == std::process::id() {
        return;
    }
    let Ok(process) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else {
        return;
    };
    let owned = unsafe { OwnedHandle::from_raw_handle(process.0) };
    let mut pins = s.extra_pins.lock().unwrap_or_else(|e| e.into_inner());
    if s.stopping.load(Ordering::SeqCst) {
        return;
    }
    pins.retain(|_, process| running(process));
    pins.insert(pid, owned);
}

fn running(process: &OwnedHandle) -> bool {
    unsafe { WaitForSingleObject(HANDLE(process.as_raw_handle()), 0) == WAIT_TIMEOUT }
}

pub(crate) fn extra_pin_owners() -> Vec<u32> {
    let Some(s) = session() else { return vec![] };
    let mut pins = s.extra_pins.lock().unwrap_or_else(|e| e.into_inner());
    pins.retain(|_, process| running(process));
    pins.keys().copied().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn embedded_entry_dedup_only_hides_unchanged_unbound_presets() {
        use crate::quick_action::{builtin_action, builtin_actions, HistoryPolicy};
        let actions = builtin_actions();
        let shared: Vec<_> = actions
            .iter()
            .filter(|a| a.uses_main_entry())
            .map(|a| a.id.as_str())
            .collect();
        assert_eq!(shared, ["capture", "ocr-copy"]);
        let original = builtin_action("ocr-copy").unwrap();
        let mut customized = original.clone();
        customized.recipe.history = HistoryPolicy::Inherit;
        assert!(!customized.uses_main_entry());
        let mut named = original.clone();
        named.name = "定制 OCR".into();
        assert!(!named.uses_main_entry());
        let mut custom = original.clone();
        custom.id = "custom-01".into();
        assert!(!custom.uses_main_entry());
        let mut bound = original.clone();
        bound.hotkey = Some(crate::hotkey::HotkeySpec::default());
        assert!(!bound.uses_main_entry());
        let mut disabled = original;
        disabled.enabled = false;
        assert!(!disabled.uses_main_entry());
    }

    #[test]
    fn commands_have_distinct_host_actions_and_isolated_window_names() {
        let mut names = std::collections::HashSet::new();
        for target in HotkeyTarget::ALL {
            assert!(names.insert(action_key(target)));
        }
        assert_eq!(names.len(), 13);
        assert_eq!(canonical_page("history"), "gallery");
        assert_eq!(canonical_page("settings"), "settings");
        assert_eq!(canonical_page("pins"), "pins");
        assert_ne!(crate::brand::RESIDENT_CLASS_NAME, "RustShot.MVP.Window");
        assert!(request_page("not-a-page").is_err());
    }
}

#[cfg(test)]
#[test]
fn pending_capture_activity_expires_and_observes_exited_worker_without_timer() {
    use std::{os::windows::process::CommandExt, process::Command};
    let started = Instant::now();
    let mut pending = PendingCaptureActivity { started, worker: None };
    assert!(pending.active_at(started + Duration::from_secs(10)));
    assert!(!pending.active_at(started + Duration::from_secs(15)));

    let mut child = Command::new("cmd.exe").args(["/d", "/c", "exit", "0"])
        .creation_flags(0x08000000).spawn().unwrap();
    pending.worker = Some((child.id(), child.as_handle().try_clone_to_owned().unwrap()));
    child.wait().unwrap();
    assert!(!pending.active_at(started + Duration::from_millis(500)));
}
