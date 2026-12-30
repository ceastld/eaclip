//! Capture is optional independently of clipboard data and key assignments.
use super::HostState;
use crate::i18n::tr;
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
};

const FILE: &str = "FeatureSettings.json";

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Features {
    capture_enabled: bool,
}

impl Default for Features {
    fn default() -> Self {
        Self {
            capture_enabled: true,
        }
    }
}

type Switch = dyn Fn(bool, &dyn Fn() -> Result<(), String>) -> Result<(), String> + Send + Sync;

pub(super) struct CaptureSettings {
    pub(super) enabled: AtomicBool,
    switch: OnceLock<Box<Switch>>,
    read_error: Option<String>,
}

impl CaptureSettings {
    pub(super) fn load(configs: &Path) -> Self {
        let settings = crate::config_compat::load::<Features>(&configs.join(FILE));
        Self {
            enabled: AtomicBool::new(settings.as_ref().map_or(true, |s| s.capture_enabled)),
            switch: OnceLock::new(),
            read_error: settings.err(),
        }
    }
}

impl HostState {
    /// The native service calls save after successful startup or while idle, before shutdown.
    /// Isolated hosts only persist the preference and recalculate their hotkey plan.
    pub fn install_capture_switch(&self, switch: Box<Switch>) -> Result<(), String> {
        self.capture_settings
            .switch
            .set(switch)
            .map_err(|_| tr("截图服务已连接。", "Capture service is already attached.").to_owned())
    }

