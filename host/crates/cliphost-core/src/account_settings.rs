//! One opt-in binding per data root. GlobalConfig and ClipConfig remain the
//! working copy. The last acknowledged portable projection lives beside them.
use super::{persisted_clip_config, HostState};
use crate::{
    alinko::{self, Account, AccountState},
    config_file,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::{watch, Notify};

#[path = "account_settings/client.rs"]
mod client;
#[path = "account_settings/profile.rs"]
mod profile;
#[path = "account_settings/shortcuts.rs"]
mod shortcuts;
#[cfg(test)]
#[path = "account_settings/tests.rs"]
mod tests;
use profile::{Profile, INVALID};

const CHANGED: &str = "登录账号或设置同步授权已变化。";
const STORAGE: &str = "无法读写同步状态，已保留本机设置。";

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u64,
    settings: Option<Profile>,
}

impl Snapshot {
    fn validate(&self) -> Result<(), String> {
        if (self.version == 0) != self.settings.is_none() {
            return Err(INVALID.into());
        }
        if let Some(p) = &self.settings {
            p.validate()?
        }
        Ok(())
    }
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    scope: String,
    enabled: bool,
    base: Option<Snapshot>,
    previous: Option<Profile>,
    // Older confirmations explicitly excluded keyboard bindings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    keys: Option<shortcuts::State>,
}

#[derive(Default)]
struct Status {
    binding: Option<Binding>,
    generation: u64,
    running: bool,
    error: String,
    last_sync: String,
    unreadable: bool,
}

pub(super) struct Runtime {
    file: PathBuf,
    status: Mutex<Status>,
    pub(super) changed: Notify,
    wake: Notify,
}

impl Runtime {
    pub(super) fn load(root: &Path) -> Self {
        let file = root.join("account-settings.v1.json");
        let binding = crate::config_compat::read(&file).and_then(|value| {
            let Some(value) = value else { return Ok(None) };
            let binding: Binding = serde_json::from_value(value).map_err(|_| STORAGE)?;
            if let Some(base) = &binding.base {
                base.validate()?;
                if base.settings.is_none() {
                    return Err(STORAGE.into());
                }
            }
            if let Some(previous) = &binding.previous {
                previous.validate()?
            }
            Ok(Some(binding))
        });
        let status = match binding {
            Ok(binding) => Status {
                binding,
                ..Status::default()
            },
            Err(_) => Status {
                unreadable: true,
                error: STORAGE.into(),
                ..Status::default()
            },
        };
        Self {
            file,
            status: Mutex::new(status),
            changed: Notify::new(),
            wake: Notify::new(),
        }
    }
}

impl HostState {
    pub fn account_settings_status(&self) -> Value {
        let Some(account) = self.alinko() else {
            return Value::Null;
        };
        let sessions = account.subscribe();
        let AccountState::SignedIn(id) = &*sessions.borrow() else {
            return Value::Null;
        };
        let state = self.account_settings.status.lock();
        let binding = state.binding.as_ref();
        if binding.is_some_and(|b| b.scope != id.storage_key()) {
            return json!({"boundToOther":true});
        }
        json!({
            "bound": binding.is_some(), "enabled": binding.is_some_and(|b| b.enabled),
            "initialized":binding.is_some_and(|b| b.base.is_some()),
            "canRestore":binding.is_some_and(|b| b.previous.is_some()),
            "keysEnabled":binding.is_some_and(|b| b.keys.is_some()),
            "keyConflicts":binding.and_then(|b| b.keys.as_ref()).map(shortcuts::State::issues),
            "canRestoreKeys":binding.is_some_and(|b| b.keys.as_ref().is_some_and(|k| k.can_restore())),
            "running":state.running, "lastSync":state.last_sync, "error":state.error,
            "unreadable":state.unreadable
        })
    }

