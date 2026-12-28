//! Alinko membership is an in-memory overlay on ClipLink. Manual pairing
//! credentials and the account's sync consent have independent lifetimes.
use super::HostState;
use crate::{
    alinko::{
        devices::{self, Directory, Member, Profile},
        Account, AccountState, Identity,
    },
    lan::{self, LanDiscoveredPeer, LanRuntime},
};
use chrono::Utc;
use serde_json::{json, Value};
use std::{collections::BTreeSet, sync::Arc, time::Duration};
use tokio::sync::Notify;

#[derive(Clone, Default)]
pub(crate) struct Links {
    pub preference: Option<bool>,
    pub scope: Option<String>,
    pub key: Option<String>,
    pub status: &'static str,
    pub sync: BTreeSet<String>,
    pub blocked: BTreeSet<String>,
    pub wake: Arc<Notify>,
    pub probe: Arc<Notify>,
    members: Vec<Arc<Member>>,
}

impl std::fmt::Debug for Links {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Links")
            .field("status", &self.status)
            .field("count", &self.members.len())
            .finish()
    }
}

impl Links {
    pub fn load(&mut self, value: &Value) {
        self.sync = serde_json::from_value(value["accountSync"].clone()).unwrap_or_default();
        self.blocked = serde_json::from_value(value["accountBlocked"].clone()).unwrap_or_default();
    }

    pub fn sync_allowed(&self) -> bool {
        self.scope.as_ref().is_some_and(|s| self.sync.contains(s))
    }

    pub fn has_device(&self, id: &str) -> bool {
        self.members.iter().any(|m| m.profile.id == id)
    }

    // Only peers holding the directional credential for this session can
    // confirm the account link. LAN discovery never publishes an account key.
    pub fn verified_key(&self, authorization: Option<&str>) -> Option<&str> {
        let token = authorization?.strip_prefix("Bearer ")?;
        let hash = lan::sha256_utf8_hex(token);
        self.members
            .iter()
            .find(|m| lan::fixed_time_eq_hex(&m.inbound, &hash) && !self.blocked(&m.profile.id))?;
        self.key.as_deref()
    }

    fn block_key(&self, id: &str) -> String {
        lan::sha256_utf8_hex(&format!(
            "{}\n{id}",
            self.scope.as_deref().unwrap_or_default()
        ))
    }

    fn blocked(&self, id: &str) -> bool {
        self.blocked.contains(&self.block_key(id))
    }

    pub fn apply(&mut self, params: &Value) -> Result<(), String> {
        for name in ["accountSyncEnabled", "accountBlock", "accountUnblock"] {
            let Some(value) = params.get(name) else {
                continue;
            };
            let scope = self.scope.as_ref().ok_or("请先登录 Alinko。")?;
            if name == "accountSyncEnabled" {
                if value.as_bool().ok_or("同步设置必须是开关。")? {
                    self.sync.insert(scope.clone());
                } else {
                    self.sync.remove(scope);
                }
            } else {
                let id = value
                    .as_str()
                    .filter(|id| self.has_device(id))
                    .ok_or("设备已下线。")?;
                let key = self.block_key(id);
                if name == "accountBlock" {
                    self.blocked.insert(key);
                } else {
                    self.blocked.remove(&key);
                }
            }
        }
        Ok(())
    }

    pub fn rows(&self, lan: &LanRuntime) -> Vec<Value> {
        self.members
            .iter()
            .map(|m| {
                let p = &m.profile;
                let peer = lan.discovered.get(&p.id);
                let connected = peer.is_some_and(|peer| {
                    peer.trusted()
                        && peer.certificate_fingerprint == p.fingerprint
                        && (peer.account_key.is_some()
                            || peer.last_seen_at_utc >= Utc::now() - lan::DISCOVERY_PEER_TTL)
                });
                json!({
                    "deviceId":p.id, "alias":p.alias, "deviceKind":p.kind,
                    "direct": connected, "blocked":self.blocked(&p.id),
                    "manual":peer.is_some_and(|peer| peer.paired && peer.account_key.is_none())
                })
            })
            .collect()
    }
}

