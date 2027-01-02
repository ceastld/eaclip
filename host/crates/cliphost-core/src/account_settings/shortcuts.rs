//! Windows keyboard bindings have their own revision. Keep the cloud and
//! actually installed values separate: a rejected binding is not a local edit.
use super::{client::Client, Binding, HostState, CHANGED, STORAGE};
use crate::{
    config_file,
    global_hotkey::{self as hotkey, BindingState, BindingStatus},
    i18n::tr,
    quick_paste::{QuickPasteKeys, QUICK_PASTE_KEY_FIELDS as QUICK},
    settings_form::{self, GlobalHotkeys, QuickPasteConfig},
};
use reqwest::header::HeaderValue;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

type Keys = BTreeMap<String, String>;
const INVALID: &str = "云端快捷键版本或格式无效，已保留本机按键。";
const TRIGGER: &str = "HotkeyQuickPaste";

#[derive(Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct State {
    version: u64,
    cloud: Keys,
    local: Keys,
    conflicts: Keys,
    previous: Option<Keys>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u64,
    settings: Option<Keys>,
}

pub(super) struct Plan {
    state: State,
    incoming: Keys,
}

fn label(key: &str) -> &'static str {
    if let Some(entry) = hotkey::shortcut(key) {
        return entry.label.get();
    }
    let labels = [
        tr("主要操作", "Primary action"),
        tr("次要操作", "Secondary action"),
        tr("删除当前项", "Delete item"),
        tr("粘贴并回车", "Paste and Enter"),
        tr("顺序粘贴", "Sequential paste"),
        tr("上一项", "Previous item"),
        tr("下一项", "Next item"),
    ];
    QUICK
        .iter()
        .position(|k| *k == key)
        .map_or("", |i| labels[i])
}

fn valid(key: &str, chord: &str) -> bool {
    if chord != hotkey::normalize(chord) {
        return false;
    }
    if let Some(i) = QUICK.iter().position(|k| *k == key) {
        return QuickPasteKeys::key_vk(i, chord).is_ok();
    }
    if key == "UseWinVShortcut" || hotkey::shortcut(key).is_none() {
        return false;
    }
    if chord.is_empty() {
        return true;
    }
    if chord == hotkey::WIN_V_CHORD {
        return key == TRIGGER;
    }
    hotkey::try_to_native(chord)
        .is_some_and(|(mods, vk)| mods.native_flags() != 0 || matches!(vk, 0x70..=0x87 | 0x2C))
}

fn read(hotkeys: &GlobalHotkeys, qp: &QuickPasteConfig) -> Keys {
    let mut result = Keys::new();
    let actions = qp.effective_action_keys();
    for (key, raw) in hotkey::SHORTCUTS
        .iter()
        .map(|e| (e.key, e.chord(hotkeys, false)))
        .chain(QUICK.into_iter().zip(actions.values()))
    {
        let chord = hotkey::normalize(raw);
        if (raw.trim().is_empty() || !chord.is_empty()) && valid(key, &chord) {
            result.insert(key.into(), chord);
        }
    }
    result
}

fn local(host: &HostState) -> Keys {
    let inner = host.inner.lock();
    read(&inner.hotkeys, &inner.qp_config)
}

fn display(chord: Option<&String>) -> String {
    match chord {
        Some(c) if !c.is_empty() => hotkey::format_display(c),
        _ => tr("未设置", "Unbound").into(),
    }
}

impl State {
    pub(super) fn issues(&self) -> Vec<Value> {
        self.conflicts.iter().map(|(key,reason)| json!({
            "key":key,"label":label(key),"quick":QUICK.contains(&key.as_str()),
            "cloud":display(self.cloud.get(key)),"local":display(self.local.get(key)),"reason":reason
        })).collect()
    }

    pub(super) fn can_restore(&self) -> bool {
        self.previous.is_some()
    }

    pub(super) fn resolve(&mut self, key: &str, retry: bool) -> Result<(), String> {
        self.conflicts.remove(key).ok_or(CHANGED)?;
        // Forget just this action's local baseline to explicitly rejoin it.
        if retry {
            self.local.remove(key);
        }
        Ok(())
    }

