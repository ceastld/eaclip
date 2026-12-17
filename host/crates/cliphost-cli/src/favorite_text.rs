use crate::{
    invocation::{
        self, FavoriteTextInput, FavoriteTextRequest, FavoriteTextStatusRequest,
        MAX_FAVORITE_TEXT_INPUT,
    },
    Failure,
};
use serde_json::{json, Value};
use std::{
    io::{self, IsTerminal, Read},
    path::Path,
    time::Duration,
};

#[derive(Debug, PartialEq, Eq)]
pub struct FavoriteText {
    pub expected_host_pid: u32,
    pub request_id: String,
    pub parent_id: Option<String>,
}

fn invalid() -> Failure {
    Failure::new("invalid_favorite_text_input", "Expected one bounded UTF-8 JSON object with text and matching SHA-256 on redirected stdin.", 2)
}

fn parse(input: impl Read) -> Result<FavoriteTextInput, Failure> {
    let mut bytes = Vec::new();
    input
        .take(MAX_FAVORITE_TEXT_INPUT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| invalid())?;
    if bytes.len() > MAX_FAVORITE_TEXT_INPUT {
        return Err(invalid());
    }
    let body: FavoriteTextInput = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    body.validate().map_err(|_| invalid())?;
    Ok(body)
}

impl FavoriteText {
    pub fn payload(
        &self,
        root: &Path,
        test_profile: bool,
        status: bool,
        remaining: Duration,
    ) -> Result<Value, Failure> {
        let expected_data_root = root.to_owned();
        let request_id = self.request_id.clone();
        if status {
            return serde_json::to_value(FavoriteTextStatusRequest {
                schema_version: 1,
                expected_data_root,
                test_profile,
                request_id,
            })
            .map_err(|_| invalid());
        }
        if io::stdin().is_terminal() {
            return Err(invalid());
        }
        // A caller can keep its pipe open. Bound the wait without making runtime
        // shutdown wait for an uncancellable blocking read on the stdin handle.
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .spawn(move || {
                let _ = tx.send(parse(io::stdin().lock()));
            })
            .map_err(|_| invalid())?;
        let input = rx
            .recv_timeout(remaining)
            .map_err(|_| Failure::new("timeout", "Timed out reading standard input.", 4))??;
        serde_json::to_value(FavoriteTextRequest {
            schema_version: 1,
            expected_data_root,
            test_profile,
            request_id,
            parent_id: self.parent_id.clone(),
            text: input.text,
            sha256: input.sha256,
        })
        .map_err(|_| invalid())
    }

    pub fn receipt(&self, reply: &Value, status: bool) -> Result<Value, Failure> {
        let scope = if status {
            "favorite_text_status"
        } else {
            "favorite_text"
        };
        let reject = || Failure::new("invalid_receipt", "Invalid text favorite receipt.", 6);
        if reply["schemaVersion"] != 1
            || reply["requestId"] != self.request_id
            || reply["scope"] != scope
        {
            return Err(reject());
        }
        let mut result = json!({"requestId":self.request_id,"status":reply["status"]});
        match reply["status"].as_str() {
            Some("verified") => {
                let id = invocation::favorite_text_id(&self.request_id);
                if reply["favoriteId"] != id {
                    return Err(reject());
                }
                result["favoriteId"] = json!(id);
                if !status {
                    result["replayed"] = json!(reply["replayed"].as_bool().ok_or_else(reject)?);
                }
            }
            Some("not_found" | "deleted" | "changed") if status => {}
            _ => return Err(reject()),
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn text_stdin_rejects_extra_objects_oversized_input_and_bad_hashes() {
        let body = "  Hello 🧪\r\n";
        let raw = json!({"text":body, "sha256":format!("{:x}", Sha256::digest(body.as_bytes()))})
            .to_string();
        assert_eq!(parse(raw.as_bytes()).unwrap().text, body);
        assert!(parse(format!("{raw}{raw}").as_bytes()).is_err());
        assert!(parse(raw.replace("Hello", "Changed").as_bytes()).is_err());
        assert!(parse(format!("{raw}{}", " ".repeat(MAX_FAVORITE_TEXT_INPUT)).as_bytes()).is_err());
    }

    #[test]
    fn only_bound_receipts_are_returned_and_body_is_never_echoed() {
        let request = FavoriteText {
            request_id: "a".repeat(32),
            parent_id: None,
            expected_host_pid: 10,
        };
        let mut reply = json!({"schemaVersion":1, "scope":"favorite_text", "requestId":request.request_id,
            "status":"verified", "replayed":false, "text":"private", "favoriteId":"wrong"});
        assert!(request.receipt(&reply, false).is_err());
        reply["favoriteId"] = json!(invocation::favorite_text_id(&request.request_id));
        assert!(!request
            .receipt(&reply, false)
            .unwrap()
            .to_string()
            .contains("private"));
        assert!(request.receipt(&reply, true).is_err());
    }
}
