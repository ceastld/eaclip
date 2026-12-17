//! Native authorization code flow. The port and PKCE material live for one attempt.
use super::{Error, Result, ISSUER};
use axum::{
    extract::{RawQuery, State},
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::get,
    Router,
};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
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
    port: u16,
}

impl Attempt {
    fn new(port: u16) -> Result<Self> {
        let host = format!("127.0.0.1:{port}");
        Ok(Self {
            redirect: format!("http://{host}{PATH}"),
            verifier: Zeroizing::new(random()?),
            state: random()?,
            nonce: random()?,
            port,
        })
    }

    fn url(&self) -> Url {
        // The account page supplies the fixed client, scope and loopback path.
        // Keep per-attempt values out of the web server's request URL.
        let mut url = Url::parse("https://alinko.cc/account?app=eaclip").unwrap();
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(self.verifier.as_bytes()));
        let fragment = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("port", &self.port.to_string())
            .append_pair("state", &self.state)
            .append_pair("nonce", &self.nonce)
            .append_pair("code_challenge", &challenge)
            .finish();
        url.set_fragment(Some(&fragment));
        url
    }

    // Unrelated localhost requests must not consume the user's pending login.
    fn parse(&self, host: &str, query: &str) -> Option<Result<String>> {
        if host != format!("127.0.0.1:{}", self.port) || query.len() > 8192 {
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

enum CallbackPage {
    Received,
    Denied,
    Invalid,
    Gone,
}

impl IntoResponse for CallbackPage {
    fn into_response(self) -> Response {
        // The app still needs to exchange the code and validate the session.
        let (status, state, title, message, symbol) = match self {
            Self::Received => (
                StatusCode::OK,
                "received",
                "EaClip 已收到授权",
                "请返回 EaClip 查看登录结果。",
                "m6.5 12 3.5 3.5 7.5-7.5",
            ),
            Self::Denied => (
                StatusCode::OK,
                "denied",
                "未完成授权",
                "如需登录，请返回 EaClip 重试。",
                "M7 12h10",
            ),
            Self::Invalid => (
                StatusCode::BAD_REQUEST,
                "invalid",
                "登录链接无效",
                "请从 EaClip 重新发起登录。",
                "M12 6.5v6m0 4.5v.1",
            ),
            Self::Gone => (
                StatusCode::GONE,
                "gone",
                "登录请求已结束",
                "请返回 EaClip 查看结果或重新登录。",
                "M12 6v6l4 2",
            ),
        };
        // Browsers normalize HTML line endings before checking inline CSP hashes.
        let style = include_str!("browser/callback.css").replace("\r\n", "\n");
        let script = include_str!("browser/callback.js").replace("\r\n", "\n");
        let policy = format!(
            "default-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'; \
             style-src 'sha256-{}'; script-src 'sha256-{}'",
            STANDARD.encode(Sha256::digest(&style)),
            STANDARD.encode(Sha256::digest(&script)),
        );
        let page = format!(
            include_str!("browser/callback.html"),
            state = state,
            symbol = symbol,
            title = title,
            message = message,
            style = style,
            script = script,
        );
        (
            status,
            [
                ("cache-control", "no-store"),
                ("referrer-policy", "no-referrer"),
                ("content-security-policy", &policy),
            ],
            Html(page),
        )
            .into_response()
    }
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
        return CallbackPage::Invalid.into_response();
    };
    let page = if result.is_ok() {
        CallbackPage::Received
    } else {
        CallbackPage::Denied
    };
    let Some(done) = cb.done.lock().take() else {
        return CallbackPage::Gone.into_response();
    };
    if done.send(result).is_err() {
        return CallbackPage::Gone.into_response();
    }
    page.into_response()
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
        assert_eq!(
            &url[..url::Position::AfterQuery],
            "https://alinko.cc/account?app=eaclip"
        );
        let params: std::collections::HashMap<_, _> =
            url::form_urlencoded::parse(url.fragment().unwrap().as_bytes()).collect();
        assert_eq!(params.len(), 4);
        assert_eq!(params["state"], a.state);
        assert_eq!(params["nonce"], a.nonce);
        assert_eq!(
            format!("http://127.0.0.1:{}/oauth/callback", params["port"]),
            a.redirect
        );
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
            let html = r.text().await.unwrap();
            assert!(html.contains("<h1>登录链接无效</h1>"));
            assert!(!html.contains(&a.state));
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
        assert_eq!(r.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(r.headers()[header::REFERRER_POLICY], "no-referrer");
        let csp = r.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .to_owned();
        let html = r.text().await.unwrap();
        assert!(html.contains("<h1>EaClip 已收到授权</h1>"));
        assert!(!html.contains("登录成功"));
        assert!(!html.contains("fixture-code"));
        assert!(!html.contains(&a.state));
        assert!(csp.contains("default-src 'none'"));
        for tag in ["style", "script"] {
            let (_, rest) = html.split_once(&format!("<{tag}>")).unwrap();
            let (content, _) = rest.split_once(&format!("</{tag}>")).unwrap();
            let hash = STANDARD.encode(Sha256::digest(content.replace("\r\n", "\n")));
            assert!(csp.contains(&format!("{tag}-src 'sha256-{hash}'")));
        }
        assert_eq!(server.await.unwrap().unwrap(), "fixture-code");
        assert!(client.get(url).send().await.is_err());
    }

    #[tokio::test]
    async fn denial_and_repeated_callback_show_distinct_pages() {
        let attempt = Arc::new(Attempt::new(41234).unwrap());
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, "127.0.0.1:41234".parse().unwrap());
        let query = format!("state={}&error=fixture-denial", attempt.state);
        let (done, received) = oneshot::channel();
        let cb = Arc::new(Callback {
            attempt,
            done: parking_lot::Mutex::new(Some(done)),
        });
        for (status, title) in [
            (StatusCode::OK, "未完成授权"),
            (StatusCode::GONE, "登录请求已结束"),
        ] {
            let response = callback(
                State(cb.clone()),
                headers.clone(),
                RawQuery(Some(query.clone())),
            )
            .await;
            assert_eq!(response.status(), status);
            let body = axum::body::to_bytes(response.into_body(), 65536)
                .await
                .unwrap();
            let html = std::str::from_utf8(&body).unwrap();
            assert!(html.contains(&format!("<h1>{title}</h1>")));
            assert!(!html.contains("fixture-denial"));
            assert!(!html.contains(&cb.attempt.state));
        }
        assert_eq!(received.await.unwrap(), Err(Error::Denied));
    }

    #[test]
    fn denial_requires_matching_state() {
        let a = Attempt::new(41234).unwrap();
        assert_eq!(
            a.parse(
                "127.0.0.1:41234",
                &format!("state={}&error=access_denied", a.state)
            ),
            Some(Err(Error::Denied))
        );
        assert!(a
            .parse("evil.example", "state=no&error=access_denied")
            .is_none());
    }
}
