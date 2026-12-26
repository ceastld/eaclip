//! The editor, persistence, duplicate checks and Windows dispatcher share this catalog.
//! Its order is the registration priority. Existing shortcuts win over new actions.
use super::*;
use crate::{i18n::Text, settings_form::GlobalHotkeys};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Clipboard,
    Favorites,
    QuickPaste,
    WinV,
    SuperMenu,
    #[cfg(feature = "fusion")]
    Capture {
        id: i32,
        action: &'static str,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct Shortcut {
    pub key: &'static str,
    pub command: Command,
    pub label: Text,
    pub hint: Text,
}

impl Shortcut {
    pub fn native_id(&self) -> Option<i32> {
        Some(match self.command {
            Command::Clipboard => HOTKEY_ID_CLIP_TOGGLE,
            Command::Favorites => HOTKEY_ID_FAVOR_TOGGLE,
            Command::QuickPaste => return None, // Hold/release uses the low-level hook.
            Command::WinV => HOTKEY_ID_WIN_V,
            Command::SuperMenu => HOTKEY_ID_SUPER_MENU,
            #[cfg(feature = "fusion")]
            Command::Capture { id, .. } => id,
        })
    }

    pub fn default_chord(&self) -> &'static str {
        match self.command {
            Command::Clipboard => DEFAULT_CLIP_TOGGLE,
            Command::Favorites => DEFAULT_FAVOR_TOGGLE,
            Command::QuickPaste => DEFAULT_QUICK_PASTE,
            Command::SuperMenu => DEFAULT_SUPER_MENU,
            Command::WinV => "",
            #[cfg(feature = "fusion")]
            Command::Capture { .. } => "", // Do not compete with an installed capture utility.
        }
    }

    pub(crate) fn chord<'a>(&self, config: &'a GlobalHotkeys, win_v: bool) -> &'a str {
        match self.command {
            Command::Clipboard => &config.hotkey_show_clipboard,
            Command::Favorites => &config.hotkey_favor_toggle,
            Command::QuickPaste => &config.hotkey_quick_paste,
            Command::SuperMenu => &config.hotkey_super_menu,
            Command::WinV => {
                if win_v {
                    WIN_V_CHORD
                } else {
                    ""
                }
            }
            #[cfg(feature = "fusion")]
            Command::Capture { .. } => config
                .capture_shortcuts
                .get(self.key)
                .map(String::as_str)
                .unwrap_or_default(),
        }
    }

    pub(crate) fn apply(&self, config: &mut GlobalHotkeys, values: &Value) {
        let value = values.get(self.key).or_else(|| {
            if self.command == Command::Clipboard {
                values.get("HotkeyShowClipboard")
            } else {
                None
            }
        });
        let Some(chord) = value.and_then(Value::as_str) else {
            return;
        };
        let normalized = normalize(chord);
        // An unknown key in a future client must never clear a working shortcut.
        if !chord.trim().is_empty() && normalized.is_empty() {
            return;
        }
        match self.command {
            Command::Clipboard => config.hotkey_show_clipboard = normalized,
            Command::Favorites => config.hotkey_favor_toggle = normalized,
            Command::QuickPaste => config.hotkey_quick_paste = normalized,
            Command::SuperMenu => config.hotkey_super_menu = normalized,
            Command::WinV => {} // Special opt-in stored in ClipConfig.
            #[cfg(feature = "fusion")]
            Command::Capture { .. } => {
                config.capture_shortcuts.insert(self.key.into(), normalized);
            }
        }
    }
}

#[cfg(feature = "fusion")]
const fn capture(
    key: &'static str,
    id: i32,
    action: &'static str,
    label: Text,
    hint: Text,
) -> Shortcut {
    Shortcut {
        key,
        command: Command::Capture { id, action },
        label,
        hint,
    }
}