fn direct(member: &Member, previous: Option<String>) -> Option<LanDiscoveredPeer> {
    let p = &member.profile;
    let mut addresses = p.addresses.clone();
    addresses.sort_by_key(|ip| previous.as_deref() != Some(&format!("https://{ip}:{}", p.port)));
    for ip in addresses {
        let Ok(info) = lan::https_get(
            &ip.to_string(),
            p.port,
            "/cliplink/v1/info",
            &p.fingerprint,
            &[("Authorization", &format!("Bearer {}", member.token))],
        ) else {
            continue;
        };
        if info["deviceId"] != p.id
            || info["certificateFingerprint"] != p.fingerprint
            || info["accountKey"] != member.key
        {
            continue;
        }
        return Some(LanDiscoveredPeer {
            account_key: Some(member.key.clone()),
            clipboard_transport: Default::default(),
            device_id: p.id.clone(),
            alias: p.alias.clone(),
            base_url: format!("https://{ip}:{}", p.port),
            certificate_fingerprint: p.fingerprint.clone(),
            last_seen_at_utc: Utc::now(),
            pairing_available: false,
            paired: true,
            online: true,
            token: Some(member.token.clone()),
            inbound_token_hash: Some(member.inbound.clone()),
            paired_certificate_fingerprint: Some(p.fingerprint.clone()),
            device_kind: p.kind,
        });
    }
    None
}

impl HostState {
    pub(super) fn refresh_account_sync(&self) {
        let runtime = &self.clipboard_sync.devices;
        {
            let lan = self.lan.lock();
            let mut state = runtime.state.lock();
            let next = lan
                .discovered
                .values()
                .filter(|p| {
                    lan.enabled
                        && lan.links.sync_allowed()
                        && p.account_key.is_some()
                        && p.trusted()
                })
                .map(|p| p.device_id.clone())
                .collect();
            if state.account_peers == next {
                return;
            }
            state.account_peers = next;
            state.generation = state.generation.wrapping_add(1);
            state.pending.clear();
            state.outgoing.clear();
            state.current_key = None;
        }
        self.device_sync_refresh_raw_capture();
        let _ = runtime.changes.send(());
        self.push_event("deviceSyncChanged", self.device_sync_status());
    }

    fn links_changed(&self) {
        self.refresh_account_sync();
        self.push_event(lan::PEERS_CHANGED_EVENT, json!({"reason":"account"}));
    }

    fn reset_links(&self, scope: Option<String>, status: &'static str) {
        {
            let mut lan = self.lan.lock();
            lan.discovered.retain(|_, p| p.account_key.is_none());
            lan.links.members.clear();
            lan.links.key = None;
            lan.links.scope = scope;
            lan.links.status = status;
            // Start discovery on a new installation. Never override a user's
            // explicit Off, or persist a login-triggered listener on logout.
            if lan.links.preference.is_none() {
                lan.enabled =
                    lan.links.scope.is_some() || lan.discovered.values().any(|p| p.paired);
            }
        }
        self.links_changed();
    }

    fn publish_members(&self, members: Vec<Member>) {
        {
            let mut lan = self.lan.lock();
            if !lan.enabled {
                return;
            }
            let mut ids = BTreeSet::new();
            let mut members: Vec<_> = members
                .into_iter()
                .filter(|m| ids.insert(m.profile.id.clone()))
                .map(Arc::new)
                .collect();
            members.sort_by(|a, b| a.profile.id.cmp(&b.profile.id));
            if lan.links.status == "online"
                && members.iter().map(|m| (&m.key, &m.profile)).eq(lan
                    .links
                    .members
                    .iter()
                    .map(|m| (&m.key, &m.profile)))
            {
                return;
            }
            lan.discovered.retain(|_, p| {
                p.account_key.as_ref().is_none_or(|key| {
                    members.iter().any(|m| {
                        m.key == *key
                            && m.profile.id == p.device_id
                            && m.profile.fingerprint == p.certificate_fingerprint
                    })
                })
            });
            lan.links.members = members;
            lan.links.status = "online";
            lan.links.probe.notify_one();
        }
        self.links_changed();
    }

    fn accept_probe(&self, m: &Arc<Member>, peer: Option<LanDiscoveredPeer>) {
        let id = &m.profile.id;
        let mut lan = self.lan.lock();
        if !lan.enabled
            || lan.links.blocked(id)
            || !lan.links.members.iter().any(|v| Arc::ptr_eq(v, m))
        {
            return;
        }
        let old = lan.discovered.get(id);
        if old.is_some_and(|p| p.paired && p.account_key.is_none()) {
            return;
        }
        let changed = if let Some(peer) = peer {
            let changed = old.is_none_or(|p| {
                p.account_key != peer.account_key
                    || p.base_url != peer.base_url
                    || p.alias != peer.alias
            });
            lan.discovered.insert(id.clone(), peer);
            changed
        } else if old.is_some_and(|p| p.account_key.is_some()) {
            lan.discovered.remove(id);
            true
        } else {
            false
        };
        drop(lan);
        if changed {
            self.links_changed()
        }
    }

