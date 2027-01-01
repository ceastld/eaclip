//! A hover card displays one page. Never interpret an arbitrary selection,
//! truncated token, rich link label or shell path as a destination.
use super::validated_url;
use crate::content_links::{collect_inline_links, InlineLink, OpenTarget};
use std::ops::Range;

#[derive(Clone, Debug)]
pub struct MacInlineAddress {
    range: Range<usize>,
    offset: usize,
    address: String,
    digest: blake3::Hash,
}

impl MacInlineAddress {
    /// UTF-8 byte offsets within the displayed page.
    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn matches(&self, text: &str) -> bool {
        self.digest == blake3::hash(text.as_bytes())
            && text
                .get(self.offset + self.range.start..self.offset + self.range.end)
                .and_then(validated_url)
                .as_deref()
                == Some(self.address.as_str())
    }
}

fn boundary(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            '，' | '。'
                | '：'
                | '、'
                | '！'
                | '；'
                | '？'
                | '“'
                | '”'
                | '（'
                | '）'
                | '《'
                | '》'
        )
}

// Reject inner targets in file URLs and command-line assignments.
fn valid_start(text: &str, start: usize) -> bool {
    !text[..start]
        .chars()
        .next_back()
        .is_some_and(|c| !boundary(c) && !matches!(c, '<' | '(' | '[' | '"' | '\'' | '【'))
}

// The shared highlighter stops at prose punctuation. A following open
// bracket may instead begin part of the path or query. Never open a prefix.
fn cut_token(raw: &str, tail: &str) -> bool {
    raw.ends_with('…') || tail.starts_with(['…', '(', '[', '{', '\'']) || tail.starts_with("...")
}

/// Preserve the spelling shown in the list. Normalization can hide a truncated
/// target or turn a misleading numeric host into a different address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacListAddress {
    raw: String,
    address: String,
}

