//! The host owns URL parsing, IDNA conversion and sensitive-text policy.
//! A scan is untrusted even after normalization. Require one explicit web URL
//! and an identical second validation of the exact ASCII target shown by AppKit.
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::OnceLock;

type Validator = fn(&str) -> Option<String>;
static VALIDATOR: OnceLock<Validator> = OnceLock::new();
const MAX_URL: usize = 2048;

/// Install once at startup. Without a host policy, scans are review-only.
pub fn install_url_validator(validator: fn(&str) -> Option<String>) {
    let _ = VALIDATOR.set(validator);
}

fn hidden(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\\' | '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
        )
}

fn web_text(text: &str) -> Option<&str> {
    if !(1..=MAX_URL).contains(&text.len()) || text.chars().any(|c| c.is_whitespace() || hidden(c))
    {
        return None;
    }
    let (scheme, rest) = text.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains(['@', '%']) || authority.ends_with(':') {
        return None;
    }
    // The system handoff uses the original, normalized escapes. Inspect a
    // decoded copy only to reject controls, bidi overrides and nested URLs.
    let mut bytes = rest.bytes();
    let mut decoded = Vec::with_capacity(rest.len());
    while let Some(byte) = bytes.next() {
        decoded.push(if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            (16 * high + low) as u8
        } else {
            byte
        });
    }
    let visible = std::str::from_utf8(&decoded).ok()?;
    if visible.chars().any(hidden) || visible.contains("://") {
        return None;
    }
    Some(authority)
}

// No DNS lookup or network request. Reject local names and literal private,
// loopback, link-local, multicast and special-use addresses at the UI boundary.
fn public_authority(authority: &str) -> bool {
    let (host, port) = if authority.starts_with('[') {
        let Some((host, tail)) = authority.split_once(']') else {
            return false;
        };
        if !tail.is_empty() && !tail.starts_with(':') {
            return false;
        }
        (host, tail.strip_prefix(':'))
    } else {
        authority
            .split_once(':')
            .map_or((authority, None), |(host, port)| (host, Some(port)))
    };
    if port.is_some_and(|p| p.parse::<u16>().is_err() || p == "0" || p.starts_with('+')) {
        return false;
    }
    if let Some(literal) = host.strip_prefix('[') {
        return literal.parse::<Ipv6Addr>().is_ok_and(|ip| {
            let segments = ip.segments();
            (0x2000..0x4000).contains(&segments[0])
                && !matches!(segments, [0x2001, 0xdb8, ..] | [0x2002, ..])
        });
    }
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        let [first, second, ..] = ip.octets();
        return !ip.is_private()
            && !ip.is_loopback()
            && !ip.is_link_local()
            && !ip.is_documentation()
            && (1..224).contains(&first)
            && !(first == 100 && (64..128).contains(&second))
            && !(first == 198 && matches!(second, 18 | 19))
            && !matches!(ip.octets(), [192, 0, 0, _] | [192, 88, 99, _]);
    }
    let Some((_, suffix)) = host.rsplit_once('.') else {
        return false;
    };
    host.len() <= 253
        && !host.ends_with(".home.arpa")
        && !matches!(suffix, "localhost" | "local" | "internal" | "lan")
        && suffix.bytes().any(|b| b.is_ascii_alphabetic())
        && host.split('.').all(|part| {
            (1..=63).contains(&part.len())
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn destination(raw: &str, policy: Option<Validator>) -> Option<String> {
    let validate = policy?;
    web_text(raw)?;
    let normalized = validate(raw)?;
    if !normalized.is_ascii() || !public_authority(web_text(&normalized)?) {
        return None;
    }
    (validate(&normalized)? == normalized).then_some(normalized)
}

#[cfg_attr(target_os = "macos", no_mangle)]
unsafe extern "C" fn rustshot_direct_qr_url(
    input: *const u8,
    length: usize,
    output: *mut u8,
    capacity: usize,
) -> usize {
    if input.is_null() || output.is_null() || !(1..=MAX_URL).contains(&length) {
        return 0;
    }
    // AppKit lends separate buffers for this synchronous call.
    let bytes = unsafe { std::slice::from_raw_parts(input, length) };
    let Ok(text) = std::str::from_utf8(bytes) else {
        return 0;
    };
    let Ok(Some(url)) = std::panic::catch_unwind(|| destination(text, VALIDATOR.get().copied()))
    else {
        return 0;
    };
    if url.len() > capacity {
        return 0;
    }
    unsafe { std::ptr::copy_nonoverlapping(url.as_ptr(), output, url.len()) };
    url.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(input: &str) -> Option<String> {
        match input {
            "HTTPS://例子.测试/文" => Some("https://xn--fsqu00a.xn--0zwm56d/%E6%96%87".into()),
            "https://example.invalid/?token=s" => None,
            "https://changed.invalid/" => Some("https://next.invalid/".into()),
            "https://next.invalid/" => Some("https://other.invalid/".into()),
            _ => Some(input.to_owned()),
        }
    }

    #[test]
    fn macos_direct_qr_requires_one_stable_host_validated_web_target() {
        assert_eq!(destination("https://example.invalid/", None), None);
        assert_eq!(
            destination("HTTPS://例子.测试/文", Some(policy)).as_deref(),
            Some("https://xn--fsqu00a.xn--0zwm56d/%E6%96%87")
        );
        for target in [
            "https://example.invalid:8443/a%20b?q=3#anchor",
            "http://example.invalid/",
        ] {
            assert_eq!(destination(target, Some(policy)).as_deref(), Some(target));
        }
        for input in [
            "www.example.invalid",
            "file:///tmp/example",
            "javascript:open(1)",
            "https://a.invalid\nhttps://b.invalid",
            " https://example.invalid/",
            "https://one.invalid/?redirect=https%3A%2F%2Ftwo.invalid",
            "https://user:secret@example.invalid/",
            "https://example.invalid/?token=s",
            "https://example.invalid/%E2%80%AE",
            "https://example.invalid/%00",
            "https://example.invalid/\\",
            "https://example.invalid/%zz",
            "https://example.invalid:65536",
            "https://changed.invalid/",
        ] {
            assert!(destination(input, Some(policy)).is_none());
        }
        let long = format!("https://example.invalid/{}", "x".repeat(MAX_URL));
        assert!(destination(&long, Some(policy)).is_none());
    }

    #[test]
    fn macos_direct_qr_rejects_local_destinations_and_invalid_buffers() {
        for host in [
            "localhost",
            "router.local",
            "box.internal",
            "printer.home.arpa",
            "test.lan",
            "127.0.0.1:3000",
            "10.0.0.2",
            "0.0.0.0",
            "172.16.5.4",
            "100.65.1.2",
            "192.168.0.1",
            "169.254.169.254",
            "[::1]",
            "[fe80::1]",
            "[::ffff:7f00:1]",
        ] {
            assert!(destination(&format!("https://{host}/"), Some(policy)).is_none());
        }
        let mut buffer = [42; 32];
        for input in [&[][..], &[255][..]] {
            assert_eq!(
                unsafe {
                    rustshot_direct_qr_url(
                        input.as_ptr(),
                        input.len(),
                        buffer.as_mut_ptr(),
                        buffer.len(),
                    )
                },
                0
            );
            assert_eq!(buffer, [42; 32]);
        }
    }
}
