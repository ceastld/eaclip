//! The portable format has no local paths, executable kinds, source IDs,
//! account metadata, or references into the destination database. The first
//! entry is the virtual root. Every edge and owner is a package-local index.
//!
//! Both versions use a magic line, one JSON line per entry (followed by
//! the stated number of raw bytes for images), then a 64-byte lowercase
//! SHA-256 of everything preceding it. The checksum detects damage, not trust.
//! Only packages with a checked link or HTML fragment require version 2.
use super::*;
use crate::clipboard_sync::{validate_image, MAX_IMAGE_BYTES};
use crate::image_gif::snapshot::validate_animation;
use crate::model::sha256_hex;
use serde::{Deserialize, Serialize};

#[path = "transfer_html.rs"]
pub(super) mod markup;

const MAGIC: &[u8] = b"EaClip Favorites 1\n";
const MAGIC_RICH: &[u8] = b"EaClip Favorites 2\n";
pub(super) const MAX_PACKAGE: usize = 128 * 1024 * 1024;
const MAX_ROWS: usize = 10_000;
const MAX_EDGES: usize = 50_000;
const MAX_LINE: usize = 4 * 1024 * 1024;
const MAX_NAME: usize = 4096;
const MAX_DEPTH: usize = 64;
const MAX_PIXELS: u64 = 320_000_000;

fn invalid() -> String {
    tr(
        "收藏文件不完整、结构无效或版本不受支持。",
        "The favorites file is incomplete, invalid, or from an unsupported version.",
    )
    .into()
}

