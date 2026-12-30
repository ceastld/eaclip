//! Portable clipboard history. V1 is a magic line, platform line, and JSON
//! entries followed immediately by the declared bytes of each image. The last
//! 64 bytes are the lowercase SHA-256 of the preceding bytes. This detects
//! truncation and accidental edits; it does not authenticate the author.
//!
//! No executable kinds, database IDs, managed paths or sync state cross the
//! boundary. File references are plain strings until separately approved.
use super::*;
use crate::model::sha256_hex;
use serde::{Deserialize, Serialize};

const MAGIC: &[u8] = b"EaClip History 1\n";
const LINE_LIMIT: usize = 16 * 1024 * 1024;
const IMAGE_LIMIT: usize = crate::clipboard_sync::MAX_IMAGE_BYTES;
const MAX_PIXELS: u64 = 1_000_000_000;
const MAX_PATHS: usize = 100_000;
const PLATFORM: &[u8] = if cfg!(windows) {
    b"windows\n"
} else {
    b"macos\n"
};

fn invalid() -> String {
    tr("历史备份损坏、内容不受支持或版本不匹配。未导入任何记录。","The history backup is damaged, unsupported or from a different version. No records were imported.").into()
}

fn web_url(s: &str) -> bool {
    !s.chars().any(char::is_control)
        && url::Url::parse(s)
            .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
}

