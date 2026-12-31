//! A bounded text projection, never a document loader. Keep original HTML for
//! HTML clients. Generate only formatting and escaped text for RTF clients.
use super::MAX_TEXT_UTF16;
use html5ever::{
    tendril::StrTendril,
    tokenizer::{
        states::RawKind, BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer,
    },
};
use std::{borrow::Cow, cell::RefCell, fmt::Write};

#[path = "macos_clipboard_rtf.rs"]
mod rtf;

#[path = "macos_clipboard_table.rs"]
mod table;

#[cfg(test)]
#[path = "macos_clipboard_rich_tests.rs"]
mod tests;

pub(crate) const MAX_RICH_BYTES: usize = 4 * 1024 * 1024;
const MAX_DEPTH: usize = 96;
const MAX_RUNS: usize = 8192;
type Rgb = [u8; 3];

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct Style {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    color: Option<Rgb>,
    background: Option<Rgb>,
    half_points: Option<u16>,
}

#[derive(Default)]
struct Runs {
    units: Vec<u16>,
    starts: Vec<(usize, Style)>,
    invalid: bool,
}

impl Runs {
    fn push(&mut self, style: Style, unit: u16) {
        // NSAttributedString can represent a soft break with a Unicode line
        // separator and a hard break with a paragraph separator. Match the
        // searchable text produced by <br>, RTF line and RTF par.
        let unit = match unit {
            0x2028 | 0x2029 => 10,
            value => value,
        };
        if self.invalid || self.units.len() >= MAX_TEXT_UTF16 || unit == 0 {
            self.invalid = true;
            return;
        }
        if self
            .starts
            .last()
            .is_none_or(|(_, previous)| *previous != style)
        {
            if self.starts.len() == MAX_RUNS {
                self.invalid = true;
                return;
            }
            self.starts.push((self.units.len(), style));
        }
        self.units.push(unit);
    }

    fn text(&self) -> Option<String> {
        if self.invalid || self.units.is_empty() {
            return None;
        }
        String::from_utf16(&self.units).ok()
    }

    fn parts(&self) -> impl Iterator<Item = (Style, &[u16])> {
        self.starts.iter().enumerate().map(|(i, &(start, style))| {
            let end = self
                .starts
                .get(i + 1)
                .map_or(self.units.len(), |(end, _)| *end);
            (style, &self.units[start..end])
        })
    }
}

pub(crate) fn from_rtf(data: &[u8]) -> Option<(String, String)> {
    let runs = rtf::read(data)?;
    let text = runs.text()?;
    let mut html = String::new();
    for (s, units) in runs.parts() {
        html.push_str("<span style=\"white-space:pre-wrap");
        if let Some([r, g, b]) = s.color {
            write!(html, ";color:#{r:02x}{g:02x}{b:02x}").ok()?;
        }
        if let Some([r, g, b]) = s.background {
            write!(html, ";background-color:#{r:02x}{g:02x}{b:02x}").ok()?;
        }
        if let Some(size) = s.half_points {
            write!(html, ";font-size:{}pt", f32::from(size) / 2.).ok()?;
        }
        html.push_str("\">");
        let tags = [
            (s.bold, "b"),
            (s.italic, "i"),
            (s.underline, "u"),
            (s.strike, "s"),
        ];
        for (enabled, tag) in tags {
            if enabled {
                write!(html, "<{tag}>").ok()?;
            }
        }
        html.push_str(
            &String::from_utf16(units)
                .ok()?
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;"),
        );
        for (enabled, tag) in tags.into_iter().rev() {
            if enabled {
                write!(html, "</{tag}>").ok()?;
            }
        }
        html.push_str("</span>");
    }
    Some((text, html))
}

pub(crate) fn html_text(html: &str) -> Option<String> {
    tokenize(html)?.text()
}

pub(crate) fn to_rtf(html: &str) -> Option<Vec<u8>> {
    rtf::write(&tokenize(html)?)
}

fn start_html(raw: &str) -> Option<usize> {
    raw.lines()
        .take(16)
        .find_map(|s| s.strip_prefix("StartHTML:"))?
        .trim()
        .parse()
        .ok()
}

