//! Project only commands supported by the non-activating Mac panel. Never
//! rewrite an unsupported Windows key just because another setting was saved.
use super::QuickPasteConfig;
use crate::{
    global_hotkey::{normalize, try_to_native, DEFAULT_QUICK_PASTE},
    i18n::tr,
    quick_paste::{QuickPasteKeys, QUICK_PASTE_KEY_FIELDS as ALL},
};
use serde_json::Value;

const INDEX: [usize; 6] = [2, 4, 5, 6, 0, 1];
pub const FIELDS: [&str; 6] = [ALL[2], ALL[4], ALL[5], ALL[6], ALL[0], ALL[1]];

pub fn default_for_field(field: &str) -> Option<&'static str> {
    // Windows D1/D2 are permanent numeric selectors on Mac. Only an explicit
    // nonnumeric assignment may arm an extra operation during a gesture.
    if field == ALL[0] || field == ALL[1] {
        Some("")
    } else {
        QuickPasteKeys::default_for_field(field)
    }
}

fn supported(index: usize, vk: u32) -> bool {
    matches!(vk, 0x41..=0x5a | 0x70..=0x83) // ANSI letters, F1..F20
        || matches!((index, vk), (5, 0x26) | (6, 0x28))
}

pub fn configured(cfg: &QuickPasteConfig) -> QuickPasteKeys {
    let mut keys = cfg.action_keys.clone();
    keys.paste_enter.clear();
    // Keep the delete checkbox as an independent safety interlock.
    if !cfg.enable_fifo_shortcut {
        keys.fifo.clear();
    }
    // A corrupt legacy mapping must not let a formerly hidden key take over
    // Delete, queue or navigation. Repair conflicts one assignment at a time.
    for i in 0..2 {
        let original = cfg.action_keys.values();
        let vk = try_to_native(original[i]).map(|(_, vk)| vk);
        if vk.is_some() && original[2..].iter().any(|key| {
            try_to_native(key).map(|(_, other)| other) == vk
        }) {
            keys.set_field(ALL[i], "");
        }
    }
    let resolved = keys.resolved(0xc0); // Option-grave
    for index in INDEX {
        if !supported(index, resolved[index]) {
            keys.set_field(ALL[index], "");
        }
    }
    keys
}

pub(super) fn unavailable(cfg: &QuickPasteConfig, keys: &QuickPasteKeys, index: usize) -> bool {
    (index != 4 || cfg.enable_fifo_shortcut)
        && !(index < 2 && Some(cfg.action_keys.values()[index]) == QuickPasteKeys::default_for_field(ALL[index]))
        && !cfg.action_keys.values()[index].is_empty()
        && keys.values()[index].is_empty()
}

/// The native boundary carries six single-key VKs, never user strings.
/// Arrow slots use their permanent bindings, disabled slots use zero.
pub fn codes(cfg: &QuickPasteConfig) -> [u8; 6] {
    let keys = configured(cfg);
    INDEX.map(|i| try_to_native(keys.values()[i]).map_or(0, |(_, vk)| vk as u8))
}

