//! Carry a bounded subset of document styles into selected clipboard markup.
//! No document loader, stylesheet fetches, CSS evaluation or unselected tags.
use super::{color, MAX_DEPTH, MAX_RICH_BYTES};
use html5ever::{
    tendril::StrTendril,
    tokenizer::{
        states::RawKind, BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer,
    },
};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::{BTreeMap, HashSet},
    fmt::Write,
    rc::Rc,
};

const MAX_PREFIX: usize = 256 * 1024;
const MAX_CSS: usize = 128 * 1024;
const MAX_RULES: usize = 256;
const MAX_TAGS: usize = 8192;
const MAX_EXTRA: usize = 512 * 1024;
type Properties = BTreeMap<&'static str, String>;

fn tokens<S: TokenSink<Handle = ()>>(text: &str, sink: S) -> S {
    let tokenizer = Tokenizer::new(sink, Default::default());
    let input = BufferQueue::default();
    input.push_back(StrTendril::from(text));
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    tokenizer.sink
}

fn attr<'a>(tag: &'a Tag, name: &str) -> Option<&'a str> {
    tag.attrs
        .iter()
        .find(|a| a.name.local.as_ref() == name)
        .map(|a| a.value.as_ref())
}

#[derive(Default)]
struct Head {
    closed: bool,
    style: bool,
    invalid: bool,
    sheets: Vec<String>,
    size: usize,
    // A CF_HTML slice can start inside a styled (or entirely hidden) container.
    // Retain only open tags, never the surrounding document's text.
    parents: Vec<Tag>,
}

fn void_tag(name: &str) -> bool {
    matches!(
        name,
        "br" | "col" | "wbr" | "hr" | "img" | "meta" | "link" | "base" | "area"
            | "embed" | "input" | "param" | "source" | "track"
    )
}