impl MacListAddress {
    pub fn from_display(
        text: &str,
        link: &InlineLink,
        sensitive: fn(&str) -> bool,
    ) -> Option<Self> {
        let OpenTarget::Http(address) = &link.target else {
            return None;
        };
        let raw = text.get(link.range.clone())?;
        let tail = &text[link.range.end..];
        if raw.is_empty()
            || raw.len() > super::MAX_URL_BYTES
            || !valid_start(text, link.range.start)
            || cut_token(raw, tail)
        {
            return None;
        }
        // The shared recognizer also accepts bare domains with a public suffix.
        let checked = if raw.contains("://") {
            validated_url(raw)?
        } else {
            validated_url(&format!("https://{raw}"))?
        };
        if checked != *address || sensitive(raw) || sensitive(&checked) {
            return None;
        }
        Some(Self {
            raw: raw.to_owned(),
            address: checked,
        })
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn matches_body(&self, body: &str) -> bool {
        body.len() <= 1024 * 1024
            && collect_inline_links(body).iter().any(|link| {
                body.get(link.range.clone()) == Some(self.raw.as_str())
                    && Self::from_display(body, link, |_| false).as_ref() == Some(self)
            })
    }
}

/// Invoke the shared recognizer only on complete tokens within a single
/// display page. Bind the address to every byte, including the unseen tail.
pub fn hover_addresses(
    text: &str,
    page: Range<usize>,
    sensitive: fn(&str) -> bool,
) -> Vec<MacInlineAddress> {
    let Some(shown) = text.get(page.clone()) else {
        return vec![];
    };
    if text.len() > 1024 * 1024
        || shown.len() > 16 * 1024
        || shown.is_empty()
        || !shown.contains("://")
        || sensitive(shown)
    {
        return vec![];
    }
    let start = if text[..page.start]
        .chars()
        .next_back()
        .is_some_and(|c| !boundary(c))
    {
        shown.find(boundary).unwrap_or(shown.len())
    } else {
        0
    };
    let end = if text[page.end..]
        .chars()
        .next()
        .is_some_and(|c| !boundary(c))
    {
        shown.rfind(boundary).unwrap_or(0)
    } else {
        shown.len()
    };
    if start >= end {
        return vec![];
    }
    let digest = blake3::hash(text.as_bytes());
    collect_inline_links(shown)
        .into_iter()
        .filter_map(|candidate| {
            let OpenTarget::Http(address) = candidate.target else {
                return None;
            };
            let range = candidate.range;
            if range.start < start || range.end > end {
                return None;
            }
            if !valid_start(shown, range.start) {
                return None;
            }
            let raw = shown.get(range.clone())?;
            if cut_token(raw, &shown[range.end..])
                || validated_url(raw)? != address
                || sensitive(raw)
                || sensitive(&address)
            {
                return None;
            }
            Some(MacInlineAddress {
                range,
                offset: page.start,
                address,
                digest,
            })
        })
        .take(64)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_inline_url_keeps_visible_spelling_and_complete_targets() {
        let text = "搜索：例子 https://例子.测试/文件，另见 example.com/path";
        let urls: Vec<_> = collect_inline_links(text)
            .iter()
            .filter_map(|l| MacListAddress::from_display(text, l, |_| false))
            .collect();
        assert_eq!(urls.len(), 2);
        assert!(urls[0].address().starts_with("https://xn--"));
        assert_eq!(urls[1].address(), "https://example.com/path");
        assert!(urls.iter().all(|l| l.matches_body(text)));
        assert!(!urls[1].matches_body("example.com/path?access_token=secret"));
        assert!(!urls[1].matches_body("https://example.com/path"));
        assert!(!urls[1].matches_body("example.com/path..."));
        for text in [
            "https://example.com/wiki/Swift_(language)",
            "https://example.com/?filters[0]=id",
            "https://example.com/it's-a-path",
        ] {
            assert!(hover_addresses(text, 0..text.len(), |_| false).is_empty());
            assert!(collect_inline_links(text)
                .iter()
                .all(|l| MacListAddress::from_display(text, l, |_| false).is_none()));
        }
        let wrapped = "(https://example.com/path)";
        assert_eq!(
            hover_addresses(wrapped, 0..wrapped.len(), |_| false).len(),
            1
        );
        for s in [
            "https://127.1/file",
            "https://example.com/truncated...",
            "https://a:b@example.com/",
            "https://example.com/…",
            "https://example.com/?token=x",
            "file:///tmp/https://example.com/",
            r"C:\tmp\example.com",
        ] {
            assert!(
                collect_inline_links(s)
                    .iter()
                    .all(|l| MacListAddress::from_display(s, l, |_| false).is_none()),
                "{s}"
            );
        }
        for link in collect_inline_links(text) {
            assert!(MacListAddress::from_display(text, &link, |_| true).is_none());
        }
    }

    #[test]
    fn macos_hover_inline_addresses_preserve_unicode_ranges_and_normalized_targets() {
        let intro = "上一页🧭\n";
        let text = format!("{intro}资料：https://例子.测试/文，见 (HTTP://EXAMPLE.invalid:80/a).\n另见 https://two.invalid/#b");
        let links = hover_addresses(&text, intro.len()..text.len(), |_| false);
        assert_eq!(links.len(), 3);
        let page = &text[intro.len()..];
        assert_eq!(&page[links[0].range()], "https://例子.测试/文");
        assert_eq!(
            links[0].address(),
            "https://xn--fsqu00a.xn--0zwm56d/%E6%96%87"
        );
        assert_eq!(links[1].address(), "http://example.invalid/a");
        assert_eq!(links[2].address(), "https://two.invalid/#b");
        for link in links {
            assert!(link.matches(&text));
            assert!(!link.matches(&format!("{text} new")));
        }
    }

    #[test]
    fn macos_hover_inline_addresses_reject_cut_tokens_commands_and_secrets() {
        let text = "前文 https://ok.invalid/ https://long.invalid/prefix?token=offpage";
        let end = text.find('?').unwrap();
        let links = hover_addresses(text, 0..end, |_| false);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].address(), "https://ok.invalid/");
        let text = "file:///tmp/https://inner.invalid/ https://example.invalid/…";
        assert!(
            hover_addresses(text, text.find("https").unwrap()..text.len(), |_| false).is_empty()
        );
        for body in [
            "open https://user:pw@example.invalid",
            "open https://127.1/path",
            "web www.example.com file:///tmp/item",
            "prefixhttps://inside.invalid/",
            "open https://example.invalid/?password=secret",
            "https://a.invalid/%0d%0a",
            "path C:\\temp\\abc",
        ] {
            assert!(
                hover_addresses(body, 0..body.len(), |_| false).is_empty(),
                "{body}"
            );
        }
        assert!(hover_addresses(text, 0..text.len(), |_| true).is_empty());
        assert!(hover_addresses("中", 0..1, |_| false).is_empty());
        let many = "https://a.invalid/ ".repeat(100);
        assert_eq!(hover_addresses(&many, 0..many.len(), |_| false).len(), 64);
    }
}
