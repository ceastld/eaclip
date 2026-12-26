//! Tray lifetime and Win32 menu transport for the existing HostState commands.
//! The tray owns its own message thread; it does not reuse the single-instance
//! service's hidden HWND or execute clipboard/input work on the GPUI thread.

use cliphost_core::HostState;

#[cfg(windows)]
pub struct TrayGuard {
    hwnd: isize,
    thread_id: u32,
    worker: Option<std::thread::JoinHandle<()>>,
}

#[cfg(windows)]
impl TrayGuard {
    pub fn start(host: &HostState) -> Result<Self, String> {
        let host = host.clone();
        let (ready, receiver) = std::sync::mpsc::sync_channel(1);
        let worker = std::thread::Builder::new()
            .name("cliphost-gpui-tray".into())
            .spawn(move || unsafe {
                if let Err(error) = win::run(host, &ready) {
                    let _ = ready.send(Err(error.clone()));
                    eprintln!("EaClip tray: {error}");
                }
            })
            .map_err(|error| error.to_string())?;
        match receiver.recv().map_err(|error| error.to_string())? {
            Ok((hwnd, thread_id)) => Ok(Self {
                hwnd,
                thread_id,
                worker: Some(worker),
            }),
            Err(error) => {
                let _ = worker.join();
                Err(error)
            }
        }
    }
}