    pub fn account_settings_command(&self, subject: &str, command: &str) -> Result<(), String> {
        let account = self.alinko().ok_or(CHANGED)?;
        let sessions = account.subscribe();
        let _settings = self.settings_operation.lock();
        let AccountState::SignedIn(id) = &*sessions.borrow() else {
            return Err(CHANGED.into());
        };
        let runtime = &self.account_settings;
        let mut state = runtime.status.lock();
        if state.unreadable {
            return Err(STORAGE.into());
        }
        let scope = id.storage_key();
        if id.subject != subject || state.binding.as_ref().is_some_and(|b| b.scope != scope) {
            return Err(CHANGED.into());
        }
        let mut binding = state.binding.clone().unwrap_or(Binding {
            scope,
            enabled: false,
            base: None,
            previous: None,
            keys: cfg!(windows).then(shortcuts::State::default),
        });
        let mut restore = None;
        match command {
            "enable" => binding.enabled = true,
            "disable" if binding.enabled => binding.enabled = false,
            "sync" if binding.enabled => {}
            "enableKeys" if cfg!(windows) && binding.enabled && binding.keys.is_none() => {
                binding.keys = Some(shortcuts::State::default());
            }
            "restoreKeys" if cfg!(windows) && !binding.enabled => {
                shortcuts::restore(self, &mut binding)?;
            }
            "restore" if !binding.enabled => {
                restore = Some(binding.previous.take().ok_or(CHANGED)?);
            }
            _ => return Err(CHANGED.into()),
        }
        if command != "sync" {
            if command != "restoreKeys" {
                self.save_account_settings(&binding, restore.as_ref())?;
            }
            state.generation = state.generation.wrapping_add(1);
            state.binding = Some(binding);
        }
        state.error.clear();
        runtime.wake.notify_one();
        Ok(())
    }

    pub fn resolve_account_shortcut(
        &self,
        subject: &str,
        key: &str,
        retry: bool,
    ) -> Result<(), String> {
        let account = self.alinko().ok_or(CHANGED)?;
        let sessions = account.subscribe();
        let _settings = self.settings_operation.lock();
        let AccountState::SignedIn(id) = &*sessions.borrow() else {
            return Err(CHANGED.into());
        };
        let runtime = &self.account_settings;
        let mut state = runtime.status.lock();
        let mut binding = state.binding.clone().ok_or(CHANGED)?;
        if !cfg!(windows)
            || !binding.enabled
            || id.subject != subject
            || binding.scope != id.storage_key()
        {
            return Err(CHANGED.into());
        }
        binding.keys.as_mut().ok_or(CHANGED)?.resolve(key, retry)?;
        self.save_account_settings(&binding, None)?;
        state.binding = Some(binding);
        state.generation = state.generation.wrapping_add(1);
        runtime.wake.notify_one();
        Ok(())
    }

    fn portable_settings(&self) -> Result<Profile, String> {
        let inner = self.inner.lock();
        Profile::read(&inner.extras.global, &inner.config)
    }

    // Caller serializes with normal settings edits. Only publish in-memory
    // state after all writes (including the sync baseline) have succeeded.
    fn save_account_settings(
        &self,
        binding: &Binding,
        apply: Option<&Profile>,
    ) -> Result<(), String> {
        let file = &self.account_settings.file;
        let Some(profile) = apply else {
            return config_file::save(file, binding).map_err(|_| STORAGE.into());
        };
        let (configs, mut global, mut config) = {
            let inner = self.inner.lock();
            (
                inner.paths.configs.clone(),
                inner.extras.global.clone(),
                inner.config.clone(),
            )
        };
        profile.apply(&mut global, &mut config)?;
        config_file::save_values(&[
            (
                configs.join("GlobalConfig.json"),
                serde_json::to_value(&global).map_err(|_| STORAGE)?,
            ),
            (
                configs.join("ClipConfig.json"),
                persisted_clip_config(&config)?,
            ),
            (
                file.clone(),
                serde_json::to_value(binding).map_err(|_| STORAGE)?,
            ),
        ])
        .map_err(|_| STORAGE)?;
        let event = {
            let mut inner = self.inner.lock();
            config.clip_monitor_on = inner.config.clip_monitor_on;
            #[cfg(any(target_os = "macos", test))]
            inner.macos_config_changing(&config);
            inner.extras.global = global;
            inner.config = config;
            json!(&inner.config)
        };
        self.push_event("clipConfigChanged", event);
        for id in ["global", "clip"] {
            self.push_event("nativeSettingsChanged", json!({"configId":id}));
        }
        Ok(())
    }

