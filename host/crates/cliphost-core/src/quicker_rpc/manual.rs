//! Windows only. The launcher's existing pipe can accept one explicit action
//! without making it a provider for search, expressions or clipboard data.
use super::{Outbound, Pending, Registry};
use crate::{
    i18n::tr,
    pipe_rpc::{PipeRpcMessage, MAX_FRAME_LENGTH},
};
use serde_json::json;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

const WRITE_TIMEOUT: Duration = Duration::from_millis(350);
const REPLY_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DispatchResult {
    Accepted,
    RemoteError,
    Unknown,
}

impl Registry {
    /// Only Ok(false) permits a URI launch. Never retry a request that might
    /// have reached the plugin, even on disconnect, timeout or a remote error.
    pub(crate) fn post_favorite(
        &self,
        action_id: &str,
        parameters: &str,
        verify: &dyn Fn() -> Result<(), String>,
        finish: impl FnOnce(DispatchResult) + Send + 'static,
    ) -> Result<bool, String> {
        // Use the most recently connected launcher. Never fan out to V1 and V2.
        let session = self
            .sessions
            .lock()
            .iter()
            .rev()
            .find(|s| s.manual_runtime.is_some() && s.state.lock().alive)
            .cloned();
        let Some(session) = session else {
            return Ok(false);
        };
        let runtime = session.manual_runtime.as_ref().unwrap().clone();
        // Even if every byte needs a six-byte JSON escape, this frame must fit.
        if action_id.len().saturating_add(parameters.len()) > (MAX_FRAME_LENGTH - 256) / 6 {
            return Err(tr(
                "Quicker 动作参数过长。",
                "Quicker action parameters are too long.",
            )
            .into());
        }
        let id = session.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let message = PipeRpcMessage::request(
            id,
            "quicker.invokeAction",
            json!({
                "ActionId": action_id, "QuickerInParams": parameters,
            }),
        );
        let (sender, receiver) = oneshot::channel();
        // The handoff commits the click. It must neither wait for Quicker nor
        // keep the menu open to validate a later response. No UI locks in I/O.
        verify()?;
        let now = Instant::now();
        {
            let mut state = session.state.lock();
            if !state.alive {
                return Err(tr(
                    "Quicker 插件已断开连接。",
                    "The Quicker plugin disconnected.",
                )
                .into());
            }
            if !state.pending.is_empty() {
                return Err(tr(
                    "Quicker 正在处理上一次请求。",
                    "Quicker is still handling the previous request.",
                )
                .into());
            }
            state.pending.insert(id, Pending::Manual(sender));
            let request = Outbound {
                message,
                deadline: now + WRITE_TIMEOUT,
                verify: None,
            };
            if session.outbound.try_send(request).is_err() {
                state.pending.remove(&id);
                return Err(tr(
                    "无法向 Quicker 插件发送请求。",
                    "Could not send the request to Quicker.",
                )
                .into());
            }
        }
        runtime.spawn(async move {
            let result = match tokio::time::timeout_at((now + REPLY_TIMEOUT).into(), receiver).await
            {
                Ok(Ok(true)) => DispatchResult::Accepted,
                Ok(Ok(false)) => DispatchResult::RemoteError,
                Ok(Err(_)) => DispatchResult::Unknown,
                Err(_) => {
                    let pending = session.state.lock().pending.remove(&id);
                    if pending.is_some() {
                        session.send(PipeRpcMessage::cancel(id));
                    }
                    DispatchResult::Unknown
                }
            };
            // Usage storage and notifications must not block the pipe reader.
            tokio::task::spawn_blocking(move || finish(result));
        });
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        paths::{VERB_RPC_PIPE_V1, VERB_RPC_PIPE_V2},
        quicker_rpc::Session,
    };

    #[tokio::test]
    async fn manual_action_uses_one_verified_peer_and_does_not_enable_other_callbacks() {
        let registry = Registry::default();
        let (ordinary, mut plain) = Session::new(VERB_RPC_PIPE_V1, false);
        registry.sessions.lock().push(ordinary);
        assert!(!registry
            .post_favorite("id", "", &|| Ok(()), |_| panic!())
            .unwrap());
        let (v1, mut first) = Session::new(VERB_RPC_PIPE_V1, true);
        let (v2, mut second) = Session::new(VERB_RPC_PIPE_V2, true);
        registry.sessions.lock().extend([v1, v2.clone()]);
        assert!(registry.select().is_none());
        let (tx, rx) = oneshot::channel();
        let verify = || {
            // A guard may re-enter the registry. Do not hold session locks here.
            assert!(!registry.connection_state().callback_ready);
            Ok(())
        };
        assert!(registry
            .post_favorite("id", "p", &verify, move |r| tx.send(r).unwrap())
            .unwrap());
        let request = second.try_recv().unwrap().message;
        assert_eq!(request.method.as_deref(), Some("quicker.invokeAction"));
        v2.complete(PipeRpcMessage::error(
            request.id,
            "remote_error",
            "private details",
        ));
        assert_eq!(rx.await.unwrap(), DispatchResult::RemoteError);
        assert!(first.try_recv().is_err());
        assert!(plain.try_recv().is_err());
        assert!(registry.select().is_none());

        let (tx, rx) = oneshot::channel();
        assert!(registry
            .post_favorite("id", "", &verify, move |r| tx.send(r).unwrap())
            .unwrap());
        v2.disconnect();
        assert_eq!(rx.await.unwrap(), DispatchResult::Unknown);
        assert!(
            first.try_recv().is_err(),
            "no replay on the older connection"
        );
    }
}
