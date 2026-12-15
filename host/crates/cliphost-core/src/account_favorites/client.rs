//! Fixed Alinko origin. Grants and access tokens never enter the sync database.
use super::{Commit, Runtime, Snapshot};
use crate::alinko::{self, Account};
use reqwest::header::{HeaderValue, AUTHORIZATION, CONTENT_TYPE};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::json;
use std::time::{Duration, Instant};

const MAX_BODY: usize = 64 * 1024 * 1024;
const NETWORK: &str = "暂时无法连接云端收藏，将自动重试。";
const INVALID: &str = "云端收藏响应无效，已停止本次同步。";

#[derive(Deserialize)]
struct Head {
    version: u64,
}

#[derive(Deserialize)]
struct Grant {
    grant: String,
    #[serde(default, rename = "webLaunch")]
    web_launch: bool,
}

#[derive(Deserialize)]
struct Missing {
    missing: Vec<String>,
}

pub(super) struct Client {
    http: reqwest::Client,
    token: HeaderValue,
    grant: Option<HeaderValue>,
    issuer: Option<(Account, String)>,
    granted_at: Instant,
    #[cfg(test)]
    origin: String,
}

pub(super) enum Published {
    Accepted(u64),
    Stale,
    Rejected(String),
}

impl Client {
    pub(super) async fn for_account(
        runtime: &Runtime,
        account: &Account,
        subject: &str,
    ) -> Result<Self, String> {
        let token = account
            .authorization_for(subject)
            .await
            .map_err(|_| "无法取得收藏同步授权，请检查登录状态。")?;
        let http = runtime
            .http
            .get_or_try_init(|| async { alinko::http_client().map_err(|_| NETWORK) })
            .await?;
        Ok(Self {
            http: http.clone(),
            token,
            grant: None,
            issuer: Some((account.clone(), subject.to_owned())),
            granted_at: Instant::now(),
            #[cfg(test)]
            origin: alinko::ISSUER.into(),
        })
    }

    #[cfg(test)]
    pub(super) async fn loopback(port: u16, token: HeaderValue) -> Result<Self, String> {
        Self {
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .build()
                .unwrap(),
            origin: format!("http://127.0.0.1:{port}"),
            token,
            grant: None,
            issuer: None,
            granted_at: Instant::now(),
        }
        .authorize()
        .await
    }

    pub(super) async fn authorize(mut self) -> Result<Self, String> {
        self.refresh_grant().await?;
        Ok(self)
    }

    async fn refresh_grant(&mut self) -> Result<(), String> {
        self.grant = None;
        let payload = json!({"scope":"favorites:sync"});
        let response = self.send("grant", payload.to_string().into_bytes()).await?;
        let auth: Grant =
            serde_json::from_slice(&body(response, 4096).await?).map_err(|_| INVALID)?;
        if auth.web_launch || auth.grant.trim().is_empty() {
            return Err(INVALID.into());
        }
        let mut header = HeaderValue::from_str(&auth.grant).map_err(|_| INVALID)?;
        header.set_sensitive(true);
        self.grant = Some(header);
        self.granted_at = Instant::now();
        Ok(())
    }

    // A first restore can take longer than the five-minute grant. Recheck
    // the pinned identity and refresh before starting another transfer.
    async fn post(&mut self, action: &str, body: Vec<u8>) -> Result<reqwest::Response, String> {
        if let Some((account, subject)) = &self.issuer {
            let token = account
                .authorization_for(subject)
                .await
                .map_err(|_| "无法取得收藏同步授权，请检查登录状态。")?;
            if token != self.token || self.granted_at.elapsed() >= Duration::from_secs(180) {
                self.token = token;
                self.refresh_grant().await?;
            }
        }
        self.send(action, body).await
    }

    async fn send(&self, action: &str, body: Vec<u8>) -> Result<reqwest::Response, String> {
        #[cfg(not(test))]
        let origin = alinko::ISSUER;
        #[cfg(test)]
        let origin = &self.origin;
        let mime = if action.starts_with("upload/") {
            "application/octet-stream"
        } else {
            "application/json"
        };
        let mut request = self
            .http
            .post(format!("{origin}/betterclip/v1/favorites/{action}"))
            .timeout(Duration::from_secs(120))
            .header(AUTHORIZATION, self.token.clone())
            .header(CONTENT_TYPE, mime);
        if let Some(grant) = &self.grant {
            request = request.header("X-Favorites-Grant", grant.clone());
        }
        request
            .body(body)
            .send()
            .await
            .map_err(|_| NETWORK.to_owned())
    }

