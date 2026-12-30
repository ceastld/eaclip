//! Session-bound, read-only requests for the open-pages menu.
//! BrowserClient::call at the pinned broker revision only binds a profile.
//! Use the same v1 framing here so a reconnect cannot redirect a window query.
use super::{BookmarkError, Source, CHANGED, PERMISSION};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use omnitrigger_browser::{framing, platform, CHUNK_BYTES, MAX_RESULT};
use serde_json::{json, Value};

#[cfg(test)]
mod tests;

pub(super) struct TabReader<'a> {
    stream: platform::Client,
    source: &'a Source,
}

impl<'a> TabReader<'a> {
    pub(super) async fn connect(pipe: &str, source: &'a Source) -> Result<Self, BookmarkError> {
        let mut stream = platform::connect(pipe).await.map_err(|_| CHANGED)?;
        framing::write(&mut stream, &json!({"type":"hello","v":1,"role":"client"}))
            .await
            .map_err(|_| CHANGED)?;
        let ack = framing::read(&mut stream).await.map_err(|_| CHANGED)?;
        if ack["type"] != "hello" || ack["v"] != 1 || ack["ok"] != true {
            return Err(CHANGED);
        }
        Ok(Self { stream, source })
    }

    pub(super) async fn windows(&mut self) -> Result<Value, BookmarkError> {
        self.query(
            "windows.getAll",
            "windows",
            json!({"windowTypes":["normal"]}),
        )
        .await
    }

    pub(super) async fn tabs(&mut self, window: i64) -> Result<Value, BookmarkError> {
        self.query(
            "tabs.query",
            &format!("tabs:{window}"),
            json!({"windowId":window}),
        )
        .await
    }

    pub(super) async fn active_tab(&mut self, window: i32) -> Result<Value, BookmarkError> {
        self.query(
            "tabs.query",
            "active-tab",
            json!({"windowId":window,"active":true}),
        )
        .await
    }

    pub(super) async fn tab(&mut self, id: i32) -> Result<Value, BookmarkError> {
        self.query("tabs.get", "verify-tab", json!(id)).await
    }

    pub(super) async fn window(&mut self, id: i32) -> Result<Value, BookmarkError> {
        self.query("windows.get", "verify-window", json!(id)).await
    }

    async fn query(
        &mut self,
        method: &str,
        id: &str,
        filter: Value,
    ) -> Result<Value, BookmarkError> {
        let call = json!({
            "type":"call", "id":id, "v":1, "method":method, "args":[filter],
            "browser_instance_id":self.source.profile, "session_id":self.source.session, "timeout_ms":3500
        });
        framing::write(&mut self.stream, &call)
            .await
            .map_err(|_| CHANGED)?;
        let mut first = self.read(id).await?;
        match first["type"].as_str() {
            Some("result") if first["ok"] == true && first["has_value"] == true => {
                Ok(first["value"].take())
            }
            Some("result.begin") => self.chunks(id, &first).await,
            _ => Err(CHANGED),
        }
    }

    async fn read(&mut self, id: &str) -> Result<Value, BookmarkError> {
        let message = framing::read(&mut self.stream).await.map_err(|_| CHANGED)?;
        if message["id"] != id || message["v"] != 1 {
            return Err(CHANGED);
        }
        if message["type"] == "result" && message["ok"] == false {
            // Never forward an extension's untrusted diagnostic text to the menu.
            return Err(match message["error"]["code"].as_str() {
                Some("permission_required" | "api_unavailable") => PERMISSION,
                _ => CHANGED,
            });
        }
        if message["session_id"] != self.source.session {
            return Err(CHANGED);
        }
        Ok(message)
    }

    async fn chunks(&mut self, id: &str, header: &Value) -> Result<Value, BookmarkError> {
        let size = header["total_bytes"]
            .as_u64()
            .filter(|&n| n > 0 && n <= MAX_RESULT as u64)
            .ok_or(CHANGED)? as usize;
        let count = header["chunk_count"]
            .as_u64()
            .filter(|n| (1..=4096).contains(n))
            .ok_or(CHANGED)?;
        let mut bytes = Vec::new();
        for index in 0..count {
            let part = self.read(id).await?;
            if part["type"] != "result.chunk" || part["index"].as_u64() != Some(index) {
                return Err(CHANGED);
            }
            let data = STANDARD
                .decode(part["data"].as_str().ok_or(CHANGED)?)
                .map_err(|_| CHANGED)?;
            if data.is_empty() || data.len() > CHUNK_BYTES || data.len() > size - bytes.len() {
                return Err(CHANGED);
            }
            bytes.extend_from_slice(&data);
            let ack = json!({"type":"result.ack", "v":1, "id":id, "index":index});
            framing::write(&mut self.stream, &ack)
                .await
                .map_err(|_| CHANGED)?;
        }
        if self.read(id).await?["type"] != "result.end" || bytes.len() != size {
            return Err(CHANGED);
        }
        serde_json::from_slice(&bytes).map_err(|_| CHANGED)
    }
}