#[cfg(windows)]
impl Drop for TrayGuard {
    fn drop(&mut self) {
        use windows::Win32::{
            Foundation::{HWND, LPARAM, WPARAM},
            UI::WindowsAndMessaging::*,
        };
        unsafe {
            let hwnd = HWND(self.hwnd as *mut _);
            if GetWindowThreadProcessId(hwnd, None) == self.thread_id {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            } else {
                let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(not(windows))]
pub struct TrayGuard;
#[cfg(not(windows))]
impl TrayGuard {
    pub fn start(_: &HostState) -> Result<Self, String> {
        Ok(Self)
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use cliphost_core::i18n::{set_language, tr};
    use std::cell::{Cell, RefCell};
    use std::sync::mpsc::SyncSender;
    use windows::{
        core::{w, PCWSTR},
        Win32::{
            Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM},
            System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
            UI::{Shell::*, WindowsAndMessaging::*},
        },
    };

    const CALLBACK: u32 = WM_APP + 317;
    const SHOW: usize = 1;
    const HIDE: usize = 2;
    const EXIT: usize = 3;
    const MAIN: usize = 4;
    const FAVORITES: usize = 5;
    const SETTINGS: usize = 6;
    const HELP: usize = 7;
    const SUPER_MENU: usize = 8;
    const LAN_SHARE: usize = 9;
    #[cfg(feature = "fusion")]
    const TRIGGERS: usize = 10;
    #[cfg(feature = "fusion")]
    const FIRST_TOOL: usize = 20;
    #[cfg(feature = "fusion")]
    const FIRST_EXTRA: usize = 100;
    const LANGUAGE_TIMER: usize = 1;

    fn tooltip() -> &'static str {
        #[cfg(feature = "fusion")]
        let text = tr("EaClip 融合版 · 剪贴板与截图", "EaClip Fusion · Clipboard & Capture");
        #[cfg(not(feature = "fusion"))]
        let text = tr("EaClip · 剪贴板", "EaClip · Clipboard");
        text
    }

    struct TrayState {
        host: HostState,
        icon: HICON,
        taskbar_created: u32,
        tooltip: RefCell<String>,
        visible: Cell<bool>,
    }

    pub unsafe fn run(
        host: HostState,
        ready: &SyncSender<Result<(isize, u32), String>>,
    ) -> Result<(), String> {
        set_language(host.ui_language());
        let instance = HINSTANCE(GetModuleHandleW(None).map_err(|error| error.to_string())?.0);
        let class_name = w!("ClipHostGpui.Tray");
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: class_name,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(format!(
                "Tray class registration failed: {}",
                windows::core::Error::from_win32()
            ));
        }
        // Resource 1 is the same product icon GPUI loads for its window class.
        // LoadIconW returns a shared resource handle; do not destroy it.
        let icon = LoadIconW(Some(instance), PCWSTR(1 as _))
            .map_err(|error| format!("Could not load the EaClip product icon: {error}"))?;
        let mut state = Box::new(TrayState {
            host,
            icon,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            tooltip: RefCell::new(tooltip().to_owned()),
            visible: Cell::new(false),
        });
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_name,
            w!("EaClip tray"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            Some((&mut *state as *mut TrayState).cast()),
        )
        .map_err(|error| error.to_string())?;
        if state.host.show_tray_icon() && !notify_icon(hwnd, &state, NIM_ADD) {
            let _ = DestroyWindow(hwnd);
            let _ = UnregisterClassW(class_name, Some(instance));
            return Err("Could not add the EaClip tray icon.".into());
        }
        state.visible.set(state.host.show_tray_icon());
        // The GPUI maintenance loop applies language changes to the shared
        // process setting. Keep the retained icon in sync without database work.
        SetTimer(Some(hwnd), LANGUAGE_TIMER, 1_000, None);
        let _ = ready.send(Ok((hwnd.0 as isize, GetCurrentThreadId())));
        let mut message = MSG::default();
        let result = loop {
            let status = GetMessageW(&mut message, None, 0, 0).0;
            if status == 0 {
                break Ok(());
            }
            if status < 0 {
                break Err(format!(
                    "Tray message loop failed: {}",
                    windows::core::Error::from_win32()
                ));
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        };
        let _ = notify_icon(hwnd, &state, NIM_DELETE);
        if IsWindow(Some(hwnd)).as_bool() {
            let _ = DestroyWindow(hwnd);
        }
        let _ = UnregisterClassW(class_name, Some(instance));
        result
    }

    unsafe fn notify_icon(hwnd: HWND, state: &TrayState, message: NOTIFY_ICON_MESSAGE) -> bool {
        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: CALLBACK,
            hIcon: state.icon,
            ..Default::default()
        };
        for (destination, ch) in data.szTip.iter_mut().zip(tooltip().encode_utf16()) {
            *destination = ch;
        }
        Shell_NotifyIconW(message, &data).as_bool()
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        if message == WM_NCCREATE {
            let create = &*(lp.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
            return LRESULT(1);
        }
        let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut TrayState;
        if let Some(state) = state.as_ref() {
            if state.taskbar_created != 0 && message == state.taskbar_created {
                state.visible.set(state.host.show_tray_icon() && notify_icon(hwnd, state, NIM_ADD));
                return LRESULT(0);
            }
            match message {
                WM_TIMER if wp.0 == LANGUAGE_TIMER => {
                    let visible = state.host.show_tray_icon();
                    if state.visible.get() != visible {
                        let operation = if visible { NIM_ADD } else { NIM_DELETE };
                        if notify_icon(hwnd, state, operation) { state.visible.set(visible); }
                    }
                    let next = tooltip();
                    let changed = state.tooltip.borrow().as_str() != next;
                    if changed && state.visible.get() {
                        *state.tooltip.borrow_mut() = next.to_owned();
                        let _ = notify_icon(hwnd, state, NIM_MODIFY);
                    }
                    return LRESULT(0);
                }
                CALLBACK => {
                    match lp.0 as u32 {
                        WM_LBUTTONUP | WM_LBUTTONDBLCLK => state.host.request_show(),
                        WM_RBUTTONUP | WM_CONTEXTMENU => {
                            if let Err(error) = show_menu(hwnd, state) {
                                eprintln!("EaClip tray menu: {error}");
                            }
                        }
                        _ => {}
                    }
                    return LRESULT(0);
                }
                WM_CLOSE => {
                    let _ = DestroyWindow(hwnd);
                    return LRESULT(0);
                }
                WM_DESTROY => {
                    let _ = notify_icon(hwnd, state, NIM_DELETE);
                    PostQuitMessage(0);
                    return LRESULT(0);
                }
                WM_NCDESTROY => {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                }
                _ => {}
            }
        }
        DefWindowProcW(hwnd, message, wp, lp)
    }

    #[cfg(feature = "fusion")]
    unsafe fn append_capture_tools(
        menu: HMENU,
        host: &HostState,
        extras: &mut Vec<String>,
    ) -> Result<(), String> {
        let statuses = host.hotkey_binding_statuses();
        let tools = crate::fusion_tools::TOOLS;
        let label = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
        let capture = label(&tools[0].label(&statuses, "\t"));
        AppendMenuW(menu, MF_STRING, FIRST_TOOL, PCWSTR(capture.as_ptr()))
            .map_err(|error| error.to_string())?;
        let more = label(tr("截图与录屏", "Capture tools"));
        let submenu = CreatePopupMenu().map_err(|error| error.to_string())?;
        // Attach first: DestroyMenu on the parent will also clean up this
        // submenu if appending any of its children fails.
        if let Err(error) = AppendMenuW(menu, MF_POPUP, submenu.0 as usize, PCWSTR(more.as_ptr())) {
            let _ = DestroyMenu(submenu);
            return Err(error.to_string());
        }
        for (index, tool) in tools.into_iter().enumerate().skip(1) {
            if matches!(tool.action, "pin" | "settings") {
                AppendMenuW(submenu, MF_SEPARATOR, 0, None).map_err(|error| error.to_string())?;
            }
            let item = label(&tool.label(&statuses, "\t"));
            AppendMenuW(
                submenu,
                MF_STRING,
                FIRST_TOOL + index,
                PCWSTR(item.as_ptr()),
            )
            .map_err(|error| error.to_string())?;
        }
        for (action, zh, en) in [
            ("tools", "图片工具", "Image tools"),
            ("help", "截图帮助", "Capture help"),
        ] {
            let text = label(tr(zh, en));
            AppendMenuW(
                submenu,
                MF_STRING,
                FIRST_EXTRA + extras.len(),
                PCWSTR(text.as_ptr()),
            )
            .map_err(|error| error.to_string())?;
            extras.push(action.to_string());
        }
        let pins = [
            ("pin-file", "打开图片贴图…", "Pin file…"),
            (
                "pin-restore",
                "恢复最近关闭的贴图",
                "Restore last closed pin",
            ),
            (
                "pin-toggle",
                "显示或隐藏当前分组",
                "Show or hide current group",
            ),
            ("pin-previous", "上一个分组", "Previous group"),
            ("pin-next", "下一个分组", "Next group"),
            ("pin-interact", "恢复贴图交互", "Restore interaction"),
            ("pin-show-all", "显示全部贴图", "Show all pins"),
            ("pin-hide-all", "隐藏全部贴图", "Hide all pins"),
            ("pin-close-all", "关闭全部贴图", "Close all pins"),
            ("pins", "贴图管理", "Manage pins"),
        ]
        .into_iter()
        .map(|(action, zh, en)| (action.into(), tr(zh, en).to_string()))
        .collect::<Vec<_>>();
        let mut recipes = rustshot::embedded_resident::quick_actions()
            .into_iter()
            .map(|(id, title)| (format!("quick:{id}"), title))
            .collect::<Vec<_>>();
        recipes.push((
            "quick-actions".into(),
            tr("管理快捷动作…", "Manage actions…").into(),
        ));
        for (title, actions) in [
            (tr("贴图", "Pins"), pins),
            (tr("快捷动作", "Quick actions"), recipes),
        ] {
            let sub = CreatePopupMenu().map_err(|e| e.to_string())?;
            let title = label(title);
            if let Err(err) = AppendMenuW(menu, MF_POPUP, sub.0 as usize, PCWSTR(title.as_ptr())) {
                let _ = DestroyMenu(sub);
                return Err(err.to_string());
            }
            for (index, (action, title)) in actions.into_iter().enumerate() {
                if index > 0
                    && matches!(
                        action.as_str(),
                        "pin-toggle" | "pin-show-all" | "pins" | "quick-actions"
                    )
                {
                    AppendMenuW(sub, MF_SEPARATOR, 0, None).map_err(|e| e.to_string())?;
                }
                let mut title = title.replace('&', "&&").replace(['\r', '\n', '\t'], " ");
                if let Some(key) = rustshot::embedded_resident::shortcut_label(&action) {
                    title.push('\t');
                    title.push_str(&key);
                }
                let text = label(&title);
                AppendMenuW(
                    sub,
                    MF_STRING,
                    FIRST_EXTRA + extras.len(),
                    PCWSTR(text.as_ptr()),
                )
                .map_err(|e| e.to_string())?;
                extras.push(action);
            }
        }
        AppendMenuW(menu, MF_SEPARATOR, 0, None).map_err(|error| error.to_string())
    }

    unsafe fn show_menu(hwnd: HWND, state: &TrayState) -> Result<(), String> {
        set_language(state.host.ui_language());
        // The native menu lives on this worker, outside GPUI's themed windows.
        // Read only the in-memory global form and refresh before each opening.
        let form = state.host.settings_form_get(&serde_json::json!({"configId":"global"}));
        let theme = crate::tray_theme::ThemeMode::from_global_form(
            form.as_ref().unwrap_or(&serde_json::Value::Null),
        );
        let _ = crate::tray_theme::apply(hwnd, theme);
        let foreground = GetForegroundWindow();
        let external = if cliphost_core::input_target::belongs_to_host(foreground.0 as isize) {
            cliphost_core::active_window::last_visible_foreground_except(state.host.host_hwnd())
        } else {
            foreground.0 as isize
        };
        let target = cliphost_core::input_target::InputTarget::capture(external).ok();
        let menu = CreatePopupMenu().map_err(|error| error.to_string())?;
        #[cfg(feature = "fusion")]
        let mut extra_actions = Vec::new();
        let result = (|| {
            for (id, zh, en) in [
                (MAIN, "打开主窗口", "Open main window"),
                (SHOW, "剪贴板", "Clipboard"),
                (FAVORITES, "收藏", "Favorites"),
                (SUPER_MENU, "超级菜单", "Super menu"),
                (LAN_SHARE, "设备互传", "Device sharing"),
                #[cfg(feature = "fusion")]
                (TRIGGERS, "快捷键与唤起", "Shortcuts & triggers"),
                (SETTINGS, "设置", "Settings"),
                (HELP, "帮助", "Help"),
            ] {
                let label: Vec<u16> = tr(zh, en).encode_utf16().chain(Some(0)).collect();
                AppendMenuW(menu, MF_STRING, id, PCWSTR(label.as_ptr()))
                    .map_err(|error| error.to_string())?;
                #[cfg(feature = "fusion")]
                if id == SHOW {
                    append_capture_tools(menu, &state.host, &mut extra_actions)?;
                }
            }
            AppendMenuW(menu, MF_SEPARATOR, 0, None).map_err(|error| error.to_string())?;
            let exit: Vec<u16> = tr("退出", "Exit").encode_utf16().chain(Some(0)).collect();
            AppendMenuW(menu, MF_STRING, EXIT, PCWSTR(exit.as_ptr()))
                .map_err(|error| error.to_string())?;
            let mut point = POINT::default();
            GetCursorPos(&mut point).map_err(|error| error.to_string())?;
            // Win32 requires a foreground menu owner for outside-click dismissal.
            // Its temporary own-process HWND must not become a paste destination.
            let _ = SetForegroundWindow(hwnd);
            let action = TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
                point.x,
                point.y,
                None,
                hwnd,
                None,
            )
            .0 as usize;
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            #[cfg(feature = "fusion")]
            if let Some(action) = action.checked_sub(FIRST_TOOL)
                .and_then(|index| crate::fusion_tools::TOOLS.get(index).map(|tool| tool.action))
                .or_else(|| action.checked_sub(FIRST_EXTRA).and_then(|index|extra_actions.get(index).map(String::as_str))) {
                // A screenshot doesn't require a paste destination. An elevated
                // foreground may refuse activation without blocking capture.
                if IsWindow(Some(foreground)).as_bool() {
                    let _ = SetForegroundWindow(foreground);
                }
                state.host.notify_accessibility_foreground();
                return state.host.launch_fusion(action);
            }
            if action != EXIT {
                if foreground.0 as isize == external {
                    if let Some(target) = target {
                        target.activate()?;
                    }
                } else if IsWindow(Some(foreground)).as_bool() {
                    let _ = SetForegroundWindow(foreground);
                }
                state.host.notify_accessibility_foreground();
            }
            match action {
                SHOW if target.is_some() => {
                    // The existing verb context preserves the verified external
                    // target even when the clipboard owned focus before the menu.
                    state.host.execute_verb_with_context(
                        "clip show -t clip",
                        Some(&cliphost_core::verb::VerbRunContext {
                            target_window_handle: external as i64,
                            ..Default::default()
                        }),
                    )?;
                }
                SHOW => state.host.show_web_route("/clipboard"),
                FAVORITES => state.host.show_web_route("/favorites"),
                MAIN => state.host.show_web_route("/main/home"),
                SUPER_MENU => state.host.request_super_menu()?,
                LAN_SHARE => state.host.show_web_route("/main/lan"),
                #[cfg(feature = "fusion")]
                TRIGGERS => state.host.show_web_route("/main/settings/trigger"),
                SETTINGS => state.host.show_web_route("/main/settings"),
                HELP => state.host.show_web_route("/main/docs"),
                HIDE => {
                    state.host.window_hide();
                }
                EXIT => {
                    state.host.chrome_web_action(
                        &serde_json::json!({"kind":"mainHostCommand","command":"exit"}),
                    );
                }
                _ => {}
            }
            Ok(())
        })();
        let _ = DestroyMenu(menu);
        result
    }
}
