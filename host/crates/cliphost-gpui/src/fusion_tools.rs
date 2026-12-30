//! One ordered command list for the workspace and tray.
//! Keep these distinct from the existing actions on a selected clipboard image.

use cliphost_core::{
    global_hotkey::{format_display, Command, Shortcut, SHORTCUTS},
    i18n::Text,
};
use serde_json::Value;

#[derive(Clone, Copy)]
pub(crate) struct Tool {
    pub action: &'static str,
    pub icon: &'static str,
}

const fn tool(action: &'static str, icon: &'static str) -> Tool {
    Tool { action, icon }
}

pub(crate) const CAPTURE: Tool = tool("capture", "capture");

pub(crate) const TOOLS: [Tool; 9] = [
    CAPTURE,
    tool("fullscreen", "desktop"),
    tool("all-screens", "multi-screen"),
    tool("record", "record"),
    tool("ocr", "ocr"),
    tool("pin", "pin"),
    tool("pins", "pins"),
    tool("history", "image"),
    tool("settings", "gear"),
];

pub(crate) fn shortcut(statuses: &Value, binding: &str) -> Option<String> {
    let status = statuses
        .as_array()?
        .iter()
        .find(|item| item["configKey"] == binding)?;
    if status["state"] != "Registered" {
        return None;
    }
    let key = format_display(status["chord"].as_str()?);
    (!key.is_empty()).then_some(key)
}

impl Tool {
    fn binding(self) -> Option<&'static Shortcut> {
        SHORTCUTS.iter().find(|binding| {
            matches!(binding.command, Command::Capture { action, .. } if action == self.action)
        })
    }

    pub fn title(self) -> &'static str {
        if self.action == "history" {
            return Text("图库", "Library").get();
        }
        self.binding()
            .map_or(Text("截图设置", "Capture settings"), |b| b.label)
            .get()
    }

    fn resolve_shortcut(
        self,
        statuses: &Value,
        advanced: impl FnOnce() -> Option<String>,
    ) -> (Option<String>, &'static str) {
        if let Some(keys) = self.binding().and_then(|b| shortcut(statuses, b.key)) {
            (Some(keys), "trigger/capture")
        } else if let Some(keys) = advanced().filter(|keys| !keys.trim().is_empty()) {
            (Some(keys), "shot-hotkeys")
        } else {
            (None, "trigger/capture")
        }
    }

    pub fn shortcut_with_page(self, statuses: &Value) -> (Option<String>, &'static str) {
        self.resolve_shortcut(statuses, || {
            if cfg!(test) || cliphost_core::is_headless() {
                None
            } else {
                rustshot::embedded_resident::shortcut_label(self.action)
            }
        })
    }

    pub fn shortcut(self, statuses: &Value) -> Option<String> {
        self.shortcut_with_page(statuses).0
    }

    pub fn label(self, statuses: &Value, gap: &str) -> String {
        let title = self.title();
        match self.shortcut(statuses) {
            Some(keys) => format!("{title}{gap}{keys}"),
            None => title.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::{DesignTokens, TOKENS_JSON};
    use gpui::AssetSource;
    use serde_json::json;
    use std::collections::HashSet;

    #[test]
    fn all_tools_have_embedded_icons_and_distinct_actions() {
        let tokens = DesignTokens::from_json(TOKENS_JSON).unwrap();
        let mut seen = HashSet::new();
        for tool in TOOLS {
            assert!(seen.insert(tool.action));
            assert_eq!(tool.binding().is_some(), tool.action != "settings");
            let asset = &tokens.icons[tool.icon];
            assert!(crate::DesignAssets.load(asset).unwrap().is_some());
            assert!(!tool.title().is_empty());
        }
        assert_eq!(seen.len(), TOOLS.len());
        assert_eq!(
            TOOLS.map(|tool| tool.action),
            cliphost_core::fusion::ACTIONS
        );
        for binding in SHORTCUTS {
            if let Command::Capture { action, .. } = binding.command {
                assert!(seen.contains(action));
            }
        }
    }

    #[test]
    fn capture_badge_opens_the_editor_for_the_displayed_shortcut() {
        let mut status = json!([{
            "configKey": "HotkeyCapture", "state": "Registered", "chord": "Ctrl+Oem3"
        }]);
        let advanced = || Some("CapsLock + A".to_owned());
        assert_eq!(
            CAPTURE.resolve_shortcut(&status, advanced),
            (Some("Ctrl+`".to_owned()), "trigger/capture")
        );
        status[0]["state"] = json!("Failed");
        assert_eq!(
            CAPTURE.resolve_shortcut(&status, advanced),
            (advanced(), "shot-hotkeys")
        );
        assert_eq!(
            CAPTURE.shortcut_with_page(&Value::Null),
            (None, "trigger/capture")
        );
        assert_eq!(
            CAPTURE.resolve_shortcut(&status, || Some(" ".to_owned())),
            (None, "trigger/capture")
        );
    }

    #[test]
    fn shortcut_hints_only_advertise_registered_actions() {
        let mut status = json!([{
            "configKey": "HotkeyCapture", "state": "Registered", "chord": "Ctrl+Oem3"
        }]);
        assert_eq!(CAPTURE.shortcut(&status).as_deref(), Some("Ctrl+`"));
        status[0]["state"] = json!("Failed");
        assert_eq!(CAPTURE.label(&status, " "), CAPTURE.title());
        assert!(CAPTURE.shortcut(&Value::Null).is_none());
    }
}
