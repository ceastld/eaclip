//! Direct launches use an argv array. An existing instance receives only a
//! typed request, never a command line, a path to open, or a route from argv.

use cliphost_core::ceabox::CeaBoxSource;

const SHOW: &[u8] = b"show\n";
#[cfg(feature = "fusion")]
const WORKSPACE: &[u8] = b"work\n";
const TEXT: &[u8] = b"text\n";
const HEADER: usize = TEXT.len() + 8;
const MAX_TEXT: usize = 128 * 1024;
pub(super) const MAX_FRAME: usize = HEADER + MAX_TEXT;

#[derive(Clone, Default, PartialEq, Eq)]
pub enum Launch {
    #[default]
    Clipboard,
    #[cfg(feature = "fusion")]
    Workspace,
    Search(SearchRequest),
    Collect(Draft),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchRequest {
    Show(CeaBoxSource),
    Toggle(CeaBoxSource),
    Hide,
}

impl SearchRequest {
    // Fixed frames only. Neither a query nor arbitrary verb arguments can
    // reach a running host through this channel.
    const FRAMES: [(Self, &'static [u8]); 7] = [
        (Self::Show(CeaBoxSource::All), b"find-all\n"),
        (Self::Show(CeaBoxSource::Clipboard), b"find-clip\n"),
        (Self::Show(CeaBoxSource::Favorite), b"find-favor\n"),
        (Self::Toggle(CeaBoxSource::All), b"toggle-all\n"),
        (Self::Toggle(CeaBoxSource::Clipboard), b"toggle-clip\n"),
        (Self::Toggle(CeaBoxSource::Favorite), b"toggle-favor\n"),
        (Self::Hide, b"hide-search\n"),
    ];

    fn parse(mut args: &[String]) -> Result<Self, &'static str> {
        const HELP: &str = "Expected search [show|toggle] [all|clip|favor] or search hide.";
        let action = args.first().map(|s| s.to_ascii_lowercase());
        let toggle = match action.as_deref() {
            Some("hide" | "close") if args.len() == 1 => return Ok(Self::Hide),
            Some("toggle" | "show_or_hide") => {
                args = &args[1..];
                true
            }
            Some("show") => {
                args = &args[1..];
                false
            }
            _ => false,
        };
        // Use the same source names as cliphost-cli, but reject ambiguous
        // scopes and trailing actions rather than silently overriding one.
        let mut scoped = false;
        let mut focus = false;
        let mut parts = args.iter().map(String::as_str);
        while let Some(arg) = parts.next() {
            match arg {
                "--focus-search" if !focus => focus = true,
                "--focus-search" => return Err(HELP),
                _ if scoped => return Err(HELP),
                "--source" | "--tab" | "-t" => {
                    parts.next().ok_or(HELP)?;
                    scoped = true;
                }
                _ => scoped = true,
            }
        }
        let name = cliphost_core::invocation::local_search_source(args.iter().map(String::as_str))?;
        let source = CeaBoxSource::parse(name);
        Ok(if toggle {
            Self::Toggle(source)
        } else {
            Self::Show(source)
        })
    }

