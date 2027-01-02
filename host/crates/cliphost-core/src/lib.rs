//! ClipHost Tauri domain. Isolated from C# `%LocalAppData%\BetterClip\`.

pub const NATIVE_ACCEPTANCE_BUILD: bool = cfg!(feature = "native-acceptance");
#[cfg(all(feature = "webdav-sync-dev", not(debug_assertions)))]
compile_error!("webdav-sync-dev is restricted to Debug development builds");
pub mod webdav_favorites;
#[cfg(feature = "native-acceptance")]
pub mod native_acceptance;

pub mod alinko;
#[cfg(windows)]
mod windows_dpapi;
pub mod bookmarks;
#[cfg(windows)]
mod browser_connector;
#[cfg(windows)]
mod browser_connector_install;
mod omnitrigger_bookmarks;
pub mod browser;
pub mod cf_html;
pub mod ceabox;
pub mod csharp_import;
mod csharp_import_assets;
mod csharp_import_configs;
mod csharp_import_document;
mod csharp_store_document;
mod config_compat;
mod store_connection;
pub mod clip_dedupe;
pub mod clip_filter;
pub mod clip_fuzzy;
pub mod content_links;
pub mod clipboard;
mod volatile_images;
mod file_history;
pub mod clipboard_sync;
#[cfg(feature = "private-sync")]
pub mod relay_sync;
pub mod device_sync;
mod clipboard_payload;
mod clipboard_text;
mod quicker_wire;
pub mod dto;
pub mod elevation;
pub mod extra_settings;
pub mod edge_hide;
mod edge_hide_monitor;
pub mod explorer;
pub mod reopen_history;
pub mod active_window;
pub mod favor_menu;
pub mod fa_vector;
pub mod fifo;
pub mod global_hotkey;
#[cfg(feature = "fusion")]
pub mod fusion;
pub mod file_dialog_locate;
pub mod file_dialog_pick;
mod color_dialog_pick;
pub mod screen_color_pick;
pub mod screen_edge;
mod native_owner_picker;
mod window_background_snapshot;
pub use window_background_snapshot::{BoundedWindowBackgroundSnapshot, WindowBackgroundSnapshot};
pub mod file_icon;
mod file_icon_cache;
pub mod file_menu;
pub mod file_browser;
pub mod file_menu_extract;
pub mod macos_file_preview;
pub mod macos_link;
pub mod hide_policy;
pub mod host_hit_test;
pub mod hooks;
pub mod host;
pub mod layout;
pub mod log_file;
pub mod retry_log;
pub mod im_rich;
pub mod i18n;
pub mod image_menu;
mod image_gif;
mod image_identity;
pub mod input_text;
pub mod input_target;
mod selection_capture;
mod config_file;
mod data_location;
pub mod lan;
pub mod lan_device;
#[cfg(windows)]
mod lan_key;
pub mod menu_api;
pub mod menu_sessions;
pub mod model;
pub mod ole_drag;
pub mod overlay_row_actions;
#[cfg(windows)]
pub mod quicker_drop;
pub mod panel;
mod pinyin_data;
pub mod pinyin;
pub mod paste;
pub mod pipe_rpc;
pub mod pin_overlay;
pub mod process_restart;
mod restart_handoff;
mod restart_environment;
#[cfg(windows)]
mod restart_shell;
pub mod quicker_steps;
pub mod paths;
pub mod quick_paste;
pub mod quicker_action;
mod quicker_rpc;
mod quicker_expression;
pub mod settings_form;
pub mod shell_file;
mod shell_open;
mod shell_reveal;
pub mod shell_path;
pub mod startup;
pub mod store;
pub mod storage_core;
pub mod storage_v2;
pub mod text_actions;
pub mod text_actions_ui;
#[path = "../../../shared/invocation.rs"]
pub mod invocation;
#[cfg(windows)]
#[path = "../../../shared/windows_path.rs"]
mod windows_path;
pub mod verb;
pub mod vv_tab;
pub mod win_v;
pub mod window_background;
pub mod window_chrome;
pub mod window_menu;
pub mod window_place;
pub mod window_state;
mod window_state_writer;
pub mod window_thumb;

pub use dto::*;
pub use clipboard::{force_headless, is_headless};
pub use host::{resolve_listen_port, ChromeCommand, ClipboardKeyboardMode, HostState, NativeContextMenuKey, NativeContextMenuKeyboardScope};
pub use model::*;
pub use paths::{AppPaths, HEALTH_SERVICE_ID, DEFAULT_API_PORT, DATA_ROOT_ENV, API_PORT_ENV};
pub use store::{AppStore, StoreError};