// A reader may prepend a UTF-8 BOM *after* computing CF_HTML byte offsets.
// Choose the coordinate system before slicing either the head or selection.
// Valid UTF-8 at a fragment offset is insufficient evidence for ASCII text.
fn aligned(raw: &str) -> Option<&str> {
    let Some(without_bom) = raw.strip_prefix('\u{feff}') else {
        return Some(raw);
    };
    if !crate::cf_html::looks_like_complete_format(raw) {
        return Some(without_bom);
    }
    if let Some(start) = start_html(raw) {
        let begins = |s: &str| s.as_bytes().get(start) == Some(&b'<');
        match (begins(raw), begins(without_bom)) {
            (true, false) => return Some(raw),
            (false, true) => return Some(without_bom),
            _ => {}
        }
    }
    // Marker-only documents still have an unambiguous selection.
    let lower = raw.to_ascii_lowercase();
    let (_, rest) = lower.split_once("<!--startfragment-->")?;
    rest.contains("<!--endfragment-->").then_some(raw)
}

/// HTML, generated RTF and missing-body text all use this exact projection.
/// A successfully hidden table is never replaced with its original bytes.
fn selected_html(raw: &str) -> Option<Cow<'_, str>> {
    let raw = aligned(raw.trim_end_matches('\0'))?;
    let complete = crate::cf_html::looks_like_complete_format(raw);
    let (prefix, selected) = if let Some((start, end)) = crate::cf_html::fragment_range(raw) {
        if complete && start_html(raw).is_some_and(|html| start < html) {
            return None;
        }
        (&raw[..start], raw.get(start..end)?)
    } else if complete || raw.is_empty() {
        return None;
    } else {
        // A public.html snapshot can arrive without CF_HTML or a plain body.
        // Use the same body boundaries as the clipboard monitor's later save.
        let start = raw.trim_start();
        if raw.len() > MAX_RICH_BYTES
            || !(start
                .get(..5)
                .is_some_and(|s| s.eq_ignore_ascii_case("<html"))
                || start
                    .get(..9)
                    .is_some_and(|s| s.eq_ignore_ascii_case("<!doctype")))
        {
            return Some(Cow::Borrowed(raw));
        }
        let wrapped = crate::cf_html::build_clipboard_html(raw, None);
        let (start, end) = crate::cf_html::fragment_range(&wrapped)?;
        if let Some(styled) = table::styled(&wrapped[..start], wrapped.get(start..end)?) {
            return (!styled.is_empty()).then_some(Cow::Owned(styled));
        }
        return Some(Cow::Borrowed(raw));
    };
    match table::styled(prefix, selected) {
        Some(styled) => (!styled.is_empty()).then_some(Cow::Owned(styled)),
        None => (!selected.is_empty()).then_some(Cow::Borrowed(selected)),
    }
}

pub(crate) fn output_fragment(raw: &str) -> Option<String> {
    selected_html(raw).map(Cow::into_owned)
}

fn tokenize(html: &str) -> Option<Runs> {
    if html.len() > MAX_RICH_BYTES || html.is_empty() {
        return None;
    }
    let html = selected_html(html)?;
    let tokenizer = Tokenizer::new(Sink::default(), Default::default());
    let input = BufferQueue::default();
    input.push_back(StrTendril::from(html.trim_start_matches('\u{feff}')));
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    let runs = tokenizer.sink.0.into_inner().runs;
    (!runs.invalid && !runs.units.is_empty()).then_some(runs)
}

#[derive(Clone, Copy, Default)]
struct Frame {
    style: Style,
    hidden: bool,
    pre: bool,
}

impl Frame {
    fn css(&mut self, css: &str) {
        for attr in css.split(';') {
            let Some((name, value)) = attr.split_once(':') else {
                continue;
            };
            let value = value.trim();
            match name.trim() {
                "font-weight" => {
                    self.style.bold =
                        value == "bold" || value.parse::<u16>().is_ok_and(|n| n >= 600)
                }
                "font-style" => self.style.italic = matches!(value, "italic" | "oblique"),
                "text-decoration" | "text-decoration-line" => {
                    self.style.underline = value.contains("underline");
                    self.style.strike = value.contains("line-through");
                }
                "font-size" => {
                    let size = value
                        .strip_suffix("pt")
                        .map(|s| (s, 2.0))
                        .or_else(|| value.strip_suffix("px").map(|s| (s, 1.5)));
                    if let Some((num, factor)) = size {
                        if let Ok(n) = num.parse::<f32>() {
                            let half_points = (n * factor).round() as u16;
                            if (2..=1024).contains(&half_points) {
                                self.style.half_points = Some(half_points);
                            }
                        }
                    }
                }
                "color" => self.style.color = color(value),
                "background-color" | "background" => self.style.background = color(value),
                "white-space" => self.pre = value.starts_with("pre"),
                "display" if value == "none" => self.hidden = true,
                "visibility" if value == "hidden" => self.hidden = true,
                _ => {}
            }
        }
    }
}