#[derive(Default)]
struct HeadSink(RefCell<Head>);
impl TokenSink for HeadSink {
    type Handle = ();
    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let mut head = self.0.borrow_mut();
        if head.invalid {
            return TokenSinkResult::Continue;
        }
        match token {
            Token::TagToken(tag) => {
                let start = tag.kind == TagKind::StartTag;
                if start && !void_tag(tag.name.as_ref()) {
                    if head.parents.len() >= MAX_DEPTH {
                        head.invalid = true;
                        return TokenSinkResult::Continue;
                    }
                    head.parents.push(tag.clone());
                } else if !start {
                    if let Some(at) = head.parents.iter().rposition(|t| t.name == tag.name) {
                        head.parents.truncate(at);
                    }
                }
                match tag.name.as_ref() {
                    "head" if !start => head.closed = true,
                    "body" => head.closed = true,
                    "style" if start => {
                        // HTML permits the <head> opener to be omitted. Never
                        // treat a nested style block as document metadata.
                        head.style = !head.closed
                            && head.parents.iter().all(|t| {
                                matches!(t.name.as_ref(), "html" | "head" | "style")
                            })
                            && attr(&tag, "type")
                                .is_none_or(|v| v.eq_ignore_ascii_case("text/css"))
                            && attr(&tag, "media")
                                .is_none_or(|v| matches!(v, "all" | "screen" | ""))
                            && attr(&tag, "disabled").is_none();
                        if !head.style || head.sheets.len() >= 32 {
                            head.invalid = true;
                        } else {
                            head.sheets.push(String::new());
                        }
                        return TokenSinkResult::RawData(RawKind::Rawtext);
                    }
                    "style" => head.style = false,
                    "script" if start => return TokenSinkResult::RawData(RawKind::ScriptData),
                    "title" if start => return TokenSinkResult::RawData(RawKind::Rcdata),
                    "textarea" if start => return TokenSinkResult::RawData(RawKind::Rcdata),
                    "iframe" | "noembed" | "noframes" if start => {
                        return TokenSinkResult::RawData(RawKind::Rawtext);
                    }
                    _ => {}
                }
            }
            Token::CharacterTokens(s) if head.style => {
                head.size += s.len();
                if head.size <= MAX_CSS {
                    if let Some(css) = head.sheets.last_mut() {
                        css.push_str(&s);
                    }
                } else {
                    head.invalid = true;
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

// Keep declaration boundaries out of quoted Excel number formats, comments
// and function arguments. Ignore unsupported constructs, including at-rules.
fn fields(css: &str) -> Option<Vec<(&str, u8)>> {
    let mut parts = Vec::new();
    let bytes = css.as_bytes();
    let (mut start, mut i, mut quote, mut depth) = (0, 0, 0, 0usize);
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'\\' {
            i += 2;
            continue;
        } else if quote != 0 {
            if c == quote {
                quote = 0;
            }
        } else if matches!(c, b'\'' | b'"') {
            quote = c;
        } else if c == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let end = i + 2 + css[i + 2..].find("*/")? + 2;
            if css[start..i].trim().is_empty() {
                start = end;
            }
            i = end;
            continue;
        } else if c == b'(' {
            depth += 1;
        } else if c == b')' {
            depth = depth.checked_sub(1)?;
        } else if depth == 0 && matches!(c, b';' | b'{' | b'}') {
            if parts.len() == 4096 {
                return None;
            }
            parts.push((css[start..i].trim(), c));
            start = i + 1;
        }
        i += 1;
    }
    if quote != 0 || depth != 0 {
        return None;
    }
    parts.push((css[start..].trim(), b';'));
    Some(parts)
}

// Return canonical values only. Never pass an unrecognized string from a
// stylesheet to a paste target, even when it looks like a harmless fallback.
fn pigment(value: &str) -> Option<String> {
    let rgb = match value {
        "black" | "windowtext" => [0, 0, 0],
        "white" => [255, 255, 255],
        "red" => [255, 0, 0],
        "green" => [0, 128, 0],
        "blue" => [0, 0, 255],
        "yellow" => [255, 255, 0],
        "gray" | "grey" => [128, 128, 128],
        "navy" => [0, 0, 128],
        "orange" => [255, 165, 0],
        "purple" => [128, 0, 128],
        _ if value.starts_with('#') && value.len() == 4 => {
            let short = u16::from_str_radix(&value[1..], 16).ok()?;
            [
                (short >> 8) as u8 * 17,
                ((short >> 4) & 15) as u8 * 17,
                (short & 15) as u8 * 17,
            ]
        }
        _ => color(value)?,
    };
    Some(format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]))
}

fn length(value: &str) -> Option<String> {
    let unit = ["pt", "px"]
        .into_iter()
        .find(|unit| value.ends_with(*unit))?;
    let number = value.strip_suffix(unit)?.parse::<f32>().ok()?;
    (0.0..=512.0)
        .contains(&number)
        .then(|| format!("{number}{unit}"))
}

fn border(value: &str) -> Option<String> {
    if matches!(value, "none" | "0") {
        return Some("none".into());
    }
    let mut fields = value.split_ascii_whitespace();
    let width = match fields.next()? {
        word @ ("thin" | "medium" | "thick") => word.to_owned(),
        number => length(number)?,
    };
    let line = fields.next()?;
    if !matches!(line, "solid" | "dashed" | "dotted" | "double") {
        return None;
    }
    let color = pigment(fields.next().unwrap_or("black"))?;
    fields
        .next()
        .is_none()
        .then(|| format!("{width} {line} {color}"))
}