    async fn probe_members(&self) {
        let signal = self.lan.lock().links.probe.clone();
        let mut interval = 25;
        loop {
            tokio::select! {
                _=signal.notified()=>{interval=3;},
                _=tokio::time::sleep(Duration::from_secs(interval))=>{interval=25;},
            }
            let members = self.lan.lock().links.members.clone();
            let mut probes = tokio::task::JoinSet::new();
            for m in members {
                let previous = {
                    let lan = self.lan.lock();
                    let old = lan.discovered.get(&m.profile.id);
                    if lan.links.blocked(&m.profile.id)
                        || old.is_some_and(|p| p.paired && p.account_key.is_none())
                    {
                        continue;
                    }
                    old.map(|p| p.base_url.clone())
                };
                while probes.len() >= 4 {
                    if let Some(Ok((m, peer))) = probes.join_next().await {
                        self.accept_probe(&m, peer);
                    }
                }
                probes.spawn_blocking(move || {
                    let peer = direct(&m, previous);
                    (m, peer)
                });
            }
            while let Some(Ok((m, peer))) = probes.join_next().await {
                self.accept_probe(&m, peer);
            }
        }
    }

    async fn discover_members(
        &self,
        account: &Account,
        identity: &Identity,
    ) -> Result<(), crate::alinko::Error> {
        let client = devices::client()?;
        let mut directory = Directory::new(identity.storage_key())?;
        self.lan.lock().links.key = Some(directory.key.clone());
        loop {
            let roster = directory.poll(&client, account, &identity.subject).await?;
            if !matches!(&*account.subscribe().borrow(), AccountState::SignedIn(id) if id.subject == identity.subject)
            {
                return Err(crate::alinko::Error::AccountChanged);
            }
            let mut local = Profile::local(&self.lan.lock());
            local.refresh_addresses();
            self.publish_members(directory.update(local, roster)?);
        }
    }

    pub async fn run_account_devices(self, account: Account) {
        // Login registration must also work with discovery and sync turned off.
        tokio::join!(
            crate::alinko::login_device::run(&account),
            self.run_discovery(&account)
        );
    }

    async fn run_discovery(&self, account: &Account) {
        let mut state = account.subscribe();
        let wake = self.lan.lock().links.wake.clone();
        let mut delay = 5;
        loop {
            let current = state.borrow_and_update().clone();
            let AccountState::SignedIn(identity) = current else {
                if self.lan.lock().links.scope.is_some() {
                    self.reset_links(None, "");
                }
                if state.changed().await.is_err() {
                    return;
                }
                continue;
            };
            let scope = identity.storage_key();
            self.reset_links(Some(scope.clone()), "connecting");
            if !self.lan.lock().enabled {
                self.reset_links(Some(scope), "disabled");
                tokio::select! {
                    _ = wake.notified() => {},
                    result = state.changed() => if result.is_err() { return },
                }
                continue;
            }
            let changed = async {
                while state.changed().await.is_ok() {
                    match &*state.borrow_and_update() {
                        AccountState::Connecting => continue,
                        AccountState::SignedIn(id) if id.subject == identity.subject => continue,
                        _ => break,
                    }
                }
            };
            tokio::select! {
                biased;
                _ = changed => {
                    if state.has_changed().is_err() {
                        self.reset_links(None, "");
                        return;
                    }
                    delay = 5;
                },
                _ = wake.notified() => { delay = 5; },
                _ = self.probe_members() => {},
                _ = self.discover_members(account, &identity) => {
                    if self.lan.lock().links.status == "online" { delay = 5; }
                    self.reset_links(Some(scope), "offline");
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(delay)) => {},
                        _ = state.changed() => {},
                        _ = wake.notified() => {},
                    }
                    delay = (delay * 2).min(180);
                },
            }
        }
    }
}

// Only compiled into isolated HTTP integration fixtures. Simulate the
// authenticated directory but exercise the real encryption, pinning and TLS.
#[cfg(feature = "test-support")]
impl HostState {
    pub fn link_account_loopback_for_test(&self, other: &Self) -> String {
        assert!(crate::is_headless());
        let mut a = Directory::new("fixture".into()).unwrap();
        let mut b = Directory::new("fixture".into()).unwrap();
        self.reset_links(Some("fixture".into()), "connecting");
        other.reset_links(Some("fixture".into()), "connecting");
        let local = Profile::local(&self.lan.lock());
        let remote = Profile::local(&other.lan.lock());
        self.lan.lock().links.key = Some(a.key.clone());
        other.lan.lock().links.key = Some(b.key.clone());
        assert!(a.exchange_for_test(local.clone(), &b).is_empty());
        let mut ba = b.exchange_for_test(remote, &a).pop().unwrap();
        let mut ab = a.exchange_for_test(local, &b).pop().unwrap();
        ab.profile.addresses = vec![std::net::Ipv4Addr::LOCALHOST];
        ba.profile.addresses = vec![std::net::Ipv4Addr::LOCALHOST];
        let token = ab.token.clone();
        self.publish_members(vec![ab]);
        other.publish_members(vec![ba]);
        for host in [self, other] {
            assert_eq!(host.lan_status()["accountDevices"][0]["direct"], false);
            let m = host.lan.lock().links.members[0].clone();
            host.accept_probe(&m, direct(&m, None));
            assert_eq!(host.lan_status()["accountDevices"][0]["direct"], true);
            host.lan.lock().persist_paired_peers().unwrap();
        }
        token
    }

