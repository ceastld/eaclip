//! Validate complete HTTP(S) destinations. Only the plain-text hover reader
//! can also offer individual addresses found inside a paragraph.
#[path = "macos_inline_links.rs"]
mod inline;
pub use inline::{hover_addresses, MacInlineAddress};
use url::{Host, Url};

const MAX_URL_BYTES: usize = 2048;

fn invalid_char(ch: char) -> bool {
    ch.is_control()
        || ch.is_whitespace()
        || matches!(
            ch,
            '\\' | '<' | '>' | '"' | '\u{ad}' | '\u{61c}' | '\u{180e}'
                | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{feff}'
        )
}

fn credential_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase().replace('-', "_");
    matches!(
        key.as_str(),
        "password"
            | "passwd"
            | "pwd"
            | "secret"
            | "token"
            | "apikey"
            | "api_key"
            | "private_key"
            | "authorization"
            | "passwordreset"
            | "密码"
            | "口令"
            | "密钥"
            | "令牌"
            | "验证码"
    ) || key.ends_with("_token")
        || key.ends_with("_secret")
        || key.ends_with("_password")
}

fn valid_escapes(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            i += 1;
            continue;
        }
        let Some(pair) = value.get(i + 1..i + 3) else {
            return false;
        };
        if !pair.bytes().all(|b| b.is_ascii_hexdigit())
            || u8::from_str_radix(pair, 16).is_ok_and(|b| b.is_ascii_control())
        {
            return false;
        }
        i += 3;
    }
    true
}

/// The result is the exact ASCII serialization used for the OS handoff,
/// including an IDNA host and percent-encoded Unicode paths when needed.
pub fn validated_url(body: &str) -> Option<String> {
    if body.len() > MAX_URL_BYTES || body.chars().any(invalid_char) || !valid_escapes(body) {
        return None;
    }
    let (scheme, rest) = body.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains(['@', '%']) || authority.ends_with(':') {
        return None;
    }
    let url = Url::parse(body).ok()?;
    if url.cannot_be_a_base()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.as_str().len() > MAX_URL_BYTES
        || !url.as_str().is_ascii()
    {
        return None;
    }
    // Do not silently reinterpret an abbreviated or octal host as an IP.
    match url.host()? {
        Host::Ipv4(ip) if authority.split(':').next()? != ip.to_string() => return None,
        Host::Domain(domain) if domain.trim_end_matches('.').split('.').any(str::is_empty) => {
            return None
        }
        _ => {}
    }
    if url.query_pairs().any(|(k, _)| credential_key(&k))
        || url.fragment().is_some_and(|hash| {
            let args = hash.split_once('?').map_or(hash, |(_, q)| q);
            url::form_urlencoded::parse(args.as_bytes()).any(|(k, _)| credential_key(&k))
        })
    {
        return None;
    }
    Some(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_link_normalizes_only_complete_http_addresses() {
        for (input, expected) in [
            (
                "HTTPS://EXAMPLE.invalid:443/docs?a=1&b=2#test",
                "https://example.invalid/docs?a=1&b=2#test",
            ),
            ("http://127.0.0.1:9000/", "http://127.0.0.1:9000/"),
            ("https://[::1]/a%20b", "https://[::1]/a%20b"),
            (
                "https://例子.测试/文",
                "https://xn--fsqu00a.xn--0zwm56d/%E6%96%87",
            ),
        ] {
            let normalized = validated_url(input).unwrap();
            assert_eq!(normalized, expected);
            assert_eq!(validated_url(&normalized).as_deref(), Some(expected));
        }
        let mut limit = "https://example.invalid/".to_owned();
        limit.push_str(&"x".repeat(MAX_URL_BYTES - limit.len()));
        assert!(validated_url(&limit).is_some());
        limit.push('x');
        assert!(validated_url(&limit).is_none());
        assert!(validated_url(&format!("https://example.invalid/{}", "文".repeat(300))).is_none());
    }

    #[test]
    fn macos_link_rejects_embedded_targets_credentials_and_ambiguous_input() {
        for input in [
            "",
            "example.invalid",
            " https://example.invalid",
            "https://one.invalid\nhttps://two.invalid",
            "see https://example.invalid",
            "<https://example.invalid>",
            "https://example.invalid/\0",
            "https:example.invalid",
            "https:///example.invalid",
            "file:///private/test",
            "mailto:abc",
            "data:text/html,hello",
            "javascript:noop",
            "quicker://run",
            "https://a.invalid:/",
            "https://a.invalid:70000/",
            "https://a.invalid\\b",
            "http://127.1/",
            "http://0177.0.0.1/",
            "https://bad..host",
            "https://x.invalid/%",
            "http://a.invalid/\u{202e}test",
            "https://a.invalid/%0d%0a",
            "https://ho%73t.invalid",
            "https://a.invalid/@\u{200b}b",
            "https://@a.invalid",
            "https://user:pw@a.invalid",
            "https://a.invalid?access_token=x",
            "https://a.invalid/#refresh-token=x",
            "https://a.invalid?%70assword=x",
        ] {
            assert!(validated_url(input).is_none(), "{input:?}");
        }
    }
}
