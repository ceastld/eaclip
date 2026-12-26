//! 宿主和嵌入式触发器分别管理自己的生命周期，使用同一份虚拟键和前缀冲突规则。
use crate::{
    hotkey::{HotkeySpec, HotkeyTarget, ALT, CTRL, SHIFT, WIN},
    preferences::Preferences,
    quick_action_store::QuickActionStore,
    trigger::{triggers_conflict, Activation, Button, MouseButton, Trigger},
};
use std::sync::OnceLock;

pub(crate) type Reservation = Box<dyn Send + Sync>;
type Snapshot = Box<dyn Fn() -> Vec<HostBinding> + Send + Sync>;
type Record = Box<dyn Fn(isize) -> Option<Reservation> + Send + Sync>;
static HOST: OnceLock<(Snapshot, Record)> = OnceLock::new();

/// 紧贴输入时只暂停对方的监听。磁盘读取和冲突检测均由设置和注册路径执行。
pub fn install(
    snapshot: impl Fn() -> Vec<HostBinding> + Send + Sync + 'static,
    record: impl Fn(isize) -> Option<Box<dyn Send + Sync>> + Send + Sync + 'static,
) {
    let _ = HOST.set((Box::new(snapshot), Box::new(record)));
}

pub(crate) fn suspend_host(owner: isize) -> Option<Reservation> {
    HOST.get().and_then(|(_, record)| record(owner))
}

/// 录制框失焦、切页或销毁时通过 Drop 确保监听恢复。
pub struct Recording(usize);
impl Recording {
    pub fn begin(owner: isize) -> Option<Self> {
        if owner == 0 || HOST.get().is_none() {
            return None;
        }
        crate::ui::set_hotkey_recording(true, owner as usize);
        Some(Self(owner as usize))
    }
}
impl Drop for Recording {
    fn drop(&mut self) {
        crate::ui::set_hotkey_recording(false, self.0);
    }
}

enum Kind {
    Combo(HotkeySpec),
    Side(MouseButton),
}

pub struct HostBinding {
    label: String,
    kind: Kind,
}

impl HostBinding {
    /// 传入 Windows RegisterHotKey 的 MOD_* 位和 VK，不解析本地化按键名称。
    pub fn keyboard(label: String, flags: u32, key: u32) -> Self {
        let mut modifiers = 0;
        for (native, bit) in [(0x1, ALT), (0x2, CTRL), (0x4, SHIFT), (0x8, WIN)] {
            if flags & native != 0 {
                modifiers |= bit;
            }
        }
        Self {
            label,
            kind: Kind::Combo(HotkeySpec { modifiers, key }),
        }
    }

    pub fn mouse_wheel(label: String, prefix: &str) -> Option<Self> {
        let button = match prefix {
            "x1" => MouseButton::X1,
            "x2" => MouseButton::X2,
            _ => return None,
        };
        Some(Self {
            label,
            kind: Kind::Side(button),
        })
    }

    fn overlaps(&self, trigger: &Trigger) -> bool {
        match self.kind {
            Kind::Combo(combo) => triggers_conflict(&Trigger::Hotkey(combo), trigger),
            Kind::Side(side) => {
                let key = Button::Mouse(side);
                matches!(trigger, Trigger::Input(input) if input.held.contains(&key)
                    || input.activation == Activation::Press(key))
            }
        }
    }
}

fn host_bindings() -> Vec<HostBinding> {
    HOST.get()
        .map(|(snapshot, _)| snapshot())
        .unwrap_or_default()
}

pub(crate) fn host_conflict(bindings: &[(String, Trigger)]) -> Option<String> {
    let reserved = host_bindings();
    for (name, trigger) in bindings {
        if let Some(host) = reserved.iter().find(|entry| entry.overlaps(trigger)) {
            return Some(trf!(
                "「{}」的组合 {} 与「{}」冲突，请使用其他按键。",
                "{} ({}) conflicts with {}. Choose another shortcut.",
                name,
                trigger.label(),
                host.label
            ));
        }
    }
    None
}

/// 普通快捷键录入前，检查已保存的额外组合及启用中的快捷动作。
pub fn conflict(candidate: &HostBinding) -> Option<String> {
    // 设计预览和无头测试不建立宿主回调，也不读个人数据。
    HOST.get()?;
    let shortcuts = Preferences::embedded_shortcuts();
    for target in HotkeyTarget::ALL {
        if shortcuts
            .trigger_for(target)
            .is_some_and(|t| candidate.overlaps(&t))
        {
            return Some(target.label().to_owned());
        }
    }
    QuickActionStore::load()
        .actions
        .into_iter()
        .find(|action| {
            action.enabled
                && action
                    .hotkey
                    .is_some_and(|combo| candidate.overlaps(&Trigger::Hotkey(combo)))
        })
        .map(|action| action.label().to_owned())
}

/// 异常退出、旧版本或外部工具可能绕过编辑器写入重复项；只跳过本次注册，绝不改写这些键。
pub(crate) fn for_resident(mut profile: Preferences) -> Preferences {
    let host = host_bindings();
    for target in HotkeyTarget::ALL {
        if profile
            .trigger_for(target)
            .is_some_and(|trigger| host.iter().any(|entry| entry.overlaps(&trigger)))
        {
            profile.set_hotkey_mode(target, 4);
        }
    }
    profile
}

pub(crate) fn for_resident_actions(mut store: QuickActionStore) -> QuickActionStore {
    let host = host_bindings();
    for action in &mut store.actions {
        if action.hotkey.is_some_and(|combo| {
            host.iter()
                .any(|entry| entry.overlaps(&Trigger::Hotkey(combo)))
        }) {
            action.hotkey = None;
        }
    }
    store
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trigger::{InputTrigger, WheelDirection};

    #[test]
    fn host_keyboard_checks_native_modifiers_and_consumed_prefixes() {
        let binding = HostBinding::keyboard("host".into(), 0x4002, 0x41);
        assert!(binding.overlaps(&Trigger::Hotkey(HotkeySpec {
            modifiers: CTRL,
            key: 0x41
        })));
        assert!(!binding.overlaps(&Trigger::Hotkey(HotkeySpec {
            modifiers: ALT,
            key: 0x41
        })));
        let input = InputTrigger::new(
            vec![Button::Key(0x14)],
            Activation::Press(Button::Key(0x41)),
        )
        .unwrap();
        assert!(binding.overlaps(&Trigger::Input(input)));
    }

    #[test]
    fn host_side_button_is_reserved_across_wheel_directions() {
        let binding = HostBinding::mouse_wheel("host".into(), "x1").unwrap();
        for side in [MouseButton::X1, MouseButton::X2] {
            let input = InputTrigger::new(
                vec![Button::Mouse(side)],
                Activation::Wheel(WheelDirection::Down),
            )
            .unwrap();
            assert_eq!(
                binding.overlaps(&Trigger::Input(input)),
                side == MouseButton::X1
            );
        }
        assert!(HostBinding::mouse_wheel("host".into(), "none").is_none());
    }
}