    fn plan(&self, source: &Keys, version: u64, remote: &Keys) -> Plan {
        let mut state = self.clone();
        state.version = version;
        state.cloud = remote.clone();
        state.local = source.clone();
        let mut incoming = Keys::new();
        let mut outgoing = Keys::new();
        for (key, value) in source {
            let old = self.local.get(key);
            let cloud = remote.get(key);
            let edited = old.is_some_and(|s| s != value);
            let updated = cloud != self.cloud.get(key);
            if old == Some(value) && !updated && cloud.is_some() {
                continue;
            }
            state.conflicts.remove(key);
            match cloud {
                Some(other) if other == value => {}
                Some(_) if edited && updated => {
                    state.conflicts.insert(
                        key.clone(),
                        tr("两台电脑都改了这个按键。", "Edited on both computers.").into(),
                    );
                }
                Some(other) if !edited => {
                    incoming.insert(key.clone(), other.clone());
                }
                _ => {
                    outgoing.insert(key.clone(), value.clone());
                }
            }
        }
        // A concurrent edit of another action can occupy the proposed chord.
        prune(remote, &mut outgoing, &mut state.conflicts);
        state.cloud.extend(outgoing);
        Plan { state, incoming }
    }

    pub(super) async fn reconcile(
        &self,
        host: &HostState,
        client: &Client,
        grant: &HeaderValue,
    ) -> Result<Plan, String> {
        let source = local(host);
        for _ in 0..3 {
            let value = client
                .post("settings-keys-read", Some(grant), json!({}))
                .await?
                .ok_or(INVALID)?;
            let snapshot: Snapshot = serde_json::from_value(value).map_err(|_| INVALID)?;
            if snapshot.settings.is_none() != (snapshot.version == 0)
                || snapshot.version < self.version
            {
                return Err(INVALID.into());
            }
            let remote = snapshot.settings.unwrap_or_default();
            if snapshot.version == self.version && remote != self.cloud {
                return Err(INVALID.into());
            }
            // Builds without capture leave its cloud fields untouched.
            for (key, chord) in &remote {
                if !cfg!(feature = "fusion") && key.starts_with("HotkeyCapture") {
                    continue;
                }
                if !valid(key, chord) {
                    return Err(INVALID.into());
                }
            }
            let mut plan = self.plan(&source, snapshot.version, &remote);
            // Even an identical default on a newly joined computer may have
            // failed Windows registration. Retry on join or explicit retry.
            for status in &host.inner.lock().hotkey_statuses {
                let key = &status.config_key;
                if status.state == BindingState::Failed
                    && !self.local.contains_key(key)
                    && remote.get(key) == Some(&status.chord)
                    && source.get(key) == Some(&status.chord)
                {
                    plan.incoming.insert(key.clone(), status.chord.clone());
                }
            }
            if plan.state.cloud == remote {
                return Ok(plan);
            }
            let data = json!({"baseVersion":snapshot.version,"settings":plan.state.cloud});
            if let Some(ack) = client
                .post("settings-keys-commit", Some(grant), data)
                .await?
            {
                plan.state.version = snapshot.version.checked_add(1).ok_or(INVALID)?;
                if ack["version"].as_u64() != Some(plan.state.version) {
                    return Err(INVALID.into());
                }
                return Ok(plan);
            }
        }
        Err("其他设备正在修改快捷键，稍后将自动重试。".into())
    }
}

fn overlap(a: &str, x: &str, b: &str, y: &str) -> bool {
    if x.is_empty() || y.is_empty() {
        return false;
    }
    if QUICK.contains(&a) == QUICK.contains(&b) {
        return x == y;
    }
    if a != TRIGGER && b != TRIGGER {
        return false;
    }
    let vk = |c| hotkey::try_to_native(c).map(|(_, v)| v);
    vk(x) == vk(y)
}

// Check the whole proposed map, allowing swaps. Reject only a changed action,
// then recheck as its original chord can block another proposed change.
fn prune(base: &Keys, edits: &mut Keys, conflicts: &mut Keys) {
    loop {
        let mut proposed = base.clone();
        proposed.extend(edits.clone());
        let collision = edits.iter().find_map(|(key, chord)| {
            proposed
                .iter()
                .find(|(other, value)| {
                    *other != key
                        && (!edits.contains_key(*other) || *other < key)
                        && overlap(key, chord, other, value)
                })
                .map(|(other, _)| (key.clone(), label(other)))
        });
        let Some((key, other)) = collision else { break };
        edits.remove(&key);
        conflicts.insert(
            key,
            crate::trf!("与「{other}」冲突。", "Conflicts with {other}."),
        );
    }
}

impl Plan {
    pub(super) fn apply(mut self, host: &HostState, binding: &mut Binding) -> Result<(), String> {
        let current = local(host);
        // Changes made while waiting for the server belong to the next round.
        self.incoming
            .retain(|key, _| current.get(key) == self.state.local.get(key));
        if current != self.state.local {
            host.account_settings.changed.notify_one();
        }
        if binding.keys.as_ref() == Some(&self.state) && self.incoming.is_empty() {
            return Ok(());
        }
        binding.keys = Some(self.state);
        commit(host, binding, self.incoming, false)
    }
}