fn declaration(field: &str) -> Option<(&'static str, String)> {
    if field.len() > 128 {
        return None;
    }
    let (name, value) = field.split_once(':')?;
    let name = name.trim().to_ascii_lowercase();
    let value = value.trim().to_ascii_lowercase();
    let v = value.strip_suffix("!important").unwrap_or(&value).trim();
    let key = [
        "color",
        "background-color",
        "font-size",
        "width",
        "height",
        "font-weight",
        "font-style",
        "text-decoration",
        "text-align",
        "vertical-align",
        "white-space",
        "border-collapse",
        "border",
        "border-top",
        "border-right",
        "border-bottom",
        "border-left",
        "display",
        "visibility",
    ]
    .into_iter()
    .find(|key| {
        *key == match name.as_str() {
            "background" => "background-color",
            "text-decoration-line" => "text-decoration",
            name => name,
        }
    })?;
    let value = match key {
        "background-color" if matches!(v, "transparent" | "none") => "transparent".into(),
        "color" | "background-color" => pigment(v)?,
        "font-size" | "width" | "height" => length(v)?,
        "font-weight"
            if matches!(
                v,
                "bold"
                    | "normal"
                    | "100"
                    | "200"
                    | "300"
                    | "400"
                    | "500"
                    | "600"
                    | "700"
                    | "800"
                    | "900"
            ) =>
        {
            v.into()
        }
        "font-style" if matches!(v, "italic" | "oblique" | "normal") => v.into(),
        "text-decoration"
            if matches!(
                v,
                "none"
                    | "underline"
                    | "line-through"
                    | "underline line-through"
                    | "line-through underline"
            ) =>
        {
            v.into()
        }
        "text-align" if matches!(v, "left" | "right" | "center" | "justify") => v.into(),
        "vertical-align" if matches!(v, "top" | "middle" | "bottom" | "baseline") => v.into(),
        "white-space" if matches!(v, "normal" | "nowrap" | "pre" | "pre-wrap") => v.into(),
        "border-collapse" if matches!(v, "collapse" | "separate") => v.into(),
        "display" if v == "none" => v.into(),
        "visibility" if matches!(v, "hidden" | "collapse") => "hidden".into(),
        "border" | "border-top" | "border-bottom" | "border-left" | "border-right" => border(v)?,
        _ => return None,
    };
    Some((key, value))
}

struct Rule {
    tag: String,
    class: String,
    properties: Rc<Properties>,
}

// A discarded stylesheet may have kept a selection private. Losing an
// unsupported colour is acceptable. Making a hidden run visible is not.
fn visible_display(value: &str) -> bool {
    matches!(
        value,
        "inline" | "block" | "inline-block" | "table" | "table-cell" | "table-row" | "flex"
            | "grid" | "inline-flex" | "list-item" | "contents"
    )
}

fn visibility_hint(lower: &str) -> bool {
    ["visibility", "opacity", "mso-hide", "\\"].iter().any(|word| lower.contains(*word))
        || lower.match_indices("display").any(|(offset, word)| {
            // Common links and inline images specify display:inline-block.
            // Their original attributes are still useful when we cannot
            // safely reserialize an attachment.
            let Some(rest) = lower[offset + word.len()..].trim_start().strip_prefix(':') else {
                return true;
            };
            let value = rest.trim_start().split([';', '}', '"', '\'', '!']).next().unwrap_or("");
            !visible_display(value.trim())
        })
}

fn may_hide(markup: &str) -> bool {
    if !markup.contains('<') {
        return false;
    }
    let lower = markup.to_ascii_lowercase();
    // A URL containing "/display" or "/hidden" alone is not a style.
    (lower.contains("style") && (visibility_hint(&lower) || lower.contains("&#")))
        || lower.match_indices("hidden").any(|(index, _)| {
            index > 0 && lower.as_bytes()[index - 1].is_ascii_whitespace()
        })
}

fn visibility_property(key: &str) -> bool {
    matches!(key, "display" | "visibility")
}

fn unsafe_declaration(field: &str) -> bool {
    let (key, value) = field.split_once(':').unwrap_or((field, ""));
    let key = key.trim().to_ascii_lowercase();
    if !visibility_hint(&key) {
        return false;
    }
    let value = value.trim().to_ascii_lowercase();
    match key.as_str() {
        "display" => !visible_display(&value),
        "visibility" => value != "visible",
        "opacity" => value != "1",
        "mso-hide" => value != "none",
        _ => true,
    }
}

