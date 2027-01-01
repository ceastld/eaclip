//! Install only for an interactive, non-isolated session. Nothing captures or
//! reads clipboard contents until a user action. Opt-in list paste captures
//! only the pasteboard version and the original receiver on list invocation.
use cliphost_core::{ceabox::CeaBoxSource, host::MacPasteTarget, i18n::tr, HostState};
use cliphost_gpui::{
    instance::macos_activation::SearchRequest,
    macos_capture_feature as feature, macos_flows as flows,
    macos_workspace::{
        AdjustImage, AnnotateClipboard, AnnotateFile, CaptureDesktop, CaptureRegion, ComposeImages,
        CopyAndSaveRegion, CopyMainDisplay, CopyRegion, CopyRegionText, ImagesToPdf, ManagePins,
        PinClipboard, PinRegion, QuickCopy, QuickSaveRegion, SavePreferences,
        SearchHistoryAndFavorites, ShowFavoritesPanel, ShowGallery, StartRecording, PANEL_STATUS_COMMAND,
    },
    view::ClipboardPreview,
};
use gpui::{actions, App, KeyBinding, Menu, MenuItem, PromptLevel, WindowHandle};
use rustshot::{
    macos_capture::{self as capture, CaptureError},
    macos_editor as editor, macos_gallery as gallery, macos_image_tools as tools, macos_pin as pin,
    macos_record as record,
};
use std::{
    cell::Cell,
    ffi::c_void,
    fmt::Display,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

actions!(
    eaclip,
    [
        ShowHistory,
        ShowFavorites,
        SearchHistoryOnly,
        SearchFavoritesOnly,
        OpenWorkspace,
        OpenLibraryPage,
        OpenPinsPage,
        OpenOutputPage,
        OpenRecordingPage,
        OpenPreferences,
        QuickSaveFolder,
        AnnotateSelected,
        ReadSelectedTable,
        PinSelected,
        ComposeSelection,
        ReopenLastPin,
        ClearLastPin,
        HidePins,
        ShowPins,
        RestorePins,
        SavePinSession,
        RestorePinSession,
        ClearPinSession,
        ConfigurePinResume,
        ClosePins,
        ToggleRecordingPause,
        StopRecording,
        QuitEaClip
    ]
);

type MainWindow = WindowHandle<ClipboardPreview>;

fn show_error(handle: MainWindow, error: impl Display, cx: &mut App) {
    cx.activate(true);
    let _ = handle.update(cx, |_, window, cx| {
        window.activate_window();
        let _reply = window.prompt(
            PromptLevel::Warning,
            tr("操作未完成", "Action failed"),
            Some(&error.to_string()),
            &[tr("好", "OK")],
            cx,
        );
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaptureMode {
    CopyMain,
    Annotate,
    Direct(editor::RegionAction),
    QuickSave,
    Flow(flows::Plan, u64),
}

fn flow_output(output: flows::Output) -> editor::RegionAction {
    use editor::RegionAction as R;
    use flows::Output::*;
    match output {
        Image => R::CopyImage,
        Text => R::CopyText,
        Table => R::CopyTable,
        Qr => R::CopyQr,
        Open => R::OpenQr,
        Save => R::QuickSave,
        Pin => R::Pin,
        CopyPin => R::CopyAndPin,
        CopySave => R::CopyAndSave,
        SavePin => R::SaveAndPin,
        CopySavePin => R::CopySaveAndPin,
    }
}

fn begin_capture(handle: MainWindow, busy: &Rc<Cell<bool>>, mode: CaptureMode, cx: &mut App) {
    let generation = feature::epoch();
    if !feature::current(generation) || busy.get() {
        return;
    }
    if mode != CaptureMode::CopyMain && editor::is_active() {
        return show_error(handle, editor::EditorError::Busy, cx);
    }
    if !capture::has_permission() && !capture::request_permission() {
        show_error(handle, CaptureError::PermissionDenied, cx);
        return;
    }
    if !feature::current(generation) {
        return;
    }
    let (display, version) = if mode != CaptureMode::CopyMain {
        match editor::pointer_display() {
            Ok(display) => (display, None),
            Err(error) => return show_error(handle, error, cx),
        }
    } else {
        match capture::clipboard_version() {
            Ok(version) => (0, Some(version)),
            Err(error) => return show_error(handle, error, cx),
        }
    };
    // Bind a saved action to the original display and clipboard before the
    // asynchronous capture. Recheck both before presenting the editor.
    let flow = if let CaptureMode::Flow(plan, revision) = mode {
        use rustshot::quick_action::Source;
        if !flows::current(revision, cx) {
            return;
        }
        let source = match plan.source {
            Source::Region => editor::RegionSource::Region,
            Source::LastRegion => editor::RegionSource::LastRegion,
            Source::CurrentScreen => editor::RegionSource::CurrentScreen,
            _ => return,
        };
        let guard = match editor::region_screen(display, source) {
            Ok(guard) => guard,
            Err(error) => return show_error(handle, error, cx),
        };
        let stamp = if plan.output.copies() {
            match capture::clipboard_version() {
                Ok(value) => Some(value),
                Err(error) => return show_error(handle, error, cx),
            }
        } else {
            None
        };
        Some((guard, source, stamp))
    } else {
        None
    };
    busy.set(true);
    let busy = busy.clone();
    cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move { capture::capture_png(display) })
            .await;
        let _ = cx.update(|cx| {
            busy.set(false);
            if !feature::current(generation) {
                return;
            }
            let png = match result {
                Ok(png) => png,
                Err(error) => return show_error(handle, error, cx),
            };
            if let Some(version) = version {
                if let Err(error) = capture::copy_png_if_unchanged(&png, version) {
                    show_error(handle, error, cx);
                }
            } else {
                let result = match mode {
                    CaptureMode::Flow(plan, revision) => {
                        let Some((guard, source, stamp)) = flow else {
                            return;
                        };
                        if !flows::current(revision, cx) {
                            return;
                        }
                        if stamp.is_some() && capture::clipboard_version().ok() != stamp {
                            return show_error(handle, CaptureError::ClipboardChanged, cx);
                        }
                        guard.check().and_then(|_| {
                            editor::region_flow(
                                &png,
                                display,
                                flow_output(plan.output),
                                plan.edit,
                                plan.keep_history,
                                source,
                            )
                        })
                    }
                    CaptureMode::QuickSave => editor::quick_region(&png, display),
                    CaptureMode::Direct(action) => editor::direct_region(&png, display, action),
                    CaptureMode::Annotate => editor::edit(&png, Some(display)),
                    CaptureMode::CopyMain => return,
                };
                if let Err(error) = result {
                    show_error(handle, error, cx);
                }
            }
        });
    })
    .detach();
}

fn begin_multiscreen(handle: MainWindow, busy: &Rc<Cell<bool>>, cx: &mut App) {
    let generation = feature::epoch();
    if !feature::current(generation) {
        return;
    }
    if busy.get() || editor::is_active() {
        return show_error(handle, editor::EditorError::Busy, cx);
    }
    if !capture::has_permission() && !capture::request_permission() {
        return show_error(handle, CaptureError::PermissionDenied, cx);
    }
    if !feature::current(generation) {
        return;
    }
    if let Err(error) = editor::capture_multiscreen() {
        show_error(handle, error, cx);
    }
}

fn start_recording(handle: MainWindow, cx: &mut App) {
    if !feature::enabled() {
        return;
    }
    let display = match editor::pointer_display() {
        Ok(display) => display,
        Err(error) => return show_error(handle, error, cx),
    };
    if let Err(error) = record::start_interactive(display) {
        show_error(handle, error, cx);
    }
}

// AppKit callbacks may arrive inside an existing App borrow. Queue
// the command and its source before invoking GPUI or presenting a panel.
unsafe extern "C" {
    fn eaclip_macos_status_install(
        send: extern "C" fn(u32, u64, *mut c_void),
        chinese: bool,
    ) -> bool;
    fn eaclip_macos_status_language(chinese: bool);
    fn eaclip_macos_status_capture(enabled: bool);
    fn eaclip_macos_queue_sync(token: u64, next: u32, total: u32, busy: bool);
    fn eaclip_macos_queue_error(text: *const u8, len: usize);
}

struct StatusCommand {
    command: u32,
    generation: u64,
    token: u64,
    target: Option<MacPasteTarget>,
    received: Instant,
}

static STATUS: std::sync::OnceLock<tokio::sync::mpsc::Sender<StatusCommand>> =
    std::sync::OnceLock::new();

struct QueueCancel {
    token: u64,
    cancelled: Arc<AtomicBool>,
    changed: Arc<tokio::sync::Notify>,
}

thread_local! {
    // Only the AppKit main thread updates or invokes this menu capability.
    static QUEUE_CANCEL: Cell<Option<QueueCancel>> = const { Cell::new(None) };
}

extern "C" fn status_command(command: u32, token: u64, snapshot: *mut c_void) {
    // Take ownership immediately, including on channel saturation or shutdown.
    let target = (command == 14 || !snapshot.is_null())
        .then(|| unsafe { MacPasteTarget::from_raw(snapshot) });
    if command == 15 {
        // Cancellation must reach the final AX guard synchronously, even if
        // the status channel is full or the worker just rotated its token.
        QUEUE_CANCEL.with(|slot| {
            let Some(active) = slot.take() else { return };
            if active.token == token {
                active.cancelled.store(true, Ordering::Release);
                active.changed.notify_one();
            } else {
                slot.set(Some(active));
            }
        });
        return;
    }
    if let Some(tx) = STATUS.get() {
        let _ = tx.try_send(StatusCommand {
            command,
            generation: feature::epoch(),
            token,
            target,
            received: Instant::now(),
        });
    }
}

fn follow_queue(host: Arc<HostState>, cx: &mut App) {
    let changed = host.macos_fifo_notifier();
    cx.spawn(async move |cx| {
        let mut last = None;
        loop {
            let worker = host.clone();
            let indicator = cx
                .background_executor()
                .spawn(async move { worker.macos_fifo_indicator() })
                .await;
            let state = indicator.as_ref().map(|(status, _)| *status);
            if state != last {
                let (token, next, total, busy) = state.unwrap_or_default();
                let cancel = indicator.map(|(_, cancelled)| QueueCancel {
                    token,
                    cancelled,
                    changed: changed.clone(),
                });
                if cx
                    .update(|_| {
                        QUEUE_CANCEL.with(|slot| slot.set(cancel));
                        unsafe { eaclip_macos_queue_sync(token, next, total, busy) }
                    })
                    .is_err()
                {
                    break;
                }
                last = state;
            }
            // No polling when disarmed. Even with history capture disabled a
            // new clipboard version must retire the current queue.
            if state.is_some() {
                tokio::select! {
                    _ = changed.notified() => {},
                    _ = gpui::Timer::after(Duration::from_millis(450)) => {},
                }
            } else {
                changed.notified().await;
            }
        }
    })
    .detach();
}

fn install_status(handle: MainWindow, host: Arc<HostState>, busy: Rc<Cell<bool>>, cx: &mut App) {
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    if STATUS.set(tx).is_err() {
        return;
    }
    let chinese = !cliphost_core::i18n::is_english();
    if !unsafe { eaclip_macos_status_install(status_command, chinese) } {
        log::warn!("Menu bar unavailable. Application menus remain enabled.");
        return;
    }
    follow_queue(host.clone(), cx);
    cx.spawn(async move |cx| {
        while let Some(StatusCommand {
            command,
            generation,
            token,
            target,
            received,
        }) = rx.recv().await
        {
            if matches!(command, 13 | 14) {
                let worker = host.clone();
                // Keep Cancel available while the target application responds.
                cx.background_executor()
                    .spawn(async move {
                        if received.elapsed() > Duration::from_secs(2) {
                            return;
                        }
                        if let Err(message) = worker.macos_fifo_next(token, target, received) {
                            // AppKit copies the message and presents it on the main queue.
                            unsafe { eaclip_macos_queue_error(message.as_ptr(), message.len()) };
                        }
                    })
                    .detach();
                continue;
            }
            if cx
                .update(|cx| {
                    if !feature::accepts_status(command, generation) {
                        return;
                    }
                    let result = match command {
                        1 | 12 | 19 => {
                            // Resolve once so the presented page and its one-shot
                            // return offer always refer to the same tab.
                            let favorites = command == 12
                                || (command == 19 && host.native_clipboard_reopens_favorites());
                            cliphost_gpui::macos_return::show(
                                handle,
                                host.clone(),
                                token,
                                favorites,
                                cx,
                            );
                            return;
                        }
                        2 => return begin_capture(handle, &busy, CaptureMode::Annotate, cx),
                        3 => pin::pin_clipboard().map_err(|e| e.to_string()),
                        4 => editor::edit_clipboard().map_err(|e| e.to_string()),
                        5 => return capture_page(&host, "/main/settings/shot-pins", cx),
                        6 => return start_recording(handle, cx),
                        7 => record::stop_interactive().map_err(|e| e.to_string()),
                        9 => return begin_multiscreen(handle, &busy, cx),
                        10 => return capture_page(&host, "/main/settings/shot-gallery", cx),
                        11 => return begin_capture(handle, &busy, CaptureMode::QuickSave, cx),
                        20..=22 | 24 => {
                            let action = match command {
                                20 => editor::RegionAction::CopyImage,
                                21 => editor::RegionAction::Pin,
                                24 => editor::RegionAction::CopyAndSave,
                                _ => editor::RegionAction::CopyText,
                            };
                            return begin_capture(handle, &busy, CaptureMode::Direct(action), cx);
                        }
                        18 => return capture_page(&host, "/main/settings/shot-save", cx),
                        17 => {
                            cliphost_gpui::macos_return::show_search(handle, &host, token, cx);
                            return;
                        }
                        flows::FIRST..=flows::LAST => {
                            if received.elapsed() < Duration::from_secs(2) {
                                flows::dispatch(command, token, cx);
                            }
                            return;
                        }
                        23 => return show_workspace(&host, cx),
                        PANEL_STATUS_COMMAND if token == 0 && received.elapsed() < Duration::from_secs(2) =>
                            return show_favorites_panel(handle, cx),
                        16 => {
                            host.show_web_route("/main/settings/clip");
                            cx.activate(true);
                            return;
                        }
                        8 => {
                            host.chrome_web_action(
                                &serde_json::json!({"kind":"mainHostCommand","command":"exit"}),
                            );
                            return;
                        }
                        _ => return,
                    };
                    if let Err(error) = result {
                        show_error(handle, error, cx);
                    }
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
}

fn show_favorites_panel(handle: MainWindow, cx: &mut App) {
    // The action can originate inside the clipboard window itself.
    cx.defer(move |cx| {
        let _ = handle.update(cx, |view, _, cx| view.request_favorites_panel(String::new(), cx));
    });
}

fn show_search(handle: MainWindow, host: &Arc<HostState>, source: CeaBoxSource, cx: &mut App) {
    let host = host.clone();
    // Menu commands can originate in the clipboard window itself.
    cx.defer(move |cx| {
        if handle
            .read(cx)
            .is_ok_and(|view| view.macos_accepts_search(cx))
        {
            SearchRequest::Show(source).present(&host);
        }
    });
}

fn capture_page(host: &HostState, route: &'static str, cx: &mut App) {
    if feature::enabled() && host.capture_enabled() {
        host.show_web_route(route);
        cx.activate(true);
    }
}

fn show_workspace(host: &HostState, cx: &mut App) {
    host.show_web_route("/main/home");
    cx.activate(true);
}

// Installing startup restore consumes the automatic pin snapshot. Defer the
// entire profile setup until capture is first enabled, then keep it attached.
fn install_capture_profile(host: &HostState) {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        if gallery::install(&host.data_root()).is_err() {
            log::warn!("Local media gallery unavailable. Files can still be saved.");
        }
        if editor::install_quick_save(&host.data_root()).is_err() {
            log::warn!("Quick Save is unavailable for this profile.");
        }
        if pin::install_startup_restore(&host.data_root()).is_err() {
            log::warn!("Automatic pin restore is unavailable for this profile.");
        }
    });
}

fn is_capture_binding(binding: &KeyBinding) -> bool {
    binding.action().partial_eq(&CaptureRegion) || binding.action().partial_eq(&PinClipboard)
}

fn bind_capture_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-shift-s", CaptureRegion, None),
        KeyBinding::new("cmd-shift-p", PinClipboard, None),
    ]);
}

fn apply_capture_change(host: &HostState, cx: &mut App) {
    let on = feature::enabled();
    unsafe { eaclip_macos_status_capture(on) };
    if on {
        bind_capture_keys(cx);
        install_capture_profile(host);
    } else {
        editor::forget_last_region();
        // GPUI exposes only whole-keymap replacement. Retain all other
        // actions, contexts, precedence and explicit unbindings in order.
        let retained: Vec<_> = cx
            .key_bindings()
            .borrow()
            .bindings()
            .filter(|binding| !is_capture_binding(binding))
            .cloned()
            .collect();
        cx.clear_key_bindings();
        cx.bind_keys(retained);
    }
    set_application_menus(cx, cliphost_gpui::editor::localized_macos_edit_menu());
}

pub(super) fn install(handle: MainWindow, host: Arc<HostState>, cx: &mut App) {
    let busy = Rc::new(Cell::new(false));
    feature::install(&host, busy.clone(), apply_capture_change, cx);
    unsafe { eaclip_macos_status_capture(feature::enabled()) };
    cliphost_gpui::macos_quick::install(host.clone(), cx);
    feature::refresh_presentations();
    cx.on_action(|_: &QuickCopy, _| cliphost_gpui::macos_quick::open_copy());
    cx.on_action(move |_: &ShowFavoritesPanel, cx| show_favorites_panel(handle, cx));
    let search = host.clone();
    cx.on_action(move |_: &SearchHistoryAndFavorites, cx| {
        show_search(handle, &search, CeaBoxSource::All, cx)
    });
    let search = host.clone();
    cx.on_action(move |_: &SearchHistoryOnly, cx| {
        show_search(handle, &search, CeaBoxSource::Clipboard, cx)
    });
    let search = host.clone();
    cx.on_action(move |_: &SearchFavoritesOnly, cx| {
        show_search(handle, &search, CeaBoxSource::Favorite, cx)
    });
    let workspace = host.clone();
    cx.on_action(move |_: &OpenWorkspace, cx| show_workspace(&workspace, cx));
    let clipboard = host.clone();
    cx.on_action(move |_: &ShowHistory, cx| {
        clipboard.show_web_route("/clipboard");
        cx.activate(true);
    });
    let favorites = host.clone();
    let settings = host.clone();
    cx.on_action(move |_: &OpenPreferences, cx| {
        settings.show_web_route("/main/settings/clip");
        cx.activate(true);
    });
    cx.on_action(move |_: &ShowFavorites, cx| {
        favorites.show_web_route("/favorites");
        cx.activate(true);
    });
    if feature::enabled() {
        install_capture_profile(&host);
    }
    install_status(handle, host.clone(), busy.clone(), cx);
    let recipe = busy.clone();
    flows::install(cx, move |plan, revision, cx| {
        begin_capture(handle, &recipe, CaptureMode::Flow(plan, revision), cx);
    });
    let desktop = busy.clone();
    cx.on_action(move |_: &CaptureDesktop, cx| begin_multiscreen(handle, &desktop, cx));
    let selection = busy.clone();
    cx.on_action(move |_: &CaptureRegion, cx| {
        begin_capture(handle, &selection, CaptureMode::Annotate, cx)
    });
    macro_rules! bind_region {
        ($action:ty, $output:ident) => {{
            let selection = busy.clone();
            cx.on_action(move |_: &$action, cx| {
                let mode = CaptureMode::Direct(editor::RegionAction::$output);
                begin_capture(handle, &selection, mode, cx)
            });
        }};
    }
    bind_region!(CopyRegion, CopyImage);
    bind_region!(CopyAndSaveRegion, CopyAndSave);
    bind_region!(PinRegion, Pin);
    bind_region!(CopyRegionText, CopyText);
    let quick = busy.clone();
    cx.on_action(move |_: &QuickSaveRegion, cx| {
        begin_capture(handle, &quick, CaptureMode::QuickSave, cx)
    });
    cx.on_action(move |_: &CopyMainDisplay, cx| {
        begin_capture(handle, &busy, CaptureMode::CopyMain, cx)
    });
    macro_rules! bind {
        ($action:ty, $perform:path) => {
            bind!($action, $perform, feature::enabled());
        };
        ($action:ty, $perform:path, $available:expr) => {
            cx.on_action(move |_: &$action, cx| {
                if !$available {
                    return;
                }
                if let Err(error) = $perform() {
                    show_error(handle, error, cx);
                }
            });
        };
    }
    bind!(AnnotateClipboard, editor::edit_clipboard);
    cx.on_action(move |_: &AnnotateSelected, cx| {
        if !feature::enabled() {
            return;
        }
        let _ = handle.update(cx, |view, _, cx| view.macos_edit_selected(false, cx));
    });
    cx.on_action(move |_: &ReadSelectedTable, cx| {
        if !feature::enabled() {
            return;
        }
        let _ = handle.update(cx, |view, _, cx| {
            view.macos_open_selected(pin::ItemAction::Table, cx)
        });
    });
    cx.on_action(move |_: &PinSelected, cx| {
        if !feature::enabled() {
            return;
        }
        let _ = handle.update(cx, |view, _, cx| view.macos_edit_selected(true, cx));
    });
    bind!(AnnotateFile, editor::open_file);
    bind!(ComposeImages, tools::open);
    bind!(ImagesToPdf, tools::open_pdf);
    bind!(AdjustImage, tools::open_adjust);
    cx.on_action(move |_: &ComposeSelection, cx| {
        if !feature::enabled() {
            return;
        }
        let _ = handle.update(cx, |view, _, cx| view.macos_compose_selected(cx));
    });
    // The menu and launcher open the retained, searchable GPUI pages.
    // The gallery still exposes file import and pin group management explicitly.
    let library = host.clone();
    cx.on_action(move |_: &OpenLibraryPage, cx| capture_page(&library, "/main/settings/shot-gallery", cx));
    let pins = host.clone();
    cx.on_action(move |_: &OpenPinsPage, cx| capture_page(&pins, "/main/settings/shot-pins", cx));
    let output = host.clone();
    cx.on_action(move |_: &OpenOutputPage, cx| capture_page(&output, "/main/settings/shot-save", cx));
    let recorder = host.clone();
    cx.on_action(move |_: &OpenRecordingPage, cx| capture_page(&recorder, "/main/settings/shot-record", cx));
    bind!(ShowGallery, gallery::show);
    bind!(QuickSaveFolder, editor::choose_quick_save_folder);
    bind!(SavePreferences, editor::open_save_settings);
    bind!(PinClipboard, pin::pin_clipboard);
    bind!(ManagePins, pin::show_manager);
    bind!(ReopenLastPin, pin::reopen_last);
    bind!(ClearLastPin, pin::clear_last_closed);
    bind!(HidePins, pin::hide_all);
    bind!(ShowPins, pin::show_all);
    bind!(RestorePins, pin::restore_all);
    macro_rules! session {
        ($action:ty, $perform:path) => {{
            let owner = host.clone();
            cx.on_action(move |_: &$action, cx| {
                if !feature::enabled() {
                    return;
                }
                if let Err(error) = $perform(&owner.data_root()) {
                    show_error(handle, error, cx);
                }
            });
        }};
    }
    session!(SavePinSession, pin::save_session);
    session!(RestorePinSession, pin::restore_session);
    session!(ClearPinSession, pin::clear_session);
    session!(ConfigurePinResume, pin::configure_startup_restore);
    bind!(ClosePins, pin::close_all, true);
    bind!(StopRecording, record::stop_interactive, true);
    bind!(ToggleRecordingPause, record::toggle_pause_interactive, true);
    cx.on_action(move |_: &StartRecording, cx| start_recording(handle, cx));
    cx.on_action(move |_: &QuitEaClip, _| {
        host.chrome_web_action(&serde_json::json!({"kind":"mainHostCommand","command":"exit"}));
    });
    cx.bind_keys([
        KeyBinding::new("cmd-q", QuitEaClip, None),
        KeyBinding::new("cmd-,", OpenPreferences, None),
        KeyBinding::new("cmd-shift-f", SearchHistoryAndFavorites, None),
    ]);
    if feature::enabled() {
        bind_capture_keys(cx);
    }
    let edit_menu = cliphost_gpui::editor::macos_edit_menu(cx);
    set_application_menus(cx, edit_menu);
}

/// The status and quick-paste bridges own live capabilities. Only refresh
/// presentation, keeping the installed actions and key bindings intact.
pub(super) fn refresh_language(cx: &mut App) {
    if STATUS.get().is_none() {
        return;
    }
    let english = cliphost_core::i18n::is_english();
    unsafe { eaclip_macos_status_language(!english) };
    cliphost_gpui::macos_quick::refresh_language(english);
    set_application_menus(cx, cliphost_gpui::editor::localized_macos_edit_menu());
}

fn set_application_menus(cx: &mut App, edit_menu: Menu) {
    let mut menus = vec![
        Menu {
            name: "EaClip".into(),
            items: vec![
                MenuItem::action(tr("工作台…", "Workspace…"), OpenWorkspace),
                MenuItem::action(tr("显示剪贴板历史", "Show Clipboard History"), ShowHistory),
                MenuItem::action(tr("显示收藏", "Show Favorites"), ShowFavorites),
                MenuItem::action(tr("打开收藏面板", "Open Favorites Panel"), ShowFavoritesPanel),
                MenuItem::action(
                    tr("搜索历史与收藏…", "Search History and Favorites…"),
                    SearchHistoryAndFavorites,
                ),
                MenuItem::action(tr("仅搜索历史…", "Search History Only…"), SearchHistoryOnly),
                MenuItem::action(
                    tr("仅搜索收藏…", "Search Favorites Only…"),
                    SearchFavoritesOnly,
                ),
                MenuItem::action(tr("便捷复制…", "Quick Copy…"), QuickCopy),
                MenuItem::action(tr("设置…", "Settings…"), OpenPreferences),
                MenuItem::separator(),
                MenuItem::action(tr("退出 EaClip", "Quit EaClip"), QuitEaClip),
            ],
        },
        edit_menu,
    ];
    if !feature::enabled() {
        cx.set_menus(menus);
        return;
    }
    menus.extend([
        Menu {
            name: tr("截图", "Capture").into(),
            items: vec![
                MenuItem::action(
                    tr("选区截图与标注", "Capture and Annotate Region"),
                    CaptureRegion,
                ),
                MenuItem::action(tr("框选即复制", "Select and Copy Image"), CopyRegion),
                MenuItem::action(tr("框选即贴图", "Select and Pin"), PinRegion),
                MenuItem::action(
                    tr("框选识别并复制", "Select and Copy Recognized Text"),
                    CopyRegionText,
                ),
                MenuItem::action(
                    tr("框选后直接保存", "Capture Region and Save"),
                    QuickSaveRegion,
                ),
                MenuItem::action(
                    tr("框选复制并快存", "Copy and Quick Save Region"),
                    CopyAndSaveRegion,
                ),
                MenuItem::action(tr("保存与输出…", "Save & Output…"), OpenOutputPage),
                MenuItem::action(
                    tr("设置快速保存目录…", "Choose Quick Save Folder…"),
                    QuickSaveFolder,
                ),
                MenuItem::action(
                    tr("跨屏截图与标注", "Capture Across Displays"),
                    CaptureDesktop,
                ),
                MenuItem::action(
                    tr("复制主屏幕截图", "Copy Main Display Screenshot"),
                    CopyMainDisplay,
                ),
                MenuItem::separator(),
                MenuItem::action(
                    tr("标注剪贴板图片", "Annotate Clipboard Image"),
                    AnnotateClipboard,
                ),
                MenuItem::action(
                    tr("标注选中图片", "Annotate Selected Image"),
                    AnnotateSelected,
                ),
                MenuItem::action(tr("打开图片标注…", "Open Image…"), AnnotateFile),
                MenuItem::action(
                    tr(
                        "识别选中图片中的表格…",
                        "Recognize Table in Selected Image…",
                    ),
                    ReadSelectedTable,
                ),
                MenuItem::action(tr("本地图库", "Local Gallery"), OpenLibraryPage),
                MenuItem::action(
                    tr(
                        "用选中图片拼图或制作 GIF…",
                        "Combine Selected Images or Create GIF…",
                    ),
                    ComposeSelection,
                ),
                MenuItem::action(
                    tr("拼图与 GIF…", "Combine Images or Create GIF…"),
                    ComposeImages,
                ),
                MenuItem::action(tr("本地图片转 PDF…", "Local Images to PDF…"), ImagesToPdf),
                MenuItem::action(
                    tr("调整本地图片大小与格式…", "Resize and Convert Local Image…"),
                    AdjustImage,
                ),
                MenuItem::separator(),
                MenuItem::action(
                    tr("录制当前屏幕…", "Record Current Display…"),
                    StartRecording,
                ),
                MenuItem::action(
                    tr("暂停或继续录屏", "Pause or Resume Recording"),
                    ToggleRecordingPause,
                ),
                MenuItem::action(tr("停止录屏", "Stop Recording"), StopRecording),
                MenuItem::action(tr("录屏设置…", "Recording Settings…"), OpenRecordingPage),
            ],
        },
        Menu {
            name: tr("贴图", "Pins").into(),
            items: vec![
                MenuItem::action(tr("贴出剪贴板内容", "Pin Clipboard"), PinClipboard),
                MenuItem::action(tr("贴出选中内容", "Pin Selected Item"), PinSelected),
                MenuItem::action(tr("管理贴图", "Manage Pins"), OpenPinsPage),
                MenuItem::action(
                    tr("恢复最近关闭的贴图", "Reopen Last Closed Pin"),
                    ReopenLastPin,
                ),
                MenuItem::action(
                    tr("清除最近关闭记录", "Clear Recently Closed Pins"),
                    ClearLastPin,
                ),
                MenuItem::separator(),
                MenuItem::action(tr("隐藏所有贴图", "Hide All Pins"), HidePins),
                MenuItem::action(tr("显示所有贴图", "Show All Pins"), ShowPins),
                MenuItem::action(tr("恢复位置并解锁", "Restore and Unlock Pins"), RestorePins),
                MenuItem::separator(),
                MenuItem::action(tr("保存当前贴图…", "Save Current Pins…"), SavePinSession),
                MenuItem::action(
                    tr("启动时恢复贴图…", "Restore Pins at Startup…"),
                    ConfigurePinResume,
                ),
                MenuItem::action(
                    tr("恢复已保存的贴图", "Restore Saved Pins"),
                    RestorePinSession,
                ),
                MenuItem::action(
                    tr("清除已保存的贴图…", "Clear Saved Pins…"),
                    ClearPinSession,
                ),
                MenuItem::separator(),
                MenuItem::action(tr("关闭所有贴图…", "Close All Pins…"), ClosePins),
            ],
        },
    ]);
    cx.set_menus(menus);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_capture_feature_only_detaches_local_capture_bindings() {
        let keys = [
            KeyBinding::new("cmd-q", QuitEaClip, None),
            KeyBinding::new("cmd-shift-s", CaptureRegion, None),
            KeyBinding::new("cmd-shift-f", SearchHistoryAndFavorites, None),
            KeyBinding::new("cmd-shift-p", PinClipboard, None),
            KeyBinding::new("cmd-,", OpenPreferences, None),
        ];
        let kept: Vec<_> = keys.iter().filter(|key| !is_capture_binding(key)).collect();
        assert_eq!(kept.len(), 3);
        assert!(kept[0].action().partial_eq(&QuitEaClip));
        assert!(kept[1].action().partial_eq(&SearchHistoryAndFavorites));
        assert!(kept[2].action().partial_eq(&OpenPreferences));
    }
}