pub(super) fn restore(host: &HostState, binding: &mut Binding) -> Result<(), String> {
    let state = binding.keys.as_mut().ok_or(CHANGED)?;
    let mut edits = state.previous.take().ok_or(CHANGED)?;
    let current = local(host);
    edits.retain(|key, chord| current.get(key).is_some_and(|c| c != chord) && valid(key, chord));
    commit(host, binding, edits, true)
}

// Caller holds settings_operation. Trial registration uses the real listener,
// so a system conflict is discovered before saving a binding. Reinstall the
// original set on any failure, including a failed multi-file publish.
fn commit(
    host: &HostState,
    binding: &mut Binding,
    mut edits: Keys,
    restore: bool,
) -> Result<(), String> {
    let (configs, original, qp, win_v) = {
        let inner = host.inner.lock();
        (
            inner.paths.configs.clone(),
            inner.hotkeys.clone(),
            inner.qp_config.clone(),
            inner.config.use_win_v_shortcut,
        )
    };
    let current = read(&original, &qp);
    let mut conflicts = Keys::new();
    edits.retain(|key, chord| {
        if !valid(key, chord) {
            conflicts.insert(key.clone(), INVALID.into());
            return false;
        }
        if win_v && chord == hotkey::WIN_V_CHORD {
            conflicts.insert(
                key.clone(),
                tr(
                    "本机已启用系统 Win+V。",
                    "Win+V is reserved on this computer.",
                )
                .into(),
            );
            return false;
        }
        #[cfg(feature = "fusion")]
        if host.capture_enabled() && !chord.is_empty() && !QUICK.contains(&key.as_str()) {
            let check = host.inner.lock().fusion_shortcut_validator;
            if let Some(Err(reason)) = check.map(|f| f(key, &json!(chord))) {
                conflicts.insert(key.clone(), reason);
                return false;
            }
        }
        true
    });
    let mut registered = false;
    let result = (|| {
        let (hotkeys, qp, statuses) = loop {
            prune(&current, &mut edits, &mut conflicts);
            if restore && !conflicts.is_empty() {
                return Err(conflicts.values().next().unwrap().clone());
            }
            let mut hotkeys = original.clone();
            let mut qp = qp.clone();
            let values = json!(edits);
            settings_form::apply_hotkeys(&mut hotkeys, &values);
            settings_form::apply_quick_paste_keys(
                &mut qp,
                &values,
                &hotkeys.hotkey_quick_paste,
                hotkeys.hotkey_quick_paste != original.hotkey_quick_paste,
            )?;
            if edits.is_empty() {
                break (hotkeys, qp, Vec::new());
            }
            registered = true;
            let statuses = register(host, &hotkeys, win_v);
            if !reject_failed(&statuses, &mut edits, &mut conflicts) {
                break (hotkeys, qp, statuses);
            }
        };
        if !restore {
            let state = binding.keys.as_mut().ok_or(CHANGED)?;
            if edits
                .iter()
                .any(|(key, chord)| current.get(key) != Some(chord))
            {
                state.previous = Some(current);
            }
            state.local.extend(edits.clone());
            state.conflicts.extend(conflicts);
        }
        let mut files = if edits.is_empty() {
            Vec::new()
        } else {
            super::super::shortcut_config_files(&configs, &hotkeys, &qp)?
        };
        files.push((
            host.account_settings.file.clone(),
            serde_json::to_value(&binding).map_err(|_| STORAGE)?,
        ));
        config_file::save_values(&files).map_err(|_| STORAGE)?;
        if !edits.is_empty() {
            {
                let mut inner = host.inner.lock();
                inner.hotkeys = hotkeys.clone();
                inner.qp_config = qp;
            }
            host.install_global_hotkeys(&hotkeys, statuses);
            registered = false;
            for id in ["trigger", "quickPaste"] {
                host.push_event("nativeSettingsChanged", json!({"configId":id}));
            }
        }
        Ok(())
    })();
    if registered {
        host.refresh_global_hotkeys()
    }
    result
}

fn register(host: &HostState, hotkeys: &GlobalHotkeys, win_v: bool) -> Vec<BindingStatus> {
    #[cfg(test)]
    if crate::clipboard::is_headless() {
        return hotkey::plan_configured_bindings(hotkeys, win_v, true);
    }
    host.register_global_hotkeys(hotkeys, win_v)
}

fn reject_failed(statuses: &[BindingStatus], edits: &mut Keys, conflicts: &mut Keys) -> bool {
    let mut failed = false;
    for status in statuses {
        if status.state == BindingState::Failed && edits.remove(&status.config_key).is_some() {
            conflicts.insert(status.config_key.clone(), status.message.clone());
            failed = true;
        }
    }
    failed
}