    pub async fn run_account_settings(self, account: Account) {
        let runtime = &self.account_settings;
        let mut sessions = account.subscribe();
        let http = tokio::sync::OnceCell::new();
        loop {
            let current = sessions.borrow_and_update().clone();
            // Expired sessions may have failed renewal while offline. Request
            // renewal after a delay, but never transfer until SignedIn again.
            if let AccountState::Offline(id) = &current {
                let retry = runtime
                    .status
                    .lock()
                    .binding
                    .as_ref()
                    .is_some_and(|b| b.enabled && b.scope == id.storage_key());
                tokio::select! {
                    changed = sessions.changed() => if changed.is_err() { return },
                    _ = runtime.wake.notified() => {}
                    _ = tokio::time::sleep(Duration::from_secs(90)), if retry => {
                        let _ = account.authorization_for(&id.subject).await;
                    }
                }
                continue;
            }
            let job = Job::start(&self, &current, sessions.clone());
            let enabled = job.is_some();
            if let Some(job) = job {
                let generation = job.generation;
                let result = tokio::select! {
                    biased;
                    _ = runtime.wake.notified() => None,
                    _ = sessions.changed() => None,
                    result = job.sync(&account, &http) => Some(result),
                };
                let mut state = runtime.status.lock();
                state.running = false;
                let Some(result) = result else { continue };
                if generation != state.generation {
                    continue;
                }
                match result {
                    Ok(()) => {
                        state.error.clear();
                        state.last_sync = chrono::Local::now().format("%m-%d %H:%M:%S").to_string();
                    }
                    Err(e) => state.error = e,
                }
            }
            tokio::select! {
                changed = sessions.changed() => if changed.is_err() { return },
                _ = runtime.wake.notified() => {}
                _ = runtime.changed.notified(), if enabled => {
                    tokio::time::sleep(Duration::from_millis(800)).await;
                }
                _ = tokio::time::sleep(Duration::from_secs(90)), if enabled => {}
            }
        }
    }
}

struct Job {
    host: HostState,
    sessions: watch::Receiver<AccountState>,
    subject: String,
    generation: u64,
    base: Option<Snapshot>,
    keys: Option<shortcuts::State>,
}

impl Job {
    fn start(
        host: &HostState,
        current: &AccountState,
        sessions: watch::Receiver<AccountState>,
    ) -> Option<Self> {
        let AccountState::SignedIn(id) = current else {
            return None;
        };
        let mut state = host.account_settings.status.lock();
        let binding = state
            .binding
            .as_ref()
            .filter(|b| b.enabled && b.scope == id.storage_key())?;
        let base = binding.base.clone();
        let keys = if cfg!(windows) {
            binding.keys.clone()
        } else {
            None
        };
        state.running = true;
        Some(Self {
            host: host.clone(),
            sessions,
            subject: id.subject.clone(),
            generation: state.generation,
            base,
            keys,
        })
    }

    async fn sync(
        self,
        account: &Account,
        http: &tokio::sync::OnceCell<reqwest::Client>,
    ) -> Result<(), String> {
        let token = account
            .authorization_for(&self.subject)
            .await
            .map_err(|_| CHANGED)?;
        let client = client::Client {
            token,
            http: http
                .get_or_try_init(|| async {
                    alinko::http_client().map_err(|_| "无法连接云端设置。")
                })
                .await?
                .clone(),
            #[cfg(test)]
            origin: alinko::ISSUER.into(),
        };
        self.transfer(&client).await
    }

    async fn transfer(self, client: &client::Client) -> Result<(), String> {
        let local = self.host.portable_settings()?;
        let grant = client.authorize().await?;
        let snapshot = client.reconcile(&grant, self.base.as_ref(), &local).await?;
        let keys = match &self.keys {
            Some(base) => Some(base.reconcile(&self.host, client, &grant).await),
            None => None,
        };
        tokio::task::spawn_blocking(move || self.finish_all(&local, snapshot, keys))
            .await
            .map_err(|_| STORAGE)?
    }

    #[cfg(test)]
    fn finish(&self, local: &Profile, snapshot: Snapshot) -> Result<(), String> {
        self.finish_all(local, snapshot, None)
    }

    fn finish_all(
        &self,
        local: &Profile,
        snapshot: Snapshot,
        keys: Option<Result<shortcuts::Plan, String>>,
    ) -> Result<(), String> {
        let host = &self.host;
        let _settings = host.settings_operation.lock();
        let AccountState::SignedIn(id) = &*self.sessions.borrow() else {
            return Err(CHANGED.into());
        };
        let mut state = host.account_settings.status.lock();
        let mut binding = state.binding.clone().ok_or(CHANGED)?;
        if self.sessions.has_changed().unwrap_or(true)
            || !binding.enabled
            || binding.scope != id.storage_key()
            || id.subject != self.subject
            || state.generation != self.generation
            || binding.base != self.base
        {
            return Err(CHANGED.into());
        }
        let current = host.portable_settings()?;
        let remote = snapshot.settings.as_ref().ok_or(INVALID)?;
        let merged = remote.merge(Some(local), &current, true)?;
        if &merged != remote {
            host.account_settings.changed.notify_one();
        }
        let apply = (merged != current).then_some(&merged);
        if apply.is_some() {
            binding.previous = Some(current);
        }
        binding.base = Some(snapshot);
        if state.binding.as_ref() != Some(&binding) || apply.is_some() {
            host.save_account_settings(&binding, apply)?;
            state.binding = Some(binding.clone());
        }
        if let Some(plan) = keys {
            plan?.apply(host, &mut binding)?;
            state.binding = Some(binding);
        }
        Ok(())
    }
}
