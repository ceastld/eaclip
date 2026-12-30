//! Shared tokenizer for local history and favorites. History keeps its V1
//! compatibility rules. Favorites carry only a checked text fragment.
use crate::{cf_html, macos_link};
use html5ever::tokenizer::{TagKind, Token};
use std::cell::{Cell, RefCell};

pub(in crate::host) fn web_url(s: &str) -> bool {
    !s.chars().any(char::is_control)
        && url::Url::parse(s)
            .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
}

// Keep table layout, links and inline formatting. Do not give stored markup
// a way to load local resources when a receiving application pastes it.
pub(in crate::host) fn portable_html(html: &str) -> bool {
    allowed(html, None)
}

fn allowed(html: &str, expected: Option<&str>) -> bool {
    use html5ever::{
        tendril::StrTendril,
        tokenizer::{BufferQueue, Token, TokenSink, TokenSinkResult, Tokenizer},
    };
    struct Check<'a>(Cell<bool>, Option<Fragment<'a>>);
    impl TokenSink for Check<'_> {
        type Handle = ();
        fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
            if !self.0.get() {
                return TokenSinkResult::Continue;
            }
            if self
                .1
                .as_ref()
                .is_some_and(|fragment| !fragment.accept(&token))
            {
                self.0.set(false);
                return TokenSinkResult::Continue;
            }
            if let Token::TagToken(tag) = token {
                let name: &str = tag.name.as_ref();
                if !matches!(
                    name,
                    "html"
                        | "head"
                        | "body"
                        | "title"
                        | "meta"
                        | "a"
                        | "p"
                        | "div"
                        | "span"
                        | "code"
                        | "pre"
                        | "br"
                        | "wbr"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                        | "b"
                        | "strong"
                        | "u"
                        | "i"
                        | "em"
                        | "s"
                        | "strike"
                        | "sub"
                        | "sup"
                        | "mark"
                        | "font"
                        | "small"
                        | "big"
                        | "blockquote"
                        | "q"
                        | "article"
                        | "section"
                        | "center"
                        | "hr"
                        | "ins"
                        | "del"
                        | "ul"
                        | "ol"
                        | "li"
                        | "dl"
                        | "dt"
                        | "dd"
                        | "table"
                        | "caption"
                        | "colgroup"
                        | "col"
                        | "thead"
                        | "tbody"
                        | "tfoot"
                        | "tr"
                        | "td"
                        | "th"
                        | "bdi"
                        | "bdo"
                        | "ruby"
                        | "rt"
                        | "rp"
                ) {
                    self.0.set(false);
                }
                for attr in tag.attrs {
                    let key: &str = attr.name.local.as_ref();
                    if key.starts_with("on")
                        || matches!(
                            key,
                            "src"
                                | "srcset"
                                | "background"
                                | "http-equiv"
                                | "dynsrc"
                                | "lowsrc"
                                | "ping"
                        )
                        || key.ends_with("href") && (name != "a" || !web_url(&attr.value))
                    {
                        self.0.set(false);
                    }
                    if key == "style" {
                        let style = attr.value.to_ascii_lowercase();
                        if [
                            "url",
                            "@",
                            "expression",
                            "\\",
                            "/*",
                            "-moz-binding",
                            "behavior",
                            "image-set",
                        ]
                        .iter()
                        .any(|part| style.contains(*part))
                        {
                            self.0.set(false);
                        }
                    }
                }
            }
            TokenSinkResult::Continue
        }
    }
    if html.trim().is_empty()
        || html.contains('\0')
        || crate::cf_html::try_parse_source_url(html)
            .as_deref()
            .is_some_and(|s| !web_url(s))
    {
        return false;
    }
    let tokenizer = Tokenizer::new(
        Check(Cell::new(true), expected.map(Fragment::new)),
        Default::default(),
    );
    let input = BufferQueue::default();
    input.push_back(StrTendril::from(html));
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    tokenizer.sink.0.get() && tokenizer.sink.1.as_ref().is_none_or(Fragment::complete)
}

pub(super) fn link(value: &str) -> bool {
    macos_link::validated_url(value).is_some()
}

// A document may have an arbitrary CF_HTML header or markup outside the
// selection. Store neither. The receiving host creates new byte offsets.
pub(super) fn extract(
    raw: &str,
    body: &str,
    source: Option<&str>,
) -> Option<(String, Option<String>)> {
    if raw.len() > super::MAX_LINE || !portable_html(raw) {
        return None;
    }
    let header = cf_html::try_parse_source_url(raw);
    let source = source.filter(|s| !s.is_empty());
    if source.zip(header.as_deref()).is_some_and(|(a, b)| a != b) {
        return None;
    }
    let source = source.or(header.as_deref());
    let fragment = if cf_html::looks_like_complete_format(raw) {
        cf_html::try_extract_fragment_and_source_url(raw)?.0
    } else if let Some((start, end)) = cf_html::fragment_range(raw) {
        raw.get(start..end)?.to_owned()
    } else {
        let wrapped = cf_html::build_clipboard_html(raw, None);
        cf_html::try_extract_fragment_and_source_url(&wrapped)?.0
    };
    valid_fragment(&fragment, body, source).then(|| (fragment, source.map(str::to_owned)))
}

