//! 普通触发与额外截图组合都以 Windows 虚拟键检查冲突。
//! 只在真实宿主启动时接通，预览与独立工作进程不访问用户的触发配置。
use cliphost_core::{global_hotkey, i18n::tr, HostState};
use rustshot::embedded_triggers::{self, HostBinding};
use serde_json::Value;
use std::sync::Arc;

fn keyboard(label: String, chord: &str) -> Option<HostBinding> {
    let (mods, key) = global_hotkey::try_to_native(chord)?;
    Some(HostBinding::keyboard(label, mods.native_flags(), key))
}

pub fn install(host: &Arc<HostState>) {
    host.set_fusion_shortcut_validator(validate);
    let snapshot = Arc::downgrade(host);
    let recorder = snapshot.clone();
    embedded_triggers::install(
        move || {
            let Some(host) = snapshot.upgrade() else {
                return Vec::new();
            };
            let (rows, wheel) = host.fusion_shortcut_reservations();
            let mut bindings: Vec<_> = rows
                .into_iter()
                .filter_map(|(label, chord)| keyboard(label, &chord))
                .collect();
            bindings.extend(HostBinding::mouse_wheel(
                tr("便捷粘贴", "Quick paste").into(),
                &wheel,
            ));
            bindings
        },
        move |hwnd| {
            let host = recorder.upgrade()?;
            Some(Box::new(host.begin_shortcut_recording(hwnd)))
        },
    );
}

fn candidate(key: &str, value: &Value) -> Option<HostBinding> {
    match key {
        "MouseWheelTrigger" => HostBinding::mouse_wheel(String::new(), value.as_str()?),
        "UseWinVShortcut" if value == true => keyboard(String::new(), global_hotkey::WIN_V_CHORD),
        _ => {
            global_hotkey::shortcut(key)?;
            keyboard(String::new(), value.as_str()?)
        }
    }
}

pub(crate) fn validate(key: &str, value: &Value) -> Result<(), String> {
    let Some(label) =
        candidate(key, value).and_then(|binding| embedded_triggers::conflict(&binding))
    else {
        return Ok(());
    };
    if key == "MouseWheelTrigger" {
        return Err(cliphost_core::trf!(
            "侧键已用于「{}」，请先在「更多组合」中修改。",
            "Side button is assigned to {}. Change it under Extra bindings first.",
            label
        ));
    }
    let chord = value.as_str().unwrap_or(global_hotkey::WIN_V_CHORD);
    Err(cliphost_core::trf!(
        "{} 已分配给截图操作「{}」，请换一个组合键。",
        "{} is assigned to the capture action {}. Try another combination.",
        global_hotkey::format_display(chord).replace('+', " + "),
        label
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_enabled_input_bindings_reserve_keys() {
        assert!(candidate("MouseWheelTrigger", &json!("x1")).is_some());
        assert!(candidate("MouseWheelTrigger", &json!("")).is_none());
        assert!(candidate("UseWinVShortcut", &json!(true)).is_some());
        assert!(candidate("UseWinVShortcut", &json!(false)).is_none());
        assert!(candidate("HotkeyCapture", &json!("Alt+F4")).is_some());
        assert!(candidate("HotkeyCapture", &json!("")).is_none());
        assert!(candidate("unrelated", &json!("Alt+F4")).is_none());
    }
}
