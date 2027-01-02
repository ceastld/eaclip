//! Account favorites. Use the existing durable local collection as the offline
//! working copy. The acknowledged cloud snapshot and any unacknowledged request
//! are committed with the corresponding local projection.
use super::HostState;
use crate::{
    alinko::{Account, AccountState, Identity},
    store::AppStore,
    webdav_favorites::{self as portable, ApplyPlan, Limits},
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, time::Duration};
use tokio::sync::{watch, Notify};

#[path = "account_favorites/client.rs"]
mod client;
#[path = "account_favorites/events.rs"]
mod events;
#[path = "account_favorites/merge.rs"]
mod merge;
#[cfg(test)]
#[path = "account_favorites/tests.rs"]
pub(super) mod tests;
use client::{Client, Published};

const PREFERENCE: &str = "account-favorites:binding:v1";
const REPLICA: &str = "account-favorites:replica:v1";
const STORAGE: &str = "无法读写本机收藏同步状态。";
const CHANGED: &str = "账号或同步授权已变化。";
const INVALID: &str = "云端收藏数据不完整或版本不兼容。";

#[derive(Default)]
pub(super) struct Runtime {
    state: Mutex<Status>,
    // Reuse only the HTTPS transport. Credentials belong to a single job or launch.
    http: tokio::sync::OnceCell<reqwest::Client>,
    pub(super) changed: Notify,
    wake: Notify,
}

#[derive(Default)]
struct Status {
    preference: Option<Preference>,
    generation: u64,
    running: bool,
    error: String,
    last_sync: String,
    count: usize,
}

#[derive(Serialize, Deserialize)]
struct Preference {
    scope: String,
    enabled: bool,
}

