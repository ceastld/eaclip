//! Menus classify list metadata only. Load the original on a worker following
//! an explicit click. Display only after the caller rechecks the window ticket,
//! the selection and the exact list snapshot which supplied this path.
use cliphost_core::macos_file_preview::{classify, Kind};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Candidate {
    path: String,
    pub(crate) kind: Kind,
}

impl Candidate {
    pub(crate) fn new(kind: &str, count: i32, paths: &[String]) -> Option<Self> {
        let [path] = paths else { return None };
        if count != 1 || !matches!(kind, "File" | "FileClipItem") {
            return None;
        }
        Some(Self {
            kind: classify(path)?,
            path: path.clone(),
        })
    }
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
mod ui {
    use super::*;
    use cliphost_core::{
        host::{HostState, NativeClipboardActionRequest},
        i18n::tr,
    };
    use rustshot::macos_pin::ItemAction;

    unsafe extern "C" {
        fn ec_text_preview(
            name: *const u8,
            name_len: usize,
            text: *const u8,
            len: usize,
            english: bool,
        ) -> bool;
    }

    impl Candidate {
        pub(crate) fn history_eligible(
            &self,
            host: &HostState,
            id: &str,
            ticket: &NativeClipboardActionRequest,
        ) -> bool {
            host.macos_can_preview_history_file(id, &self.path, ticket)
        }

        pub(crate) fn action(&self) -> ItemAction {
            match self.kind {
                Kind::Video => ItemAction::PreviewVideo,
                Kind::Text => ItemAction::PreviewText,
                Kind::Image => ItemAction::PreviewImage,
            }
        }

        pub(crate) fn load(
            self,
            host: &HostState,
            id: &str,
            favorite: bool,
            lease: u64,
            ticket: &NativeClipboardActionRequest,
        ) -> Result<Loaded, String> {
            if !host.native_context_menu_is_current(lease) {
                return Err(tr("菜单已关闭。", "The menu closed.").to_owned());
            }
            // A filtered list can show a single match from a larger group.
            // The host verifies the complete, original record each time.
            match self.kind {
                Kind::Video => {
                    let file = host.macos_video_source(id, favorite, &self.path, ticket)?;
                    Ok(Loaded::Video(self.path, file))
                }
                Kind::Image => host
                    .macos_image_preview(id, favorite, &self.path, ticket)
                    .map(Loaded::Image),
                Kind::Text => {
                    let text = host.macos_text_preview(id, favorite, &self.path, ticket)?;
                    let name = self.path.rsplit('/').next().unwrap_or_default();
                    Ok(Loaded::Text(name.to_owned(), text))
                }
            }
        }
    }

    pub(crate) enum Loaded {
        Video(String, std::fs::File),
        Image(Vec<u8>),
        Text(String, String),
    }

    impl Loaded {
        pub(crate) fn open(self) -> Result<(), String> {
            match self {
                Self::Video(path, file) => {
                    if !rustshot::macos_gallery::preview_video(&path, &file) {
                        return Err(tr(
                            "无法打开视频。请先关闭已有的截帧窗口，并确认原文件仍在本机。",
                            "Cannot preview the video. Close the previous frame window and check the local file.",
                        ).to_owned());
                    }
                }
                Self::Image(bytes) => {
                    rustshot::macos_image_inspect::open(&[bytes]).map_err(|e| e.to_string())?;
                }
                Self::Text(name, text) => {
                    // AppKit copies these strings before returning. It never receives a source URL.
                    if !unsafe {
                        ec_text_preview(
                            name.as_ptr(),
                            name.len(),
                            text.as_ptr(),
                            text.len(),
                            cliphost_core::i18n::is_english(),
                        )
                    } {
                        return Err(
                            tr("无法显示文本预览。", "Cannot display the text preview.").to_owned()
                        );
                    }
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
                assert_eq!(Candidate::new(kind, 1, &paths).unwrap().kind, expected);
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
}