pub const SHORTCUTS: &[Shortcut] = &[
    Shortcut {
        key: "HotkeyClipToggle",
        command: Command::Clipboard,
        label: Text("剪贴板", "Clipboard"),
        hint: Text("显示或隐藏剪贴板窗口。", "Show or hide the clipboard window."),
    },
    Shortcut {
        key: "HotkeyFavorToggle",
        command: Command::Favorites,
        label: Text("收藏面板", "Favorites panel"),
        hint: Text("显示或隐藏收藏面板。", "Show or hide the favorites panel."),
    },
    Shortcut {
        key: "HotkeyQuickPaste",
        command: Command::QuickPaste,
        label: Text("便捷粘贴", "Quick paste"),
        hint: Text("按住预览，滚轮或方向键选择，松开粘贴。", "Hold to preview, choose with the wheel or arrow keys, then release to paste."),
    },
    Shortcut {
        key: "UseWinVShortcut",
        command: Command::WinV,
        label: Text("Win+V 打开剪贴板", "Open Clipboard with Win+V"),
        hint: Text("修改注册表，禁用 Windows 剪贴板历史并接管 Win+V。重启资源管理器后生效。", "Changes the registry to turn off Windows clipboard history and take over Win+V. Restart Explorer to apply."),
    },
    Shortcut {
        key: "HotkeySuperMenu",
        command: Command::SuperMenu,
        label: Text("超级菜单", "Super menu"),
        hint: Text("直接打开窗口、文件、收藏、书签、文本和剪贴板菜单。", "Open the menu for windows, files, favorites, bookmarks, text and clipboard."),
    },
    #[cfg(feature = "fusion")]
    capture("HotkeyCapture", 10, "capture", Text("区域截图", "Capture region"),
        Text("选择屏幕区域并标注、保存或复制。", "Select a region to annotate, save or copy.")),
    #[cfg(feature = "fusion")]
    capture("HotkeyCaptureFullscreen", 11, "fullscreen", Text("全屏截图", "Capture full screen"),
        Text("截取鼠标所在屏幕。", "Capture the screen under the pointer.")),
    #[cfg(feature = "fusion")]
    capture("HotkeyCaptureAllScreens", 12, "all-screens", Text("截取所有屏幕", "Capture all displays"),
        Text("一次截取所有显示器。", "Capture all monitors at once.")),
    #[cfg(feature = "fusion")]
    capture("HotkeyCaptureRecord", 13, "record", Text("屏幕录制", "Record screen"),
        Text("选择区域录屏。", "Select an area to record.")),
    #[cfg(feature = "fusion")]
    capture("HotkeyCaptureOcr", 14, "ocr", Text("识别并复制文字", "Recognize and copy text"),
        Text("选择屏幕区域，OCR 识别文字后复制到剪贴板。", "Select a region and copy its text to the clipboard with OCR.")),
    #[cfg(feature = "fusion")]
    capture("HotkeyCapturePin", 15, "pin", Text("剪贴板贴图", "Pin from clipboard"),
        Text("把剪贴板内容贴到屏幕上。", "Pin clipboard content to the screen.")),
    #[cfg(feature = "fusion")]
    capture("HotkeyCapturePins", 16, "pins", Text("贴图管理", "Manage pins"),
        Text("打开贴图工作区。", "Open the pin workspace.")),
    #[cfg(feature = "fusion")]
    capture("HotkeyCaptureHistory", 17, "history", Text("截图历史", "Capture history"),
        Text("查看之前的截图与录屏。", "Browse previous captures and recordings.")),
];

pub fn shortcut(key: &str) -> Option<&'static Shortcut> {
    SHORTCUTS.iter().find(|s| s.key == key)
}

pub(crate) fn command_for_id(id: i32) -> Option<Command> {
    SHORTCUTS
        .iter()
        .find(|s| s.native_id() == Some(id))
        .map(|s| s.command)
}

pub(crate) fn changes(
    old: &GlobalHotkeys,
    new: &GlobalHotkeys,
    previous_win_v: bool,
    win_v: bool,
    form_id: &str,
) -> Vec<String> {
    SHORTCUTS
        .iter()
        .filter(|s| {
            (matches!(form_id, "trigger" | "hotkeys")
                || (form_id == "quickPaste" && s.command == Command::QuickPaste))
                && normalize(s.chord(old, previous_win_v)) != normalize(s.chord(new, win_v))
        })
        .map(|s| s.key.to_string())
        .collect()
}

// Windows may send WM_HOTKEY instead of delivering an already assigned combination
// to the focused recorder. Forward only the command id to that editor. A dropped
// receipt ends interception automatically, even if the window was destroyed.
#[derive(Debug)]
pub struct Recording {
    hwnd: isize,
    pressed: std::sync::atomic::AtomicI32,
}

impl Recording {
    pub(crate) fn new(hwnd: isize) -> Self {
        Self {
            hwnd,
            pressed: Default::default(),
        }
    }

    pub(crate) fn active(&self, foreground: isize) -> bool {
        self.hwnd != 0 && self.hwnd == foreground
    }

    pub(crate) fn redirect(&self, foreground: isize, id: i32) -> bool {
        if !self.active(foreground) {
            return false;
        }
        self.pressed.store(id, std::sync::atomic::Ordering::Release);
        true
    }