pub(super) fn valid_fragment(fragment: &str, body: &str, source: Option<&str>) -> bool {
    !body.trim().is_empty()
        && !body.contains('\0')
        && source.is_none_or(link)
        && !cf_html::looks_like_complete_format(fragment)
        && cf_html::try_parse_source_url(fragment).is_none()
        && allowed(fragment, Some(body))
}

// The plain and HTML representations must describe the same text. Layout
// separators differ across applications (tabs in tables, CRLF in lists).
struct Fragment<'a> {
    remaining: Cell<&'a str>,
    stack: RefCell<Vec<String>>,
    tags: Cell<usize>,
}

impl<'a> Fragment<'a> {
    fn new(body: &'a str) -> Self {
        Self {
            remaining: Cell::new(body),
            stack: RefCell::new(Vec::new()),
            tags: Cell::new(0),
        }
    }

    fn complete(&self) -> bool {
        self.tags.get() != 0
            && self.stack.borrow().is_empty()
            && self.remaining.get().trim().is_empty()
    }

    fn accept(&self, token: &Token) -> bool {
        match token {
            Token::CharacterTokens(text) => {
                let mut rest = self.remaining.get();
                for ch in text.chars().filter(|c| !c.is_whitespace()) {
                    let Some(next) = rest.trim_start().strip_prefix(ch) else {
                        return false;
                    };
                    rest = next;
                }
                self.remaining.set(rest);
                true
            }
            Token::TagToken(tag) => {
                let name: &str = tag.name.as_ref();
                if self.tags.get() >= 65_536
                    || matches!(name, "html" | "head" | "body" | "title" | "meta")
                {
                    return false;
                }
                self.tags.set(self.tags.get() + 1);
                let mut stack = self.stack.borrow_mut();
                if tag.kind == TagKind::EndTag {
                    return tag.attrs.is_empty() && stack.pop().as_deref() == Some(name);
                }
                if !matches!(name, "br" | "wbr" | "col" | "hr") {
                    if tag.self_closing || stack.len() >= 64 {
                        return false;
                    }
                    stack.push(name.to_owned());
                }
                tag.attrs.iter().all(|attr| {
                    let value: &str = &attr.value;
                    match attr.name.local.as_ref() {
                        "href" => name == "a" && link(value),
                        "style" => inline_style(value),
                        "class" | "id" | "lang" | "title" | "dir" | "align" | "valign"
                        | "width" | "height" | "colspan" | "rowspan" | "span" | "scope"
                        | "border" | "cellspacing" | "cellpadding" | "bgcolor" | "nowrap"
                        | "size" | "color" | "face" | "start" | "type" | "value" | "rel"
                        | "target" => !value.contains(['<', '>']),
                        _ => false,
                    }
                })
            }
            Token::EOFToken => true,
            _ => false,
        }
    }
}

// In addition to the shared CSS checks, allow only presentation properties.
// Arbitrary functions (including image(), paint(), var()) cannot pass through.
fn inline_style(value: &str) -> bool {
    value
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .all(|s| {
            let Some((key, value)) = s.split_once(':') else {
                return false;
            };
            let key = key.trim().to_ascii_lowercase();
            if !matches!(
                key.as_str(),
                "color"
                    | "background-color"
                    | "background"
                    | "white-space"
                    | "font"
                    | "font-family"
                    | "font-weight"
                    | "font-style"
                    | "font-size"
                    | "text-decoration"
                    | "text-decoration-line"
                    | "text-align"
                    | "text-indent"
                    | "vertical-align"
                    | "line-height"
                    | "letter-spacing"
                    | "word-spacing"
                    | "border"
                    | "border-collapse"
                    | "border-color"
                    | "border-width"
                    | "width"
                    | "height"
                    | "margin"
                    | "padding"
                    | "list-style-type"
                    | "direction"
            ) {
                return false;
            }
            let value = value.trim().to_ascii_lowercase();
            if let Some((function, args)) = value.split_once('(') {
                return matches!(function, "rgb" | "rgba" | "hsl" | "hsla")
                    && args.strip_suffix(')').is_some_and(|s| {
                        s.chars()
                            .all(|c| c.is_ascii_digit() || " ,.%/-".contains(c))
                    });
            }
            !value.contains([')', '<', '>', ':', '{', '}', '/', '\\'])
        })
}
