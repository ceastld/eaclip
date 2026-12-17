//! The issuer, client, JWKS and endpoints are fixed by the EaClip registration.
//! No client secret, cookies, redirects, or response bodies in diagnostics.
use super::{browser::Attempt, Error, Identity, Result, Session, CLIENT_ID, ISSUER};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use reqwest::{Client, Response};
use rsa::{traits::PublicKeyParts, BigUint, Pkcs1v15Sign, RsaPublicKey};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::time::Duration;
use zeroize::{Zeroize, Zeroizing};

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    refresh_token: String,
    id_token: String,
    token_type: String,
    expires_in: u64,
}

impl Drop for Tokens {
    fn drop(&mut self) {
        self.access_token.zeroize();
        self.refresh_token.zeroize();
        self.id_token.zeroize();
    }
}

#[derive(Deserialize)]
struct KeySet {
    keys: Vec<Jwk>,
}

#[derive(Deserialize)]
struct Jwk {
    kid: String,
    kty: String,
    alg: Option<String>,
    #[serde(rename = "use")]
    usage: Option<String>,
    n: Option<String>,
    e: Option<String>,
}

#[derive(Deserialize)]
struct Header {
    kid: String,
    alg: String,
    crit: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: serde_json::Value,
    azp: Option<String>,
    owner: String,
    sub: String,
    #[serde(rename = "tokenType")]
    kind: String,
    nonce: Option<String>,
    exp: u64,
    iat: u64,
    nbf: Option<u64>,
    name: Option<String>,
    preferred_username: Option<String>,
    at_hash: Option<String>,
    c_hash: Option<String>,
}

fn decode(input: &str) -> Result<Vec<u8>> {
    B64.decode(input).map_err(|_| Error::Invalid)
}

fn signed_claims(jwt: &str, keys: &KeySet) -> Result<Claims> {
    let (message, signature) = jwt.rsplit_once('.').ok_or(Error::Invalid)?;
    let (header, payload) = message.split_once('.').ok_or(Error::Invalid)?;
    let header: Header = serde_json::from_slice(&decode(header)?).map_err(|_| Error::Invalid)?;
    if header.alg != "RS256" || header.kid.is_empty() || header.crit.is_some() {
        return Err(Error::Invalid);
    }
    let mut candidates = keys.keys.iter().filter(|key| key.kid == header.kid);
    let jwk = candidates.next().ok_or(Error::Invalid)?;
    if candidates.next().is_some()
        || jwk.kty != "RSA"
        || jwk.alg.as_deref().is_some_and(|alg| alg != "RS256")
        || jwk.usage.as_deref().is_some_and(|usage| usage != "sig")
    {
        return Err(Error::Invalid);
    }
    let n = decode(jwk.n.as_deref().ok_or(Error::Invalid)?)?;
    let e = decode(jwk.e.as_deref().ok_or(Error::Invalid)?)?;
    let key = RsaPublicKey::new(BigUint::from_bytes_be(&n), BigUint::from_bytes_be(&e))
        .map_err(|_| Error::Invalid)?;
    if key.n().bits() < 2048 {
        return Err(Error::Invalid);
    }
    key.verify(
        Pkcs1v15Sign::new::<Sha256>(),
        &Sha256::digest(message.as_bytes()),
        &decode(signature)?,
    )
    .map_err(|_| Error::Invalid)?;
    serde_json::from_slice(&decode(payload)?).map_err(|_| Error::Invalid)
}

fn half_hash(data: &str) -> String {
    B64.encode(&Sha256::digest(data.as_bytes())[..16])
}

enum Proof<'a> {
    Login { nonce: &'a str, code: &'a str },
    Refresh { subject: &'a str },
}