    pub fn take_pressed(&self) -> Option<&'static Shortcut> {
        let id = self.pressed.swap(0, std::sync::atomic::Ordering::AcqRel);
        SHORTCUTS.iter().find(|s| s.native_id() == Some(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_form::apply_hotkeys;
    use std::collections::HashSet;

    #[test]
    fn shortcut_registry_keeps_unique_keys_windows_ids_and_stable_defaults() {
        let mut keys = HashSet::new();
        let mut ids = HashSet::new();
        let config = GlobalHotkeys::default();
        for entry in SHORTCUTS {
            assert!(keys.insert(entry.key));
            assert_eq!(entry.chord(&config, false), entry.default_chord());
            if let Some(id) = entry.native_id() {
                assert!(ids.insert(id));
                assert_eq!(command_for_id(id), Some(entry.command));
            } else {
                assert_eq!(entry.command, Command::QuickPaste);
            }
        }
        assert_eq!(command_for_id(0), None);
        assert_eq!(
            shortcut("HotkeyCapture").is_some(),
            cfg!(feature = "fusion")
        );
    }

    #[test]
    fn shortcut_recording_receives_only_the_foreground_editor_command_once() {
        let editor = Recording::new(123);
        assert!(!editor.redirect(456, HOTKEY_ID_SUPER_MENU));
        assert!(editor.take_pressed().is_none());
        assert!(editor.redirect(123, HOTKEY_ID_SUPER_MENU));
        assert_eq!(editor.take_pressed().unwrap().command, Command::SuperMenu);
        assert!(editor.take_pressed().is_none());
        assert!(!Recording::new(0).redirect(0, HOTKEY_ID_SUPER_MENU));
    }

    #[test]
    fn shortcut_edits_keep_unknown_keys_and_report_quick_paste_changes_in_either_form() {
        let old = GlobalHotkeys::default();
        let mut config = old.clone();
        apply_hotkeys(
            &mut config,
            &json!({"HotkeyClipToggle":"Ctrl+Unknown", "HotkeyQuickPaste":"Alt+F1"}),
        );
        assert_eq!(config.hotkey_show_clipboard, old.hotkey_show_clipboard);
        for form in ["trigger", "hotkeys", "quickPaste"] {
            assert_eq!(
                changes(&old, &config, false, false, form),
                ["HotkeyQuickPaste"]
            );
        }
        assert_eq!(normalize("Ctrl+PrtSc"), "Ctrl+PrintScreen");
        assert_eq!(normalize("Ctrl+["), "Ctrl+OemOpenBrackets");
    }

    #[cfg(feature = "fusion")]
    #[test]
    fn shortcut_capture_uses_native_nonrepeating_bindings_and_yields_to_existing_keys() {
        let mut config = GlobalHotkeys::default();
        let mut keys = HashSet::new();
        for entry in SHORTCUTS {
            if let Command::Capture { action, .. } = entry.command {
                assert!(keys.insert(action));
                assert!(crate::fusion::ACTIONS.contains(&action));
                assert!(entry.chord(&config, false).is_empty());
                apply_hotkeys(
                    &mut config,
                    &json!({(entry.key): format!("Ctrl+F{}", keys.len())}),
                );
            }
        }
        assert_eq!(keys.len(), 8);
        let all = plan_configured_bindings(&config, true, true);
        let windows = natives_to_register(&all);
        assert_eq!(windows.len(), 4 + keys.len());
        for entry in SHORTCUTS {
            if let Command::Capture { id, .. } = entry.command {
                assert!(windows.iter().any(|(native_id, flags, _)| {
                    *native_id == id && *flags == MOD_CONTROL | MOD_NOREPEAT
                }));
            }
        }
        for chord in [
            DEFAULT_CLIP_TOGGLE,
            DEFAULT_FAVOR_TOGGLE,
            DEFAULT_SUPER_MENU,
            "Alt+Oem3",
            WIN_V_CHORD,
            "Ctrl+F2",
        ] {
            apply_hotkeys(&mut config, &json!({"HotkeyCapture":chord}));
            let mut statuses = plan_configured_bindings(&config, true, true);
            // A collision within capture modes is resolved by the first command.
            let loser = if chord == "Ctrl+F2" {
                "HotkeyCaptureFullscreen"
            } else {
                "HotkeyCapture"
            };
            assert_eq!(
                statuses
                    .iter()
                    .find(|s| s.config_key == loser)
                    .unwrap()
                    .state,
                BindingState::Failed
            );
            assert!(statuses[..5]
                .iter()
                .all(|s| s.state == BindingState::Registered));
            let receipts = natives_to_register(&statuses)
                .into_iter()
                .map(|(id, _, _)| {
                    (
                        id,
                        if id == 13 {
                            ERROR_HOTKEY_ALREADY_REGISTERED
                        } else {
                            0
                        },
                    )
                })
                .collect::<Vec<_>>();
            apply_win32_results(&mut statuses, &receipts);
            assert_eq!(
                statuses
                    .iter()
                    .find(|s| s.config_key == "HotkeyCaptureRecord")
                    .unwrap()
                    .state,
                BindingState::Failed
            );
        }
    }
}
