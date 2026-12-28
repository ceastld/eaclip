//! Durable login counts are independent of ephemeral ClipLink presence.
use super::{http_client, Account, AccountState, Error, Identity, Result, Vault, ISSUER};
use reqwest::{
    header::{HeaderValue, AUTHORIZATION, CONTENT_TYPE},
    Client, StatusCode,
};
use std::{
    io::{ErrorKind, Read, Write},
    path::Path,
    time::Duration,
};
use tokio::sync::watch;

const PATH: &str = "/betterclip/v1/favorites/device-login";

// One seed per local OS user, outside all portable data roots. Never send it or
// the LAN identity. Concurrent first starts must agree on the same seed.
fn device_id(directory: &Path, account_key: &str) -> Result<String> {
    let path = directory.join("login-device.v1");
    let mut seed = [0u8; 32];
    let mut file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            std::fs::create_dir_all(directory).map_err(|_| Error::Storage)?;
            getrandom::getrandom(&mut seed).map_err(|_| Error::Storage)?;
            let mut temp =
                tempfile::NamedTempFile::new_in(directory).map_err(|_| Error::Storage)?;
            temp.write_all(&seed)
                .and_then(|_| temp.as_file().sync_all())
                .map_err(|_| Error::Storage)?;
            if let Err(e) = temp.persist_noclobber(&path) {
                if e.error.kind() != ErrorKind::AlreadyExists {
                    return Err(Error::Storage);
                }
            }
            std::fs::File::open(&path).map_err(|_| Error::Storage)?
        }
        Err(_) => return Err(Error::Storage),
    };
    if file.metadata().map_err(|_| Error::Storage)?.len() != 32 {
        return Err(Error::Storage);
    }
    file.read_exact(&mut seed).map_err(|_| Error::Storage)?;
    let scope = format!("eaclip/login-device/v1/{account_key}");
    Ok(blake3::keyed_hash(&seed, scope.as_bytes())
        .to_hex()
        .to_string())
}

async fn post(client: &Client, origin: &str, token: HeaderValue, id: &str) -> Result<()> {
    let status = client
        .post(format!("{origin}{PATH}"))
        .header(AUTHORIZATION, token)
        .header(CONTENT_TYPE, "application/json")
        .body(serde_json::json!({"deviceId": id}).to_string())
        .send()
        .await
        .map_err(|_| Error::Network)?
        .status();
    match status {
        StatusCode::OK => Ok(()),
        StatusCode::TOO_MANY_REQUESTS | StatusCode::REQUEST_TIMEOUT => Err(Error::Network),
        code if code.is_server_error() => Err(Error::Network),
        _ => Err(Error::Invalid),
    }
}

async fn register(account: &Account, identity: Identity) -> Result<()> {
    let key = identity.storage_key();
    let id = tokio::task::spawn_blocking(move || device_id(&Vault::local_directory()?, &key))
        .await
        .map_err(|_| Error::Storage)??;
    let client = http_client()?;
    let mut delay = 10;
    loop {
        // A delayed retry should never be the reason to renew an expired session.
        if !identity.usable(super::now()) {
            return Err(Error::Expired);
        }
        let token = account.authorization_for(&identity.subject).await?;
        match post(&client, ISSUER, token, &id).await {
            Err(Error::Network) => {
                tokio::time::sleep(Duration::from_secs(delay)).await;
                delay = (delay * 3).min(900);
            }
            result => return result,
        }
    }
}

pub(crate) async fn run(account: &Account) {
    watch_logins(account.subscribe(), |id| register(account, id)).await;
}

