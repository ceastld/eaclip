use super::{
    profile::{Profile, INVALID},
    Snapshot,
};
#[cfg(not(test))]
use crate::alinko;
use reqwest::header::{HeaderValue, AUTHORIZATION, CONTENT_TYPE};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

const NETWORK: &str = "暂时无法连接云端设置，稍后将自动重试。";

pub(super) struct Client {
    pub http: reqwest::Client,
    pub token: HeaderValue,
    #[cfg(test)]
    pub origin: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    grant: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ack {
    version: u64,
}

impl Client {
    pub(super) async fn post(
        &self,
        action: &str,
        grant: Option<&HeaderValue>,
        data: Value,
    ) -> Result<Option<Value>, String> {
        #[cfg(not(test))]
        let origin = alinko::ISSUER;
        #[cfg(test)]
        let origin = &self.origin;
        let mut request = self
            .http
            .post(format!("{origin}/betterclip/v1/favorites/{action}"))
            .timeout(Duration::from_secs(20))
            .header(AUTHORIZATION, self.token.clone())
            .header(CONTENT_TYPE, "application/json");
        if let Some(grant) = grant {
            request = request.header("X-Favorites-Grant", grant.clone());
        }
        let mut response = request
            .body(data.to_string())
            .send()
            .await
            .map_err(|_| NETWORK)?;
        match response.status().as_u16() {
            200 => {}
            409 if action.ends_with("-commit") => return Ok(None),
            401 | 403 => return Err("设置同步授权已失效，稍后将重新获取。".into()),
            400 | 413 => return Err(INVALID.into()),
            _ => return Err(NETWORK.into()),
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| NETWORK)? {
            if bytes.len() + chunk.len() > 4096 {
                return Err(INVALID.into());
            }
            bytes.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| INVALID.into())
    }

    pub(super) async fn authorize(&self) -> Result<HeaderValue, String> {
        let value = self
            .post("grant", None, json!({"scope":"settings:sync"}))
            .await?
            .ok_or(INVALID)?;
        let grant: Grant = serde_json::from_value(value).map_err(|_| INVALID)?;
        let mut header = HeaderValue::from_str(&grant.grant).map_err(|_| INVALID)?;
        header.set_sensitive(true);
        Ok(header)
    }

    pub(super) async fn reconcile(
        &self,
        header: &HeaderValue,
        base: Option<&Snapshot>,
        local: &Profile,
    ) -> Result<Snapshot, String> {
        local.validate()?;
        for _ in 0..3 {
            let value = self
                .post("settings-read", Some(header), json!({}))
                .await?
                .ok_or(INVALID)?;
            let remote: Snapshot = serde_json::from_value(value).map_err(|_| INVALID)?;
            remote.validate()?;
            if let Some(base) = base {
                if remote.version < base.version
                    || (remote.version == base.version && remote != *base)
                {
                    return Err("云端设置版本回退，已停止覆盖。".into());
                }
            }
            let merged = match &remote.settings {
                None => local.clone(),
                Some(settings) => {
                    settings.merge(base.and_then(|b| b.settings.as_ref()), local, false)?
                }
            };
            if remote.settings.as_ref() == Some(&merged) {
                return Ok(remote);
            }
            let data = json!({"baseVersion":remote.version,"settings":merged});
            if let Some(value) = self.post("settings-commit", Some(header), data).await? {
                let ack: Ack = serde_json::from_value(value).map_err(|_| INVALID)?;
                if remote.version.checked_add(1) != Some(ack.version) {
                    return Err(INVALID.into());
                }
                return Ok(Snapshot {
                    version: ack.version,
                    settings: Some(merged),
                });
            }
        }
        Err("其他设备正在修改设置，稍后将自动重试。".into())
    }
}