    /// Called on the GPUI thread. Showing the search window activates it
    /// after it is ready. Hiding it must never activate the clipboard.
    pub fn present(self, host: &cliphost_core::HostState) -> bool {
        let state = host.ceabox_native_snapshot();
        if state.executing {
            return false;
        }
        match self {
            Self::Hide | Self::Toggle(_) if state.visible => host.ceabox_hide(),
            Self::Hide => {}
            Self::Show(source) | Self::Toggle(source) => host.ceabox_show(source, None),
        }
        true
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Draft {
    pub(crate) title: String,
    pub(crate) data: String,
}

impl Launch {
    pub fn is_command(first: &str) -> bool {
        ["collect", "verb", "search", "ceabox", "search-toggle"]
            .iter()
            .any(|command| first.eq_ignore_ascii_case(command))
    }

    pub fn parse_command(argv: &[String]) -> Result<Self, &'static str> {
        let args = match argv {
            [verb, separator, rest @ ..]
                if verb.eq_ignore_ascii_case("verb") && separator == "--" =>
            {
                rest
            }
            _ => argv,
        };
        match args {
            [cmd] if cmd.eq_ignore_ascii_case("search-toggle") => {
                Ok(Self::Search(SearchRequest::Toggle(CeaBoxSource::All)))
            }
            [cmd, rest @ ..]
                if cmd.eq_ignore_ascii_case("search") || cmd.eq_ignore_ascii_case("ceabox") =>
            {
                SearchRequest::parse(rest).map(Self::Search)
            }
            _ => Self::parse_text(argv),
        }
    }

    /// Match the strict collect-text argv grammar in cliphost-cli. The older
    /// free-form verb parser drops extra tokens and can default to a board read.
    pub fn parse_text(argv: &[String]) -> Result<Self, &'static str> {
        const HELP: &str = "Expected collect text --data TEXT [--title TITLE].";
        let args = match argv {
            [verb, separator, rest @ ..]
                if verb.eq_ignore_ascii_case("verb") && separator == "--" =>
            {
                rest
            }
            _ => argv,
        };
        let [action, kind, args @ ..] = args else {
            return Err(HELP);
        };
        if !action.eq_ignore_ascii_case("collect") || !kind.eq_ignore_ascii_case("text") {
            return Err(HELP);
        }
        let mut args = args.iter().map(String::as_str).peekable();
        let mut data = args.next_if(|value| !value.starts_with('-'));
        let mut title = None;
        while let Some(option) = args.next() {
            let target = match option {
                "-d" | "--data" if data.is_none() => &mut data,
                "-t" | "--title" if title.is_none() => &mut title,
                _ => return Err(HELP),
            };
            // Values may be empty or look like another launch option.
            *target = Some(args.next().ok_or(HELP)?);
        }
        Self::draft(title.unwrap_or_default(), data.ok_or(HELP)?)
            .ok_or("The draft must be valid text without NUL and at most 128 KiB.")
    }

    fn draft(title: &str, data: &str) -> Option<Self> {
        if title.len().checked_add(data.len())? > MAX_TEXT
            || title.contains('\0')
            || data.contains('\0')
        {
            return None;
        }
        Some(Self::Collect(Draft {
            title: title.into(),
            data: data.into(),
        }))
    }

    pub(super) fn encode(&self) -> Vec<u8> {
        match self {
            Self::Clipboard => SHOW.to_vec(),
            #[cfg(feature = "fusion")]
            Self::Workspace => WORKSPACE.to_vec(),
            Self::Search(request) => SearchRequest::FRAMES
                .iter()
                .find(|(value, _)| value == request)
                .expect("all search requests have a wire format")
                .1
                .to_vec(),
            Self::Collect(draft) => {
                let mut bytes = Vec::with_capacity(HEADER + draft.title.len() + draft.data.len());
                bytes.extend_from_slice(TEXT);
                for field in [&draft.title, &draft.data] {
                    bytes.extend_from_slice(&(field.len() as u32).to_be_bytes());
                }
                bytes.extend_from_slice(draft.title.as_bytes());
                bytes.extend_from_slice(draft.data.as_bytes());
                bytes
            }
        }
    }