    async fn json<T: DeserializeOwned>(
        &mut self,
        action: &str,
        value: serde_json::Value,
    ) -> Result<T, String> {
        let response = self.post(action, value.to_string().into_bytes()).await?;
        decode(response).await
    }

    pub async fn version(&mut self) -> Result<u64, String> {
        Ok(self.json::<Head>("head", json!({})).await?.version)
    }

    pub async fn read(&mut self) -> Result<Snapshot, String> {
        self.json("read", json!({})).await
    }

    pub async fn missing(&mut self, hashes: Vec<&str>) -> Result<Vec<String>, String> {
        Ok(self
            .json::<Missing>("missing", json!({"hashes":hashes}))
            .await?
            .missing)
    }

    pub async fn upload(&mut self, hash: &str, bytes: &[u8]) -> Result<(), String> {
        let response = self.post(&format!("upload/{hash}"), bytes.to_vec()).await?;
        body(response, 1024).await?;
        Ok(())
    }

    pub async fn download(&mut self, hash: &str, length: usize) -> Result<Vec<u8>, String> {
        let response = self
            .post(&format!("download/{hash}"), b"{}".to_vec())
            .await?;
        let data = body(response, length).await?;
        if data.len() != length || crate::model::sha256_hex(&data) != hash {
            return Err("云端收藏附件校验失败。".into());
        }
        Ok(data)
    }

    pub async fn commit(&mut self, change: &Commit) -> Result<Published, String> {
        let bytes = serde_json::to_vec(change).map_err(|_| INVALID)?;
        if bytes.len() > MAX_BODY {
            return Ok(Published::Rejected("收藏元数据超过 64 MiB。".into()));
        }
        let response = self.post("commit", bytes).await?;
        match response.status().as_u16() {
            409 => return Ok(Published::Stale),
            400 | 413 => {
                return Ok(Published::Rejected(
                    message(response.status().as_u16()).into(),
                ))
            }
            _ => {}
        }
        let ack: Head = decode(response).await?;
        if change.base_version.checked_add(1) != Some(ack.version) {
            return Err(INVALID.into());
        }
        Ok(Published::Accepted(ack.version))
    }
}

fn message(status: u16) -> &'static str {
    match status {
        401 | 403 => "收藏同步授权已失效，将重新取得授权。",
        404 => "云端收藏服务或所需资源暂不可用。",
        413 => "收藏数据或附件超出云端容量限制。",
        507 => "云端存储空间不足，本机收藏已保留。",
        400 => "云端拒绝了本次收藏数据，请核对收藏和附件。",
        _ => NETWORK,
    }
}

async fn body(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>, String> {
    if response.status() != reqwest::StatusCode::OK {
        return Err(message(response.status().as_u16()).into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| NETWORK)? {
        if bytes.len() + chunk.len() > limit {
            return Err(INVALID.into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn decode<T: DeserializeOwned>(response: reqwest::Response) -> Result<T, String> {
    serde_json::from_slice(&body(response, MAX_BODY).await?).map_err(|_| INVALID.into())
}

#[cfg(test)]
#[tokio::test]
async fn sync_grant_uses_only_the_sync_scope() {
    use axum::{http::HeaderMap, routing::post, Json, Router};

    let _ = rustls::crypto::ring::default_provider().install_default();
    let app = Router::new().route(
        "/betterclip/v1/favorites/grant",
        post(
            |headers: HeaderMap, Json(data): Json<serde_json::Value>| {
                let response = if headers.get("authorization").and_then(|h| h.to_str().ok())
                    == Some("Bearer fixture")
                    && !headers.contains_key("x-favorites-grant")
                    && data == json!({"scope":"favorites:sync"})
                {
                    json!({"grant":"sync"})
                } else {
                    json!({"grant":""})
                };
                async move { Json(response) }
            },
        ),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = Client::loopback(port, HeaderValue::from_static("Bearer fixture"))
        .await
        .unwrap();
    assert_eq!(client.grant.as_ref().unwrap(), "sync");
    assert!(client.grant.as_ref().unwrap().is_sensitive());
    server.abort();
}