    pub fn set_capture_enabled(&self, enabled: bool) -> Result<(), String> {
        let _operation = self.settings_operation.lock();
        if enabled == self.capture_enabled() {
            return Ok(());
        }
        let settings = &self.capture_settings;
        if let Some(error) = &settings.read_error {
            return Err(error.clone());
        }
        let path = self.inner.lock().paths.configs.join(FILE);
        let save = || {
            crate::config_file::save(
                &path,
                &Features {
                    capture_enabled: enabled,
                },
            )
        };
        if let Some(switch) = settings.switch.get() {
            switch(enabled, &save)?;
        } else {
            save()?;
        }
        settings.enabled.store(enabled, Ordering::Release);
        // The Mac menu owns its Carbon registrations on the AppKit thread.
        #[cfg(windows)]
        self.refresh_global_hotkeys();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AppPaths;
    use std::fs;

    #[cfg(windows)]
    #[test]
    fn capture_switch_restores_bindings_and_blocks_hidden_actions_across_restarts() {
        crate::clipboard::force_headless(true);
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_root(dir.path().join("data"));
        fs::create_dir_all(&paths.configs).unwrap();
        let features = paths.configs.join(FILE);
        fs::write(&features, br#"{"OtherFeature":false}"#).unwrap();
        let keys = paths.configs.join("GlobalHotkeys.json");
        let bytes = br#"{"CaptureShortcuts":{"HotkeyCapture":"Ctrl+D1"}}"#;
        fs::write(&keys, bytes).unwrap();
        let host = HostState::open(paths.clone(), 28965).unwrap();
        assert!(host.capture_enabled());
        assert_eq!(
            host.shortcut_status("HotkeyCapture").unwrap().chord,
            "Ctrl+D1"
        );
        let clipboard = host.shortcut_status("HotkeyClipToggle").unwrap().chord;
        host.set_capture_enabled(false).unwrap();
        assert!(!host.capture_enabled());
        assert!(host
            .shortcut_status("HotkeyCapture")
            .unwrap()
            .chord
            .is_empty());
        assert_eq!(
            host.shortcut_status("HotkeyClipToggle").unwrap().chord,
            clipboard
        );
        assert!(host.launch_fusion("history").is_err());
        assert!(host.launch_fusion_from_workspace("settings").is_err());
        assert!(host.prepare_fusion_capture(true).is_err());
        drop(host);
        let host = HostState::open(paths.clone(), 28965).unwrap();
        assert!(!host.capture_enabled());
        assert!(host
            .shortcut_status("HotkeyCapture")
            .unwrap()
            .chord
            .is_empty());
        host.set_capture_enabled(true).unwrap();
        assert_eq!(
            host.shortcut_status("HotkeyCapture").unwrap().chord,
            "Ctrl+D1"
        );
        assert_eq!(fs::read(keys).unwrap(), bytes);
        let data = crate::config_compat::read(&features).unwrap().unwrap();
        assert_eq!(data["OtherFeature"], false);
        assert!(CaptureSettings::load(&paths.configs)
            .enabled
            .load(Ordering::Acquire));
    }

    #[cfg(windows)]
    #[test]
    fn capture_switch_releases_shortcuts_for_clipboard_and_preserves_both_assignments() {
        crate::clipboard::force_headless(true);
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_root(dir.path().join("data"));
        let host = HostState::open(paths, 28965).unwrap();
        let update = |values| {
            host.settings_form_update(&serde_json::json!({
                "configId": "trigger", "values": values
            }))
        };
        update(serde_json::json!({"HotkeyCapture": "Ctrl+D1"})).unwrap();
        host.set_fusion_shortcut_validator(|key, _| Err(key.to_owned()));
        let changes = serde_json::json!({"HotkeyClipToggle": "Ctrl+D1", "MouseWheelTrigger": "x1"});
        assert!(update(changes.clone()).is_err());
        host.set_capture_enabled(false).unwrap();
        update(changes).unwrap();
        host.set_capture_enabled(true).unwrap();
        for key in ["HotkeyClipToggle", "HotkeyCapture"] {
            assert_eq!(host.shortcut_status(key).unwrap().chord, "Ctrl+D1");
        }
        let conflict = host.shortcut_status("HotkeyCapture").unwrap();
        assert_eq!(conflict.state, crate::global_hotkey::BindingState::Failed);
        assert!(conflict.message.contains("与其他命令重复"));
        assert!(update(serde_json::json!({"HotkeyClipToggle": "Ctrl+D2"})).is_err());
    }

    #[test]
    fn capture_switch_persists_without_touching_history_or_other_preferences() {
        crate::clipboard::force_headless(true);
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_root(dir.path().join("data"));
        fs::create_dir_all(&paths.configs).unwrap();
        let file = paths.configs.join(FILE);
        fs::write(&file, br#"{"KeepMe":"preserved"}"#).unwrap();
        let host = HostState::open(paths.clone(), 29065).unwrap();
        assert!(host.capture_enabled());
        let text = crate::ClipRecord::new_text("keep this", "fixture");
        host.store().lock().insert_clip(&text, true).unwrap();
        host.set_capture_enabled(false).unwrap();
        assert!(!host.capture_enabled());
        assert_eq!(host.store().lock().list_clips().unwrap()[0].id, text.id);
        drop(host);
        let host = HostState::open(paths.clone(), 29065).unwrap();
        assert!(!host.capture_enabled());
        assert_eq!(host.store().lock().list_clips().unwrap()[0].id, text.id);
        host.set_capture_enabled(true).unwrap();
        let saved = crate::config_compat::read(&file).unwrap().unwrap();
        assert_eq!(saved["KeepMe"], "preserved");
        assert_eq!(saved["CaptureEnabled"], true);
        assert!(CaptureSettings::load(&paths.configs)
            .enabled
            .load(Ordering::Acquire));
    }

    #[test]
    fn capture_switch_keeps_state_on_busy_service_or_failed_save() {
        crate::clipboard::force_headless(true);
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_data_root(dir.path().join("data"));
        let file = paths.configs.join(FILE);
        let host = HostState::open(paths.clone(), 28965).unwrap();
        host.install_capture_switch(Box::new(|_, _| Err("busy".into())))
            .unwrap();
        assert_eq!(host.set_capture_enabled(false).unwrap_err(), "busy");
        assert!(host.capture_enabled());
        assert!(!file.exists());
        drop(host);
        let host = HostState::open(paths.clone(), 28965).unwrap();
        fs::create_dir(&file).unwrap();
        assert!(host.set_capture_enabled(false).is_err());
        assert!(host.capture_enabled());
        drop(host);
        fs::remove_dir(&file).unwrap();
        fs::write(&file, b"invalid").unwrap();
        let host = HostState::open(paths, 28965).unwrap();
        assert!(host.set_capture_enabled(false).is_err());
        assert!(host.capture_enabled());
        assert_eq!(fs::read(file).unwrap(), b"invalid");
    }
}