fn color(value: &str) -> Option<Rgb> {
    if let Some(hex) = value.strip_prefix('#') {
        if hex.len() != 6 || !hex.is_ascii() {
            return None;
        }
        let rgb = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
        return Some([rgb[1], rgb[2], rgb[3]]);
    }
    let mut parts = value.strip_prefix("rgb(")?.strip_suffix(')')?.split(',');
    let mut result = [0; 3];
    for c in &mut result {
        *c = parts.next()?.trim().parse().ok()?;
    }
    parts.next().is_none().then_some(result)
}

#[derive(Default)]
struct Projection {
    runs: Runs,
    stack: Vec<(String, Frame)>,
    separator: Option<u16>,
}

#[derive(Default)]
struct Sink(RefCell<Projection>);

impl TokenSink for Sink {
    type Handle = ();
    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let mut state = self.0.borrow_mut();
        let mut frame = state.stack.last().map(|entry| entry.1).unwrap_or_default();
        if state.runs.invalid {
            return TokenSinkResult::Continue;
        }
        match token {
            Token::CharacterTokens(text) if !frame.hidden => {
                for c in text.encode_utf16() {
                    if !frame.pre && matches!(c, 9 | 10 | 12 | 13 | 32) {
                        state.separator.get_or_insert(32);
                        continue;
                    }
                    if let Some(separator) = state.separator.take() {
                        if !matches!(state.runs.units.last(), None | Some(10)) {
                            state.runs.push(frame.style, separator);
                        }
                    }
                    state.runs.push(frame.style, c);
                }
            }
            Token::TagToken(tag) => {
                let name = tag.name.as_ref();
                let block = matches!(
                    name,
                    "li" | "div"
                        | "p"
                        | "tr"
                        | "table"
                        | "pre"
                        | "blockquote"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                        | "section"
                        | "hr"
                );
                if block && !frame.hidden {
                    state.separator = Some(10);
                }
                if tag.kind == TagKind::EndTag {
                    if matches!(name, "td" | "th") && !frame.hidden {
                        state.separator = Some(9);
                    }
                    if let Some(index) = state.stack.iter().rposition(|(n, _)| n == name) {
                        state.stack.truncate(index);
                    }
                    return TokenSinkResult::Continue;
                }
                match name {
                    "script" | "style" | "head" | "title" | "template" | "noscript" | "object"
                    | "iframe" | "svg" | "math" | "noembed" | "noframes" => frame.hidden = true,
                    "strong" | "b" | "th" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        frame.style.bold = true
                    }
                    "em" | "i" => frame.style.italic = true,
                    "u" | "ins" => frame.style.underline = true,
                    "s" | "strike" | "del" => frame.style.strike = true,
                    "pre" | "textarea" => frame.pre = true,
                    "br" if !frame.hidden => {
                        state.separator = None;
                        state.runs.push(frame.style, 10);
                    }
                    _ => {}
                }
                for a in &tag.attrs {
                    match a.name.local.as_ref() {
                        "hidden" => frame.hidden = true,
                        "style" if a.value.len() <= 4096 => {
                            frame.css(&a.value.to_ascii_lowercase())
                        }
                        "color" => frame.style.color = color(&a.value),
                        _ => {}
                    }
                }
                if !tag.self_closing
                    && !matches!(
                        name,
                        "area"
                            | "base"
                            | "br"
                            | "col"
                            | "embed"
                            | "hr"
                            | "img"
                            | "input"
                            | "link"
                            | "meta"
                            | "param"
                            | "source"
                            | "track"
                            | "wbr"
                    )
                {
                    if state.stack.len() == MAX_DEPTH {
                        state.runs.invalid = true;
                    } else {
                        state.stack.push((name.to_owned(), frame));
                    }
                }
                return match name {
                    "script" => TokenSinkResult::RawData(RawKind::ScriptData),
                    "style" | "iframe" | "noembed" | "noframes" => {
                        TokenSinkResult::RawData(RawKind::Rawtext)
                    }
                    "title" | "textarea" => TokenSinkResult::RawData(RawKind::Rcdata),
                    _ => TokenSinkResult::Continue,
                };
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}
