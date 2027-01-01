//! The menu sees names, never file contents. Preserve the original record
//! order when the chooser omits unsupported names. Only load the selected index.
use cliphost_core::macos_file_preview::{classify, Kind, MAX_GROUP_FILES};
use unicode_segmentation::UnicodeSegmentation;

#[path = "macos_text_preview.rs"]
mod macos_text_preview;
#[cfg(all(target_os = "macos", feature = "fusion"))]
use macos_text_preview::Preview;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Offer {
    Single(Kind),
    Group,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Candidate {
    shown: Vec<String>,
    count: usize,
    pub(crate) offer: Offer,
}

impl Candidate {
    pub(crate) fn history_image_path(&self) -> Option<&str> {
        if self.count != 1 || self.offer != Offer::Single(Kind::Image) {
            return None;
        }
        let [path] = self.shown.as_slice() else {
            return None;
        };
        Some(path.as_str())
    }

    pub(crate) fn new(kind: &str, count: i32, paths: &[String]) -> Option<Self> {
        let count = usize::try_from(count).ok()?;
        if !(1..=MAX_GROUP_FILES).contains(&count)
            || paths.is_empty()
            || paths.len() > count
            || paths.iter().any(|path| path.len() > 16 * 1024)
        {
            return None;
        }
        let offer = match (kind, count) {
            ("File" | "FileClipItem", 1) => Offer::Single(classify(&paths[0])?),
            // Finder groups can start with a directory. The history DTO
            // truncates the shown prefix; core verifies it against the row.
            ("File" | "FileClipItem" | "Directory", 2..)
                if paths.len() > 1
                    && (count > paths.len() || paths.iter().any(|p| classify(p).is_some())) =>
            {
                Offer::Group
            }
            _ => return None,
        };
        Some(Self {
            offer,
            shown: paths.to_vec(),
            count,
        })
    }
}

fn compact(name: &str, head: usize, tail: usize) -> String {
    let pieces: Vec<_> = name.graphemes(true).collect();
    if pieces.len() <= head + tail + 1 {
        return name.to_owned();
    }
    format!(
        "{}…{}",
        pieces[..head].concat(),
        pieces[pieces.len() - tail..].concat()
    )
}

fn chooser_rows(paths: &[String]) -> Vec<(usize, String)> {
    use cliphost_core::i18n::tr;
    use std::collections::HashMap;

    if !(2..=MAX_GROUP_FILES).contains(&paths.len()) {
        return Vec::new();
    }
    let mut entries = Vec::new();
    let mut names = HashMap::new();
    for (index, path) in paths.iter().enumerate() {
        let Some(kind) = classify(path) else { continue };
        if path.chars().any(|c| {
            matches!(
                c,
                '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}' | '\u{2029}' | '\u{feff}'
            )
        }) {
            continue;
        }
        let (parent, file) = path.rsplit_once('/').unwrap_or_default();
        *names.entry(file).or_insert(0usize) += 1;
        entries.push((index, kind, parent, file));
    }
    let mut rows = Vec::with_capacity(entries.len());
    for (index, kind, parent, file) in entries {
        let label = match kind {
            Kind::Video => tr("视频", "Video"),
            Kind::Image => tr("图片", "Image"),
            Kind::Text => tr("文本", "Text"),
        };
        let mut name = compact(file, 23, 14);
        if names[file] > 1 {
            let folder = parent.rsplit('/').next().unwrap_or_default();
            if !folder.is_empty() {
                name.push_str("  —  ");
                name.push_str(&compact(folder, 8, 6));
            }
        }
        // Let AppKit type-select by filename. The absolute ordinal always
        // distinguishes even identical labels after truncation.
        rows.push((
            index,
            format!("{name}    {label}  {}/{}", index + 1, paths.len()),
        ));
    }
    rows
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub(crate) use ui::Loaded;

fn image_rows(paths: &[String], eligible: &[usize], batch: bool) -> Vec<(Vec<usize>, String)> {
    use cliphost_core::i18n::tr;
    let mut rows: Vec<_> = chooser_rows(paths)
        .into_iter()
        .filter(|(i, _)| eligible.contains(i) && classify(&paths[*i]) == Some(Kind::Image))
        .map(|(i, name)| (vec![i], name))
        .collect();
    // Every member of a batch must also have a visible individual choice.
    if batch && rows.len() > 1 && rows.iter().map(|row| row.0[0]).eq(eligible.iter().copied()) {
        let count = rows.len();
        let label = tr("预览全部 {} 张支持的图片…", "Preview all {} supported images…")
            .replace("{}", &count.to_string());
        rows.insert(0, (eligible.to_vec(), label));
    }
    rows
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub(crate) async fn pick_row<T>(
    rows: Vec<(T, String)>,
) -> Option<(T, std::time::Instant)> {
    let (mut values, labels): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
    let (index, _, clicked) =
        crate::favorites::macos_favorites::popup_with_version(&labels, [-1, -1]).await?;
    (index < values.len()).then(|| (values.swap_remove(index), clicked))
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub(crate) async fn choose_history_images(
    paths: &[String],
    eligible: &[usize],
    batch: bool,
) -> Option<(Vec<usize>, std::time::Instant)> {
    pick_row(image_rows(paths, eligible, batch)).await
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
mod ui {
    use super::*;
    use cliphost_core::{
        host::{HostState, NativeClipboardActionRequest},
        i18n::tr,
        macos_file_preview::{FileContents, FileGroup},
    };
    use rustshot::macos_pin::ItemAction;
    use std::sync::Arc;

    enum Source {
        Single(String, bool, String, Kind),
        Group(FileGroup),
    }

    pub(crate) struct Prepared {
        host: Arc<HostState>,
        lease: u64,
        ticket: NativeClipboardActionRequest,
        source: Source,
    }

    impl Candidate {
        pub(crate) fn action(&self) -> ItemAction {
            match self.offer {
                Offer::Single(Kind::Video) => ItemAction::PreviewVideo,
                Offer::Single(Kind::Text) => ItemAction::PreviewText,
                Offer::Single(Kind::Image) => ItemAction::PreviewImage,
                Offer::Group => ItemAction::PreviewFiles,
            }
        }

        // No file or directory is probed here. Keep the exact metadata
        // snapshot used by the menu until the user chooses or cancels.
        pub(crate) async fn prepare(
            self,
            host: Arc<HostState>,
            id: String,
            favorite: bool,
            lease: u64,
            ticket: NativeClipboardActionRequest,
            cx: &mut gpui::AsyncApp,
        ) -> Result<Prepared, String> {
            cx.background_executor()
                .spawn(async move {
                    let source = match self.offer {
                        Offer::Group => Source::Group(host.macos_preview_file_group(
                            &id,
                            favorite,
                            self.count,
                            &self.shown,
                            lease,
                            &ticket,
                        )?),
                        Offer::Single(kind) => {
                            let path = self.shown.into_iter().next().ok_or_else(|| {
                                tr("记录已变化。", "The record changed.").to_owned()
                            })?;
                            if !favorite
                                && !host.macos_can_preview_history_file(&id, &path, &ticket)
                            {
                                return Err(tr("记录已变化。", "The record changed.").to_owned());
                            }
                            Source::Single(id, favorite, path, kind)
                        }
                    };
                    Ok(Prepared {
                        host,
                        lease,
                        ticket,
                        source,
                    })
                })
                .await
        }
    }

    impl Prepared {
        pub(crate) fn group_paths(&self) -> Option<&[String]> {
            match &self.source {
                Source::Group(group) => Some(group.paths()),
                Source::Single(..) => None,
            }
        }

        pub(crate) async fn choose(
            self,
            cx: &mut gpui::AsyncApp,
            current: impl Fn(&mut gpui::AsyncApp) -> bool,
        ) -> Option<Result<Loaded, String>> {
            let Self {
                host,
                lease,
                ticket,
                source,
            } = self;
            let valid = |cx: &mut gpui::AsyncApp| {
                host.native_context_menu_is_current(lease)
                    && host.is_native_clipboard_action_current(&ticket)
                    && current(cx)
            };
            if !valid(cx) {
                return None;
            }
            match source {
                Source::Single(id, favorite, path, kind) => Some(
                    cx.background_executor()
                        .spawn(async move {
                            if !host.native_context_menu_is_current(lease) {
                                return Err(tr("菜单已关闭。", "The menu closed.").to_owned());
                            }
                            match kind {
                                Kind::Video => host
                                    .macos_video_source(&id, favorite, &path, &ticket)
                                    .map(|file| Loaded::Video(path, file)),
                                Kind::Image => host
                                    .macos_image_preview(&id, favorite, &path, &ticket)
                                    .map(Loaded::Image),
                                Kind::Text => host
                                    .macos_text_preview(&id, favorite, &path, &ticket)
                                    .map(|text| Loaded::Text(Preview::file(&path, text))),
                            }
                        })
                        .await,
                ),
                Source::Group(group) => {
                    let hold = host.capture_macos_menu_reveal(ticket.clone()).ok()?;
                    let rows = chooser_rows(group.paths());
                    if rows.is_empty() {
                        return Some(Err(tr(
                            "没有可预览的文件。",
                            "No files are available to preview.",
                        )
                        .to_owned()));
                    }
                    let (index, _) = pick_row(rows).await?;
                    if !valid(cx) {
                        return None;
                    }
                    let path = group.paths().get(index)?.clone();
                    Some(
                        cx.background_executor()
                            .spawn(async move {
                                let _hold = hold;
                                host.macos_preview_group_member(group, index)
                                    .map(|content| Loaded::member(path, content))
                            })
                            .await,
                    )
                }
            }
        }
    }

    pub(crate) enum Loaded {
        Video(String, std::fs::File),
        Image(Vec<u8>),
        Text(Preview),
    }

    impl Loaded {
        pub(crate) fn member(path: String, content: FileContents) -> Self {
            match content {
                FileContents::Video(file) => Self::Video(path, file),
                FileContents::Image(bytes) => Self::Image(bytes),
                FileContents::Text(text) => Self::Text(Preview::file(&path, text)),
            }
        }

        pub(crate) fn open(self, capture_epoch: u64) -> Result<(), String> {
            // Resolve on delivery, then pin this policy to the native session.
            // Off -> on must not upgrade a preview already requested while off.
            let read_only = !crate::macos_capture_feature::current(capture_epoch);
            match self {
                Self::Video(path, file) => {
                    let opened = if read_only {
                        rustshot::macos_gallery::preview_video_read_only(&path, &file)
                    } else {
                        rustshot::macos_gallery::preview_video(&path, &file)
                    };
                    if !opened {
                        return Err(tr(
                            "无法打开视频。请先关闭已有的视频预览或截帧窗口，并确认原文件仍在本机。",
                            "Cannot open the video. Close the previous preview or frame window and check the local file.",
                        ).to_owned());
                    }
                }
                Self::Image(bytes) => {
                    rustshot::macos_image_inspect::preview(&[bytes], read_only)
                        .map_err(|e| e.to_string())?;
                }
                Self::Text(preview) => return preview.open(),
            }
            Ok(())
        }
    }
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub(crate) fn show_read_only_text(title: &str, text: String) -> Result<(), String> {
    Preview::plain(title, text).open()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_file_preview_history_image_choices_preserve_full_indices_and_require_visible_members() {
        let mut paths: Vec<_> = (0..11).map(|i| format!("/work/{i}.txt")).collect();
        paths[2] = "/work/A/同名.png".into();
        paths.push("/work/B/同名.png".into());
        paths.push("/work/other.webp".into());
        let rows = image_rows(&paths, &[2, 11], true);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].0, [2, 11]);
        assert_eq!(rows[1].0, [2]);
        assert_eq!(rows[2].0, [11]);
        assert!(rows[1].1.contains("A") && rows[1].1.ends_with("3/13"));
        assert!(rows[2].1.contains("B") && rows[2].1.ends_with("12/13"));
        assert_eq!(image_rows(&paths, &[2, 11], false).len(), 2);
        assert_eq!(image_rows(&paths, &[2, 7, 11], true).len(), 2);
        assert_eq!(image_rows(&paths, &[11], true).len(), 1);
        assert!(image_rows(&paths, &[0, 123], true).is_empty());
    }

    #[test]
    fn macos_history_image_candidate_needs_one_complete_image_reference() {
        let path = "/Users/example/Desktop/截图.Jpeg";
        let candidate = |paths: &[&str]| {
            let names: Vec<_> = paths.iter().map(|s| s.to_string()).collect();
            Candidate::new("FileClipItem", names.len() as i32, &names)
                .and_then(|candidate| candidate.history_image_path().map(str::to_owned))
        };
        assert_eq!(candidate(&[path]).as_deref(), Some(path));
        assert_eq!(candidate(&[path, path]), None);
        assert_eq!(candidate(&["/work/note.txt"]), None);
        assert_eq!(candidate(&["/work/video.mp4"]), None);
        assert_eq!(candidate(&["/Users/example/OneDrive/test.png"]), None);
    }

    #[test]
    fn macos_file_preview_offers_only_one_typed_local_path_without_io() {
        for kind in ["FileClipItem", "File"] {
            for (name, expected) in [
                ("/Users/example/Desktop/a b.MOV", Kind::Video),
                ("/Users/example/录屏.m4v", Kind::Video),
                ("/Users/example/🎬.Mp4", Kind::Video),
                ("/Users/example/hello.rs", Kind::Text),
                ("/Users/example/capture.JPEG", Kind::Image),
            ] {
                let paths = [name.to_owned()];
                assert_eq!(
                    Candidate::new(kind, 1, &paths).unwrap().offer,
                    Offer::Single(expected)
                );
                assert!(Candidate::new(kind, 2, &paths).is_none());
                assert!(Candidate::new("Text", 1, &paths).is_none());
                assert!(Candidate::new("Directory", 1, &paths).is_none());
            }
            assert!(Candidate::new(kind, 1, &["/a.mp4".into(), "/b.mov".into()]).is_none());
            for path in [
                "//server/movie.mp4",
                "relative.mov",
                "/a/../b.MP4",
                "/a.mp4/",
                "/a.avi",
                "/a\nb.mp4",
                "file:///clip.mp4",
                "https://example.org/x.mov",
            ] {
                assert!(Candidate::new(kind, 1, &[path.into()]).is_none());
            }
        }
    }

    #[test]
    fn macos_file_preview_group_limits_and_typed_names_use_no_io() {
        let paths: Vec<String> = (0..MAX_GROUP_FILES)
            .map(|i| format!("/work/file-{i}.txt"))
            .collect();
        for kind in ["FileClipItem", "File", "Directory"] {
            let source = Candidate::new(kind, MAX_GROUP_FILES as i32, &paths).unwrap();
            assert_eq!(source.offer, Offer::Group);
            assert!(Candidate::new(kind, MAX_GROUP_FILES as i32 + 1, &paths).is_none());
            assert!(Candidate::new(kind, -1, &paths).is_none());
        }
        assert_eq!(chooser_rows(&paths).len(), MAX_GROUP_FILES);
        assert!(Candidate::new("Text", 2, &paths[..2]).is_none());
        let unsupported = vec!["/work/client-secret.json".to_owned(); 10];
        assert!(Candidate::new("File", 10, &unsupported).is_none());
        // History has more names than its ten-path DTO prefix.
        assert!(Candidate::new("FileClipItem", 11, &unsupported).is_some());
    }

    #[test]
    fn macos_file_preview_group_preserves_original_indices_and_disambiguates_names() {
        let long = format!("{}-finished.jpg", "⚙️报告".repeat(70));
        let paths = vec![
            "/home/OneDrive/file.md".into(),
            "/home/first/demo.rs".into(),
            "/home/password.txt".into(),
            "/home/second/demo.rs".into(),
            "/home/invalid.avi".into(),
            format!("/home/folder/{long}"),
            "/home/video.mp4".into(),
            "/home/two\u{2028}lines.txt".into(),
        ];
        let choices = chooser_rows(&paths);
        assert_eq!(
            choices.iter().map(|r| r.0).collect::<Vec<_>>(),
            [1, 3, 5, 6]
        );
        assert!(choices[0].1.contains("first") && choices[0].1.ends_with("2/8"));
        assert!(choices[1].1.contains("second") && choices[1].1.ends_with("4/8"));
        assert!(choices[2].1.contains('…') && choices[2].1.contains("-finished.jpg"));
        assert!(choices[2].1.graphemes(true).count() <= 60);
        assert!(choices[3].1.starts_with("video.mp4"));
        assert!(choices.iter().all(|(_, s)| !s.contains("/home")));
        assert!(choices.get(4).is_none());
    }
}
