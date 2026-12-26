//! 嵌入宿主的额外绑定只保存动作与组合，独立版的默认项、服务密文和其它偏好不会进入此文件。
use super::*;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Bindings {
    bindings: BTreeMap<String, serde_json::Value>,
}

pub(super) fn path() -> PathBuf {
    data_dir().join("embedded-shortcuts.json")
}

fn file(path: &Path) -> JsonFile<'_, Bindings> {
    JsonFile {
        path,
        max_bytes: MAX_FILE_BYTES,
        schema_version: 1,
        legacy: |_| Bindings::default(),
    }
}

impl Bindings {
    fn apply(&self, profile: &mut Preferences) {
        for target in HotkeyTarget::ALL {
            let binding = self
                .bindings
                .get(target.id())
                .cloned()
                .map(CommandHotkey::from_value)
                .unwrap_or_default();
            profile.set_hotkey_mode(target, binding.mode);
            profile.set_custom_hotkey(target, binding.custom);
            profile.set_input_trigger(target, binding.input);
        }
    }

    fn set(&mut self, target: HotkeyTarget, source: &Preferences) {
        // 将历史预设转换为等效的 VK 组合，避免无意沿用独立版的默认值。
        let binding = CommandHotkey {
            mode: match source.trigger_for(target) {
                Some(Trigger::Hotkey(_)) => 3,
                Some(Trigger::Input(_)) => 6,
                None => 4,
            },
            custom: source
                .hotkey_spec_for(target)
                .unwrap_or_else(|| source.custom_hotkey_for(target)),
            input: source.custom_input_trigger_for(target).clone(),
        };
        self.bindings.insert(target.id().into(), binding.value());
    }
}

pub(super) fn load(mut profile: Preferences, path: &Path) -> Preferences {
    let bindings = file(path)
        .load()
        .unwrap_or_else(|error| {
            crate::config_recovery::report_read_failure(path, &error);
            None
        })
        .unwrap_or_default();
    bindings.apply(&mut profile);
    profile
}

pub(super) fn change(
    source: &Preferences,
    target: HotkeyTarget,
    path: &Path,
) -> Result<Preferences> {
    let json = file(path);
    let _lock = json.lock()?;
    let mut bindings = json.read_locked()?.unwrap_or_default();
    bindings.set(target, source);
    let mut next = source.clone();
    bindings.apply(&mut next);
    next.validate()?;
    json.write_locked(&bindings)?;
    Ok(next)
}

pub(super) fn revert(
    expected: &Preferences,
    previous: &Preferences,
    targets: &[HotkeyTarget],
    path: &Path,
) -> Result<()> {
    let json = file(path);
    let _lock = json.lock()?;
    let mut bindings = json.read_locked()?.unwrap_or_default();
    let mut current = expected.clone();
    bindings.apply(&mut current);
    let mut changed = false;
    for &target in targets {
        if current.hotkey_matches(target, expected) {
            bindings.set(target, previous);
            changed = true;
        }
    }
    if changed {
        bindings.apply(&mut current);
        current.validate()?;
        json.write_locked(&bindings)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn embedded_shortcuts_are_independent_of_shared_settings_and_stale_rollbacks() {
        let dir = crate::config_json::TestDir::new("embedded-bindings");
        let path = dir.join("embedded-shortcuts.json");
        let shared = dir.join("settings.json");
        let default = Preferences::default();
        let initial = load(default.clone(), &path);
        assert!(HotkeyTarget::ALL
            .into_iter()
            .all(|target| initial.trigger_for(target).is_none()));
        let target = HotkeyTarget::Capture;
        let bind = |key| {
            initial.with_hotkey_change(
                target,
                3,
                Some(HotkeySpec {
                    key,
                    modifiers: CTRL,
                }),
            )
        };
        let mut changed = change(&bind(0x51), target, &path).unwrap();
        changed.history = !default.history;
        changed.save_shared_at(&shared, true).unwrap();
        let original = Preferences::load_at(&shared);
        assert_ne!(original.history, default.history);
        assert_eq!(original.trigger_for(target), default.trigger_for(target));
        assert_eq!(
            load(original, &path).trigger_for(target),
            changed.trigger_for(target)
        );
        let newer = change(&bind(0x52), target, &path).unwrap();
        revert(&changed, &initial, &[target], &path).unwrap();
        assert_eq!(
            load(default.clone(), &path).trigger_for(target),
            newer.trigger_for(target)
        );
        revert(&newer, &initial, &[target], &path).unwrap();
        assert!(load(default, &path).trigger_for(target).is_none());
    }
}
