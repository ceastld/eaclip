//! Native authorization code flow. The port and PKCE material live for one attempt.
use super::{Error, Result, CLIENT_ID, ISSUER};
use axum::{
    extract::{RawQuery, State},
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::get,
    Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};
use tokio::{net::TcpListener, sync::oneshot};
use url::Url;
use zeroize::Zeroizing;

const PATH: &str = "/oauth/callback";

fn random() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::getrandom(&mut bytes).map_err(|_| Error::Browser)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(super) struct Attempt {
    pub redirect: String,
    pub verifier: Zeroizing<String>,
    pub nonce: String,
    state: String,
    host: String,
}

impl Attempt {
    fn new(port: u16) -> Result<Self> {
        let host = format!("127.0.0.1:{port}");
        Ok(Self {
            redirect: format!("http://{host}{PATH}"),
            verifier: Zeroizing::new(random()?),
            state: random()?,
            nonce: random()?,
            host,
        })
    }

    fn url(&self) -> Url {
        let mut url = Url::parse(&format!("{ISSUER}/login/oauth/authorize")).unwrap();
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(self.verifier.as_bytes()));
        url.query_pairs_mut().extend_pairs([
            ("client_id", CLIENT_ID),
            ("response_type", "code"),
            ("redirect_uri", &self.redirect),
            ("scope", "openid profile offline_access"),
            ("state", &self.state),
            ("nonce", &self.nonce),
            ("code_challenge_method", "S256"),
            ("code_challenge", &challenge),
        ]);
        url
    }

    // Unrelated localhost requests must not consume the user's pending login.
    fn parse(&self, host: &str, query: &str) -> Option<Result<String>> {
        if host != self.host || query.len() > 8192 {
            return None;
        }
        let (mut state, mut code, mut error, mut issuer) = (None, None, None, None);
        for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
            let slot = match k.as_ref() {
                "state" => &mut state,
                "code" => &mut code,
                "error" => &mut error,
                "iss" => &mut issuer,
                _ => continue,
            };
            if slot.replace(v.into_owned()).is_some() {
                return None;
            }
        }
        if state.as_ref() != Some(&self.state) || issuer.is_some_and(|s| s != ISSUER) {
            return None;
        }
        match (code, error) {
            (Some(s), None)
                if (1..=2048).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic()) =>
            {
                Some(Ok(s))
            }
            (None, Some(_)) => Some(Err(Error::Denied)),
            _ => None,
        }
    }
}

struct Callback {
    attempt: Arc<Attempt>,
    done: parking_lot::Mutex<Option<oneshot::Sender<Result<String>>>>,
}

async fn callback(
    State(cb): State<Arc<Callback>>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    let Some(result) = cb.attempt.parse(host, query.as_deref().unwrap_or("")) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let message = if result.is_ok() {
        "已收到授权，请返回 BetterClip 查看登录结果。"
    } else {
        "未完成授权，可以关闭此页面。"
    };
    let Some(done) = cb.done.lock().take() else {
        return StatusCode::GONE.into_response();
    };
    if done.send(result).is_err() {
        return StatusCode::GONE.into_response();
    }
    ([
        ("cache-control", "no-store"),
        ("referrer-policy", "no-referrer"),
        ("content-security-policy", "default-src 'none'; frame-ancestors 'none'; base-uri 'none'"),
    ], Html(format!("<!doctype html><meta charset=utf-8><title>BetterClip</title><h1>BetterClip</h1><p>{message}</p>"))).into_response()
}

pub(super) async fn authorize() -> Result<(Arc<Attempt>, String)> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|_| Error::Browser)?;
    let attempt = Arc::new(Attempt::new(
        listener.local_addr().map_err(|_| Error::Browser)?.port(),
    )?);
    let url = attempt.url();
    open::that_detached(url.as_str()).map_err(|_| Error::Browser)?;
    let code = wait(listener, attempt.clone()).await?;
    Ok((attempt, code))
}

async fn wait(listener: TcpListener, attempt: Arc<Attempt>) -> Result<String> {
    let (done, received) = oneshot::channel();
    let router = Router::new()
        .route(PATH, get(callback))
        .with_state(Arc::new(Callback {
            attempt,
            done: parking_lot::Mutex::new(Some(done)),
        }));
    let (stop, stopped) = oneshot::channel::<()>();
    let serve = async {
        axum::serve(listener, router)
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .await
    };
    tokio::pin!(serve);
    let result = tokio::select! {
        result = received => result.map_err(|_| Error::Browser)?,
        _ = &mut serve => return Err(Error::Browser),
        _ = tokio::time::sleep(Duration::from_secs(300)) => return Err(Error::Timeout),
    };
    let _ = stop.send(());
    let _ = tokio::time::timeout(Duration::from_secs(1), serve).await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn real_loopback_ignores_unrelated_callbacks_then_consumes_once() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let socket = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let a = Arc::new(Attempt::new(socket.local_addr().unwrap().port()).unwrap());
        let url = a.url();
        let params: std::collections::HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(params["code_challenge_method"], "S256");
        assert_eq!(params["redirect_uri"], a.redirect);
        assert_eq!(
            params["code_challenge"],
            URL_SAFE_NO_PAD.encode(Sha256::digest(a.verifier.as_bytes()))
        );
        assert!(!url.as_str().contains(a.verifier.as_str()));
        assert_ne!(a.nonce, a.state);
        let server = tokio::spawn(wait(socket, a.clone()));
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        for query in [
            "state=bad&code=no".to_string(),
            format!("state={}&code=a&code=b", a.state),
            format!("state={}&code=a&iss=wrong", a.state),
        ] {
            let r = client
                .get(format!("{}?{query}", a.redirect))
                .send()
                .await
                .unwrap();
            assert_eq!(r.status(), StatusCode::BAD_REQUEST);
        }
        let url = format!("{}?state={}&code=fixture-code", a.redirect, a.state);
        assert_eq!(
            client
                .get(&url)
                .header("Host", "example.org")
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
        let r = client.get(&url).send().await.unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        assert!(!r.text().await.unwrap().contains("fixture-code"));
        assert_eq!(server.await.unwrap().unwrap(), "fixture-code");
        assert!(client.get(url).send().await.is_err());
    }

    #[test]
    fn denial_requires_matching_state() {
        let a = Attempt::new(41234).unwrap();
        assert_eq!(
            a.parse(&a.host, &format!("state={}&error=access_denied", a.state)),
            Some(Err(Error::Denied))
        );
        assert!(a
            .parse("evil.example", "state=no&error=access_denied")
            .is_none());
    }
}