/// Validate the same six-field draft before both queuing and persisting it.
/// The reset is scoped to these slots. It cannot re-enable deletion.
pub fn apply_edit(cfg: &mut QuickPasteConfig, values: &Value, windows_trigger: &str) -> Result<(), String> {
    let reset = values.get("ResetQuickPasteKeys").and_then(Value::as_bool) == Some(true);
    let mut pending = configured(cfg);
    // A Mac reset need not overwrite an incompatible saved Windows number.
    // Deliberately clearing the field, by contrast, always persists the edit.
    let touched = INDEX.map(|i| {
        let saved = cfg.action_keys.values()[i];
        values.get(ALL[i]).is_some() || (reset && (i >= 2
            || (!saved.contains('+') && try_to_native(saved).is_some_and(|(_, vk)| supported(i, vk)))))
    });
    if !touched.contains(&true) {
        return Ok(());
    }
    for (slot, key) in FIELDS.into_iter().enumerate() {
        if !touched[slot] {
            continue;
        }
        let value = match values.get(key) {
            Some(raw) => raw.as_str().ok_or_else(|| tr("操作键必须是单键。", "Choose a single key.").to_string())?,
            None => default_for_field(key).unwrap(),
        };
        pending.set_field(key, value);
    }
    pending.validate(DEFAULT_QUICK_PASTE)?;
    let resolved = pending.resolved(0xc0);
    let trigger = try_to_native(windows_trigger).map(|(_, vk)| vk);
    let hidden = try_to_native(&cfg.action_keys.paste_enter).map(|(_, vk)| vk);
    let mut next = cfg.clone();
    for (slot, i) in INDEX.into_iter().enumerate() {
        if !touched[slot] {
            continue;
        }
        if resolved[i] != 0 && !supported(i, resolved[i]) {
            return Err(tr(
                "请录入 A–Z 或 F1–F20 单键。数字、方向键和 Esc 保留用于选择与取消。",
                "Record a single A–Z or F1–F20 key. Digits, arrows and Escape are reserved for selection and cancellation.",
            ).into());
        }
        // Only check the slots being written. A legacy duplicate elsewhere
        // must not make the settings page impossible to repair one key at a time.
        if resolved[i] != 0 && (trigger == Some(resolved[i]) || hidden == Some(resolved[i])) {
            let key = normalize(pending.values()[i]);
            return Err(format!("{key} {}", tr(
                "与已保存的 Windows 触发键或操作键冲突，请换一个键。",
                "conflicts with a saved Windows trigger or action. Choose a different key.",
            )));
        }
        let value = normalize(pending.values()[i]);
        next.action_keys.set_field(ALL[i], &value);
        if i == 4 {
            next.enable_fifo_shortcut = !value.is_empty();
        }
    }
    let actual = next.action_keys.values();
    for (slot, i) in INDEX.into_iter().enumerate() {
        if touched[slot] && resolved[i] != 0 && INDEX.iter().any(|&j| {
            i != j && try_to_native(actual[j]).is_some_and(|(_, vk)| vk == resolved[i])
        }) {
            return Err(tr("与已保存的操作键重复，请换一个键。", "This key is already assigned to another saved action.").into());
        }
    }
    *cfg = next;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn apply(cfg: &mut QuickPasteConfig, values: &Value) -> Result<(), String> {
        apply_edit(cfg, values, DEFAULT_QUICK_PASTE)
    }

    #[test]
    fn macos_quick_keys_protect_hidden_windows_slots_and_allow_incremental_repairs() {
        let mut cfg = QuickPasteConfig::default();
        cfg.action_keys.primary = "A".into();
        cfg.action_keys.secondary = "F12".into();
        cfg.action_keys.paste_enter = "D".into();
        cfg.action_keys.fifo = "F12".into();
        let original = cfg.action_keys.clone();
        for values in [
            json!({"QuickPastePreviousKey":"a"}),
            json!({"QuickPasteNextKey":"F12"}),
            json!({"QuickPasteFifoKey":"D"}),
            json!({"ResetQuickPasteKeys":true}),
        ] {
            assert!(apply(&mut cfg, &values).is_err());
            assert_eq!(cfg.action_keys, original);
        }
        assert!(apply_edit(&mut cfg, &json!({"QuickPasteNextKey":"K"}), "Alt+K").is_err());
        apply(&mut cfg, &json!({"QuickPasteDeleteKey":"M"})).unwrap();
        apply(&mut cfg, &json!({"QuickPasteFifoKey":"B"})).unwrap();
        assert_eq!(codes(&cfg), [b'M', b'B', b'Q', 0x28, b'A', 0x7b]);
        assert!(cfg.action_keys.validate(DEFAULT_QUICK_PASTE).is_ok());
        assert_eq!(cfg.action_keys.primary, "A");
        assert_eq!(cfg.action_keys.secondary, "F12");
        assert_eq!(cfg.action_keys.paste_enter, "D");
        for hidden in ["D", "F", "Q"] {
            cfg.action_keys.paste_enter = hidden.into();
            assert!(apply(&mut cfg, &json!({"ResetQuickPasteKeys":true})).is_err());
            assert_eq!(codes(&cfg), [b'M', b'B', b'Q', 0x28, b'A', 0x7b]);
        }
    }

    #[test]
    fn macos_quick_keys_persist_only_compatible_visible_edits() {
        let mut cfg = QuickPasteConfig::default();
        assert_eq!(codes(&cfg), [b'D', b'F', b'Q', 0x28, 0, 0]);
        cfg.action_keys.primary = "F5".into();
        cfg.action_keys.secondary = "NumPad1".into();
        cfg.action_keys.paste_enter = "R".into();
        cfg.action_keys.delete = "D4".into();
        cfg.enable_delete_shortcut = false;
        cfg.enable_paste_enter_shortcut = false;
        cfg.enable_fifo_shortcut = false;
        assert_eq!(codes(&cfg), [0, 0, b'Q', 0x28, 0x74, 0]);
        apply(&mut cfg, &json!({"QuickPastePreviousKey":"a","QuickPasteNextKey":"F20"})).unwrap();
        assert_eq!(cfg.action_keys.delete, "D4");
        assert!(!cfg.enable_fifo_shortcut);
        apply(&mut cfg, &json!({"QuickPasteDeleteKey":"F1","QuickPasteFifoKey":"z"})).unwrap();
        let mut cfg: QuickPasteConfig = serde_json::from_value(serde_json::to_value(cfg).unwrap()).unwrap();
        assert_eq!(codes(&cfg), [0x70, b'Z', b'A', 0x83, 0x74, 0]);
        apply(&mut cfg, &json!({"QuickPasteFifoKey":"","QuickPastePreviousKey":"Up"})).unwrap();
        assert_eq!(codes(&cfg), [0x70, 0, 0x26, 0x83, 0x74, 0]);
        assert!(!cfg.enable_fifo_shortcut);
        apply(&mut cfg, &json!({"ResetQuickPasteKeys":true})).unwrap();
        assert_eq!(codes(&cfg), [b'D', b'F', b'Q', 0x28, 0, 0]);
        assert!(!cfg.enable_delete_shortcut && !cfg.enable_paste_enter_shortcut);
        assert!(cfg.action_keys.primary.is_empty());
        assert_eq!(cfg.action_keys.secondary, "NumPad1");
        assert_eq!(cfg.action_keys.paste_enter, "R");
    }

    #[test]
    fn macos_quick_keys_reject_reserved_and_duplicate_assignments_atomically() {
        let mut cfg = QuickPasteConfig::default();
        for key in ["D1", "0", "NumPad1", "Esc", "Ctrl+A", "Oem3", "Space", "F21", "Q", "Down", "F"] {
            assert!(apply(&mut cfg, &json!({"QuickPasteDeleteKey":key,"QuickPasteNextKey":"N"})).is_err(), "{key}");
            assert_eq!(cfg.action_keys, QuickPasteKeys::default());
        }
        apply(&mut cfg, &json!({"QuickPasteDeleteKey":"F","QuickPasteFifoKey":"D"})).unwrap();
        assert_eq!(codes(&cfg), [b'F', b'D', b'Q', 0x28, 0, 0]);
    }

    #[test]
    fn macos_quick_keys_primary_secondary_keep_digit_selection_and_allow_explicit_clear() {
        let mut cfg = QuickPasteConfig::default();
        assert_eq!(default_for_field(FIELDS[4]), Some(""));
        assert_eq!(default_for_field(FIELDS[5]), Some(""));
        assert_eq!(codes(&cfg), [b'D', b'F', b'Q', 0x28, 0, 0]);
        assert!(!unavailable(&cfg, &configured(&cfg), 0));
        cfg.action_keys.primary = "NumPad1".into();
        assert!(unavailable(&cfg, &configured(&cfg), 0));
        apply(&mut cfg, &json!({"ResetQuickPasteKeys":true})).unwrap();
        assert_eq!(cfg.action_keys.primary, "NumPad1");
        assert_eq!(cfg.action_keys.secondary, "D2");
        for bad in ["1", "D2", "Q", "d", "F", "E", "Up", "Ctrl+Z", "F21", "P"] {
            assert!(apply(&mut cfg, &json!({"QuickPastePrimaryKey":bad, "QuickPasteSecondaryKey":"P"})).is_err());
            assert_eq!(cfg.action_keys.primary, "NumPad1");
            assert_eq!(cfg.action_keys.secondary, "D2");
        }
        apply(&mut cfg, &json!({"QuickPastePrimaryKey":"X", "QuickPasteSecondaryKey":"F20"})).unwrap();
        assert_eq!(codes(&cfg), [b'D', b'F', b'Q', 0x28, b'X', 0x83]);
        apply(&mut cfg, &json!({"QuickPastePrimaryKey":"F20", "QuickPasteSecondaryKey":"X"})).unwrap();
        assert_eq!(codes(&cfg), [b'D', b'F', b'Q', 0x28, 0x83, b'X']);
        apply(&mut cfg, &json!({"QuickPastePrimaryKey":"", "QuickPasteSecondaryKey":""})).unwrap();
        assert_eq!(codes(&cfg), [b'D', b'F', b'Q', 0x28, 0, 0]);
        assert!(cfg.action_keys.primary.is_empty() && cfg.action_keys.secondary.is_empty());
        assert_eq!(cfg.action_keys.paste_enter, "E");
        // Reset must not reveal a duplicate otherwise hidden by the first key.
        cfg.action_keys.primary = "X".into();
        cfg.action_keys.secondary = "X".into();
        apply(&mut cfg, &json!({"ResetQuickPasteKeys":true})).unwrap();
        assert_eq!(codes(&cfg), [b'D', b'F', b'Q', 0x28, 0, 0]);
    }
}
