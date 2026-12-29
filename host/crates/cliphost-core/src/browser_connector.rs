//! A shared broker for standalone Windows installs. The browser starts its
//! Native Messaging host. EaClip supplies the other endpoint while it is open.
//! An existing Reflex/standalone server always gets the first connection attempt.

use crate::{
    bookmarks::{BookmarkError, BookmarkProvider},
    browser_connector_install as package,
    omnitrigger_bookmarks::OmniTriggerBookmarks,
};
use omnitrigger_browser::client::BrowserClient;
use parking_lot::Mutex;
use std::{sync::Arc, thread, time::Duration};
use tokio::sync::oneshot;

#[derive(Default)]
enum Installation {
    #[default]
    Idle,
    Working,
    Failed(String),
}

#[derive(Default)]
pub(crate) struct Connector {
    installation: Mutex<Installation>,
    // Dropping the last host also closes this channel. The worker deliberately
    // does not hold a host/connector reference or outlive its runtime.
    broker: Mutex<Option<oneshot::Sender<()>>>,
}

impl Connector {
    pub(crate) fn status(&self) -> (bool, String) {
        match &*self.installation.lock() {
            Installation::Idle => (false, String::new()),
            Installation::Working => (
                true,
                crate::i18n::tr(
                    "正在下载并配置连接器，关闭菜单后仍会继续。",
                    "Setting up the connector. You can close this menu.",
                )
                .into(),
            ),
            Installation::Failed(message) => (false, message.clone()),
        }
    }

    pub(crate) fn install(self: &Arc<Self>) -> Result<(), String> {
        self.run_install(|connector| {
            let provider = || OmniTriggerBookmarks::discover(Some(connector.clone())).connections();
            // The menu snapshot may predate a successful connection or an
            // installation from a different process. Never replace that install.
            if provider().is_ok() {
                return Ok(());
            }
            if !package::is_registered() {
                package::install()?;
            }
            // A successful profiles handshake, even with no browser open, is
            // the postcondition. It also wakes the broker if setup was first.
            provider()
                .map(|_| ())
                .map_err(|_| "连接器已安装，暂时无法启动。请重新检测或重试。".into())
        })
    }

    fn run_install(
        self: &Arc<Self>,
        work: impl FnOnce(&Arc<Self>) -> Result<(), String> + Send + 'static,
    ) -> Result<(), String> {
        let mut state = self.installation.lock();
        if matches!(*state, Installation::Working) {
            return Ok(());
        }
        let owner = self.clone();
        thread::Builder::new()
            .name("eaclip-browser-setup".into())
            .spawn(move || {
                let result =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&owner)))
                        .unwrap_or_else(|_| Err("安装中断，请重试。".into()));
                *owner.installation.lock() = match result {
                    Ok(()) => Installation::Idle,
                    Err(reason) => Installation::Failed(reason),
                };
            })
            .map_err(|_| "无法启动安装任务，请重试。".to_string())?;
        *state = Installation::Working;
        Ok(())
    }

    pub(crate) async fn connect_registered(
        &self,
        pipe: &str,
        profile: Option<String>,
    ) -> Result<BrowserClient, BookmarkError> {
        // No code or pipe path from a custom connection file is launched.
        if omnitrigger_browser::platform::default_pipe()
            .as_deref()
            .ok()
            != Some(pipe)
            || !package::is_registered()
        {
            return Err(BookmarkError::ConnectorOffline);
        }
        self.start_and_connect(pipe, profile).await
    }

    fn start_broker(&self, pipe: &str) -> std::io::Result<()> {
        let mut slot = self.broker.lock();
        if slot.as_ref().is_some_and(|tx| !tx.is_closed()) {
            return Ok(());
        }
        let (tx, stop) = oneshot::channel();
        let endpoint = pipe.to_owned();
        thread::Builder::new()
            .name("eaclip-browser".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(error) => {
                        tracing::warn!(%error, "Could not start bookmark runtime");
                        return;
                    }
                };
                runtime.block_on(async {
                    tokio::select! {
                        _ = stop => {}
                        // The upstream broker uses first-pipe-instance and a
                        // per-user ACL. Another process can win this race safely.
                        result = omnitrigger_browser::broker::serve(&endpoint) => {
                            if let Err(error) = result {
                                tracing::debug!(%error, "Bookmark broker stopped");
                            }
                        }
                    }
                });
            })?;
        *slot = Some(tx);
        Ok(())
    }

    async fn start_and_connect(
        &self,
        pipe: &str,
        profile: Option<String>,
    ) -> Result<BrowserClient, BookmarkError> {
        const FAILED: BookmarkError = BookmarkError::Status("无法启动本机连接器，请重新检测。");
        self.start_broker(pipe).map_err(|_| FAILED)?;
        // Do not block GPUI or a host lock while the listener is being created.
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let Ok(client) = BrowserClient::connect(pipe, profile.clone()).await {
                    return client;
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        })
        .await
        .map_err(|_| FAILED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn broker_is_shared_and_exits_when_the_last_owner_is_gone() {
        let pipe = format!(r"\\.\pipe\eaclip-bookmark-test-{}", uuid::Uuid::new_v4());
        let owner = Arc::new(Connector::default());
        let other = owner.clone();
        let (one, two) = tokio::join!(
            owner.start_and_connect(&pipe, None),
            other.start_and_connect(&pipe, None),
        );
        assert_eq!(
            one.unwrap().profiles().await.unwrap(),
            serde_json::json!([])
        );
        drop(owner);
        assert_eq!(
            two.unwrap().profiles().await.unwrap(),
            serde_json::json!([])
        );
        // A client probe can create another connection during shutdown and
        // retry a busy pipe for the entire timeout. Require exclusive reuse.
        assert!(omnitrigger_browser::platform::create(&pipe, true).is_err());
        drop(other);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while let Err(error) = omnitrigger_browser::platform::create(&pipe, true) {
            assert!(
                tokio::time::Instant::now() < deadline,
                "broker did not release pipe: {error}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    #[test]
    fn setup_is_single_flight_and_retriable_after_failure() {
        let owner = Arc::new(Connector::default());
        let (send, receive) = std::sync::mpsc::channel();
        owner
            .run_install(move |_| {
                receive.recv_timeout(Duration::from_secs(3)).unwrap();
                Err("offline".into())
            })
            .unwrap();
        assert!(owner.status().0);
        owner.run_install(|_| panic!("duplicate install")).unwrap();
        send.send(()).unwrap();
        let wait = || {
            let start = std::time::Instant::now();
            while owner.status().0 {
                assert!(start.elapsed() < Duration::from_secs(3));
                thread::sleep(Duration::from_millis(10));
            }
        };
        wait();
        assert_eq!(owner.status(), (false, "offline".into()));
        owner.run_install(|_| Ok(())).unwrap();
        wait();
        assert_eq!(owner.status(), (false, String::new()));
    }
}