    pub(super) fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes == SHOW {
            return Some(Self::Clipboard);
        }
        #[cfg(feature = "fusion")]
        if bytes == WORKSPACE {
            return Some(Self::Workspace);
        }
        if let Some((request, _)) = SearchRequest::FRAMES
            .iter()
            .find(|(_, frame)| *frame == bytes)
        {
            return Some(Self::Search(*request));
        }
        if !(HEADER..=MAX_FRAME).contains(&bytes.len()) {
            return None;
        }
        let (lengths, payload) = bytes.strip_prefix(TEXT)?.split_at(8);
        let n = u32::from_be_bytes(lengths[..4].try_into().ok()?) as usize;
        let m = u32::from_be_bytes(lengths[4..].try_into().ok()?) as usize;
        if n.checked_add(m)? != payload.len() {
            return None;
        }
        let (title, data) = payload.split_at(n);
        Self::draft(
            std::str::from_utf8(title).ok()?,
            std::str::from_utf8(data).ok()?,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Launch, &'static str> {
        Launch::parse_command(&args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn macos_instance_search_strict_sources_and_fixed_frames() {
        use CeaBoxSource::{All, Clipboard, Favorite};
        use SearchRequest::{Hide, Show, Toggle};
        for (args, expected) in [
            (&["search"][..], Show(All)),
            (&["search-toggle"], Toggle(All)),
            (&["verb", "--", "search", "favor"], Show(Favorite)),
            (&["verb", "--", "search", "clip"], Show(Clipboard)),
            (&["ceabox", "SHOW", "--tab", "Favorites"], Show(Favorite)),
            (
                &["search", "show_or_hide", "--source", "CLIPBOARD"],
                Toggle(Clipboard),
            ),
            (
                &["search", "toggle", "-t", "favorite", "--focus-search"],
                Toggle(Favorite),
            ),
            (&["search", "hide"], Hide),
            (&["verb", "--", "search", "close"], Hide),
        ] {
            assert!(Launch::is_command(args[0]));
            let request = parse(args).unwrap();
            assert!(request == Launch::Search(expected));
            let frame = request.encode();
            assert!(Launch::decode(&frame) == Some(request));
            for len in 0..frame.len() {
                assert!(Launch::decode(&frame[..len]).is_none());
            }
            let mut trailing = frame;
            trailing.extend_from_slice(SHOW);
            assert!(Launch::decode(&trailing).is_none());
        }
    }

    #[test]
    fn macos_instance_search_rejects_bad_scopes_and_extra_arguments() {
        for args in [
            &["search-toggle", "clip"][..],
            &["verb", "search", "clip"],
            &["search", "favor", "clip"],
            &["search", "actions"],
            &["search", "--source"],
            &["search", "--source", "clip", "--source", "favor"],
            &["search", "--focus-search", "--focus-search"],
            &["search", "--source", "--focus-search"],
            &["search", "hidden\0"],
            &["search", "hide", "all"],
            &["verb", "--", "search", "show", "PRIVATE"],
            &["ceabox", "--query", "PRIVATE"],
            &["search", "clip", "--apply-update"],
            &["verb", "--", "search", "collect", "text", "PRIVATE"],
        ] {
            assert!(!parse(args).err().unwrap().contains("PRIVATE"));
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn macos_instance_search_show_toggle_and_hide_preserve_history() {
        use cliphost_core::{AppPaths, HostState};
        use CeaBoxSource::{All, Clipboard, Favorite};
        use SearchRequest::{Hide, Show, Toggle};
        cliphost_core::force_headless(true);
        let parent = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .unwrap()
            .join(".tmp");
        std::fs::create_dir_all(&parent).unwrap();
        let root = tempfile::Builder::new()
            .prefix("mac-search-")
            .tempdir_in(parent)
            .unwrap();
        let paths = AppPaths::from_data_root(root.path().to_owned());
        let host = HostState::open_isolated_visual(paths, 29065).unwrap();
        host.window_hide();
        let route = host.native_clipboard_route();
        for (request, visible, source) in [
            (Hide, false, All),
            (Toggle(All), true, All),
            (Show(Clipboard), true, Clipboard),
            (Show(Favorite), true, Favorite),
            (Toggle(All), false, Favorite),
            (Toggle(Clipboard), true, Clipboard),
            (Hide, false, Clipboard),
            (Hide, false, Clipboard),
        ] {
            assert!(request.present(&host));
            let state = host.ceabox_native_snapshot();
            assert_eq!((state.visible, state.source), (visible, source));
            assert!(!host.hide_snapshot().visible);
            assert_eq!(host.native_clipboard_route(), route);
            assert_eq!(host.window_state_dto()["isMonitorPaused"], true);
        }
    }

    #[test]
    fn macos_instance_collect_text_preserves_windows_argv_values_and_aliases() {
        for (args, title, body) in [
            (&["collect", "text", "", "-t", ""][..], "", ""),
            (
                &["collect", "text", "订单 A", "--title", "标题"],
                "标题",
                "订单 A",
            ),
            (
                &["COLLECT", "Text", "-t", "--json", "-d", "--title"],
                "--json",
                "--title",
            ),
            (
                &[
                    "verb",
                    "--",
                    "collect",
                    "text",
                    "--data",
                    " 甲\n乙 ",
                    "--title",
                    "--data=原文",
                ],
                "--data=原文",
                " 甲\n乙 ",
            ),
            (
                &[
                    "collect",
                    "text",
                    "--data",
                    "a\\b | \"🧭\" \r\n",
                    "--title",
                    "--workspace",
                ],
                "--workspace",
                "a\\b | \"🧭\" \r\n",
            ),
        ] {
            let launch = parse(args).unwrap();
            assert!(launch == Launch::draft(title, body).unwrap());
            assert!(Launch::decode(&launch.encode()).as_ref() == Some(&launch));
        }
    }

    #[test]
    fn macos_instance_collect_text_rejects_extra_actions_and_never_echoes_input() {
        for tail in [
            &[][..],
            &["--title", "PRIVATE"],
            &["-d"],
            &["PRIVATE", "-t"],
            &["PRIVATE", "other"],
            &["--data", "PRIVATE", "--workspace"],
            &["--data", "--title", "PRIVATE"],
            &["--data=PRIVATE"],
            &["PRIVATE", "--title=x"],
            &["PRIVATE", "-d", "other"],
            &["-d", "", "--data", "PRIVATE"],
            &["PRIVATE", "--title", "", "-t", "PRIVATE"],
            &["x\0PRIVATE"],
        ] {
            let mut args = vec!["collect", "text"];
            args.extend_from_slice(tail);
            assert!(!parse(&args).err().unwrap().contains("PRIVATE"));
        }
        for command in [
            &["collect"][..],
            &["collect", "file", "x"],
            &["collect", "clip"],
            &["verb", "--", "paste", "text"],
            &["verb", "collect", "text", "x"],
        ] {
            assert!(parse(command).is_err());
        }
    }

    #[test]
    fn macos_instance_payload_is_bounded_typed_and_not_a_command_line() {
        assert!(Launch::decode(b"show\n") == Some(Launch::Clipboard));
        assert_eq!(
            Launch::decode(b"work\n").is_some(),
            cfg!(feature = "fusion")
        );
        let max = "🧭".repeat(MAX_TEXT / 4);
        let frame = Launch::draft("", &max).unwrap().encode();
        assert_eq!(frame.len(), MAX_FRAME);
        assert!(Launch::decode(&frame).is_some());
        assert!(Launch::draft("!", &max).is_none());
        let good = Launch::draft("中文", "ok").unwrap().encode();
        for n in 0..good.len() {
            assert!(Launch::decode(&good[..n]).is_none());
        }
        for extra in [
            b"exit\n".as_slice(),
            b"show\n!",
            b"collect text x",
            b"work\nshow\n",
        ] {
            assert!(Launch::decode(extra).is_none());
        }
        let mut trailing = good.clone();
        trailing.push(0);
        assert!(Launch::decode(&trailing).is_none());
        for (pos, value) in [(HEADER, 0xff), (HEADER, 0), (TEXT.len(), 0xff)] {
            let mut bad = good.clone();
            bad[pos] = value;
            assert!(Launch::decode(&bad).is_none());
        }
    }
}