fn limit() -> String {
    tr(
        "收藏文件超出容量、条数或层级限制。未写入任何内容。",
        "The favorites file exceeds a size, item count, or depth limit. Nothing was saved.",
    )
    .into()
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    owner: Option<usize>,
    content: Content,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
enum Content {
    Folder(Vec<usize>),
    Text(String),
    Image(usize),
    Link(String),
    Html {
        body: String,
        fragment: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        source: Option<String>,
    },
}

impl Content {
    fn formatted(row: &FavorRecord) -> Option<Self> {
        let body = row.body_text.as_deref()?;
        match row.kind {
            ClipKind::LinkClipItem if markup::link(body) => Some(Self::Link(body.to_owned())),
            ClipKind::HtmlClipItem | ClipKind::QQRichTextItem => {
                let (fragment, source) = markup::extract(
                    row.html_data.as_deref()?,
                    body,
                    row.html_source_url.as_deref(),
                )?;
                Some(Self::Html {
                    body: body.to_owned(),
                    fragment,
                    source,
                })
            }
            _ => None,
        }
    }
}

impl Entry {
    fn folder(name: String) -> Self {
        Self {
            name,
            owner: None,
            content: Content::Folder(Vec::new()),
        }
    }

    fn children(&self) -> &[usize] {
        match &self.content {
            Content::Folder(children) => children,
            _ => &[],
        }
    }

    fn append(&mut self, index: usize) -> Result<(), String> {
        let Content::Folder(children) = &mut self.content else {
            return Err(invalid());
        };
        children.push(index);
        Ok(())
    }
}

pub(super) struct Picture {
    pub extension: &'static str,
    pub bytes: Vec<u8>,
}

// Skip unavailable source images on export. The same failure in a supplied
// archive invalidates the whole import. Exceeding the batch limit always fails.
pub(super) fn picture(bytes: Vec<u8>, remaining: &mut u64) -> Result<Option<Picture>, String> {
    use image::ImageFormat;
    let Ok(format) = image::guess_format(&bytes) else {
        return Ok(None);
    };
    let extension = match format {
        ImageFormat::Gif => {
            let mut budget = crate::image_gif::snapshot::GIF_PIXEL_BUDGET;
            if validate_animation(&bytes, &mut budget).is_err() {
                return Ok(None);
            }
            let pixels = crate::image_gif::snapshot::GIF_PIXEL_BUDGET - budget;
            *remaining = remaining.checked_sub(pixels).ok_or_else(limit)?;
            "gif"
        }
        format @ (ImageFormat::Png | ImageFormat::Jpeg) => {
            if (format == ImageFormat::Png && !bytes.ends_with(b"\0\0\0\0IEND\xae\x42\x60\x82"))
                || (format == ImageFormat::Jpeg && !bytes.ends_with(&[0xff, 0xd9]))
            {
                return Ok(None);
            }
            let Ok(info) = validate_image(&bytes) else {
                return Ok(None);
            };
            *remaining = remaining
                .checked_sub(u64::from(info.width) * u64::from(info.height))
                .ok_or_else(limit)?;
            if format == ImageFormat::Png {
                "png"
            } else {
                "jpg"
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(Picture { extension, bytes }))
}

pub(super) struct Package {
    entries: Vec<Entry>,
    pictures: HashMap<usize, Picture>,
    // Planning information only. Never trust a count supplied by the file.
    pub(super) flattened: usize,
}

impl Package {
    pub(super) fn formats(&self) -> (usize, usize) {
        let mut links = 0;
        let mut html = 0;
        for entry in &self.entries {
            match entry.content {
                Content::Link(_) => links += 1,
                Content::Html { .. } => html += 1,
                _ => {}
            }
        }
        (links, html)
    }

    pub fn counts(&self) -> (usize, usize, usize) {
        let folders = self
            .entries
            .iter()
            .skip(1)
            .filter(|row| matches!(row.content, Content::Folder(_)))
            .count();
        let images = self.pictures.len();
        (folders, self.entries.len() - 1 - folders - images, images)
    }

    /// Use the same projected child order as the panel, including old
    /// ParentId-only data. A shared favorite gets one index and many edges.
    pub fn collect(
        items: &[FavorRecord],
        roots: &[String],
        mut read: impl FnMut(&str) -> Result<Option<Vec<u8>>, String>,
    ) -> Result<(Self, usize), String> {
        let mut package = Self {
            entries: vec![Entry::folder(String::new())],
            pictures: HashMap::new(),
            flattened: 0,
        };
        let mut formats = Vec::new();
        let mut indices = HashMap::new();
        let mut remaining = MAX_PIXELS;
        let mut budget = MAX_PACKAGE;
        for row in items {
            let index = package.entries.len();
            let mut name = row.name.clone();
            let content = if row.is_folder {
                Content::Folder(Vec::new())
            } else if row.kind.is_text_like() {
                let Some(body) = row.body_text.as_deref().filter(|s| !s.is_empty()) else {
                    continue;
                };
                budget = budget.checked_sub(body.len()).ok_or_else(limit)?;
                if row.kind != ClipKind::TextClipItem {
                    formats.push((index, row));
                }
                Content::Text(body.to_owned())
            } else if row.kind == ClipKind::ImageClipItem {
                let Some(locator) = row.image_path.as_deref() else {
                    continue;
                };
                let Some(bytes) = read(locator)? else {
                    continue;
                };
                let length = bytes.len();
                budget = budget.checked_sub(length).ok_or_else(limit)?;
                let Some(value) = picture(bytes, &mut remaining)? else {
                    continue;
                };
                package.pictures.insert(index, value);
                // Some legacy image titles were filled with the local locator.
                let title = name.trim();
                if title == locator
                    || title.starts_with(['/', '\\'])
                    || title
                        .get(..5)
                        .is_some_and(|s| s.eq_ignore_ascii_case("file:"))
                    || (title
                        .as_bytes()
                        .first()
                        .is_some_and(u8::is_ascii_alphabetic)
                        && title.as_bytes().get(1) == Some(&b':'))
                {
                    name.clear();
                }
                Content::Image(length)
            } else {
                continue;
            };
            budget = budget.checked_sub(name.len()).ok_or_else(limit)?;
            if index > MAX_ROWS || name.len() > MAX_NAME {
                return Err(limit());
            }
            if indices.insert(row.id.as_str(), index).is_some() {
                return Err(invalid());
            }
            package.entries.push(Entry {
                name,
                owner: None,
                content,
            });
        }
        if indices.is_empty() {
            return Err(tr(
                "没有可导出的收藏夹、文字或本机图片。",
                "No folders, text or local images are available to export.",
            )
            .into());
        }
        let children = crate::panel::effective_children(items);
        let mut count = 0;
        for folder in items.iter().filter(|row| row.is_folder) {
            let parent = indices[folder.id.as_str()];
            let mut seen = HashSet::new();
            for child in &children[&folder.id] {
                let Some(&index) = indices.get(child.as_str()) else {
                    continue;
                };
                if !seen.insert(index) {
                    continue;
                }
                count += 1;
                if count > MAX_EDGES {
                    return Err(limit());
                }
                package.entries[parent].append(index)?;
                package.entries[index].owner.get_or_insert(parent);
            }
        }
        let mut ordered: Vec<_> = items.iter().collect();
        ordered.sort_by_key(|row| (row.sub_index, row.create_time, &row.id));
        let mut root_order = normalized_root_order(items, roots);
        root_order.extend(ordered.iter().map(|row| row.id.clone()));
        for id in &root_order {
            let Some(&index) = indices.get(id.as_str()) else {
                continue;
            };
            if package.entries[index].owner.is_none() {
                package.entries[index].owner = Some(0);
                package.entries[0].append(index)?;
            }
        }
        for row in items {
            let Some(&index) = indices.get(row.id.as_str()) else {
                continue;
            };
            if let Some(&parent) = row.parent_id.as_deref().and_then(|p| indices.get(p)) {
                if package.entries[parent].children().contains(&index) {
                    package.entries[index].owner = Some(parent);
                }
            }
        }
        package.validate()?;
        package.retain_formats(formats)?;
        Ok((package, items.len() - indices.len()))
    }

    // Reserve the complete V1 representation first, including escaped JSON,
    // numeric edges and images. Rich text cannot displace a later entry.
    fn retain_formats(&mut self, formats: Vec<(usize, &FavorRecord)>) -> Result<(), String> {
        if formats.is_empty() {
            return Ok(());
        }
        let mut spare = MAX_PACKAGE - MAGIC_RICH.len() - 64;
        let mut sizes = Vec::with_capacity(self.entries.len());
        for (i, entry) in self.entries.iter().enumerate() {
            let len = serde_json::to_vec(entry).map_err(|_| invalid())?.len();
            if len > MAX_LINE {
                return Err(limit());
            }
            let image = self.pictures.get(&i).map_or(0, |p| p.bytes.len());
            spare = spare.checked_sub(len + 1 + image).ok_or_else(limit)?;
            sizes.push(len);
        }
        for (i, row) in formats {
            let Some(content) = Content::formatted(row) else {
                self.flattened += 1;
                continue;
            };
            let entry = &mut self.entries[i];
            let plain = std::mem::replace(&mut entry.content, content);
            let len = serde_json::to_vec(entry).map_err(|_| invalid())?.len();
            if len > MAX_LINE || len > sizes[i] + spare {
                self.flattened += 1;
                entry.content = plain;
            } else {
                spare = sizes[i] + spare - len;
            }
        }
        Ok(())
    }

    // Validate every edge, including otherwise unreachable nodes and all
    // secondary references. Bound expansion through shared subfolders too.
    fn validate(&self) -> Result<(), String> {
        let n = self.entries.len();
        if !(2..=MAX_ROWS + 1).contains(&n)
            || self.entries[0].owner.is_some()
            || !self.entries[0].name.is_empty()
            || self.entries[0].children().is_empty()
        {
            return Err(invalid());
        }
        let mut incoming = vec![0; n];
        let mut owned = vec![false; n];
        let mut budget = MAX_EDGES;
        for (i, row) in self.entries.iter().enumerate() {
            if row.name.len() > MAX_NAME || row.name.contains('\0') {
                return Err(invalid());
            }
            match &row.content {
                Content::Text(s) if s.is_empty() || s.len() > MAX_LINE || s.contains('\0') => {
                    return Err(invalid())
                }
                Content::Link(body) if !markup::link(body) => return Err(invalid()),
                Content::Html {
                    body,
                    fragment,
                    source,
                } if !markup::valid_fragment(fragment, body, source.as_deref()) => {
                    return Err(invalid())
                }
                Content::Image(size)
                    if !self
                        .pictures
                        .get(&i)
                        .is_some_and(|p| p.bytes.len() == *size) =>
                {
                    return Err(invalid())
                }
                _ => {}
            }
            budget = budget.checked_sub(row.children().len()).ok_or_else(limit)?;
            let mut unique = HashSet::new();
            for &j in row.children() {
                if j == 0 || j >= n || !unique.insert(j) {
                    return Err(invalid());
                }
                incoming[j] += 1;
                owned[j] |= self.entries[j].owner == Some(i);
            }
        }
        if !owned[1..].iter().all(|v| *v) {
            return Err(invalid());
        }
        let mut depth = vec![0; n];
        let mut copies = vec![0usize; n];
        copies[0] = 1;
        let mut expanded = 0usize;
        let mut queue = VecDeque::from([0usize]);
        let mut visited = 0;
        while let Some(i) = queue.pop_front() {
            visited += 1;
            expanded += copies[i];
            if expanded > 100_000 || depth[i] > MAX_DEPTH {
                return Err(limit());
            }
            for &j in self.entries[i].children() {
                depth[j] = depth[j].max(depth[i] + 1);
                copies[j] += copies[i];
                incoming[j] -= 1;
                if incoming[j] == 0 {
                    queue.push_back(j);
                }
            }
        }
        if visited != n {
            return Err(invalid());
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let magic = if self.formats() == (0, 0) {
            MAGIC
        } else {
            MAGIC_RICH
        };
        let mut bytes = magic.to_vec();
        for (i, entry) in self.entries.iter().enumerate() {
            let line = serde_json::to_vec(entry).map_err(|_| invalid())?;
            let blob = self
                .pictures
                .get(&i)
                .map_or(&[][..], |p| p.bytes.as_slice());
            if line.len() > MAX_LINE || bytes.len() + line.len() + 1 + blob.len() + 64 > MAX_PACKAGE
            {
                return Err(limit());
            }
            bytes.extend_from_slice(&line);
            bytes.push(b'\n');
            bytes.extend_from_slice(blob);
        }
        let digest = sha256_hex(&bytes);
        bytes.extend_from_slice(digest.as_bytes());
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_PACKAGE || bytes.len() <= MAGIC.len() + 64 {
            return Err(invalid());
        }
        let (body, hash) = bytes.split_at(bytes.len() - 64);
        let rich = body.starts_with(MAGIC_RICH);
        if (!rich && !body.starts_with(MAGIC)) || sha256_hex(body).as_bytes() != hash {
            return Err(invalid());
        }
        let mut data = &body[MAGIC.len()..];
        let mut package = Self {
            entries: Vec::new(),
            pictures: HashMap::new(),
            flattened: 0,
        };
        let mut remaining = MAX_PIXELS;
        let mut edges = MAX_EDGES;
        while !data.is_empty() {
            if package.entries.len() > MAX_ROWS {
                return Err(limit());
            }
            let end = data
                .iter()
                .take(MAX_LINE + 1)
                .position(|&b| b == b'\n')
                .ok_or_else(invalid)?;
            let entry: Entry = serde_json::from_slice(&data[..end]).map_err(|_| invalid())?;
            data = &data[end + 1..];
            edges = edges
                .checked_sub(entry.children().len())
                .ok_or_else(limit)?;
            if let Content::Image(size) = entry.content {
                if size == 0 || size > MAX_IMAGE_BYTES || size > data.len() {
                    return Err(invalid());
                }
                let image = picture(data[..size].to_vec(), &mut remaining)?.ok_or_else(invalid)?;
                package.pictures.insert(package.entries.len(), image);
                data = &data[size..];
            }
            package.entries.push(entry);
        }
        if rich != (package.formats() != (0, 0)) {
            return Err(invalid());
        }
        package.validate()?;
        Ok(package)
    }

    /// Rebuild from an allowlist, never by deserializing a FavorRecord.
    pub fn materialize(
        &self,
        mut publish: impl FnMut(&Picture) -> Result<String, String>,
    ) -> Result<Vec<FavorRecord>, String> {
        let ids: Vec<_> = self
            .entries
            .iter()
            .map(|_| Uuid::new_v4().simple().to_string())
            .collect();
        let mut rows = Vec::with_capacity(ids.len());
        for (index, entry) in self.entries.iter().enumerate() {
            let mut row = FavorRecord::from_clip(&ClipRecord::new_text("", ""), None);
            row.id = ids[index].clone();
            row.parent_id = entry.owner.map(|p| ids[p].clone());
            row.source_clip_id = None;
            row.sub_index = index as i32;
            row.name = if index == 0 {
                tr("导入的收藏", "Imported Favorites").to_owned()
            } else {
                entry.name.clone()
            };
            row.body_text = None;
            match &entry.content {
                Content::Folder(children) => {
                    row.is_folder = true;
                    row.kind = ClipKind::FavoriteClipItem;
                    row.children = children.iter().map(|&id| ids[id].clone()).collect();
                }
                Content::Text(body) => {
                    row.kind = ClipKind::TextClipItem;
                    row.body_text = Some(body.clone());
                }
                Content::Link(body) => {
                    row.kind = ClipKind::LinkClipItem;
                    row.body_text = Some(body.clone());
                }
                Content::Html {
                    body,
                    fragment,
                    source,
                } => {
                    row.kind = ClipKind::HtmlClipItem;
                    row.body_text = Some(body.clone());
                    row.html_data = Some(crate::cf_html::build_clipboard_html(
                        fragment,
                        source.as_deref(),
                    ));
                    row.html_source_url = source.clone();
                }
                Content::Image(_) => {
                    row.kind = ClipKind::ImageClipItem;
                    row.image_path = Some(publish(&self.pictures[&index])?);
                    if row.name.is_empty() {
                        row.name = tr("图片", "Image").into();
                    }
                }
            }
            rows.push(row);
        }
        Ok(rows)
    }
}

// Match the existing drag-copy transaction: establish all identities and
// explicit Children edges first, then attach the owners exactly once.
pub(super) fn insert_tree(db: &AppStore, rows: &[FavorRecord]) -> Result<(), String> {
    for item in rows {
        let mut detached = item.clone();
        detached.parent_id = None;
        db.insert_favor(&detached).map_err(|_| failed())?;
    }
    for item in rows.iter().skip(1) {
        let mut record = db.get_favor(&item.id).map_err(|_| failed())?;
        record.parent_id = item.parent_id.clone();
        db.save_favor(&record).map_err(|_| failed())?;
    }
    db.validate_favorite_graph().map_err(|_| failed())
}

pub(super) fn failed() -> String {
    tr(
        "无法完成收藏迁移，请检查本地文件、数据目录权限及可用空间。",
        "Could not transfer favorites. Check the local file, data folder permissions and free space.",
    ).into()
}

#[cfg(test)]
#[path = "favorite_transfer_tests.rs"]
mod tests;
