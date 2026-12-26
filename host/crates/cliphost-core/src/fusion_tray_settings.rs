//! 托盘仅控制入口显隐，不重写键位或重启输入监听。
use super::HostState;
use crate::{
    global_hotkey::{Command, SHORTCUTS},
    i18n::tr,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path, sync::Arc};

const FILE: &str = "FusionTray.json";

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct FusionTraySettings {
    #[serde(default)]
    hidden_actions: BTreeSet<String>,
    #[serde(flatten)]
    other: serde_json::Map<String, serde_json::Value>,
    #[serde(skip)]
    read_error: Option<String>,
}

/// Both settings rows and dispatched actions resolve to the same stable ID.
/// Non-action menu items such as Exit must never be removed by this file.
fn action_id(key: &str) -> Option<&'static str> {
    SHORTCUTS.iter().find_map(|shortcut| {
        let id = match shortcut.command {
            Command::Capture { action, .. } => action,
            Command::Clipboard => "clipboard",
            Command::Favorites => "favorites",
            Command::SuperMenu => "super-menu",
            Command::WinV | Command::QuickPaste => return None,
        };
        (shortcut.key == key || id == key).then_some(id)
    })
}

impl FusionTraySettings {
    pub(super) fn load(configs: &Path) -> Self {
        // A damaged menu preference should neither prevent startup nor be overwritten.
        crate::config_compat::load(&configs.join(FILE)).unwrap_or_else(|error| Self {
            read_error: Some(error),
            ..Self::default()
        })
    }

    pub fn visible(&self, key: &str) -> Option<bool> {
        action_id(key).map(|id| !self.hidden_actions.contains(id))
    }
}

impl HostState {
    pub fn fusion_tray_settings(&self) -> Arc<FusionTraySettings> {
        Arc::clone(&self.inner.lock().fusion_tray)
    }

    pub fn set_fusion_tray_action_visible(&self, key: &str, visible: bool) -> Result<(), String> {
        let id = action_id(key).ok_or_else(|| {
            tr("该动作没有托盘入口。", "No tray item for this action.").to_owned()
        })?;
        let _operation = self.settings_operation.lock();
        let (mut next, path) = {
            let inner = self.inner.lock();
            (inner.fusion_tray.clone(), inner.paths.configs.join(FILE))
        };
        if let Some(error) = &next.read_error {
            return Err(error.clone());
        }
        if next.visible(id) == Some(visible) {
            return Ok(());
        }
        let hidden = &mut Arc::make_mut(&mut next).hidden_actions;
        if visible {
            hidden.remove(id);
        } else {
            hidden.insert(id.to_owned());
        }
        crate::config_file::save(&path, next.as_ref())?;
        self.inner.lock().fusion_tray = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AppPaths;
    use std::fs;

    #[test]
    fn fusion_tray_config_round_trip_is_independent_of_bindings() {
        crate::clipboard::force_headless(true);
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_root(dir.path().join("data"));
        fs::create_dir_all(&paths.configs).unwrap();
        let keys = paths.configs.join("GlobalHotkeys.json");
        let bytes = br#"{"CaptureShortcuts":{"HotkeyCapture":"Ctrl+D1"}}"#;
        fs::write(&keys, bytes).unwrap();
        let host = HostState::open(paths.clone(), 28965).unwrap();
        let initial = host.fusion_tray_settings();
        assert_eq!(initial.visible("capture"), Some(true));
        for key in ["exit", "settings", "HotkeyQuickPaste", "UseWinVShortcut"] {
            assert_eq!(initial.visible(key), None);
            assert!(host.set_fusion_tray_action_visible(key, false).is_err());
        }
        assert!(!paths.configs.join(FILE).exists());
        host.set_fusion_tray_action_visible("HotkeyCapture", false)
            .unwrap();
        host.set_fusion_tray_action_visible("pin", false).unwrap();
        assert_eq!(initial.visible("capture"), Some(true));
        assert_eq!(host.fusion_tray_settings().visible("capture"), Some(false));
        assert_eq!(
            host.shortcut_status("HotkeyCapture").unwrap().chord,
            "Ctrl+D1"
        );
        drop(host);
        let host = HostState::open(paths.clone(), 28965).unwrap();
        assert_eq!(
            host.fusion_tray_settings().visible("HotkeyCapturePin"),
            Some(false)
        );
        host.set_fusion_tray_action_visible("capture", true)
            .unwrap();
        let prefs = FusionTraySettings::load(&paths.configs);
        assert_eq!(prefs.visible("HotkeyCapture"), Some(true));
        assert_eq!(prefs.visible("pin"), Some(false));
        assert_eq!(fs::read(keys).unwrap(), bytes);
    }

    #[test]
    fn fusion_tray_config_does_not_apply_failed_writes_or_replace_invalid_files() {
        crate::clipboard::force_headless(true);
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_root(dir.path().join("data"));
        let path = paths.configs.join(FILE);
        let host = HostState::open(paths.clone(), 28965).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(host.set_fusion_tray_action_visible("pin", false).is_err());
        assert_eq!(host.fusion_tray_settings().visible("pin"), Some(true));
        drop(host);
        fs::remove_dir(&path).unwrap();
        fs::write(&path, b"invalid").unwrap();
        let host = HostState::open(paths, 28965).unwrap();
        assert_eq!(host.fusion_tray_settings().visible("pin"), Some(true));
        assert!(host.set_fusion_tray_action_visible("pin", false).is_err());
        assert_eq!(fs::read(path).unwrap(), b"invalid");
    }
}