fn rules(css: &str, out: &mut Vec<Rule>) -> Option<()> {
    // Excel commonly wraps the entire stylesheet in an HTML comment.
    let css = css
        .trim()
        .trim_start_matches("<!--")
        .trim_end_matches("-->");
    let mut selectors = "";
    let mut group = Properties::new();
    let mut depth = 0usize;
    for (part, terminator) in fields(css)? {
        if terminator == b'{' {
            if depth == 0 {
                selectors = part;
            } else {
                selectors = "";
            }
            depth += 1;
            continue;
        }
        if depth == 1 {
            if let Some((key, value)) = declaration(part) {
                group.insert(key, value);
            } else if unsafe_declaration(part) {
                return None;
            }
        } else if depth > 1 && unsafe_declaration(part) {
            return None;
        }
        if terminator != b'}' {
            continue;
        }
        depth = depth.checked_sub(1)?;
        if depth != 0 || group.is_empty() {
            continue;
        }
        let properties = Rc::new(std::mem::take(&mut group));
        for selector in selectors.split(',').map(str::trim) {
            let (tag, class) = selector.split_once('.').unwrap_or((selector, ""));
            if selector.is_empty()
                || selector.len() > 96
                || selector.ends_with('.')
                || !tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                || !class
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            {
                if properties.keys().any(|key| visibility_property(key)) {
                    return None;
                }
                continue;
            }
            if out.len() == MAX_RULES {
                return None;
            }
            out.push(Rule {
                tag: tag.to_ascii_lowercase(),
                class: class.into(),
                properties: properties.clone(),
            });
        }
    }
    (depth == 0).then_some(())
}

struct Table<'a> {
    rules: &'a [Rule],
    output: String,
    stack: Vec<(String, bool)>,
    matched: bool,
    visible: bool,
    tags: usize,
    budget: usize,
    limit: usize,
}

