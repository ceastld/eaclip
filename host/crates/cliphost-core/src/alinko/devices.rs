//! Authenticated online rendezvous, never a clipboard transport. The account
//! service distributes ephemeral keys and per-recipient encrypted endpoints.
use super::{oauth, Account, Error, Result, ISSUER};
use crate::lan::{self, LanRuntime};
use crate::lan_device::DeviceKind;
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as B64},
    Engine,
};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, net::Ipv4Addr, time::Duration};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Profile {
    pub id: String,
    pub alias: String,
    pub fingerprint: String,
    pub kind: DeviceKind,
    pub port: u16,
    pub addresses: Vec<Ipv4Addr>,
}

fn usable(ip: &Ipv4Addr) -> bool {
    !ip.is_loopback() && !ip.is_link_local() && (1..224).contains(&ip.octets()[0])
}

impl Profile {
    pub fn local(lan: &LanRuntime) -> Self {
        Self {
            id: lan.identity.device_id.clone(),
            alias: lan.alias.clone(),
            fingerprint: lan.identity.fingerprint.clone(),
            kind: lan.device_presentation.detected(),
            port: lan.port,
            addresses: Vec::new(),
        }
    }

    pub fn refresh_addresses(&mut self) {
        self.addresses = lan::account_interfaces()
            .unwrap_or_default()
            .into_iter()
            .map(|i| i.address)
            .filter(usable)
            .collect();
        self.addresses.sort_by_key(|ip| {
            let [a, b, ..] = ip.octets();
            !(a == 100 && (64..=127).contains(&b))
        });
        self.addresses.truncate(8);
    }

    fn valid(&self) -> bool {
        lan::safe_identifier(&self.id).is_ok()
            && self.alias.chars().count() <= 64
            && !self.alias.chars().any(char::is_control)
            && self.fingerprint.len() == 64
            && self.fingerprint.bytes().all(|b| b.is_ascii_hexdigit())
            && self.port != 0
            && self.addresses.len() <= 8
            && self.addresses.iter().all(usable)
    }
}

#[derive(Deserialize)]
pub(crate) struct Roster {
    version: String,
    peers: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    key: String,
    #[serde(rename = "box")]
    envelope: Option<String>,
}

pub(crate) struct Member {
    pub key: String,
    pub profile: Profile,
    pub token: String,
    pub inbound: String,
}

pub(crate) struct Directory {
    secret: StaticSecret,
    session: Zeroizing<String>,
    pub key: String,
    scope: String,
    version: String,
    boxes: BTreeMap<String, String>,
    last: Option<Profile>,
}

// Different labels and sender/receiver ordering separate discovery encryption
// from both directions of ClipLink authorization. No account token goes to a peer.
struct Pair {
    shared: Zeroizing<[u8; 32]>,
    outbound: String,
    inbound: String,
}
impl Pair {
    fn derive(&self, direction: &str, purpose: &str) -> [u8; 32] {
        blake3::derive_key(
            &format!("BetterClip v1 {purpose} {direction}"),
            &*self.shared,
        )
    }
    fn cipher(&self, direction: &str) -> Option<LessSafeKey> {
        let raw = Zeroizing::new(self.derive(direction, "discovery"));
        Some(LessSafeKey::new(
            UnboundKey::new(&CHACHA20_POLY1305, &*raw).ok()?,
        ))
    }
    fn seal(&self, profile: &Profile) -> Option<String> {
        let mut bytes = serde_json::to_vec(profile).ok()?;
        let mut nonce = [0; 12];
        getrandom::getrandom(&mut nonce).ok()?;
        self.cipher(&self.outbound)?
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::empty(),
                &mut bytes,
            )
            .ok()?;
        Some(B64.encode([nonce.as_slice(), &bytes].concat()))
    }
    fn open(&self, key: &str, encoded: &str) -> Option<Member> {
        if !(38..=1500).contains(&encoded.len()) {
            return None;
        }
        let mut bytes = B64.decode(encoded).ok()?;
        let (nonce, ciphertext) = bytes.split_at_mut_checked(12)?;
        let plain = self
            .cipher(&self.inbound)?
            .open_in_place(
                Nonce::try_assume_unique_for_key(nonce).ok()?,
                Aad::empty(),
                ciphertext,
            )
            .ok()?;
        let profile: Profile = serde_json::from_slice(plain).ok()?;
        if !profile.valid() {
            return None;
        }
        Some(Member {
            key: key.to_owned(),
            profile,
            token: STANDARD.encode(self.derive(&self.outbound, "authorization")),
            inbound: lan::sha256_utf8_hex(
                &STANDARD.encode(self.derive(&self.inbound, "authorization")),
            ),
        })
    }
}