// Keep table layout, links and inline formatting. Do not give stored markup
// a way to load local resources when a receiving application pastes it.
fn portable_html(html: &str) -> bool {
    use html5ever::{
        tendril::StrTendril,
        tokenizer::{BufferQueue, Token, TokenSink, TokenSinkResult, Tokenizer},
    };
    use std::cell::Cell;
    struct Check(Cell<bool>);
    impl TokenSink for Check {
        type Handle = ();
        fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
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
    let tokenizer = Tokenizer::new(Check(Cell::new(true)), Default::default());
    let input = BufferQueue::default();
    input.push_back(StrTendril::from(html));
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    tokenizer.sink.0.get()
}

fn portable_qq(xml: &str, source: &str) -> bool {
    use crate::im_rich::{
        document::{ImRichDocument, RichNodeKind, RichOrigin},
        resolve_origin,
    };
    let origin = RichOrigin::from_token(resolve_origin(source, xml).as_api_token());
    let Ok(doc) = ImRichDocument::parse(xml, origin) else {
        return false;
    };
    if doc.envelope_range() != (0..xml.len()) || xml.contains('\0') {
        return false;
    }
    // The rich editor deliberately preserves unknown XML. Only retain
    // editable text, whitespace and simple Info elements in a portable copy.
    let lower = xml.to_ascii_lowercase();
    if [
        "filepath",
        "file_path",
        "file://",
        "src=",
        "path=",
        "<!entity",
        "<!doctype",
        "<?",
    ]
    .iter()
    .any(|key| lower.contains(*key))
    {
        return false;
    }
    let has_content = doc.content_nodes().next().is_some();
    has_content
        && doc.nodes().iter().all(|node| {
            let raw = node.raw_xml().trim();
            if node.is_metadata() {
                raw.is_empty()
                    || (raw.starts_with("<Info") && raw.ends_with("/>") && !raw[1..].contains('<'))
            } else {
                node.kind() == RichNodeKind::Text && node.can_edit_text() && node.path().is_empty()
            }
        })
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Entry {
    title: Option<String>,
    description: String,
    source: String,
    created: DateTime<Utc>,
    updated: DateTime<Utc>,
    top: bool,
    sub_index: i32,
    last_access: Option<DateTime<Utc>>,
    uses: i32,
    content: Content,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
enum Content {
    Text(String),
    PlainFallback(String),
    Link(String),
    Html {
        body: String,
        html: String,
        url: Option<String>,
    },
    Chat {
        body: String,
        xml: String,
        html: Option<String>,
        url: Option<String>,
    },
    Files(#[serde(deserialize_with = "read_paths")] Vec<String>),
    Image {
        bytes: usize,
        caption: Option<String>,
    },
}

// Do not let a short JSON array of millions of empty strings allocate a
// much larger Vec before the per-group limit can be applied.
fn read_paths<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Vec<String>, D::Error> {
    struct Paths;
    impl<'de> serde::de::Visitor<'de> for Paths {
        type Value = Vec<String>;
        fn expecting(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            fmt.write_str("up to 4096 file paths")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            let mut paths = vec![];
            while let Some(path) = seq.next_element::<String>()? {
                if paths.len() >= 4096 || path.is_empty() || path.len() > 32 * 1024 {
                    return Err(serde::de::Error::custom("invalid file group"));
                }
                paths.push(path);
            }
            Ok(paths)
        }
    }
    input.deserialize_seq(Paths)
}

fn date_ok(time: &DateTime<Utc>) -> bool {
    (0..=253_402_300_799).contains(&time.timestamp())
}

impl Entry {
    fn from_record(row: ClipRecord, size: Option<usize>) -> Option<Self> {
        let content = match row.kind {
            ClipKind::ImageClipItem => Content::Image {
                bytes: size?,
                caption: row.body_text,
            },
            ClipKind::FileClipItem => Content::Files(row.file_paths),
            kind if kind.is_text_like() => {
                let body = row.body_text.filter(|s| !s.is_empty())?;
                let url = row.html_source_url.filter(|s| web_url(s));
                match kind {
                    ClipKind::TextClipItem => Content::Text(body),
                    ClipKind::LinkClipItem if web_url(body.trim()) => Content::Link(body),
                    ClipKind::HtmlClipItem
                        if row.html_data.as_deref().is_some_and(portable_html) =>
                    {
                        Content::Html {
                            body,
                            html: row.html_data?,
                            url,
                        }
                    }
                    ClipKind::QQRichTextItem
                        if row
                            .qq_rich_text
                            .as_deref()
                            .is_some_and(|xml| portable_qq(xml, &row.source_process_name)) =>
                    {
                        Content::Chat {
                            body,
                            xml: row.qq_rich_text?,
                            html: row.html_data.filter(|s| portable_html(s)),
                            url,
                        }
                    }
                    _ => Content::PlainFallback(body),
                }
            }
            _ => return None,
        };
        Some(Self {
            title: row.title,
            description: row.description,
            source: row.source_process_name,
            created: row.create_time,
            updated: row.update_time,
            top: row.is_top,
            sub_index: row.sub_index,
            last_access: row.last_access,
            uses: if row.last_access.is_some() {
                row.usage_count.max(0)
            } else {
                0
            },
            content,
        })
    }

    fn count(&self, counts: &mut Counts) -> Result<(), String> {
        let valid_text = |s: &str| !s.is_empty() && !s.contains('\0');
        if self.title.as_deref().is_some_and(|s| s.contains('\0'))
            || self.description.contains('\0')
            || self.source.contains('\0')
            || self.source.len() > 32 * 1024
            || !date_ok(&self.created)
            || !date_ok(&self.updated)
            || self.last_access.as_ref().is_some_and(|t| !date_ok(t))
            || self.uses < 0
            || (self.uses > 0 && self.last_access.is_none())
        {
            return Err(invalid());
        }
        let valid = match &self.content {
            Content::Text(s) | Content::PlainFallback(s) => valid_text(s),
            Content::Link(s) => valid_text(s) && web_url(s.trim()),
            Content::Html { body, html, url } => {
                valid_text(body) && portable_html(html) && url.as_deref().is_none_or(web_url)
            }
            Content::Chat {
                body,
                xml,
                html,
                url,
            } => {
                valid_text(body)
                    && portable_qq(xml, &self.source)
                    && html.as_deref().is_none_or(portable_html)
                    && url.as_deref().is_none_or(web_url)
            }
            Content::Files(paths) => {
                !paths.is_empty()
                    && paths.len() <= 4096
                    && paths
                        .iter()
                        .all(|s| valid_text(s) && !s.trim().is_empty() && s.len() <= 32 * 1024)
            }
            Content::Image { bytes, caption } => {
                (1..=IMAGE_LIMIT).contains(bytes)
                    && caption.as_deref().is_none_or(|s| !s.contains('\0'))
            }
        };
        if !valid {
            return Err(invalid());
        }
        if self.top {
            counts.pinned += 1;
        }
        match self.content {
            Content::Image { .. } => counts.images += 1,
            Content::Files(ref paths) => {
                counts.files += 1;
                counts.paths += paths.len();
            }
            Content::PlainFallback(_) => {
                counts.texts += 1;
                counts.plain_fallbacks += 1;
            }
            _ => counts.texts += 1,
        }
        Ok(())
    }

    fn into_record(self, picture: Option<&Picture>) -> Result<ClipRecord, String> {
        let mut row = ClipRecord::new_text("", self.source);
        row.title = self.title;
        row.description = self.description;
        row.create_time = self.created;
        row.update_time = self.updated;
        row.is_top = self.top;
        row.sub_index = self.sub_index;
        row.last_access = self.last_access;
        row.usage_count = self.uses;
        row.body_text = match self.content {
            Content::Text(s) | Content::PlainFallback(s) => Some(s),
            Content::Link(s) => {
                row.kind = ClipKind::LinkClipItem;
                Some(s)
            }
            Content::Html { body, html, url } => {
                row.kind = ClipKind::HtmlClipItem;
                row.html_data = Some(html);
                row.html_source_url = url;
                Some(body)
            }
            Content::Chat {
                body,
                xml,
                html,
                url,
            } => {
                row.kind = ClipKind::QQRichTextItem;
                row.qq_rich_text = Some(xml);
                row.html_data = html;
                row.html_source_url = url;
                Some(body)
            }
            Content::Files(paths) => {
                row.kind = ClipKind::FileClipItem;
                row.file_paths = paths;
                None
            }
            Content::Image { caption, .. } => {
                row.kind = ClipKind::ImageClipItem;
                row.content_hash = sha256_hex(&picture.ok_or_else(invalid)?.bytes);
                caption
            }
        };
        Ok(row)
    }
}

#[derive(Default, Debug, PartialEq)]
pub(super) struct Counts {
    paths: usize,
    pub texts: usize,
    pub images: usize,
    pub files: usize,
    pub skipped: usize,
    pub plain_fallbacks: usize,
    pub pinned: usize,
}
impl Counts {
    pub fn total(&self) -> usize {
        self.texts + self.images + self.files
    }
}

pub(super) struct Backup {
    pub counts: Counts,
    pub bytes: Vec<u8>,
}

pub(super) fn encode(
    rows: impl IntoIterator<Item = Result<ClipRecord, String>>,
    mut image: impl FnMut(&ClipRecord) -> Result<Option<Vec<u8>>, String>,
) -> Result<Backup, String> {
    let mut bytes = MAGIC.to_vec();
    bytes.extend_from_slice(PLATFORM);
    let mut counts = Counts::default();
    let mut remaining = MAX_PIXELS;
    for row in rows {
        let row = row?;
        let pic = if row.kind == ClipKind::ImageClipItem {
            let Some(bytes) = image(&row)? else {
                counts.skipped += 1;
                continue;
            };
            if bytes.len() > IMAGE_LIMIT
                || !sha256_hex(&bytes).eq_ignore_ascii_case(&row.content_hash)
            {
                counts.skipped += 1;
                continue;
            }
            let Some(pic) = picture(bytes, &mut remaining).map_err(|_| limit())? else {
                counts.skipped += 1;
                continue;
            };
            Some(pic)
        } else {
            None
        };
        let Some(entry) = Entry::from_record(row, pic.as_ref().map(|p| p.bytes.len())) else {
            counts.skipped += 1;
            continue;
        };
        if entry.count(&mut counts).is_err() {
            counts.skipped += 1;
            continue;
        }
        let json = serde_json::to_vec(&entry).map_err(|_| invalid())?;
        let data = pic.as_ref().map_or(&[][..], |p| p.bytes.as_slice());
        if json.len() > LINE_LIMIT
            || bytes.len() + json.len() + 1 + data.len() + 64 > MAX_BYTES
            || counts.total() > MAX_ROWS
            || counts.paths > MAX_PATHS
        {
            return Err(limit());
        }
        bytes.extend_from_slice(&json);
        bytes.push(b'\n');
        bytes.extend_from_slice(data);
    }
    if counts.total() == 0 {
        return Err(tr(
            "没有可备份的历史记录。",
            "There are no history items available for backup.",
        )
        .into());
    }
    bytes.extend_from_slice(sha256_hex(&bytes).as_bytes());
    Ok(Backup { counts, bytes })
}

pub(super) struct Archive {
    pub counts: Counts,
    pub rows: Vec<ClipRecord>,
    pub pictures: Vec<(usize, Picture)>,
    pub same_platform: bool,
}

pub(super) fn decode(bytes: &[u8]) -> Result<Archive, String> {
    if bytes.len() > MAX_BYTES {
        return Err(limit());
    }
    let (body, digest) = bytes
        .split_at_checked(bytes.len().checked_sub(64).ok_or_else(invalid)?)
        .ok_or_else(invalid)?;
    if sha256_hex(body).as_bytes() != digest {
        return Err(invalid());
    }
    let body = body.strip_prefix(MAGIC).ok_or_else(invalid)?;
    let same_platform = body.starts_with(PLATFORM);
    let mut tail = body
        .strip_prefix(b"macos\n")
        .or_else(|| body.strip_prefix(b"windows\n"))
        .ok_or_else(invalid)?;
    let mut remaining = MAX_PIXELS;
    let mut counts = Counts::default();
    let mut rows = vec![];
    let mut pictures = vec![];
    while !tail.is_empty() {
        if rows.len() == MAX_ROWS {
            return Err(limit());
        }
        let n = tail
            .iter()
            .take(LINE_LIMIT + 1)
            .position(|&b| b == b'\n')
            .ok_or_else(invalid)?;
        let entry: Entry = serde_json::from_slice(&tail[..n]).map_err(|_| invalid())?;
        entry.count(&mut counts)?;
        if counts.paths > MAX_PATHS {
            return Err(limit());
        }
        tail = &tail[n + 1..];
        let pic = if let Content::Image { bytes, .. } = &entry.content {
            let (data, rest) = tail.split_at_checked(*bytes).ok_or_else(invalid)?;
            tail = rest;
            let pic = picture(data.to_vec(), &mut remaining)
                .map_err(|_| limit())?
                .ok_or_else(invalid)?;
            pictures.push((rows.len(), pic));
            pictures.last().map(|(_, p)| p)
        } else {
            None
        };
        rows.push(entry.into_record(pic)?);
    }
    if rows.is_empty() {
        return Err(invalid());
    }
    Ok(Archive {
        counts,
        rows,
        pictures,
        same_platform,
    })
}