impl Table<'_> {
    fn properties(&mut self, tag: &Tag) -> Option<Properties> {
        let name: &str = tag.name.as_ref();
        let classes = attr(tag, "class").unwrap_or("");
        let inline = attr(tag, "style").unwrap_or("");
        if classes.len() > 512 || inline.len() > 4096 {
            return None;
        }
        let classes: HashSet<_> = classes.split_ascii_whitespace().collect();
        let mut props = Properties::new();
        for (attribute, key) in [
            ("bgcolor", "background-color"),
            ("color", "color"),
            ("align", "text-align"),
            ("valign", "vertical-align"),
        ] {
            if let Some(value) = attr(tag, attribute).filter(|v| v.len() <= 32) {
                if let Some((k, v)) = declaration(&format!("{key}:{value}")) {
                    props.insert(k, v);
                }
            }
        }
        for rule in self.rules {
            if !rule.tag.is_empty() && rule.tag != name {
                continue;
            }
            if !rule.class.is_empty() && !classes.contains(rule.class.as_str()) {
                continue;
            }
            self.budget = self.budget.checked_sub(rule.properties.len())?;
            self.matched = true;
            props.extend(rule.properties.iter().map(|(&key, v)| (key, v.clone())));
        }
        // Inline values always have the last word. A shorthand border resets
        // the inherited sides, including ones supplied by a class.
        for (field, end) in fields(inline)? {
            if end != b';' {
                return None;
            }
            if let Some((key, value)) = declaration(field) {
                if key == "border" {
                    props.retain(|key, _| !key.starts_with("border-") || *key == "border-collapse");
                }
                props.insert(key, value);
            } else if unsafe_declaration(field) {
                return None;
            }
        }
        Some(props)
    }

    fn push(&mut self, token: Token) -> Option<TokenSinkResult<()>> {
        let inside_hidden = self.stack.last().is_some_and(|(_, hidden)| *hidden);
        match token {
            Token::CharacterTokens(text) if !inside_hidden => {
                self.visible |= !text.trim().is_empty();
                for ch in text.chars() {
                    match ch {
                        '<' => self.output.push_str("&lt;"),
                        '>' => self.output.push_str("&gt;"),
                        '&' => self.output.push_str("&amp;"),
                        _ => self.output.push(ch),
                    }
                    if self.output.len() > self.limit {
                        return None;
                    }
                }
            }
            Token::TagToken(tag) => {
                self.tags += 1;
                if self.tags > MAX_TAGS {
                    return None;
                }
                let name: &str = tag.name.as_ref();
                // Never parse body styles or apply them to other fragments.
                if name == "style" && !inside_hidden {
                    return None;
                }
                if tag.kind == TagKind::EndTag {
                    let (opening, hidden) = self.stack.pop()?;
                    if opening != name {
                        return None;
                    }
                    if !hidden {
                        write!(self.output, "</{name}>").ok()?;
                    }
                    return Some(TokenSinkResult::Continue);
                }
                let raw = match name {
                    "script" => Some(RawKind::ScriptData),
                    "style" | "iframe" | "noembed" | "noframes" => Some(RawKind::Rawtext),
                    "textarea" | "title" => Some(RawKind::Rcdata),
                    _ => None,
                };
                // A table with existing hyperlinks or inline photos keeps its
                // original fragment instead of losing its attachments.
                if !inside_hidden
                    && ((name == "a" && attr(&tag, "href").is_some())
                        || (name == "img"
                            && attr(&tag, "src").is_some_and(|s| s.starts_with("data:image/"))))
                {
                    return None;
                }
                let allowed = matches!(
                    name,
                    "table"
                        | "thead"
                        | "tbody"
                        | "tfoot"
                        | "tr"
                        | "td"
                        | "th"
                        | "caption"
                        | "colgroup"
                        | "col"
                        | "span"
                        | "font"
                        | "div"
                        | "p"
                        | "br"
                        | "b"
                        | "strong"
                        | "i"
                        | "em"
                        | "u"
                        | "s"
                        | "strike"
                        | "sup"
                        | "sub"
                        | "pre"
                        | "ul"
                        | "ol"
                        | "li"
                        | "small"
                        | "big"
                        | "center"
                        | "mark"
                        | "del"
                        | "ins"
                        | "a"
                        | "code"
                        | "section"
                        | "article"
                        | "blockquote"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                );
                // Unsupported visible content must not silently disappear.
                // Only known non-text/active elements may be discarded.
                if !inside_hidden
                    && !allowed
                    && raw.is_none()
                    && !matches!(
                        name,
                        "img"
                            | "meta"
                            | "link"
                            | "base"
                            | "wbr"
                            | "hr"
                            | "object"
                            | "embed"
                            | "svg"
                            | "math"
                            | "template"
                            | "source"
                            | "track"
                            | "param"
                            | "noscript"
                    )
                {
                    return None;
                }
                let mut hidden = inside_hidden || !allowed || attr(&tag, "hidden").is_some();
                if !inside_hidden && attr(&tag, "hidden").is_some() {
                    self.matched = true;
                }
                if !hidden {
                    let props = self.properties(&tag)?;
                    hidden = props.keys().any(|key| visibility_property(key));
                    self.matched |= hidden;
                    if !hidden {
                        if matches!(name, "td" | "th") {
                            self.visible = true;
                        }
                        write!(self.output, "<{name}").ok()?;
                        for key in [
                            "colspan",
                            "rowspan",
                            "span",
                            "width",
                            "height",
                            "border",
                            "cellpadding",
                            "cellspacing",
                        ] {
                            if let Some(v) = attr(&tag, key)
                                .and_then(|s| s.parse::<u16>().ok())
                                .filter(|&v| v <= 4096)
                            {
                                write!(self.output, " {key}=\"{v}\"").ok()?;
                            }
                        }
                        if !props.is_empty() {
                            self.output.push_str(" style=\"");
                            for (key, value) in props {
                                write!(self.output, "{key}:{value};").ok()?;
                            }
                            self.output.push('"');
                        }
                        self.output.push('>');
                    }
                }
                if !void_tag(name) {
                    if tag.self_closing || self.stack.len() >= MAX_DEPTH {
                        return None;
                    }
                    self.stack.push((name.into(), hidden));
                }
                if let Some(kind) = raw {
                    return Some(TokenSinkResult::RawData(kind));
                }
            }
            Token::NullCharacterToken => return None,
            _ => {}
        }
        Some(TokenSinkResult::Continue)
    }
}