    pub fn logout_devices_for_test(&self) {
        assert!(crate::is_headless());
        self.reset_links(None, "");
    }

    pub fn account_text_for_test(&self, id: &str, sequence: u32) -> Option<Value> {
        assert!(crate::is_headless());
        self.clipboard_sync
            .observe(
                sequence,
                &crate::clipboard::ClipboardSnapshot {
                    text: Some(format!("同账号直连 {sequence}")),
                    ..Default::default()
                },
            )
            .unwrap();
        let mut state = self.clipboard_sync.devices.state.lock();
        assert!(!state.durable.peers.contains_key(id));
        state.outgoing.remove(id).map(|job| json!(job.event))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;

    fn new_host() -> (tempfile::TempDir, HostState) {
        crate::clipboard::force_headless(true);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.tmp/account-device-tests");
        std::fs::create_dir_all(&root).unwrap();
        let dir = tempfile::tempdir_in(root).unwrap();
        let host = HostState::open(AppPaths::from_data_root(dir.path().into()), 28975).unwrap();
        (dir, host)
    }

    fn remote() -> Member {
        Member {
            key: "sample-session".into(),
            token: lan::create_token(),
            inbound: lan::sha256_utf8_hex(&lan::create_token()),
            profile: Profile {
                id: "second".into(),
                alias: "Sample".into(),
                fingerprint: "f".repeat(64),
                kind: crate::lan_device::DeviceKind::Laptop,
                port: 29999,
                addresses: vec![],
            },
        }
    }

    #[test]
    fn consent_disconnect_and_listener_preferences_survive_restart_per_account() {
        let (dir, host) = new_host();
        assert_eq!(host.lan_listener_port(), None);
        host.reset_links(Some("one".into()), "connecting");
        assert!(host.lan_listener_port().is_some());
        host.publish_members(vec![remote()]);
        assert!(!host.lan.lock().links.sync_allowed());
        assert!(host
            .lan_config_update(&json!({"accountSyncEnabled":true,"accountBlock":"missing"}))
            .is_err());
        assert!(!host.lan.lock().links.sync_allowed());
        host.lan_config_update(&json!({"accountSyncEnabled":true,"accountBlock":"second"}))
            .unwrap();
        host.reset_links(None, "");
        assert_eq!(host.lan_listener_port(), None);
        drop(host);

        let host = HostState::open(AppPaths::from_data_root(dir.path().into()), 28975).unwrap();
        assert_eq!(host.lan_listener_port(), None);
        for (scope, expected) in [("two", false), ("one", true)] {
            host.reset_links(Some(scope.into()), "connecting");
            host.publish_members(vec![remote()]);
            let status = host.lan_status();
            assert_eq!(status["accountSyncEnabled"], expected);
            assert_eq!(status["accountDevices"][0]["blocked"], expected);
            assert_eq!(status["accountDevices"][0]["direct"], false);
            assert_eq!(host.lan_peers(), json!([]));
        }
        host.lan_config_update(&json!({"accountUnblock":"second"}))
            .unwrap();
        assert!(!host.lan.lock().links.blocked("second"));
        host.lan_config_update(&json!({"enabled":false})).unwrap();
        host.reset_links(None, "");
        host.reset_links(Some("one".into()), "connecting");
        assert_eq!(host.lan_listener_port(), None);
    }

    #[test]
    fn account_discovery_logout_and_late_probes_preserve_manual_pairing() {
        let (_dir, host) = new_host();
        let pair = host
            .lan_accept_inbound_pair(&json!({
                "deviceId":"second","alias":"Manual","baseUrl":"https://127.0.0.1:29999",
                "certificateFingerprint":"f".repeat(64),"tokenForReceiver":lan::create_token(),
                "pairingCode":host.lan_refresh_code()["code"]
            }))
            .unwrap();
        let auth = format!("Bearer {}", pair["tokenForRequester"].as_str().unwrap());
        host.reset_links(Some("one".into()), "connecting");
        host.publish_members(vec![remote()]);
        let stale = host.lan.lock().links.members[0].clone();
        assert_eq!(host.lan_status()["accountDevices"][0]["manual"], true);
        host.reset_links(None, "");
        host.accept_probe(&stale, None);
        assert!(host.lan_authenticate(Some("second"), Some(&auth)).is_ok());
        assert_eq!(host.lan_peers()[0]["alias"], "Manual");
        assert_eq!(host.lan_peers()[0]["accountLinked"], false);
    }
}
