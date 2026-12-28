//! Alinko identity for the native host. Only public state goes to settings.
//! One worker owns the rotating session. Signing in never starts data sync.
mod browser;
pub(crate) mod devices;
pub(crate) mod login_device;
mod oauth;
mod vault;

pub(crate) fn http_client() -> Result<reqwest::Client> {
    oauth::client()
}

use reqwest::header::HeaderValue;
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::{mpsc, oneshot, watch};
use vault::Vault;
use zeroize::Zeroize;

pub const ISSUER: &str = "https://account.alinko.cc";
// Registered public native client. Never put a client secret in the binary.
const CLIENT_ID: &str = "dd938c2f1425d2f23fab";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Browser,
    Denied,
    Timeout,
    Network,
    Invalid,
    Expired,
    Storage,
    SignedOut,
    AccountChanged,
    LocalLogoutOnly,
}

type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub subject: String,
    pub display_name: String,
    pub expires_at: u64,
}

impl Identity {
    fn usable(&self, time: u64) -> bool {
        self.expires_at > time.saturating_add(60)
    }

    /// For per-account local metadata. Identity is (issuer, sub), never display name.
    pub fn storage_key(&self) -> String {
        blake3::hash(format!("{ISSUER}\0{}", self.subject).as_bytes())
            .to_hex()
            .to_string()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountState {
    Loading,
    SignedOut(Option<Error>),
    WaitingForBrowser,
    Connecting,
    SignedIn(Identity),
    Offline(Identity),
    StorageError,
    SigningOut,
}

// Neither Debug nor any host DTO contains an access or refresh token.
#[derive(Serialize, Deserialize)]
struct Session {
    identity: Identity,
    access: String,
    refresh: String,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.access.zeroize();
        self.refresh.zeroize();
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Session {
    fn usable(&self, time: u64) -> bool {
        self.identity.usable(time)
    }

    fn authorization(&self, expected: &str) -> Result<HeaderValue> {
        if self.identity.subject != expected {
            return Err(Error::AccountChanged);
        }
        if !self.usable(now()) {
            return Err(Error::Expired);
        }
        let mut header = HeaderValue::from_str(&format!("Bearer {}", self.access))
            .map_err(|_| Error::Invalid)?;
        header.set_sensitive(true);
        Ok(header)
    }
}

enum Command {
    Login,
    Cancel,
    Retry,
    Logout,
    Access(String, oneshot::Sender<Result<HeaderValue>>),
}

#[derive(Clone)]
pub struct Account {
    commands: mpsc::Sender<Command>,
    state: watch::Receiver<AccountState>,
}

impl Account {
    #[cfg(test)]
    pub(crate) fn fixture(identity: Identity) -> (Self, watch::Sender<AccountState>) {
        let (commands, _) = mpsc::channel(1);
        let (tx, state) = watch::channel(AccountState::SignedIn(identity));
        (Self { commands, state }, tx)
    }

    pub(crate) fn start(
        root: PathBuf,
        runtime: &tokio::runtime::Handle,
    ) -> (Self, tokio::task::JoinHandle<()>) {
        let (commands, rx) = mpsc::channel(8);
        let (tx, state) = watch::channel(AccountState::Loading);
        let task = runtime.spawn(async move {
            let Ok(vault) = Vault::local(&root) else {
                tx.send_replace(AccountState::StorageError);
                return;
            };
            let mut worker = Worker {
                vault,
                state: tx,
                session: None,
            };
            worker.run(rx).await;
        });
        (Self { commands, state }, task)
    }

    pub fn subscribe(&self) -> watch::Receiver<AccountState> {
        self.state.clone()
    }

    pub fn sign_in(&self) {
        let _ = self.commands.try_send(Command::Login);
    }
    pub fn cancel(&self) {
        let _ = self.commands.try_send(Command::Cancel);
    }
    pub fn retry(&self) {
        let _ = self.commands.try_send(Command::Retry);
    }
    pub fn sign_out(&self) {
        let _ = self.commands.try_send(Command::Logout);
    }

    /// Native sync workers must pin the subject at enqueue time and reacquire
    /// before sending. Never forward this header through the bridge or a URL.
    pub async fn authorization_for(&self, subject: &str) -> Result<HeaderValue> {
        let (tx, rx) = oneshot::channel();
        self.commands
            .send(Command::Access(subject.to_owned(), tx))
            .await
            .map_err(|_| Error::SignedOut)?;
        rx.await.map_err(|_| Error::SignedOut)?
    }
}

struct Worker {
    vault: Vault,
    state: watch::Sender<AccountState>,
    session: Option<Session>,
}

impl Worker {
    async fn run(&mut self, mut commands: mpsc::Receiver<Command>) {
        self.restore().await;
        while let Some(command) = commands.recv().await {
            match command {
                Command::Login if self.session.is_none() => self.login(&mut commands).await,
                Command::Logout => self.logout().await,
                Command::Retry => self.restore().await,
                Command::Access(subject, reply) => {
                    if !reply.is_closed() {
                        let _ = reply.send(self.access(&subject).await);
                    }
                }
                _ => {}
            }
        }
    }

    async fn restore(&mut self) {
        self.state.send_replace(AccountState::Loading);
        let vault = self.vault.clone();
        match tokio::task::spawn_blocking(move || vault.read()).await {
            Ok(Ok(Some(session))) => {
                let fresh = session.usable(now());
                if fresh {
                    self.state
                        .send_replace(AccountState::SignedIn(session.identity.clone()));
                }
                self.session = Some(session);
                if !fresh {
                    let _ = self.renew().await;
                }
            }
            Ok(Ok(None)) => {
                self.session = None;
                self.state.send_replace(AccountState::SignedOut(None));
            }
            _ => {
                self.session = None;
                self.state.send_replace(AccountState::StorageError);
            }
        }
    }

    async fn login(&mut self, commands: &mut mpsc::Receiver<Command>) {
        self.state.send_replace(AccountState::WaitingForBrowser);
        let pending = browser::authorize();
        tokio::pin!(pending);
        let result = loop {
            tokio::select! {
                biased;
                command=commands.recv() => match command {
                    Some(Command::Cancel | Command::Logout) | None => {
                        self.state.send_replace(AccountState::SignedOut(None));
                        return;
                    }
                    Some(Command::Access(_,reply)) => { let _=reply.send(Err(Error::SignedOut)); }
                    _ => {}
                },
                result=&mut pending => break result,
            }
        };
        let result = match result {
            Ok((attempt, code)) => {
                self.state.send_replace(AccountState::Connecting);
                oauth::login(&attempt, &code).await
            }
            Err(e) => Err(e),
        };
        match result {
            Ok(session) => {
                let _ = self.save(session).await;
            }
            Err(e) => {
                self.state.send_replace(AccountState::SignedOut(Some(e)));
            }
        }
    }

    async fn save(&mut self, session: Session) -> Result<()> {
        let vault = self.vault.clone();
        let saved = tokio::task::spawn_blocking(move || {
            vault.write(&session)?;
            Ok::<_, Error>(session)
        })
        .await;
        if let Ok(Ok(session)) = saved {
            self.state
                .send_replace(AccountState::SignedIn(session.identity.clone()));
            self.session = Some(session);
            Ok(())
        } else {
            self.session = None;
            self.state.send_replace(AccountState::StorageError);
            Err(Error::Storage)
        }
    }

    async fn access(&mut self, subject: &str) -> Result<HeaderValue> {
        let session = self.session.as_ref().ok_or(Error::SignedOut)?;
        if session.identity.subject != subject {
            return Err(Error::AccountChanged);
        }
        if !session.usable(now()) {
            self.renew().await?;
        }
        self.session
            .as_ref()
            .ok_or(Error::SignedOut)?
            .authorization(subject)
    }

    async fn renew(&mut self) -> Result<()> {
        let session = self.session.as_ref().ok_or(Error::SignedOut)?;
        self.state.send_replace(AccountState::Connecting);
        match oauth::refresh(session).await {
            Ok(next) => self.save(next).await,
            Err(Error::Network) => {
                self.state
                    .send_replace(AccountState::Offline(session.identity.clone()));
                Err(Error::Network)
            }
            Err(error) => {
                self.clear(Some(error)).await?;
                Err(error)
            }
        }
    }

    async fn clear(&mut self, reason: Option<Error>) -> Result<()> {
        let vault = self.vault.clone();
        self.session = None;
        if !matches!(
            tokio::task::spawn_blocking(move || vault.clear()).await,
            Ok(Ok(()))
        ) {
            self.state.send_replace(AccountState::StorageError);
            return Err(Error::Storage);
        }
        self.state.send_replace(AccountState::SignedOut(reason));
        Ok(())
    }

    async fn logout(&mut self) {
        let session = self.session.take();
        if self.clear(None).await.is_err() {
            return;
        }
        if let Some(session) = session {
            self.state.send_replace(AccountState::SigningOut);
            let revoked =
                tokio::time::timeout(std::time::Duration::from_secs(6), oauth::revoke(&session))
                    .await;
            let warning = (!matches!(revoked, Ok(Ok(())))).then_some(Error::LocalLogoutOnly);
            self.state.send_replace(AccountState::SignedOut(warning));
        }
    }
}

#[cfg(test)]
fn test_session() -> Session {
    Session {
        identity: Identity {
            subject: "test-subject".into(),
            display_name: "Fixture".into(),
            expires_at: now() + 3600,
        },
        access: "fixture-access".into(),
        refresh: "fixture-refresh".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_grants_are_scoped_expiring_and_redacted() {
        let mut session = test_session();
        let key = session.identity.storage_key();
        session.identity.display_name = "renamed".into();
        assert_eq!(key, session.identity.storage_key());
        let header = session.authorization("test-subject").unwrap();
        assert!(header.is_sensitive());
        assert!(!format!("{header:?}").contains("fixture-access"));
        assert_eq!(
            session.authorization("different"),
            Err(Error::AccountChanged)
        );
        session.identity.expires_at = now() + 30;
        assert_eq!(session.authorization("test-subject"), Err(Error::Expired));
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn encrypted_session_restores_without_network_and_clears_on_sign_out() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = Vault::under(tmp.path(), std::path::Path::new("fixture"));
        let (tx, rx) = watch::channel(AccountState::Loading);
        let mut worker = Worker {
            vault: vault.clone(),
            state: tx,
            session: None,
        };
        worker.restore().await;
        assert_eq!(*rx.borrow(), AccountState::SignedOut(None));
        worker.save(test_session()).await.unwrap();
        worker.session = None;
        worker.restore().await;
        assert!(matches!(*rx.borrow(), AccountState::SignedIn(_)));
        assert!(worker.access("test-subject").await.unwrap().is_sensitive());
        assert_eq!(worker.access("different").await, Err(Error::AccountChanged));
        worker.clear(None).await.unwrap();
        assert_eq!(worker.access("test-subject").await, Err(Error::SignedOut));
        worker.restore().await;
        assert_eq!(*rx.borrow(), AccountState::SignedOut(None));
        std::fs::write(vault.file(), b"corrupt").unwrap();
        worker.restore().await;
        assert_eq!(*rx.borrow(), AccountState::StorageError);
        worker.logout().await;
        assert!(vault.read().unwrap().is_none());
    }
}