#[cfg(test)]
mod tests {
    use super::*;
    const CLIP: &str = "HotkeyClipToggle";
    const FAVOR: &str = "HotkeyFavorToggle";
    const MENU: &str = "HotkeySuperMenu";

    fn keys(rows: &[(&str, &str)]) -> Keys {
        rows.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn only_known_actions_and_safe_canonical_keys_can_travel() {
        let mut hotkeys = GlobalHotkeys::default();
        let local = read(&hotkeys, &QuickPasteConfig::default());
        assert_eq!(local.len(), if cfg!(feature = "fusion") { 19 } else { 11 });
        assert!(!local.contains_key("UseWinVShortcut"));
        for chord in ["A", "Tab", "F25", "Ctrl+run.exe", "Win+V", "Alt+Ctrl+G"] {
            assert!(!valid(CLIP, chord), "{chord}");
        }
        for chord in ["", "PrintScreen", "F24", "Ctrl+Alt+Shift+Win+Oem3"] {
            assert!(valid(CLIP, chord));
        }
        assert!(valid(TRIGGER, "Win+V"));
        assert!(!valid("QuickPasteDeleteKey", "Up"));
        assert!(!valid("QuickPasteNextKey", "Ctrl+Q"));
        hotkeys.hotkey_super_menu = "unsupported-legacy-macro".into();
        assert!(!read(&hotkeys, &QuickPasteConfig::default()).contains_key(MENU));
    }

    #[test]
    fn registration_failure_retains_old_binding_and_blocks_only_dependent_edits() {
        let base = keys(&[(CLIP, "Ctrl+A"), (FAVOR, "Ctrl+B"), (MENU, "Ctrl+C")]);
        let mut edits = keys(&[(CLIP, "Ctrl+B"), (FAVOR, "Ctrl+A"), (MENU, "F10")]);
        let mut issues = Keys::new();
        prune(&base, &mut edits, &mut issues);
        assert_eq!(edits.len(), 3);
        let mut cfg = GlobalHotkeys::default();
        settings_form::apply_hotkeys(&mut cfg, &json!(edits));
        let mut statuses = hotkey::plan_configured_bindings(&cfg, false, true);
        hotkey::apply_win32_results(&mut statuses, &[(1, 1409), (2, 0), (4, 0)]);
        assert!(reject_failed(&statuses, &mut edits, &mut issues));
        prune(&base, &mut edits, &mut issues);
        assert!(issues.contains_key(CLIP) && issues.contains_key(FAVOR));
        assert_eq!(edits, keys(&[(MENU, "F10")]));
    }

    #[test]
    fn separate_baselines_prevent_republishing_a_local_fallback() {
        let local = keys(&[(CLIP, "Ctrl+A"), (FAVOR, "F8")]);
        let cloud = keys(&[(CLIP, "Ctrl+B"), (FAVOR, "F8")]);
        let mut state = State::default().plan(&local, 1, &cloud).state;
        state.conflicts.insert(CLIP.into(), "busy".into());
        let next = state.plan(&local, 1, &cloud);
        assert_eq!(next.state.cloud, cloud);
        assert!(next.incoming.is_empty());
        assert_eq!(next.state.issues().len(), 1);
        let mut retry = state.clone();
        retry.resolve(CLIP, true).unwrap();
        assert_eq!(retry.plan(&local, 1, &cloud).incoming[CLIP], "Ctrl+B");
        state.resolve(CLIP, false).unwrap();
        assert!(state.plan(&local, 1, &cloud).incoming.is_empty());
        let mut edited = local.clone();
        edited.insert(CLIP.into(), "F9".into());
        assert_eq!(state.plan(&edited, 1, &cloud).state.cloud[CLIP], "F9");
        let other = keys(&[(CLIP, "Ctrl+D"), (FAVOR, "F10")]);
        let plan = state.plan(&edited, 2, &other);
        assert_eq!(plan.incoming, keys(&[(FAVOR, "F10")]));
        assert!(plan.state.conflicts.contains_key(CLIP));
    }

    #[test]
    fn quick_actions_conflict_only_inside_the_overlay_or_with_its_trigger() {
        let base = keys(&[
            (TRIGGER, "Ctrl+K"),
            ("QuickPasteDeleteKey", "D"),
            ("QuickPasteFifoKey", "F"),
        ]);
        let mut edits = keys(&[
            (CLIP, "Ctrl+D"),
            ("QuickPasteDeleteKey", "K"),
            ("QuickPasteFifoKey", "D"),
        ]);
        let mut issues = Keys::new();
        prune(&base, &mut edits, &mut issues);
        assert_eq!(issues.len(), 2);
        assert_eq!(edits, keys(&[(CLIP, "Ctrl+D")]));
    }
}
