//! The UI binds an original index, never a reconstructed path. The passive
//! list is metadata only. The core rechecks the entire group on every click.
use cliphost_core::macos_file_preview::{can_reveal_member, classify, Kind, MAX_GROUP_FILES};

pub(super) fn prefix(count: i32, paths: &[String]) -> &[String] {
    if !(1..=MAX_GROUP_FILES as i32).contains(&count)
        || paths.len() > count as usize
        || paths.iter().any(|p| p.len() > 16 * 1024)
    {
        return &[];
    }
    paths
}

#[derive(Debug)]
pub(super) struct Entry {
    pub(super) label: String,
    pub(super) kind: Option<Kind>,
    pub(super) reveal: bool,
}

fn literal(c: char) -> bool {
    !c.is_control()
        && !matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' |
        '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

fn short(name: &str, head: usize, tail: usize) -> String {
    let mut chars = name.chars();
    let mut text = chars.by_ref().take(head).collect::<String>();
    if chars.clone().nth(tail).is_some() {
        text.push('…');
        let last = chars.rev().take(tail).collect::<Vec<_>>();
        text.extend(last.into_iter().rev());
    } else {
        text.extend(chars);
    }
    text
}

// Score individual names before shortening. Otherwise the separators,
// extension and digits make ordinary paths resemble random credentials.
pub(super) fn sensitive_path(path: &str) -> bool {
    let base = if classify(path).is_some() {
        path.rsplit_once('.').map_or(path, |(base, _)| base)
    } else {
        path
    };
    base.split('/')
        .any(crate::sensitive_text::contains_sensitive_text)
}

fn entries(paths: &[String], masked: bool) -> Vec<Entry> {
    use std::collections::HashMap;
    let names = paths
        .iter()
        .map(|path| {
            path.trim_end_matches('/')
                .rsplit_once('/')
                .unwrap_or(("", path))
        })
        .collect::<Vec<_>>();
    let mut counts = HashMap::new();
    for &(_, file) in &names {
        *counts.entry(file).or_insert(0usize) += 1;
    }
    names
        .into_iter()
        .zip(paths)
        .map(|((parent, name), path)| {
            if masked && sensitive_path(path) {
                return Entry {
                    label: cliphost_core::i18n::tr("已遮挡", "Masked").into(),
                    kind: None,
                    reveal: false,
                };
            }
            let mut label = if paths.len() == 1 && !masked {
                short(path, 154, 64)
            } else {
                let mut name_text = short(name, 34, 20);
                if counts[name] > 1 {
                    let dir = parent.rsplit('/').next().unwrap_or_default();
                    if !dir.is_empty() {
                        name_text.push_str("  ·  ");
                        name_text.push_str(&short(dir, 12, 10));
                    }
                }
                name_text
            };
            // Keep a readable name when the GPUI paint mask would treat a
            // numbered filename and its extension as one high-entropy word.
            if masked
                && classify(path).is_some()
                && crate::sensitive_text::contains_sensitive_text(&label)
            {
                let (title, folder) = label.split_once("  ·  ").unwrap_or((&label, ""));
                if let Some((base, ext)) = title.rsplit_once('.') {
                    let mut parts = vec![base, ext];
                    if !folder.is_empty() {
                        parts.push(folder);
                    }
                    label = parts.join("  ·  ");
                }
            }
            let safe = path.chars().all(literal);
            let kind = if safe {
                classify(path)
            } else {
                label = label.replace(|c| !literal(c), "�");
                None
            };
            let reveal = !masked && paths.len() > 1 && safe && can_reveal_member(path);
            Entry { label, kind, reveal }
        })
        .collect()
}

#[cfg(target_os = "macos")]
pub(super) use native::*;

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use cliphost_core::macos_file_preview::FileGroup;
    use std::sync::Arc;

    pub(in super::super) enum Detail {
        Text(String, usize),
        Image(Arc<gpui::RenderImage>, f32),
    }

    pub(in super::super) struct Snapshot {
        pub(in super::super) group: Arc<FileGroup>,
        pub(in super::super) entries: Vec<Entry>,
        pub(in super::super) detail: Option<(usize, Detail)>,
    }

    impl Snapshot {
        pub(in super::super) fn new(group: FileGroup, masked: bool) -> Self {
            Self {
                entries: entries(group.paths(), masked),
                group: Arc::new(group),
                detail: None,
            }
        }

        pub(in super::super) fn clear(
            &mut self,
            cx: &mut gpui::App,
            window: Option<&mut gpui::Window>,
        ) {
            if let Some((_, Detail::Image(image, _))) = self.detail.take() {
                cx.drop_image(image, window);
            }
        }
    }

    #[cfg(feature = "fusion")]
    pub(in super::super) enum Response {
        Inline(Detail),
        Window(crate::macos_file_preview::Loaded),
    }

    #[cfg(feature = "fusion")]
    pub(in super::super) fn load(
        host: &cliphost_core::host::HostState,
        group: &FileGroup,
        index: usize,
        window: bool,
        masked: bool,
    ) -> Option<Response> {
        use super::super::{decode, mask_allows_preview, Preview};
        use cliphost_core::macos_file_preview::FileContents;
        let path = group.paths().get(index)?;
        let data = host.macos_preview_hover_file(group, index).ok()?;
        if window || matches!(data, FileContents::Video(_)) {
            if masked
                && matches!(&data, FileContents::Text(text) if crate::sensitive_text::contains_sensitive_text(text))
            {
                return None;
            }
            return Some(Response::Window(crate::macos_file_preview::Loaded::member(
                path.clone(),
                data,
            )));
        }
        let preview = match data {
            FileContents::Text(text) => {
                if masked && !mask_allows_preview(&text, false) {
                    return None;
                }
                decode(text.into_bytes(), false)?
            }
            FileContents::Image(png) => decode(png, true)?,
            FileContents::Video(_) => return None,
        };
        Some(Response::Inline(match preview {
            Preview::Text(text, count) => Detail::Text(text, count),
            Preview::Image(frames, w, h) => Detail::Image(
                Arc::new(gpui::RenderImage::new(frames)),
                w as f32 / h as f32,
            ),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_hover_files_keep_original_ordinals_and_block_unsafe_display_names() {
        let mut paths: Vec<String> = (0..14).map(|n| format!("/Users/test/{n}/a.txt")).collect();
        paths[2] = "/Users/test/bad\nname.jpg".into();
        paths[3] = "/Users/test/link\u{202e}.mov".into();
        paths[5] = "/Users/test/CloudStorage/never.md".into();
        paths[6] = "/Users/test/unsupported.exe".into();
        paths[7] = "/Users/test/image.png".into();
        paths[8] = "/Users/test/movie.mp4".into();
        let list = entries(&paths, false);
        assert_eq!(list.len(), paths.len());
        assert_eq!(list[13].kind, Some(Kind::Text));
        assert_eq!(list[13].label, "a.txt  ·  13");
        for index in [2, 3, 5, 6] {
            assert!(list[index].kind.is_none());
            assert!(list[index].label.chars().all(literal));
        }
        assert_eq!(list[7].kind, Some(Kind::Image));
        assert_eq!(list[8].kind, Some(Kind::Video));
        assert!(entries(&paths[7..8], false)[0]
            .label
            .ends_with("/image.png"));
        assert_eq!(prefix(14, &paths[..10]), &paths[..10]);
        assert!(prefix(9, &paths[..10]).is_empty());
        assert!(prefix(MAX_GROUP_FILES as i32 + 1, &paths).is_empty());
        assert!(prefix(1, &["x".repeat(16 * 1024 + 1)]).is_empty());
    }

    #[test]
    fn macos_hover_files_reveal_respects_mask_and_path_policy_without_previewing_documents() {
        let paths: Vec<String> = [
            "/Users/test/project/notes.txt",
            "/Users/test/project/设计.pdf",
            "/Users/test/project/Exports",
            "/Users/test/project/alias\u{202e}.pdf",
            "/Users/test/CloudStorage/journal.pdf",
            "/Users/test/hidden.app/document.pdf",
            "/Users/test/credentials.json",
            "/Users/test/project/../readme.txt",
            "https://example.test/secret",
        ].into_iter().map(String::from).collect();
        let visible = entries(&paths, false);
        assert!(visible[..3].iter().all(|item| item.reveal));
        assert!(visible[3..].iter().all(|item| !item.reveal));
        assert_eq!(visible[0].kind, Some(Kind::Text));
        assert_eq!(visible[1].kind, None);
        assert_eq!(visible[2].kind, None);
        assert!(entries(&paths, true).iter().all(|item| !item.reveal));
        assert!(!entries(&paths[..1], false)[0].reveal);
    }

    #[test]
    fn macos_hover_files_mask_before_shortening_and_preserve_extensions() {
        for path in [
            "/Users/sam/Documents/readme.txt",
            "/Users/sam/Documents/report2.txt",
        ] {
            let names = entries(&[path.into()], true);
            assert_eq!(names[0].kind, Some(Kind::Text));
            assert!(!crate::sensitive_text::contains_sensitive_text(
                &names[0].label
            ));
        }
        assert!(sensitive_path("/Users/password=abc123/report2.txt"));
        let long = format!("/Users/test/{}.md", "🦀".repeat(300));
        let secret = format!("/Users/test/{}password=abc123.txt", " ".repeat(90));
        let rows = entries(&[long, secret], true);
        assert!(rows[0].label.ends_with(".md"));
        assert_eq!(rows[0].kind, Some(Kind::Text));
        assert!(rows[0].label.chars().count() < 60);
        assert!(rows[1].kind.is_none());
        assert!(!rows[1].label.contains("abc123"));
    }
}