async fn watch_logins<F: std::future::Future<Output = Result<()>>>(
    mut state: watch::Receiver<AccountState>,
    mut record: impl FnMut(Identity) -> F,
) {
    let mut registered = None;
    loop {
        let current = state.borrow_and_update().clone();
        match current {
            AccountState::SignedIn(id) if registered.as_ref() != Some(&id.subject) => {
                let subject = id.subject.clone();
                tokio::select! {
                    biased;
                    changed = state.changed() => {
                        if changed.is_err() { return; }
                        continue;
                    }
                    result = record(id) => {
                        if result.is_ok() { registered = Some(subject); }
                    }
                }
            }
            AccountState::SignedOut(_)
            | AccountState::SigningOut
            | AccountState::WaitingForBrowser => {
                registered = None;
            }
            _ => {}
        }
        if state.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
pub(crate) async fn loopback(
    port: u16,
    token: HeaderValue,
    directory: &Path,
    id: &Identity,
) -> Result<()> {
    let device = device_id(directory, &id.storage_key())?;
    let http = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .unwrap();
    post(&http, &format!("http://127.0.0.1:{port}"), token, &device).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alinko::test_session;

    #[test]
    fn login_device_is_stable_across_logouts_but_scoped_to_account_and_machine() {
        let root = tempfile::tempdir().unwrap();
        let local = root.path().join("local");
        let mut id = test_session().identity.clone();
        let first = device_id(&local, &id.storage_key()).unwrap();
        assert_eq!(first.len(), 64);
        let vault = Vault::under(&local, Path::new("profile"));
        vault.clear().unwrap();
        id.display_name.push('2');
        id.expires_at += 1000;
        assert_eq!(first, device_id(&local, &id.storage_key()).unwrap());
        assert_ne!(
            first,
            device_id(&root.path().join("other"), &id.storage_key()).unwrap()
        );
        id.subject.push('2');
        assert_ne!(first, device_id(&local, &id.storage_key()).unwrap());
        std::fs::write(local.join("login-device.v1"), b"truncated").unwrap();
        assert_eq!(device_id(&local, &id.storage_key()), Err(Error::Storage));
    }

    #[test]
    fn concurrent_first_starts_share_one_device() {
        let root = tempfile::tempdir().unwrap();
        let barrier = std::sync::Barrier::new(4);
        std::thread::scope(|scope| {
            let starts: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        device_id(root.path(), "same").unwrap()
                    })
                })
                .collect();
            let ids: Vec<_> = starts
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .collect();
            assert!(ids.iter().all(|id| id == &ids[0]));
        });
    }

    #[tokio::test]
    async fn restore_and_login_register_once_and_logout_cancels_an_unfinished_report() {
        let first = test_session().identity.clone();
        let (tx, rx) = watch::channel(AccountState::SignedIn(first.clone()));
        let (send, mut received) = tokio::sync::mpsc::unbounded_channel();
        let task = tokio::spawn(watch_logins(rx, move |id| {
            let send = send.clone();
            async move {
                send.send(id.subject.clone()).unwrap();
                if id.subject == "pending" {
                    std::future::pending::<()>().await;
                }
                Ok(())
            }
        }));
        let check = async {
            assert_eq!(received.recv().await.unwrap(), first.subject);
            tx.send_replace(AccountState::Connecting);
            tokio::task::yield_now().await;
            tx.send_replace(AccountState::SignedIn(first.clone()));
            tokio::task::yield_now().await;
            assert!(received.try_recv().is_err());
            tx.send_replace(AccountState::SignedOut(None));
            tokio::task::yield_now().await;
            tx.send_replace(AccountState::SignedIn(first.clone()));
            assert_eq!(received.recv().await.unwrap(), first.subject);
            tx.send_replace(AccountState::SignedIn(Identity {
                subject: "pending".into(),
                ..first.clone()
            }));
            assert_eq!(received.recv().await.unwrap(), "pending");
            tx.send_replace(AccountState::SignedOut(None));
            tokio::task::yield_now().await;
            tx.send_replace(AccountState::SignedIn(first.clone()));
            assert_eq!(received.recv().await.unwrap(), first.subject);
            drop(tx);
            task.await.unwrap();
        };
        tokio::time::timeout(Duration::from_secs(3), check)
            .await
            .unwrap();
    }
}