impl Directory {
    pub fn new(scope: String) -> Result<Self> {
        let mut seed = Zeroizing::new([0; 32]);
        getrandom::getrandom(&mut *seed).map_err(|_| Error::Invalid)?;
        let secret = StaticSecret::from(*seed);
        getrandom::getrandom(&mut *seed).map_err(|_| Error::Invalid)?;
        let session = Zeroizing::new(B64.encode(&*seed));
        Ok(Self {
            key: B64.encode(PublicKey::from(&secret).as_bytes()),
            secret,
            session,
            scope,
            version: String::new(),
            boxes: BTreeMap::new(),
            last: None,
        })
    }

    fn pair(&self, other: &str) -> Option<Pair> {
        if other == self.key {
            return None;
        }
        let public: [u8; 32] = B64.decode(other).ok()?.try_into().ok()?;
        let shared = self.secret.diffie_hellman(&PublicKey::from(public));
        if !shared.was_contributory() {
            return None;
        }
        Some(Pair {
            shared: Zeroizing::new(shared.to_bytes()),
            outbound: format!("{} {} {}", self.scope, self.key, other),
            inbound: format!("{} {} {}", self.scope, other, self.key),
        })
    }

    pub fn update(&mut self, local: Profile, roster: Roster) -> Result<Vec<Member>> {
        if roster.peers.len() > 15 || roster.version.len() != 36 {
            return Err(Error::Invalid);
        }
        let mut members = Vec::new();
        let mut next = BTreeMap::new();
        for entry in roster.peers {
            let Some(pair) = self.pair(&entry.key) else {
                continue;
            };
            let cached = self
                .boxes
                .get(&entry.key)
                .filter(|_| self.last.as_ref() == Some(&local));
            let sealed = match cached {
                Some(value) => value.clone(),
                None => pair.seal(&local).ok_or(Error::Invalid)?,
            };
            if let Some(member) = entry.envelope.and_then(|e| pair.open(&entry.key, &e)) {
                if member.profile.id != local.id {
                    members.push(member);
                }
            }
            next.insert(entry.key, sealed);
        }
        self.last = Some(local);
        self.boxes = next;
        self.version = roster.version;
        Ok(members)
    }

    pub async fn poll(
        &self,
        client: &reqwest::Client,
        account: &Account,
        subject: &str,
    ) -> Result<Roster> {
        let header = account.authorization_for(subject).await?;
        // A single outstanding request wakes on membership changes, not on
        // clipboard events. Nginx and the directory bound the wait at 110/90s.
        let body = serde_json::json!({"key":self.key, "session":self.session.as_str(),
            "version":self.version, "boxes":self.boxes});
        let response = client
            .post(format!("{ISSUER}/betterclip/v1/devices"))
            .timeout(Duration::from_secs(105))
            .header(reqwest::header::AUTHORIZATION, header)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .await
            .map_err(|_| Error::Network)?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(Error::Network);
        }
        serde_json::from_slice(&oauth::body(response).await?).map_err(|_| Error::Invalid)
    }
}

pub(crate) fn client() -> Result<reqwest::Client> {
    oauth::client()
}

#[cfg(any(test, feature = "test-support"))]
impl Directory {
    pub fn exchange_for_test(&mut self, local: Profile, other: &Directory) -> Vec<Member> {
        self.update(
            local,
            Roster {
                version: "0".repeat(36),
                peers: vec![Entry {
                    key: other.key.clone(),
                    envelope: other.boxes.get(&self.key).cloned(),
                }],
            },
        )
        .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn profile(id: &str) -> Profile {
        Profile {
            id: id.into(),
            alias: "Home PC".into(),
            fingerprint: "a".repeat(64),
            kind: DeviceKind::Desktop,
            port: 29766,
            addresses: vec!["100.74.6.32".parse().unwrap()],
        }
    }
    #[test]
    fn account_devices_are_scoped_encrypted_directional_and_stable_when_idle() {
        let mut a = Directory::new("one".into()).unwrap();
        let mut b = Directory::new("one".into()).unwrap();
        let mut c = Directory::new("other".into()).unwrap();
        assert!(a.exchange_for_test(profile("a"), &b).is_empty());
        let before = a.boxes.clone();
        let ba = b.exchange_for_test(profile("b"), &a).pop().unwrap();
        let ab = a.exchange_for_test(profile("a"), &b).pop().unwrap();
        assert_eq!(ab.profile, profile("b"));
        assert_eq!(ba.inbound, lan::sha256_utf8_hex(&ab.token));
        assert_ne!(ba.token, ab.token);
        assert_eq!(before, a.boxes, "must not wake peers when nothing changed");
        assert!(a.exchange_for_test(profile("a"), &c).is_empty());
        assert!(c.exchange_for_test(profile("c"), &a).is_empty());
        b.boxes.insert(a.key.clone(), B64.encode([0u8; 60]));
        assert!(a.exchange_for_test(profile("a"), &b).is_empty());
        assert!(a.pair(&B64.encode([0u8; 32])).is_none());
        assert!(!usable(&Ipv4Addr::LOCALHOST));
        assert!(!usable(&Ipv4Addr::BROADCAST));
    }
}
