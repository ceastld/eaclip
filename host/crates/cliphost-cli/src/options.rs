use crate::{
    favorite_image::{FavoriteImage, FavoriteImageStatus},
    favorite_text::FavoriteText,
    Failure,
};
use std::{ffi::OsString, path::PathBuf, time::Duration};

pub const HELP: &str = "eaclip-cli — independent ClipHost command-line client

Usage: eaclip-cli <command> [options]
  status | ping              Query the running host; never start it
  start                      Ensure the host is running in the background
  show | hide | toggle       Control the clipboard window
  search                     Search local clipboard history and favorites
  search-toggle              Show or hide CeaBox (for external hotkeys)
  favorites                  Show favorites
  inspect-image <PNG>        Read one absolute local PNG without contacting a host
                             Use --json for its dimensions, SHA-256 and a fresh request ID
  favorite-image <PNG>       Import one absolute local PNG into a running host
    --request-id <32 lowercase hex> --sha256 <64 lowercase hex>
    --host <absolute EXE> (--expected-data-root PATH | --test-data-root PATH)
    [--expected-host-pid PID] Require the same process ID returned by status
    [--parent-id ID] [--title TEXT]   No clipboard or target window required
    Use --title=TEXT as one argument for titles starting with --.
  favorite-image-status      Check an import without a source file or a new submission
    --request-id <32 lowercase hex> --host <absolute EXE>
    (--expected-data-root PATH | --test-data-root PATH) [--expected-host-pid PID]
    [--sha256 <64 lowercase hex> [--parent-id ID] [--title TEXT]]
  favorite-text --stdin-json Import one UTF-8 JSON object from redirected stdin
    {\"text\":\"original text\",\"sha256\":\"64 lowercase hex digits\"} (32 KiB text, 256 KiB input)
    [--parent-id ID]         Never put the text on the command line
  favorite-text-status       Check an existing request without reading stdin
    Both text commands require --request-id <32 lowercase hex> --expected-host-pid PID
    --host <absolute EXE> (--expected-data-root PATH | --test-data-root PATH)
    Both require a running host. Neither reads or changes the clipboard.
  settings                   Open settings
  menu                       Show the super menu
  quit                       Request graceful shutdown; never starts a host
  verb <LINE>                Execute one existing ClipHost verb, e.g. \"clip show --focus-search\"
  verb -- <VERB> [ARG ...]   Pass host arguments individually, e.g. verb -- collect text --data \"A B\"
                             Put CLI options (including --json) before the separator.
                             Limit search with verb -- search --source all|clipboard|favorite.
                             After collect specify the type. For text use one value or --data VALUE.

Options:
  --check-args               Validate CLI arguments only; never open a file, start or contact a host
  --json                     One structured result on stdout
  --host <EXE>               Explicit host executable (also used to verify the connected PID)
  --no-start                 Fail if the host is not running
  --expected-data-root PATH  Bind new invocation to this exact data root
  --test-data-root PATH      Use explicit isolated script-test host and private pipe
  --target-context JSON     Required five-field original target for explicit-root verbs
  --timeout-ms <N>           Total connection/start/request deadline (default 15000)
  --help | -h                Show this help
  --version | -V             Show CLI version without contacting a host

Success for window commands means the existing host accepted the command,
not that the window has rendered. A timeout after submission reports unknown;
the CLI never automatically resends a submitted command.";

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Status,
    Start,
    Quit,
    Verb(String),
    FavoriteImage(Box<FavoriteImage>),
    FavoriteImageStatus(Box<FavoriteImageStatus>),
    FavoriteText(Box<FavoriteText>),
    FavoriteTextStatus(Box<FavoriteText>),
}

pub struct Options {
    pub action: Action,
    pub host: Option<PathBuf>,
    pub no_start: bool,
    pub timeout: Duration,
    pub expected_root: Option<PathBuf>,
    pub script_test: bool,
    pub target: Option<crate::invocation::TargetSnapshot>,
}

pub enum Parsed {
    Help,
    Version,
    Checked,
    InspectImage(PathBuf),
    Run(Options),
}

fn invalid(message: impl ToString) -> Failure {
    Failure::new("invalid_arguments", message, 2)
}

fn option_count(arguments: &[OsString]) -> usize {
    arguments.iter().take_while(|arg| *arg != "--").count()
}

pub fn wants_json(arguments: &[OsString]) -> bool {
    arguments[..option_count(arguments)]
        .iter()
        .any(|arg| arg == "--json")
}

// 两种 verb 写法都在启动宿主前校验。仅搜索使用固定词，采集正文等其它命令保持原样。
fn check_search(line: &str) -> Result<(), Failure> {
    let line = line.trim();
    let (name, rest) = line
        .strip_prefix('"')
        .and_then(|quoted| quoted.split_once('"'))
        .or_else(|| line.split_once(char::is_whitespace))
        .unwrap_or((line, ""));
    if !name.eq_ignore_ascii_case("search") && !name.eq_ignore_ascii_case("ceabox") {
        return Ok(());
    }
    let mut args = rest
        .split_whitespace()
        .map(|arg| arg.trim_matches('"'))
        .peekable();
    args.next_if(|arg| {
        matches!(
            arg.to_ascii_lowercase().as_str(),
            "show" | "hide" | "toggle" | "show_or_hide" | "close" | "none" | "import_old_data"
        )
    });
    crate::invocation::local_search_source(args).map_err(invalid)?;
    Ok(())
}