fn validate(c: Claims, tokens: &Tokens, proof: Proof<'_>, now: u64) -> Result<Identity> {
    let aud = match &c.aud {
        serde_json::Value::Array(a) if a.len() == 1 => a[0].as_str(),
        v => v.as_str(),
    };
    if c.iss != ISSUER
        || aud != Some(CLIENT_ID)
        || c.owner != "alinko"
        || c.kind != "id-token"
        || c.azp.as_deref().is_some_and(|v| v != CLIENT_ID)
        || !(1..=255).contains(&c.sub.len())
        || !c.sub.bytes().all(|b| b.is_ascii_graphic())
        || c.exp <= now + 30
        || c.exp <= c.iat
        || c.iat > now + 60
        || now.saturating_sub(c.iat) > 360
        || c.nbf.is_some_and(|v| v > now + 60)
        || !(31..=86400).contains(&tokens.expires_in)
        || !tokens.token_type.eq_ignore_ascii_case("Bearer")
        || [&tokens.access_token, &tokens.refresh_token]
            .iter()
            .any(|t| t.is_empty() || !t.bytes().all(|b| b.is_ascii_graphic()))
        || c.at_hash
            .is_some_and(|v| v != half_hash(&tokens.access_token))
    {
        return Err(Error::Invalid);
    }
    match proof {
        Proof::Login { nonce, code }
            if c.nonce.as_deref() != Some(nonce)
                || c.c_hash.is_some_and(|v| v != half_hash(code)) =>
        {
            return Err(Error::Invalid)
        }
        Proof::Refresh { subject } if subject != c.sub => return Err(Error::Invalid),
        _ => {}
    }
    let name = [c.name, c.preferred_username]
        .into_iter()
        .flatten()
        .map(|name| {
            name.trim()
                .chars()
                .filter(|ch| {
                    !ch.is_control()
                        && !matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                })
                .take(80)
                .collect::<String>()
        })
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| "Alinko".to_string());
    Ok(Identity {
        subject: c.sub,
        display_name: name,
        expires_at: c.exp.min(now + tokens.expires_in),
    })
}

pub(super) fn client() -> Result<Client> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("EaClip/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(18))
        .build()
        .map_err(|_| Error::Network)
}