struct TableSink<'a>(RefCell<Option<Table<'a>>>);
impl TokenSink for TableSink<'_> {
    type Handle = ();
    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let mut table = self.0.borrow_mut();
        if let Some(t) = table.as_mut() {
            if let Some(result) = t.push(token).filter(|_| t.output.len() <= t.limit) {
                return result;
            }
            *table = None;
        }
        TokenSinkResult::Continue
    }
}

pub(super) fn styled<'s>(prefix: &str, selected: &'s str) -> Option<Cow<'s, str>> {
    if selected.is_empty() || selected.len() > MAX_RICH_BYTES {
        return None;
    }
    // Do not scan a CF_HTML header or SourceURL as a stylesheet or as
    // selected text. A marker-only payload may lack a usable StartHTML.
    let prefix = if crate::cf_html::looks_like_complete_format(prefix) {
        let Some(document) = super::start_html(prefix).and_then(|i| prefix.get(i..)) else {
            return (!may_hide(prefix) && !may_hide(selected)).then_some(Cow::Borrowed(selected));
        };
        document
    } else {
        prefix
    };
    // Use only the selected bytes for a safe no-op. Errors and budget limits
    // must never drop a visibility rule and then emit the unfiltered markup.
    match project(prefix, selected) {
        Some(fragment) => (!fragment.is_empty()).then_some(fragment),
        None if may_hide(prefix) || may_hide(selected) => None,
        None => Some(Cow::Borrowed(selected)),
    }
}

fn project<'s>(prefix: &str, selected: &'s str) -> Option<Cow<'s, str>> {
    if prefix.len() > MAX_PREFIX {
        return None;
    }
    let head = tokens(prefix, HeadSink::default()).0.into_inner();
    if head.invalid || head.size > MAX_CSS {
        return None;
    }
    let mut parsed = Vec::new();
    for css in head.sheets {
        rules(&css, &mut parsed)?;
    }
    // Stable source order within each specificity level.
    parsed.sort_by_key(|r| (!r.class.is_empty(), !r.tag.is_empty()));
    let mut table = Table {
        rules: &parsed,
        output: String::new(),
        stack: Vec::new(),
        matched: false,
        visible: false,
        tags: 0,
        budget: 32768,
        limit: MAX_RICH_BYTES.min(selected.len() + MAX_EXTRA),
    };
    let mut inherited = Properties::new();
    for parent in &head.parents {
        if attr(parent, "hidden").is_some()
            || matches!(
                parent.name.as_ref(),
                "head" | "script" | "style" | "template" | "noscript" | "iframe"
                    | "object" | "noembed" | "noframes" | "title"
            )
        {
            return Some(Cow::Borrowed(""));
        }
        for (key, value) in table.properties(parent)? {
            if visibility_property(key) {
                return Some(Cow::Borrowed(""));
            }
            if matches!(
                key,
                "color" | "background-color" | "font-size" | "font-weight"
                    | "font-style" | "text-decoration" | "text-align" | "white-space"
            ) {
                inherited.insert(key, value);
            }
        }
    }
    if parsed.is_empty() && inherited.is_empty() && !may_hide(selected) {
        return Some(Cow::Borrowed(selected));
    }
    table.output.reserve(selected.len());
    if !inherited.is_empty() {
        table.matched = true;
        table.output.push_str("<div style=\"");
        for (key, value) in &inherited {
            write!(table.output, "{key}:{value};").ok()?;
        }
        table.output.push_str("\">");
    }
    let result = tokens(selected, TableSink(RefCell::new(Some(table))))
        .0
        .into_inner();
    let mut table = result.filter(|t| t.stack.is_empty())?;
    if !table.matched {
        return Some(Cow::Borrowed(selected));
    }
    if !table.visible {
        return Some(Cow::Borrowed(""));
    }
    if !inherited.is_empty() {
        table.output.push_str("</div>");
    }
    (table.output.len() <= table.limit).then_some(Cow::Owned(table.output))
}