impl Options {
    pub fn parse(arguments: Vec<OsString>) -> Result<Parsed, Failure> {
        let mut host = None;
        let mut no_start = false;
        let mut timeout = None;
        let mut expected_root = None;
        let mut expected_host_pid = None;
        let mut script_test = false;
        let mut stdin_json = false;
        let mut target = None;
        let (mut request_id, mut sha256, mut parent_id, mut title) = (None, None, None, None);
        let mut words = Vec::new();
        // 先划定边界，缺值的 --host 等选项也不能吃掉分隔符。
        let prefix = option_count(&arguments);
        let inspecting = arguments[..prefix].iter().any(|arg| arg == "inspect-image");
        let text_options = arguments[..prefix].iter().any(|arg| {
            arg == "favorite-text" || arg == "favorite-text-status"
                || arg.as_encoded_bytes().starts_with(b"--stdin-json")
        });
        // 即使参数写错，预检也绝不进入 Run 分支。分隔符后的同名参数是宿主数据。
        let checking = match arguments[..prefix]
            .iter()
            .filter(|arg| *arg == "--check-args")
            .count()
        {
            0 => false,
            1 => true,
            _ => return Err(invalid("--check-args may only appear once.")),
        };
        let mut input = arguments.into_iter();
        let mut args = input.by_ref().take(prefix);
        while let Some(arg) = args.next() {
            let raw = arg.to_str();
            if let Some(value) = raw.and_then(|s| s.strip_prefix("--title=")) {
                if title.is_some() {
                    return Err(invalid("--title may only appear once."));
                }
                title = Some(value.to_owned());
                continue;
            }
            match raw {
                Some("--check-args") => {}
                Some("--help" | "-h" | "--version" | "-V") if checking => {
                    return Err(invalid(
                        "--check-args requires a command, not a help or version query.",
                    ));
                }
                Some("--help" | "-h") => return Ok(Parsed::Help),
                Some("--version" | "-V") => return Ok(Parsed::Version),
                Some("--json") => {}
                Some("--stdin-json") => {
                    if stdin_json {
                        return Err(invalid("--stdin-json may only appear once."));
                    }
                    stdin_json = true;
                }
                Some("--no-start") => no_start = true,
                Some(flag @ ("--request-id" | "--sha256" | "--parent-id" | "--title")) => {
                    let slot = match flag {
                        "--request-id" => &mut request_id,
                        "--sha256" => &mut sha256,
                        "--parent-id" => &mut parent_id,
                        _ => &mut title,
                    };
                    if slot.is_some() {
                        return Err(invalid(format!("{flag} may only appear once.")));
                    }
                    let value = args
                        .next()
                        .and_then(|value| value.into_string().ok())
                        .filter(|value| !value.starts_with("--"))
                        .ok_or_else(|| invalid(format!("{flag} requires a value.")))?;
                    *slot = Some(value);
                }
                Some("--expected-host-pid") => {
                    if expected_host_pid.is_some() {
                        return Err(invalid("--expected-host-pid may only appear once."));
                    }
                    let raw = args
                        .next()
                        .ok_or_else(|| invalid("--expected-host-pid requires a value."))?;
                    let pid = raw
                        .to_str()
                        .filter(|v| v.bytes().all(|b| b.is_ascii_digit()))
                        .and_then(|v| v.parse::<u32>().ok())
                        .filter(|pid| *pid != 0)
                        .ok_or_else(|| {
                            invalid("--expected-host-pid must be between 1 and 4294967295.")
                        })?;
                    expected_host_pid = Some(pid);
                }
                Some("--host") => {
                    if host.is_some() {
                        return Err(invalid("--host may only be specified once."));
                    }
                    let path = args
                        .next()
                        .filter(|value| {
                            !value.is_empty() && !value.as_encoded_bytes().starts_with(b"--")
                        })
                        .ok_or_else(|| invalid("--host requires an executable path."))?;
                    host = Some(PathBuf::from(path));
                }
                Some("--expected-data-root" | "--test-data-root") => {
                    if expected_root.is_some() {
                        return Err(invalid("Only one explicit data root is allowed."));
                    }
                    script_test = arg == "--test-data-root";
                    let root = PathBuf::from(
                        args.next()
                            .ok_or_else(|| invalid("Explicit data root is missing."))?,
                    );
                    crate::invocation::validate_root_spelling(&root).map_err(invalid)?;
                    expected_root = Some(root);
                }
                Some("--target-context") => {
                    if target.is_some() {
                        return Err(invalid("--target-context may only appear once."));
                    }
                    let raw = args
                        .next()
                        .ok_or_else(|| invalid("Target context is missing."))?;
                    let raw = raw
                        .to_str()
                        .filter(|value| value.len() <= 4096)
                        .ok_or_else(|| invalid("Invalid target context text."))?;
                    let value: crate::invocation::TargetSnapshot = serde_json::from_str(raw)
                        .map_err(|_| invalid("Invalid --target-context JSON or fields."))?;
                    value
                        .validate_at(crate::invocation::now_ms())
                        .map_err(invalid)?;
                    target = Some(value);
                }
                Some("--timeout-ms") => {
                    let raw = args
                        .next()
                        .ok_or_else(|| invalid("--timeout-ms requires a value."))?;
                    let value = raw
                        .to_str()
                        .and_then(|v| v.parse::<u64>().ok())
                        .filter(|v| (1..=120_000).contains(v))
                        .ok_or_else(|| invalid("--timeout-ms must be between 1 and 120000."))?;
                    timeout = Some(Duration::from_millis(value));
                }
                Some(value) if !value.starts_with('-') => words.push(value.to_string()),
                _ if checking || inspecting || text_options => {
                    return Err(invalid("Unknown CLI option. Use --help for usage."))
                }
                _ => {
                    return Err(invalid(format!(
                        "Unknown argument: {}",
                        arg.to_string_lossy()
                    )))
                }
            }
        }
        if input.next().is_some() {
            if words.len() != 1 || words[0] != "verb" {
                return Err(invalid(
                    "Use -- only after verb, without a raw command line.",
                ));
            }
            words.push(crate::command_line::verb_line(input).map_err(invalid)?);
        }
        let command = words
            .first()
            .map(String::as_str)
            .ok_or_else(|| invalid("A command is required. Use --help."))?;
        if stdin_json && command != "favorite-text" {
            return Err(invalid("--stdin-json requires favorite-text."));
        }
        if !matches!(
            command,
            "favorite-image" | "favorite-image-status" | "favorite-text" | "favorite-text-status"
        )
            && (request_id.is_some()
                || sha256.is_some()
                || parent_id.is_some()
                || title.is_some()
                || expected_host_pid.is_some())
        {
            return Err(invalid(
                "Favorite options require an image or text favorite command.",
            ));
        }
        if command == "inspect-image" {
            if words.len() != 2
                || host.is_some()
                || expected_root.is_some()
                || target.is_some()
                || timeout.is_some()
                || no_start
            {
                return Err(invalid(
                    "inspect-image requires one local PNG and no host options.",
                ));
            }
            let path = PathBuf::from(&words[1]);
            crate::favorite_image::validate_path(&path).map_err(invalid)?;
            return Ok(if checking {
                Parsed::Checked
            } else {
                Parsed::InspectImage(path)
            });
        }
        if !matches!(command, "verb" | "favorite-image") && words.len() != 1 {
            return Err(invalid(
                "This command takes no positional arguments; use verb for existing host options.",
            ));
        }
        let action = match command {
            "favorite-image" | "favorite-image-status" | "favorite-text" | "favorite-text-status" => {
                if target.is_some() {
                    return Err(invalid(
                        "Favorite commands do not take a target context.",
                    ));
                }
                for path in [host.as_deref(), expected_root.as_deref()] {
                    let path = path.ok_or_else(|| {
                        invalid("Specify --host and an explicit data root for favorites.")
                    })?;
                    crate::favorite_image::validate_spelling(path).map_err(invalid)?;
                }
                let request_id = request_id.ok_or_else(|| invalid("Missing --request-id."))?;
                no_start = true;
                if matches!(command, "favorite-text" | "favorite-text-status") {
                    if sha256.is_some() || title.is_some() {
                        return Err(invalid("Text commands do not accept --sha256 or --title."));
                    }
                    if command == "favorite-text" && !stdin_json {
                        return Err(invalid("favorite-text requires --stdin-json."));
                    }
                    if !stdin_json && parent_id.is_some() {
                        return Err(invalid("favorite-text-status does not accept --parent-id."));
                    }
                    let expected_host_pid = expected_host_pid
                        .ok_or_else(|| invalid("Missing --expected-host-pid."))?;
                    crate::invocation::validate_favorite_text_args(&request_id, parent_id.as_deref())
                        .map_err(invalid)?;
                    let text = Box::new(FavoriteText {
                        expected_host_pid,
                        request_id,
                        parent_id,
                    });
                    if stdin_json {
                        Action::FavoriteText(text)
                    } else {
                        Action::FavoriteTextStatus(text)
                    }
                } else if command == "favorite-image-status" {
                    crate::invocation::validate_favorite_image_status_args(
                        &request_id,
                        sha256.as_deref(),
                        parent_id.as_deref(),
                        title.as_deref(),
                    )
                    .map_err(invalid)?;
                    Action::FavoriteImageStatus(Box::new(FavoriteImageStatus {
                        expected_host_pid,
                        request_id,
                        sha256,
                        parent_id,
                        title,
                    }))
                } else {
                    if words.len() != 2 {
                        return Err(invalid("favorite-image requires exactly one PNG."));
                    }
                    let path = PathBuf::from(&words[1]);
                    crate::favorite_image::validate_path(&path).map_err(invalid)?;
                    let sha256 = sha256.ok_or_else(|| invalid("Missing --sha256."))?;
                    crate::invocation::validate_favorite_image_args(
                        &request_id,
                        &sha256,
                        parent_id.as_deref(),
                        title.as_deref(),
                    )
                    .map_err(invalid)?;
                    Action::FavoriteImage(Box::new(FavoriteImage {
                        path,
                        expected_host_pid,
                        request_id,
                        sha256,
                        parent_id,
                        title,
                    }))
                }
            }
            "status" | "ping" => {
                no_start = true;
                Action::Status
            }
            "start" => Action::Start,
            "quit" => {
                no_start = true;
                Action::Quit
            }
            "show" => Action::Verb("clip show".into()),
            "hide" => Action::Verb("clip hide".into()),
            "toggle" => Action::Verb("clip toggle".into()),
            "search" => Action::Verb("search show".into()),
            "search-toggle" => Action::Verb("search show_or_hide".into()),
            "favorites" => Action::Verb("favor show".into()),
            "settings" => Action::Verb("setting global".into()),
            "menu" => Action::Verb("menu".into()),
            "verb"
                if words.len() == 2
                    && !words[1].trim().is_empty()
                    && words[1].len() <= 64 * 1024
                    && !words[1].contains('\0') =>
            {
                check_search(&words[1])?;
                Action::Verb(words.remove(1))
            }
            "verb" => {
                return Err(invalid(
                    "verb requires one nonempty quoted command line (at most 64 KiB).",
                ))
            }
            _ if checking || text_options => {
                return Err(invalid("Unknown CLI command. Use --help for usage."))
            }
            _ => return Err(invalid(format!("Unknown command: {command}"))),
        };
        if expected_root.is_some() {
            if host.as_ref().is_none_or(|path| !path.is_absolute()) {
                return Err(invalid(
                    "Explicit-root invocation requires an absolute --host.",
                ));
            }
            if matches!(&action, Action::Verb(_)) && target.is_none() {
                return Err(invalid(
                    "Explicit-root verbs require --target-context; no foreground fallback.",
                ));
            }
        } else if target.is_some() {
            return Err(invalid(
                "--target-context requires --expected-data-root or --test-data-root.",
            ));
        }
        if target.is_some() && !matches!(&action, Action::Verb(_)) {
            return Err(invalid(
                "Target context is only valid for verb/window commands.",
            ));
        }
        if checking {
            return Ok(Parsed::Checked);
        }
        Ok(Parsed::Run(Self {
            action,
            host,
            no_start,
            timeout: timeout.unwrap_or(Duration::from_secs(15)),
            expected_root,
            script_test,
            target,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(values: &[&str]) -> Result<Options, Failure> {
        match Options::parse(values.iter().map(OsString::from).collect())? {
            Parsed::Run(options) => Ok(options),
            _ => panic!("expected command"),
        }
    }
    #[test]
    fn checks_return_no_runnable_command_and_preserve_host_literals() {
        for values in [
            vec!["--check-args", "start"],
            vec!["quit", "--check-args"],
            vec!["--json", "verb", "clip show", "--check-args"],
            vec![
                "verb",
                "--check-args",
                "--",
                "collect",
                "text",
                "--data",
                "--help",
            ],
            vec![
                "--check-args",
                "verb",
                "--",
                "collect",
                "text",
                "正文",
                "-t",
                "--check-args",
            ],
        ] {
            assert!(matches!(
                Options::parse(values.into_iter().map(OsString::from).collect()),
                Ok(Parsed::Checked)
            ));
        }
        let run = parse(&["verb", "--", "collect", "text", "--data", "--check-args"]).unwrap();
        assert_eq!(
            run.action,
            Action::Verb("collect text --data --check-args".into())
        );
    }

    #[test]
    fn invalid_checks_never_start_a_host_or_echo_arguments() {
        for values in [
            vec!["--check-args"],
            vec!["--check-args", "start", "--check-args"],
            vec!["--help", "--check-args"],
            vec!["--check-args", "--version"],
            vec!["start", "--host", "--check-args"],
            vec!["--check-args", "start", "--host", "--json"],
            vec!["--check-args", "show", "--timeout-ms", "0"],
            vec!["--check-args", "PRIVATE"],
            vec!["--check-args", "show", "--PRIVATE"],
            vec![
                "--check-args",
                "show",
                "--target-context",
                r#"{"PRIVATE":"x"}"#,
            ],
            vec!["--check-args", "verb", "--", "collect", "--data", "PRIVATE"],
            vec![
                "--check-args",
                "verb",
                "--",
                "collect",
                "text",
                "PRIVATE",
                "extra",
            ],
        ] {
            let Err(failure) = Options::parse(values.into_iter().map(OsString::from).collect())
            else {
                panic!("invalid argument check accepted");
            };
            assert_eq!(failure.code, "invalid_arguments");
            assert_eq!(failure.exit_code, 2);
            assert!(!failure.submitted && !failure.message.contains("PRIVATE"));
        }
    }

    #[test]
    fn inspect_image_is_a_local_operation_with_an_argument_only_check() {
        let png = if cfg!(windows) {
            r"C:\PRIVATE\未创建 🧪.PNG"
        } else {
            "/PRIVATE/未创建 🧪.PNG"
        };
        let inspect = |args: &[&str]| Options::parse(args.iter().map(OsString::from).collect());
        assert!(matches!(
            inspect(&["--json", "inspect-image", png]),
            Ok(Parsed::InspectImage(path)) if path == std::path::Path::new(png)
        ));
        assert!(matches!(
            inspect(&["inspect-image", png, "--json", "--check-args"]),
            Ok(Parsed::Checked)
        ));
        for args in [
            vec!["inspect-image"],
            vec!["inspect-image", png, png],
            vec!["inspect-image", "PRIVATE.png"],
            vec!["inspect-image", "--PRIVATE"],
            vec!["inspect-image", r"\\server\PRIVATE.png"],
            vec!["inspect-image", r"C:\OneDrive\PRIVATE.png"],
            vec!["inspect-image", r"C:\PRIVATE:stream.png"],
            vec!["inspect-image", "--host", "PRIVATE.exe", png],
            vec!["inspect-image", "--expected-data-root", png, png],
            vec!["inspect-image", "--no-start", png],
            vec!["inspect-image", "--timeout-ms", "15000", png],
            vec!["inspect-image", "--title=PRIVATE", png],
            vec!["inspect-image", "--sha256", "PRIVATE", png],
            vec!["inspect-image", "--request-id", "PRIVATE", png],
            vec!["inspect-image", "--expected-host-pid", "1", png],
            vec!["--check-args", "inspect-image", "PRIVATE.jpg"],
        ] {
            let Err(error) = inspect(&args) else {
                panic!("inspection accepted invalid arguments");
            };
            assert!(!error.submitted);
            assert!(!error.message.contains("PRIVATE"));
        }
    }

    #[test]
    fn favorite_image_requires_local_png_identity_and_exact_host() {
        let (path, host, root) = if cfg!(windows) {
            (r"C:\Folder\截图.PNG", r"C:\host.exe", r"C:\Test")
        } else {
            ("/Folder/截图.PNG", "/host.exe", "/Test")
        };
        let request = "a".repeat(32);
        let sha = "b".repeat(64);
        let mut args = vec![
            "favorite-image",
            path,
            "--host",
            host,
            "--expected-data-root",
            root,
            "--request-id",
            &request,
            "--sha256",
            &sha,
            "--title",
            "截图",
            "--parent-id",
            "folder",
        ];
        let parsed = parse(&args).unwrap();
        assert!(parsed.no_start && !parsed.script_test && parsed.target.is_none());
        let Action::FavoriteImage(image) = parsed.action else {
            panic!("unexpected action")
        };
        assert_eq!(image.path, PathBuf::from(path));
        assert_eq!(image.expected_host_pid, None);
        assert_eq!(image.parent_id.as_deref(), Some("folder"));
        assert_eq!(image.title.as_deref(), Some("截图"));
        args[4] = "--test-data-root";
        assert!(parse(&args).unwrap().script_test);
        for index in [2, 4, 6, 8] {
            let mut missing = args.clone();
            missing.drain(index..index + 2);
            assert!(parse(&missing).is_err());
        }
        for index in [6, 8, 10, 12] {
            let mut duplicate = args.clone();
            duplicate.extend_from_slice(&args[index..index + 2]);
            assert!(parse(&duplicate).is_err());
        }
        for (index, value) in [
            (1, "relative.png"),
            (1, "//server/share/x.png"),
            (3, "relative.exe"),
            (7, "ABCD"),
            (9, "not-a-sha"),
            (11, "\n"),
            (13, " "),
        ] {
            let mut invalid = args.clone();
            invalid[index] = value;
            assert!(parse(&invalid).is_err());
        }
        for suffix in [
            "note.txt",
            "NUL.png",
            "abc:stream.png",
            "OneDrive/photos.png",
            "../x.png",
        ] {
            assert!(
                crate::favorite_image::validate_path(&PathBuf::from(root).join(suffix)).is_err()
            );
        }
        assert!(parse(&["favorites", "--title", "hidden"]).is_err());
    }

    #[test]
    fn favorite_image_status_checks_identity_without_a_png_or_a_target() {
        let (host, root) = if cfg!(windows) {
            (r"C:\host.exe", r"C:\Test")
        } else {
            ("/host.exe", "/Test")
        };
        let (id, sha) = ("a".repeat(32), "b".repeat(64));
        let mut args = vec![
            "favorite-image-status",
            "--host",
            host,
            "--expected-data-root",
            root,
            "--request-id",
            &id,
        ];
        let options = parse(&args).unwrap();
        assert!(options.no_start && !options.script_test && options.target.is_none());
        let Action::FavoriteImageStatus(query) = options.action else {
            panic!("expected a read-only query");
        };
        assert_eq!(query.request_id, id);
        assert!(query.expected_host_pid.is_none() && query.sha256.is_none());
        assert!(query.parent_id.is_none() && query.title.is_none());
        for index in [1, 3, 5] {
            let mut missing = args.clone();
            missing.drain(index..index + 2);
            assert!(parse(&missing).is_err());
        }
        for extra in [
            vec!["PRIVATE.png"],
            vec!["--request-id", &id],
            vec!["--sha256", "PRIVATE"],
            vec!["--sha256", &sha, "--sha256", &sha],
            vec!["--parent-id", "folder"],
            vec!["--title=PRIVATE"],
            vec!["--sha256", &sha, "--title", " trailing "],
            vec!["--expected-host-pid", "0"],
            vec!["--test-data-root", root],
            vec!["--target-context", "{}"],
        ] {
            let mut invalid = args.clone();
            invalid.extend(extra);
            invalid.push("--check-args");
            let Err(error) = Options::parse(invalid.into_iter().map(OsString::from).collect())
            else {
                panic!("invalid query accepted");
            };
            assert_eq!(error.code, "invalid_arguments");
            assert!(!error.submitted && !error.message.contains("PRIVATE"));
        }
        args[3] = "--test-data-root";
        args.extend_from_slice(&[
            "--expected-host-pid",
            "12345",
            "--sha256",
            &sha,
            "--parent-id",
            "folder",
            "--title=--截图",
            "--json",
        ]);
        let options = parse(&args).unwrap();
        assert!(options.no_start && options.script_test && options.target.is_none());
        let Action::FavoriteImageStatus(query) = options.action else {
            panic!("expected a read-only query");
        };
        assert_eq!(query.expected_host_pid, Some(12345));
        assert_eq!(query.sha256.as_deref(), Some(sha.as_str()));
        assert_eq!(query.parent_id.as_deref(), Some("folder"));
        assert_eq!(query.title.as_deref(), Some("--截图"));
        args.push("--check-args");
        assert!(matches!(
            Options::parse(args.into_iter().map(OsString::from).collect()),
            Ok(Parsed::Checked)
        ));
    }

    #[test]
    fn favorite_image_pid_is_a_single_optional_nonzero_u32() {
        let (png, host, root) = if cfg!(windows) {
            (r"C:\missing.png", r"C:\host.exe", r"C:\Test")
        } else {
            ("/missing.png", "/host.exe", "/Test")
        };
        let parse_pid = |extra: &[&str]| {
            let (request, sha) = ("a".repeat(32), "b".repeat(64));
            let mut args = vec![
                "favorite-image",
                png,
                "--host",
                host,
                "--test-data-root",
                root,
                "--request-id",
                &request,
                "--sha256",
                &sha,
                "--expected-host-pid",
            ];
            args.extend_from_slice(extra);
            Options::parse(args.into_iter().map(OsString::from).collect())
        };
        let Ok(Parsed::Run(options)) = parse_pid(&["4294967295"]) else {
            panic!("valid PID rejected");
        };
        assert!(options.no_start && options.script_test);
        assert!(matches!(
            options.action,
            Action::FavoriteImage(image) if image.expected_host_pid == Some(u32::MAX)
        ));
        assert!(matches!(
            parse_pid(&["1", "--check-args"]),
            Ok(Parsed::Checked)
        ));
        for invalid in [
            vec![],
            vec![""],
            vec!["0"],
            vec!["-1"],
            vec!["+1"],
            vec![" 1"],
            vec!["１"],
            vec!["4294967296", "--check-args"],
            vec!["PRIVATE"],
            vec!["1", "--expected-host-pid", "1"],
        ] {
            let Err(error) = parse_pid(&invalid) else {
                panic!("invalid PID accepted");
            };
            assert_eq!(error.code, "invalid_arguments");
            assert_eq!(error.exit_code, 2);
            assert!(!error.submitted && !error.message.contains("PRIVATE"));
        }
        for command in ["status", "start", "favorites", "quit"] {
            assert!(parse(&[command, "--expected-host-pid", "1"]).is_err());
        }
        assert!(parse(&["verb", "clip show", "--expected-host-pid", "1"]).is_err());
    }

    #[test]
    fn favorite_image_inline_title_is_one_literal_unicode_argument() {
        let (png, host, root) = if cfg!(windows) {
            (r"C:\Folder\截图.png", r"C:\host.exe", r"C:\Test")
        } else {
            ("/Folder/截图.png", "/host.exe", "/Test")
        };
        let with_title = |extra: &[&str]| {
            let (request, sha) = ("a".repeat(32), "b".repeat(64));
            let mut args = vec![
                "favorite-image",
                png,
                "--host",
                host,
                "--expected-data-root",
                root,
                "--request-id",
                &request,
                "--sha256",
                &sha,
            ];
            args.extend_from_slice(extra);
            parse(&args)
        };
        let limit = "🧪".repeat(200);
        for text in [
            "--json",
            "--help",
            "--version",
            "--title=--原文",
            r#"--步骤 "A" = 中文 🧪\路径\"#,
            "e\u{301}  =  é",
            &limit,
        ] {
            let inline = format!("--title={text}");
            let options = with_title(&[&inline, "--parent-id", "folder"]).unwrap();
            let Action::FavoriteImage(image) = options.action else {
                panic!("expected image");
            };
            assert_eq!(image.title.as_deref(), Some(text));
            assert_eq!(image.parent_id.as_deref(), Some("folder"));
        }
        for invalid in [
            vec!["--title=", "--json"],
            vec!["--title= leading"],
            vec!["--title=trailing "],
            vec!["--title=a\nb"],
            vec!["--title", "--json"],
            vec!["--title", "a", "--title=b"],
            vec!["--title=a", "--title", "b"],
            vec!["--title=a", "--title=b"],
        ] {
            assert!(with_title(&invalid).is_err());
        }
        assert!(with_title(&[&format!("--title={limit}a")]).is_err());
        assert!(parse(&["status", "--title=--json"]).is_err());
    }

    #[test]
    fn maps_only_existing_verbs_and_preserves_raw_line() {
        assert_eq!(
            parse(&["show"]).unwrap().action,
            Action::Verb("clip show".into())
        );
        let line = "collect text --data \"A & $() ; 中文\"";
        assert_eq!(
            parse(&["--json", "verb", line]).unwrap().action,
            Action::Verb(line.into())
        );
    }
    #[test]
    fn verb_arguments_keep_host_flags_and_text_out_of_cli_options() {
        let options = parse(&[
            "verb",
            "--timeout-ms",
            "4321",
            "--no-start",
            "--",
            "collect",
            "text",
            "--data",
            "订单 A=1 🧪",
            "--title",
            "--help",
        ])
        .unwrap();
        assert_eq!(options.timeout, Duration::from_millis(4321));
        assert!(options.no_start && options.host.is_none());
        assert_eq!(
            options.action,
            Action::Verb(r#"collect text --data "订单 A=1 🧪" --title --help"#.into())
        );
        for literal in [
            "--host",
            "--title=foo",
            "--version",
            "--no-start",
            "--json",
            "--",
            "-V",
            "-h",
        ] {
            let parsed = parse(&["verb", "--", "collect", "text", "--data", literal]).unwrap();
            assert_eq!(
                parsed.action,
                Action::Verb(format!("collect text --data {literal}"))
            );
            assert!(!parsed.no_start && parsed.host.is_none());
        }
        let mut args: Vec<_> = ["verb", "--", "collect", "text", "--data", "--json"]
            .into_iter()
            .map(OsString::from)
            .collect();
        assert!(!wants_json(&args));
        args.insert(0, "--json".into());
        assert!(wants_json(&args));
    }

    #[test]
    fn verb_arguments_preserve_empty_values_unicode_and_windows_quoting() {
        for (value, encoded) in [
            ("", r#""""#),
            ("a\tb\nc", "\"a\tb\nc\""),
            ("头\u{3000}尾\u{2028}", "\"头\u{3000}尾\u{2028}\""),
            (r#"C:\目录 A\尾\"#, r#""C:\目录 A\尾\\""#),
            (r#"甲\"乙"丙"#, r#""甲\\\"乙\"丙""#),
            (r#"&|$()^%#"#, r#"&|$()^%#"#),
        ] {
            let parsed = parse(&["verb", "--", "collect", "text", "--data", value]).unwrap();
            assert_eq!(
                parsed.action,
                Action::Verb(format!("collect text --data {encoded}"))
            );
        }
    }

    #[test]
    fn invalid_verb_boundaries_are_rejected_before_invocation() {
        for args in [
            vec!["--", "clip"],
            vec!["show", "--", "clip"],
            vec!["verb", "clip show", "--", "clip"],
            vec!["verb", "--host", "--", "clip"],
            vec!["verb", "--"],
            vec!["verb", "--", ""],
            vec!["verb", "--", "clip show"],
            vec!["verb", "--", "not-a-verb"],
            vec!["verb", "--", "--help"],
            vec!["verb", "--", "clip", "a\0b"],
        ] {
            assert!(parse(&args).is_err(), "{args:?}");
        }
        let limit = "x".repeat(64 * 1024 - "collect text --data ".len());
        assert!(parse(&["verb", "--", "collect", "text", "--data", &limit]).is_ok());
        let over = format!("{} ", &limit[1..]); // 含空白时还需两侧的引号
        assert!(parse(&["verb", "--", "collect", "text", "--data", &over]).is_err());
    }

    #[test]
    fn status_and_quit_never_launch_and_arguments_fail_before_effects() {
        assert!(parse(&["status"]).unwrap().no_start);
        assert!(parse(&["quit"]).unwrap().no_start);
        for args in [
            vec![],
            vec!["verb"],
            vec!["verb", ""],
            vec!["show", "extra"],
            vec!["search-toggle", "extra"],
            vec!["show", "--unknown"],
            vec!["status", "--timeout-ms", "0"],
            vec!["show", "--host"],
        ] {
            assert!(parse(&args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn search_sources_are_local_for_raw_and_separate_verb_arguments() {
        for line in [
            "search --source clipboard",
            r#""ceabox" show -t "favor" --focus-search"#,
            "search toggle --tab all",
            r#"collect text --data "search --source action""#,
        ] {
            assert_eq!(
                parse(&["verb", line]).unwrap().action,
                Action::Verb(line.into())
            );
        }
        assert_eq!(
            parse(&["verb", "--", "ceabox", "show", "--source", "favorites"])
                .unwrap()
                .action,
            Action::Verb("ceabox show --source favorites".into())
        );
        for args in [
            vec!["verb", "search actions"],
            vec!["verb", r#"ceabox show --source "action""#],
            vec!["verb", "--", "search", "toggle", "-t", "ACTION"],
            vec![
                "verb", "--", "ceabox", "--tab", "actions", "--source", "all",
            ],
            vec!["verb", "--", "search", "--source", "other"],
            vec!["verb", "--", "search", "--source"],
        ] {
            for checking in [false, true] {
                let mut values: Vec<_> = args.iter().map(OsString::from).collect();
                if checking {
                    values.insert(0, "--check-args".into());
                }
                let Err(error) = Options::parse(values) else {
                    panic!("accepted invalid search source: {args:?}");
                };
                assert_eq!(error.code, "invalid_arguments");
                assert!(error.message.contains("search source"));
                assert!(!error.submitted);
            }
        }
    }

    #[test]
    fn search_hotkey_targets_ceabox_without_changing_clipboard_toggle() {
        assert_eq!(
            parse(&["search-toggle", "--no-start", "--json"])
                .unwrap()
                .action,
            Action::Verb("search show_or_hide".into())
        );
        assert!(parse(&["search-toggle", "--no-start"]).unwrap().no_start);
        assert_eq!(
            parse(&["search"]).unwrap().action,
            Action::Verb("search show".into())
        );
        assert_eq!(
            parse(&["toggle"]).unwrap().action,
            Action::Verb("clip toggle".into())
        );
    }
}

#[cfg(test)]
mod explicit_context_tests {
    use super::*;
    fn arguments(test: bool) -> Vec<OsString> {
        let root = std::env::temp_dir().join("cliphost-explicit-options");
        let target = crate::invocation::TargetSnapshot {
            window_handle: "9007199254740993".into(),
            process_id: 2,
            thread_id: 3,
            process_created_file_time: "18446744073709550000".into(),
            expires_at_unix_ms: crate::invocation::now_ms() + 30_000,
        };
        vec![
            "verb".into(),
            "clip toggle".into(),
            "--host".into(),
            std::env::current_exe().unwrap().into_os_string(),
            if test {
                "--test-data-root".into()
            } else {
                "--expected-data-root".into()
            },
            root.into_os_string(),
            "--target-context".into(),
            serde_json::to_string(&target).unwrap().into(),
        ]
    }
    #[test]
    fn checked_target_requires_all_explicit_root_arguments() {
        let mut values = arguments(true);
        values.insert(0, "--check-args".into());
        assert!(matches!(
            Options::parse(values.clone()),
            Ok(Parsed::Checked)
        ));
        values.truncate(values.len() - 2);
        assert!(Options::parse(values).is_err());
    }

    #[test]
    fn explicit_verb_arguments_keep_the_original_target_requirement() {
        let mut args = arguments(true);
        args.remove(1);
        args.extend(["--", "clip", "toggle"].map(OsString::from));
        let Parsed::Run(parsed) = Options::parse(args.clone()).unwrap() else {
            panic!("run")
        };
        assert_eq!(parsed.action, Action::Verb("clip toggle".into()));
        assert_eq!(parsed.target.unwrap().window_handle, "9007199254740993");
        args.drain(5..7);
        assert!(Options::parse(args).is_err());
    }
    #[test]
    fn explicit_options_preserve_target_and_never_supply_root_or_host_defaults() {
        for test in [false, true] {
            let Parsed::Run(options) = Options::parse(arguments(test)).unwrap() else {
                panic!("run")
            };
            assert_eq!(options.script_test, test);
            assert_eq!(options.target.unwrap().window_handle, "9007199254740993");
            let mut no_host = arguments(test);
            drop(no_host.drain(2..4));
            assert!(Options::parse(no_host).is_err());
            let mut no_root = arguments(test);
            drop(no_root.drain(4..6));
            assert!(Options::parse(no_root).is_err());
            let mut no_target = arguments(test);
            drop(no_target.drain(6..8));
            assert!(Options::parse(no_target).is_err());
        }
        let Parsed::Run(old) = Options::parse(vec!["toggle".into()]).unwrap() else {
            panic!("old")
        };
        assert!(old.target.is_none() && old.expected_root.is_none() && !old.script_test);
    }
}