impl Status {
    fn enabled(&self, scope: &str) -> bool {
        self.preference
            .as_ref()
            .is_some_and(|p| p.enabled && p.scope == scope)
    }
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u64,
    entries: BTreeMap<String, Value>,
    roots: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Commit {
    request_id: String,
    base_version: u64,
    upserts: BTreeMap<String, Value>,
    removes: Vec<String>,
    roots: Vec<String>,
}

impl Commit {
    fn between(remote: &Snapshot, merged: &Snapshot) -> Option<Self> {
        if remote.entries == merged.entries && remote.roots == merged.roots {
            return None;
        }
        Some(Self {
            base_version: remote.version,
            request_id: uuid::Uuid::new_v4().simple().to_string(),
            upserts: merged
                .entries
                .iter()
                .filter(|(key, value)| remote.entries.get(*key) != Some(*value))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            removes: remote
                .entries
                .keys()
                .filter(|k| !merged.entries.contains_key(*k))
                .cloned()
                .collect(),
            roots: merged.roots.clone(),
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Replica {
    scope: String,
    base: Snapshot,
    pending: Option<Commit>,
}

fn load_preference(db: &AppStore) -> Result<Option<Preference>, String> {
    db.kv_get(PREFERENCE)
        .map_err(|_| STORAGE)?
        .map(|s| serde_json::from_str(&s).map_err(|_| STORAGE.to_owned()))
        .transpose()
}

impl HostState {
    pub fn open_account_favorites_editor(&self) -> Result<(), String> {
        self.open_shell_target("https://alinko.cc/favorites")
    }

    pub fn account_favorites_status(&self) -> Value {
        let Some(account) = self.alinko() else {
            return Value::Null;
        };
        let current = account.subscribe();
        let state = current.borrow();
        let AccountState::SignedIn(id) = &*state else {
            return Value::Null;
        };
        let scope = id.storage_key();
        let status = self.account_favorites.state.lock();
        if status.preference.as_ref().is_some_and(|p| p.scope != scope) {
            return json!({"boundToOther":true});
        }
        json!({"enabled":status.enabled(&scope), "running":status.running,
            "lastSync":status.last_sync, "count":status.count, "error":status.error,
            "bound":status.preference.is_some(), "boundToOther":false})
    }

    pub fn account_favorites_command(&self, subject: &str, command: &str) -> Result<(), String> {
        let account = self.alinko().ok_or(CHANGED)?;
        let current = account.subscribe();
        let store = self.store();
        let db = store.try_lock().ok_or("本机收藏正在写入，请稍后重试。")?;
        let state = current.borrow();
        let AccountState::SignedIn(id) = &*state else {
            return Err(CHANGED.into());
        };
        if id.subject != subject || db.is_core_store() {
            return Err(CHANGED.into());
        }
        let scope = id.storage_key();
        let old = load_preference(&db)?;
        if old.as_ref().is_some_and(|p| p.scope != scope) {
            return Err("本机收藏已绑定其他账号。".into());
        }
        let enabled = match command {
            "enable" => true,
            "disable" if old.is_some() => false,
            "sync" if old.is_some_and(|p| p.enabled) => true,
            _ => return Err("请先开启云端收藏。".into()),
        };
        let preference = Preference { scope, enabled };
        let mut status = self.account_favorites.state.lock();
        if command != "sync" {
            let value = serde_json::to_string(&preference).map_err(|_| STORAGE)?;
            db.kv_set(PREFERENCE, &value).map_err(|_| STORAGE)?;
            status.generation = status.generation.wrapping_add(1);
        }
        status.preference = Some(preference);
        status.error.clear();
        self.account_favorites.wake.notify_one();
        Ok(())
    }

    pub async fn run_account_favorites(self, account: Account) {
        let runtime = &self.account_favorites;
        let store = self.store();
        let initial = runtime.clone();
        if tokio::task::spawn_blocking(move || {
            let db = store.lock();
            let mut status = initial.state.lock();
            match load_preference(&db) {
                Ok(preference) => status.preference = preference,
                Err(e) => status.error = e,
            }
        })
        .await
        .is_err()
        {
            return;
        }

        let (target, requested) = watch::channel(None);
        let (updates, notifications) = watch::channel(false);
        tokio::join!(
            self.sync_account_favorites(&account, target, notifications),
            events::listen(runtime, &account, requested, updates),
        );
    }

    async fn sync_account_favorites(
        &self,
        account: &Account,
        target: watch::Sender<Option<String>>,
        mut notifications: watch::Receiver<bool>,
    ) {
        let runtime = &self.account_favorites;
        let mut sessions = account.subscribe();
        let mut known_version = None;
        let mut audit = tokio::time::interval(Duration::from_secs(15 * 60));
        audit.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        audit.tick().await;
        loop {
            let current = sessions.borrow_and_update().clone();
            let desired = match &current {
                AccountState::SignedIn(id) if runtime.state.lock().enabled(&id.storage_key()) => {
                    Some(id.subject.clone())
                }
                _ => None,
            };
            target.send_if_modified(|previous| {
                if *previous == desired {
                    return false;
                }
                *previous = desired;
                true
            });
            let mut poll = false;
            if let AccountState::SignedIn(id) | AccountState::Offline(id) = current {
                let scope = id.storage_key();
                let generation = {
                    let mut status = runtime.state.lock();
                    if status.enabled(&scope) {
                        status.running = true;
                        Some(status.generation)
                    } else {
                        None
                    }
                };
                if let Some(generation) = generation {
                    poll = true;
                    let job = Job {
                        host: self.clone(),
                        scope,
                        generation,
                        sessions: sessions.clone(),
                    };
                    // A fresh grant may renew an offline session. Do not spin on
                    // the Connecting/Offline notifications produced by renewal.
                    let result = job.run(account, &id, known_version).await;
                    let same_user = matches!(&*sessions.borrow_and_update(),
                        AccountState::SignedIn(now) | AccountState::Offline(now) if now.subject == id.subject);
                    let mut status = runtime.state.lock();
                    status.running = false;
                    known_version = None;
                    if same_user && status.generation == generation {
                        match result {
                            Ok((version, count)) => {
                                known_version = Some(version);
                                if let Some(n) = count {
                                    status.count = n;
                                }
                                status.last_sync =
                                    chrono::Local::now().format("%m-%d %H:%M:%S").to_string();
                                status.error.clear();
                            }
                            Err(error) => status.error = error,
                        }
                    }
                }
            }
            let connected = *notifications.borrow();
            let retry_sync = !runtime.state.lock().error.is_empty();
            tokio::select! {
                changed = sessions.changed() => {
                    if changed.is_err() { return; }
                    known_version = None;
                }
                _ = runtime.wake.notified() => known_version = None,
                _ = runtime.changed.notified(), if poll => {
                    known_version = None;
                    tokio::time::sleep(Duration::from_millis(800)).await;
                }
                changed = notifications.changed() => {
                    if changed.is_err() { return; }
                }
                _ = tokio::time::sleep(Duration::from_secs(45)), if poll && (!connected || retry_sync) => {}
                // External writers and file replacements do not emit HostState events.
                _ = audit.tick(), if poll => known_version = None,
            }
        }
    }
}

#[derive(Clone)]
struct Job {
    host: HostState,
    scope: String,
    generation: u64,
    sessions: watch::Receiver<AccountState>,
}

impl Job {
    fn check(&self) -> Result<(), String> {
        let session = self.sessions.borrow();
        let state = self.host.account_favorites.state.lock();
        if state.generation != self.generation
            || !state.enabled(&self.scope)
            || !matches!(&*session, AccountState::SignedIn(id) if id.storage_key() == self.scope)
        {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    async fn run(
        &self,
        account: &Account,
        id: &Identity,
        known: Option<u64>,
    ) -> Result<(u64, Option<usize>), String> {
        let mut client = Client::for_account(&self.host.account_favorites, account, &id.subject)
            .await?
            .authorize()
            .await?;
        self.check()?;
        if let Some(version) = known {
            if client.version().await? == version {
                return Ok((version, None));
            }
        }
        self.sync(&mut client)
            .await
            .map(|(version, n)| (version, Some(n)))
    }

    async fn local<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&Job, &AppStore) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let job = self.clone();
        let store = self.host.store();
        tokio::task::spawn_blocking(move || {
            let db = store.lock();
            job.check()?;
            operation(&job, &db)
        })
        .await
        .map_err(|_| STORAGE)?
    }

    async fn sync(&self, client: &mut Client) -> Result<(u64, usize), String> {
        let mut replica = self
            .local(|job, db| {
                let state = match db.kv_get(REPLICA).map_err(|_| STORAGE)? {
                    Some(data) => serde_json::from_str::<Replica>(&data).map_err(|_| STORAGE)?,
                    None => Replica {
                        scope: job.scope.clone(),
                        base: Snapshot::default(),
                        pending: None,
                    },
                };
                if state.scope != job.scope {
                    return Err(CHANGED.into());
                }
                Ok(state)
            })
            .await?;
        // Replay an ambiguous result before computing any new changes. A
        // committed request may be followed by more edits on either computer.
        if replica.pending.is_some() {
            self.publish(client, &mut replica).await?;
        }
        for _ in 0..3 {
            self.check()?;
            let remote = if client.version().await? == replica.base.version {
                replica.base.clone()
            } else {
                client.read().await?
            };
            if remote.version < replica.base.version
                || (remote.version == replica.base.version && remote != replica.base)
            {
                return Err("云端收藏版本已回退或不一致，本机数据已保留。".into());
            }
            let paths = self.host.inner.lock().paths.clone();
            let host = self.host.clone();
            let current = self.clone();
            let bundle = tokio::task::spawn_blocking(move || {
                let _operation = host.settings_operation.lock();
                let (store, mut favor) = {
                    let inner = host.inner.lock();
                    (inner.store.clone(), inner.extras.favor.clone())
                };
                let db = store.lock();
                current.check()?;
                if db.document_recovery_status().map_err(|_| STORAGE)?["readOnly"] == true {
                    return Err("本机数据处于只读恢复状态，请先修复再同步。".to_string());
                }
                super::favorites_drag::recover_pending(&db, &paths, &mut favor)?;
                portable::export_favorites(&db, &paths, &Limits::account())
            })
            .await
            .map_err(|_| STORAGE)??;
            if !bundle.issues.is_empty() {
                return Err(format!(
                    "有 {} 处收藏引用或资源无法读取，请检查后重试。",
                    bundle.issues.len()
                ));
            }
            let local = Snapshot {
                entries: bundle.entries,
                roots: bundle.roots,
                version: replica.base.version,
            };
            let merged = merge::merge(&replica.base, &local, &remote)?;
            let change = Commit::between(&remote, &merged);
            let mut blobs = bundle.blobs;
            let needed = merged.resources()?;
            blobs.retain(|hash, _| needed.contains_key(hash));
            for (hash, len) in &needed {
                if !blobs.contains_key(hash) {
                    self.check()?;
                    blobs.insert(hash.clone(), client.download(hash, *len).await?);
                }
            }
            portable::validate_portable(&merged.entries, &merged.roots, &blobs, &Limits::account())
                .map_err(|_| "收藏目录关系或附件校验失败，已保留原数据。")?;
            if change.is_some() && !blobs.is_empty() {
                self.check()?;
                for hash in client
                    .missing(blobs.keys().map(String::as_str).collect())
                    .await?
                {
                    self.check()?;
                    client
                        .upload(&hash, blobs.get(&hash).ok_or(INVALID)?)
                        .await?;
                }
            }
            let updated = local.entries != merged.entries || local.roots != merged.roots;
            if !updated && change.is_none() && replica.base == remote {
                return Ok((remote.version, remote.entries.len()));
            }
            replica = Replica {
                scope: self.scope.clone(),
                base: remote,
                pending: change,
            };
            let receipt = serde_json::to_string(&replica).map_err(|_| STORAGE)?;
            if updated {
                let plan = ApplyPlan {
                    expected_revision: bundle.revision,
                    entries: merged.entries,
                    roots: merged.roots,
                    blobs,
                    receipt: Some((REPLICA.into(), receipt)),
                };
                let job = self.clone();
                tokio::task::spawn_blocking(move || job.apply(plan))
                    .await
                    .map_err(|_| STORAGE)??;
            } else {
                self.save(receipt).await?;
            }
            if self.publish(client, &mut replica).await? {
                return Ok((replica.base.version, replica.base.entries.len()));
            }
        }
        Err("其他设备正在更新云端收藏，稍后自动重试。".into())
    }

    fn apply(&self, plan: ApplyPlan) -> Result<(), String> {
        let _operation = self.host.settings_operation.lock();
        let paths = self.host.inner.lock().paths.clone();
        let store = self.host.store();
        {
            let db = store.lock();
            self.check()?;
            portable::apply_favorites_checked(&db, &paths, &plan, &Limits::account(), || {
                self.check()
            })?;
        }
        let favor = crate::config_compat::load(&paths.configs.join("FavorConfig.json"))?;
        self.host.inner.lock().extras.favor = favor;
        self.host
            .push_event("favoritesChanged", json!({"op":"reload"}));
        Ok(())
    }

    async fn save(&self, receipt: String) -> Result<(), String> {
        self.local(move |_, db| db.kv_set(REPLICA, &receipt).map_err(|_| STORAGE.into()))
            .await
    }

    async fn publish(&self, client: &mut Client, replica: &mut Replica) -> Result<bool, String> {
        let Some(request) = replica.pending.take() else {
            return Ok(true);
        };
        self.check()?;
        let result = client.commit(&request).await?;
        if let Published::Accepted(version) = result {
            replica.base.version = version;
            replica.base.roots = request.roots;
            replica.base.entries.extend(request.upserts);
            for key in request.removes {
                replica.base.entries.remove(&key);
            }
        }
        // Transport errors leave the exact request on disk. A definite
        // rejection permits rebuilding it from the current working copy.
        self.save(serde_json::to_string(&replica).map_err(|_| STORAGE)?)
            .await?;
        match result {
            Published::Stale => Ok(false),
            Published::Accepted(_) => Ok(true),
            Published::Rejected(reason) => Err(reason),
        }
    }
}

impl Snapshot {
    fn resources(&self) -> Result<BTreeMap<String, usize>, String> {
        let mut assets = BTreeMap::new();
        let mut total = 0;
        let limits = Limits::account();
        if self.entries.len() > limits.max_items {
            return Err("收藏超过 10000 项。".into());
        }
        for entry in self.entries.values() {
            for asset in entry["resources"].as_object().ok_or(INVALID)?.values() {
                let hash = asset["sha256"].as_str().ok_or(INVALID)?;
                let len = asset["byte_len"].as_u64().ok_or(INVALID)?;
                if hash.len() != 64
                    || !hash.bytes().all(|c| c.is_ascii_hexdigit())
                    || len > limits.max_file_bytes
                {
                    return Err(INVALID.into());
                }
                match assets.insert(hash.to_owned(), len as usize) {
                    None => total += len,
                    Some(old) if old != len as usize => return Err(INVALID.into()),
                    _ => {}
                }
                if total > limits.max_total_bytes {
                    return Err("收藏附件超过 256 MiB。".into());
                }
            }
        }
        Ok(assets)
    }
}
