use super::Runtime;
use crate::alinko::{self, Account};
use reqwest::{
    header::{HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE},
    Client, StatusCode,
};
use serde_json::Value;
use std::time::Duration;
use tokio::sync::watch;

const MAX_FRAME: usize = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Event {
    Ready,
    FavoritesChanged,
}

#[derive(Debug)]
pub(super) enum Disconnect {
    Retry,
    Unsupported,
}

impl From<()> for Disconnect {
    fn from(_: ()) -> Self {
        Self::Retry
    }
}

#[derive(Default)]
struct Frames {
    buffer: Vec<u8>,
}

impl Frames {
    fn push(&mut self, bytes: &[u8], mut event: impl FnMut(Event)) -> Result<(), ()> {
        for byte in bytes {
            self.buffer.push(*byte);
            if self.buffer.len() > MAX_FRAME {
                return Err(());
            }
            if self.buffer.ends_with(b"\n\n") || self.buffer.ends_with(b"\n\r\n") {
                if let Some(value) = decode(&self.buffer) {
                    event(value);
                }
                self.buffer.clear();
            }
        }
        Ok(())
    }
}

fn decode(bytes: &[u8]) -> Option<Event> {
    let mut name = None;
    let mut data = None;
    for line in std::str::from_utf8(bytes).ok()?.lines() {
        if let Some(value) = line.strip_prefix("event:") {
            name = Some(value.trim_start());
        }
        if let Some(value) = line.strip_prefix("data:") {
            data = Some(value.trim_start());
        }
    }
    match name? {
        "ready" if data == Some("{}") => Some(Event::Ready),
        "favorites.changed" => {
            serde_json::from_str::<Value>(data?).ok()?["version"].as_u64()?;
            Some(Event::FavoritesChanged)
        }
        _ => None,
    }
}

async fn receive(
    runtime: &Runtime,
    account: &Account,
    subject: &str,
    updates: &watch::Sender<bool>,
) -> Result<(), Disconnect> {
    let token = account.authorization_for(subject).await.map_err(|_| ())?;
    let http = runtime
        .http
        .get_or_try_init(|| async { alinko::http_client() })
        .await
        .map_err(|_| ())?;
    receive_from(http, alinko::ISSUER, token, updates).await
}

pub(super) async fn receive_from(
    http: &Client,
    origin: &str,
    token: HeaderValue,
    updates: &watch::Sender<bool>,
) -> Result<(), Disconnect> {
    let mut response = tokio::time::timeout(
        Duration::from_secs(10),
        http.post(format!("{origin}/betterclip/v1/favorites/events"))
            .timeout(Duration::from_secs(30 * 60))
            .header(AUTHORIZATION, token)
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "text/event-stream")
            .body("{}")
            .send(),
    )
    .await
    .map_err(|_| ())?
    .map_err(|_| ())?;
    if matches!(
        response.status(),
        StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED
    ) {
        return Err(Disconnect::Unsupported);
    }
    if !response.status().is_success()
        || response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next())
            != Some("text/event-stream")
    {
        return Err(Disconnect::Retry);
    }
    let mut frames = Frames::default();
    while let Some(chunk) = tokio::time::timeout(Duration::from_secs(65), response.chunk())
        .await
        .map_err(|_| ())?
        .map_err(|_| ())?
    {
        frames.push(&chunk, |event| {
            let connected = *updates.borrow();
            if event == Event::Ready || connected {
                updates.send_replace(true);
            }
        })?;
    }
    Ok(())
}

pub(super) async fn listen(
    runtime: &Runtime,
    account: &Account,
    mut target: watch::Receiver<Option<String>>,
    updates: watch::Sender<bool>,
) {
    let mut retry = 1;
    loop {
        let subject = target.borrow_and_update().clone();
        let Some(subject) = subject else {
            if target.changed().await.is_err() {
                return;
            }
            retry = 1;
            continue;
        };
        let result = tokio::select! {
            biased;
            result = target.changed() => {
                updates.send_if_modified(|connected| std::mem::take(connected));
                if result.is_err() {
                    return;
                }
                retry = 1;
                continue;
            }
            result = receive(runtime, account, &subject, &updates) => result,
        };
        if updates.send_if_modified(|connected| std::mem::take(connected)) {
            retry = 1;
        }
        let mut random = [0];
        let _ = getrandom::getrandom(&mut random);
        let seconds = if matches!(result, Err(Disconnect::Unsupported)) {
            300
        } else {
            retry
        };
        let delay = Duration::from_millis(seconds * 1000 + u64::from(random[0]) * 4);
        tokio::select! {
            result = target.changed() => {
                if result.is_err() {
                    return;
                }
                retry = 1;
            }
            _ = tokio::time::sleep(delay) => retry = (retry * 2).min(30),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_survive_fragmentation_and_ignore_heartbeats_and_other_topics() {
        let wire = b":\n\nevent: ready\r\ndata: {}\r\n\r\nevent: other\ndata: {}\n\nevent: favorites.changed\ndata: {\"version\":7}\n\n";
        let mut events = Vec::new();
        let mut frames = Frames::default();
        for chunk in wire.chunks(3) {
            frames.push(chunk, |event| events.push(event)).unwrap();
        }
        assert_eq!(events, [Event::Ready, Event::FavoritesChanged]);
    }

    #[test]
    fn a_stream_cannot_buffer_an_unbounded_frame() {
        assert!(Frames::default()
            .push(&vec![b'x'; MAX_FRAME + 1], |_| {})
            .is_err());
    }
}