pub(super) async fn body(mut response: Response) -> Result<Zeroizing<Vec<u8>>> {
    let mut data = Zeroizing::new(Vec::new());
    while let Some(chunk) = response.chunk().await.map_err(|_| Error::Network)? {
        if data.len() + chunk.len() > 256 * 1024 {
            return Err(Error::Invalid);
        }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

async fn exchange(form: &[(&str, &str)], proof: Proof<'_>) -> Result<Session> {
    let client = client()?;
    // Fetch keys before attempting a one-use exchange or rotating a refresh token.
    let key_response = client
        .get(format!("{ISSUER}/.well-known/jwks"))
        .send()
        .await
        .and_then(Response::error_for_status)
        .map_err(|_| Error::Network)?;
    let keys: KeySet =
        serde_json::from_slice(&body(key_response).await?).map_err(|_| Error::Invalid)?;
    let response = client
        .post(format!("{ISSUER}/api/login/oauth/access_token"))
        .form(form)
        .send()
        .await
        .map_err(|_| Error::Network)?;
    let status = response.status();
    if status.is_server_error() || status.as_u16() == 429 {
        return Err(Error::Network);
    }
    let data = body(response).await?;
    #[derive(Deserialize)]
    struct Failure {
        error: String,
    }
    if let Ok(failure) = serde_json::from_slice::<Failure>(&data) {
        return Err(match failure.error.as_str() {
            "invalid_grant" | "expired_token" => Error::Expired,
            "access_denied" => Error::Denied,
            "temporarily_unavailable" | "server_error" => Error::Network,
            _ => Error::Invalid,
        });
    }
    if !status.is_success() {
        return Err(Error::Invalid);
    }
    let mut tokens: Tokens = serde_json::from_slice(&data).map_err(|_| Error::Invalid)?;
    let claims = signed_claims(&tokens.id_token, &keys)?;
    let identity = validate(claims, &tokens, proof, super::now())?;
    Ok(Session {
        identity,
        access: std::mem::take(&mut tokens.access_token),
        refresh: std::mem::take(&mut tokens.refresh_token),
    })
}

pub(super) async fn login(attempt: &Attempt, code: &str) -> Result<Session> {
    exchange(
        &[
            ("grant_type", "authorization_code"),
            ("client_id", CLIENT_ID),
            ("code", code),
            ("redirect_uri", &attempt.redirect),
            ("code_verifier", &attempt.verifier),
        ],
        Proof::Login {
            nonce: &attempt.nonce,
            code,
        },
    )
    .await
}

pub(super) async fn refresh(session: &Session) -> Result<Session> {
    exchange(
        &[
            ("grant_type", "refresh_token"),
            ("client_id", CLIENT_ID),
            ("refresh_token", &session.refresh),
        ],
        Proof::Refresh {
            subject: &session.identity.subject,
        },
    )
    .await
}

pub(super) async fn revoke(session: &Session) -> Result<()> {
    let response = client()?
        .post(format!("{ISSUER}/api/login/oauth/revoke"))
        .form(&[
            ("client_id", CLIENT_ID),
            ("token_type_hint", "refresh_token"),
            ("token", session.refresh.as_str()),
        ])
        .send()
        .await
        .map_err(|_| Error::Network)?;
    if response.status().as_u16() != 200 || !body(response).await?.is_empty() {
        return Err(Error::Network);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tokens() -> Tokens {
        Tokens {
            access_token: "fixture-access".into(),
            refresh_token: "fixture-refresh".into(),
            id_token: "fixture-id".into(),
            token_type: "Bearer".into(),
            expires_in: 3600,
        }
    }

    fn claims() -> serde_json::Value {
        json!({
            "iss":ISSUER, "aud":[CLIENT_ID], "azp":CLIENT_ID, "owner":"alinko", "sub":"subject",
            "tokenType":"id-token", "nonce":"nonce", "iat":1000, "nbf":1000, "exp":4600,
            "name":" 测试\u{202e}用户 ", "preferred_username":"fixture",
            "at_hash":half_hash("fixture-access"), "c_hash":half_hash("fixture-code")
        })
    }

    #[test]
    fn sign_in_is_bound_to_client_issuer_code_nonce_and_lifetime() {
        let check = |value| {
            validate(
                serde_json::from_value(value).unwrap(),
                &tokens(),
                Proof::Login {
                    nonce: "nonce",
                    code: "fixture-code",
                },
                1010,
            )
        };
        let identity = check(claims()).unwrap();
        assert_eq!(identity.subject, "subject");
        assert_eq!(identity.display_name, "测试用户");
        for (key, wrong) in [
            ("iss", json!("other")),
            ("aud", json!("other")),
            ("azp", json!("other")),
            ("owner", json!("other")),
            ("sub", json!("")),
            ("nonce", json!("other")),
            ("tokenType", json!("access-token")),
            ("iat", json!(500)),
            ("exp", json!(1001)),
            ("nbf", json!(1200)),
            ("at_hash", json!("wrong")),
            ("c_hash", json!("wrong")),
        ] {
            let mut value = claims();
            value[key] = wrong;
            assert_eq!(check(value), Err(Error::Invalid), "{key}");
        }
    }

    #[test]
    fn refresh_never_switches_the_signed_in_user() {
        let mut value = claims();
        value.as_object_mut().unwrap().remove("nonce");
        let check = |subject| {
            validate(
                serde_json::from_value(value.clone()).unwrap(),
                &tokens(),
                Proof::Refresh { subject },
                1010,
            )
        };
        assert_eq!(check("subject").unwrap().subject, "subject");
        assert_eq!(check("different"), Err(Error::Invalid));
    }

    #[test]
    fn verify_real_signature_and_reject_modified_body_or_duplicate_key() {
        use rand::{rngs::StdRng, SeedableRng};
        let private = rsa::RsaPrivateKey::new(&mut StdRng::seed_from_u64(5487), 2048).unwrap();
        let jwk = json!({"alg":"RS256","kid":"test","use":"sig","kty":"RSA",
            "n":B64.encode(private.n().to_bytes_be()),"e":B64.encode(private.e().to_bytes_be())});
        let mut keys = KeySet {
            keys: vec![serde_json::from_value(jwk.clone()).unwrap()],
        };
        let header = B64.encode(br#"{"alg":"RS256","kid":"test"}"#);
        let message = format!(
            "{header}.{}",
            B64.encode(serde_json::to_vec(&claims()).unwrap())
        );
        let sig = B64.encode(
            private
                .sign(
                    Pkcs1v15Sign::new::<Sha256>(),
                    &Sha256::digest(message.as_bytes()),
                )
                .unwrap(),
        );
        let jwt = format!("{message}.{sig}");
        assert_eq!(signed_claims(&jwt, &keys).unwrap().sub, "subject");
        let mut modified = claims();
        modified["sub"] = json!("someone-else");
        let wrong = format!(
            "{header}.{}.{sig}",
            B64.encode(serde_json::to_vec(&modified).unwrap())
        );
        assert!(signed_claims(&wrong, &keys).is_err());
        keys.keys.push(serde_json::from_value(jwk).unwrap());
        assert!(signed_claims(&jwt, &keys).is_err());
    }
}
