//! 单次截图结果。文件和内存识字共用原框选、合成与进程生命周期，不写入剪贴板或历史。
use crate::{capture::Image, Result};
use gpui::{App, Window};
use serde::Serialize;
use std::{
    path::{Component, PathBuf, Prefix},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, OnceLock,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const FLAG: &str = "--capture-result-json";
const CHECK: &str = "--capture-result-check-json";
const CAPS: &str = "--capture-result-capabilities";
pub(crate) const OCR_FLAG: &str = "--capture-ocr-text-json";
const MAX_LIFETIME_MS: u64 = 30_000;
pub(crate) const MAX_BYTES: u64 = 64 * 1024 * 1024;
pub(crate) const MAX_PIXELS: u64 = 32_000_000;
static ACTIVE: AtomicBool = AtomicBool::new(false);
static STATE: OnceLock<Mutex<Progress>> = OnceLock::new();

#[derive(Clone, Debug)]
struct Request {
    id: String,
    directory: PathBuf,
    deadline: u64,
}
#[derive(Clone, Debug, Serialize)]
pub(crate) struct ImageDescriptor {
    pub file_name: String,
    pub format: &'static str,
    pub width: u32,
    pub height: u32,
    pub byte_length: String,
    pub sha256: String,
}
enum Output {
    File(Request),
    WindowsText(Option<Image>),
}
struct Progress {
    output: Output,
    stop_at: Instant,
    image: Option<ImageDescriptor>,
    attempted: bool,
    error: Option<&'static str>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ArgumentError {
    InvalidArguments,
    InvalidRequestId,
    InvalidDeadline,
    DeadlineOutOfRange,
    InvalidSessionDirectory,
    NonLocalDirectory,
    ForbiddenDirectory,
    RelativeDirectory,
}

impl ArgumentError {
    fn message(self) -> &'static str {
        match self {
            Self::InvalidArguments => "单次结果参数必须为固定请求ID、自有会话目录和绝对期限",
            Self::InvalidRequestId => "请求ID必须为32位小写十六进制",
            Self::InvalidDeadline => "截图期限无效",
            Self::DeadlineOutOfRange => "截图期限须为未来1至30000毫秒",
            Self::InvalidSessionDirectory => "结果目录须为明确本地capture-请求ID目录",
            Self::NonLocalDirectory => "结果目录只接受本地盘符路径",
            Self::ForbiddenDirectory => "结果目录不可用",
            Self::RelativeDirectory => "结果目录不能包含相对跳转",
        }
    }
}

impl Request {
    fn parse(args: &[String], command: &str, now: u64) -> std::result::Result<Self, ArgumentError> {
        if args.len() != 7
            || args[0] != command
            || args[1] != "--request-id"
            || args[3] != "--session-dir"
            || args[5] != "--deadline-ms"
        {
            return Err(ArgumentError::InvalidArguments);
        }
        let id = &args[2];
        if id.len() != 32
            || !id
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        {
            return Err(ArgumentError::InvalidRequestId);
        }
        let deadline = args[6]
            .parse::<u64>()
            .map_err(|_| ArgumentError::InvalidDeadline)?;
        if deadline <= now || deadline - now > MAX_LIFETIME_MS {
            return Err(ArgumentError::DeadlineOutOfRange);
        }
        let directory = PathBuf::from(&args[4]);
        let expected_directory = format!("capture-{id}");
        if args[4].len() > 2048
            || !directory.is_absolute()
            || directory.file_name().and_then(|x| x.to_str()) != Some(expected_directory.as_str())
        {
            return Err(ArgumentError::InvalidSessionDirectory);
        }
        let mut components = directory.components();
        if !matches!(components.next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)|Prefix::VerbatimDisk(_)))
        {
            return Err(ArgumentError::NonLocalDirectory);
        }
        for c in components {
            if let Component::Normal(part) = c {
                let name = part.to_string_lossy().to_ascii_lowercase();
                if name.starts_with("onedrive")
                    || name.starts_with("icloud")
                    || name == "dropbox"
                    || name
                        .chars()
                        .any(|c| matches!(c, ':' | '*' | '?' | '\0' | '<' | '>' | '|'))
                {
                    return Err(ArgumentError::ForbiddenDirectory);
                }
            } else if c != Component::RootDir {
                return Err(ArgumentError::RelativeDirectory);
            }
        }
        Ok(Self {
            id: id.clone(),
            directory,
            deadline,
        })
    }
}
impl Progress {
    fn complete(&self) -> bool {
        self.image.is_some() || matches!(self.output, Output::WindowsText(Some(_)))
    }

    fn report(&self, worker_ok: bool, expired: bool) -> serde_json::Value {
        let Output::File(request) = &self.output else {
            unreachable!("文件回执只用于文件模式");
        };
        let (status, code) = if self.image.is_some() {
            ("completed", None)
        } else if self.error.is_some() {
            ("failed", self.error)
        } else if expired {
            ("cancelled", Some("deadline_elapsed"))
        } else if worker_ok {
            ("cancelled", Some("user_cancelled"))
        } else {
            ("failed", Some("capture_failed"))
        };
        serde_json::json!({"protocol":"raishot.capture-result-json","version":1,"request_id":request.id,
            "completion_scope":"png_file_only",
            "status":status,"image":self.image,"error_code":code,
            "image_effect_state":if self.image.is_some(){"confirmed"}else if self.attempted{"unknown"}else{"not_started"},
            "automatic_clipboard_written":false,"automatic_history_added":false,
            "source_auto_adsorb_verified":false,"retention":"caller_owned_until_explicit_release",
            "warning_code":if self.image.is_some()&&!worker_ok{Some("worker_cleanup_failed")}else{None::<&str>}})
    }
}
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
pub(crate) fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}
pub(crate) fn capabilities() -> serde_json::Value {
    serde_json::json!({"protocol":"raishot.capture-result-json","version":1,"command":FLAG,"in_process":true,
        "max_lifetime_ms":MAX_LIFETIME_MS,"max_png_bytes":MAX_BYTES,"max_pixels":MAX_PIXELS,"image_transport":"owned_png_file"})
}

// 任意位置出现预检开关都由这里接管。只返回判断，不输出原始参数或访问目录。
fn argument_check(args: &[String], now: u64) -> Option<(i32, serde_json::Value)> {
    if !args.iter().any(|arg| arg == CHECK) {
        return None;
    }
    let error = Request::parse(args, CHECK, now).err();
    let report = serde_json::json!({
        "protocol": "raishot.capture-result-check-json",
        "version": 1,
        "scope": "arguments_only",
        "capture_started": false,
        "valid": error.is_none(),
        "error_code": error
    });
    Some((i32::from(error.is_some()), report))
}

fn directory_is_empty(entries: std::io::Result<impl Iterator>) -> bool {
    entries.is_ok_and(|mut entries| entries.next().is_none())
}

fn emit(value: &serde_json::Value) -> Result<()> {
    use std::io::Write;
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > 8192 {
        return Err("结果描述超过8KiB".into());
    }
    let mut out = std::io::stdout().lock();
    out.write_all(&bytes)?;
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}
pub(crate) fn dispatch(args: &[String]) -> Result<Option<i32>> {
    let sampled_at = Instant::now();
    let now = now_ms();
    if let Some((code, report)) = argument_check(args, now) {
        emit(&report)?;
        return Ok(Some(code));
    }
    if args.iter().any(|arg| arg == OCR_FLAG) {
        if args.len() != 1 {
            return Err("框选识字参数必须单独使用".into());
        }
        let (code, report) = screen_report(capture_text(sampled_at));
        println!("{report}");
        return Ok(Some(code));
    }
    if args.iter().any(|x| x == CAPS) {
        if args.len() != 1 {
            return Err("结果能力参数必须单独使用".into());
        }
        emit(&capabilities())?;
        return Ok(Some(0));
    }
    if !args.iter().any(|x| x == FLAG) {
        return Ok(None);
    }
    let request = Request::parse(args, FLAG, now).map_err(ArgumentError::message)?;
    // 解析和调度耗时计入原期限，不从解析完成时重新计算剩余时长。
    let stop_at = sampled_at + Duration::from_millis(request.deadline - now);
    // 只认领调用者明确创建的空目录，不搜索或读取其它配置。
    let eligible = crate::image_collection::ensure_local_directory(&request.directory).is_ok()
        && directory_is_empty(std::fs::read_dir(&request.directory));
    let data = request.directory.join("settings");
    let mut state = Progress {
        output: Output::File(request),
        stop_at,
        image: None,
        attempted: false,
        error: None,
    };
    if !eligible {
        state.error = Some("session_directory_unavailable");
        emit(&state.report(false, Instant::now() >= state.stop_at))?;
        return Ok(Some(1));
    }
    let worker_ok = capture(state, data)?;
    let progress = STATE
        .get()
        .expect("已绑定本次请求")
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let report = progress.report(worker_ok, Instant::now() >= progress.stop_at);
    // 文件已经提交时，迟到的关闭错误不能倒改成未完成或授权重发。
    let code = if progress.image.is_some() { 0 } else { 1 };
    emit(&report)?;
    Ok(Some(code))
}

fn capture(state: Progress, data: PathBuf) -> Result<bool> {
    let stop_at = state.stop_at;
    // 诊断跟踪会直接写标准输出，单次调用只允许返回一份结果。
    std::env::remove_var("RUSTSHOT_STARTUP_TRACE");
    // 在原Preferences::load前采用已有显式根机制；不从个人配置取得本次输出动作。
    std::env::set_var("RUSTSHOT_DATA_DIR", &data);
    if STATE.set(Mutex::new(state)).is_err() {
        return Err("单次截图只允许本进程运行一次".into());
    }
    let quick = crate::quick_action::QuickRecipe::default()
        .pack()
        .map_err(|e| e.to_string())?;
    if Instant::now() >= stop_at {
        return Ok(true);
    }
    ACTIVE.store(true, Ordering::Release);
    let result = crate::gpui_capture::run_quick(false, false, false, quick);
    ACTIVE.store(false, Ordering::Release);
    Ok(result.is_ok())
}

fn screen_report(outcome: Result<(i32, serde_json::Value)>) -> (i32, serde_json::Value) {
    outcome.unwrap_or_else(|_| {
        (
            2,
            serde_json::json!({
                "kind":"capture_ocr","provider":"windows","status":"failed","text":null
            }),
        )
    })
}

fn capture_text(start: Instant) -> Result<(i32, serde_json::Value)> {
    // 仅给偏好设置分配本进程的空目录，图像只在内存中转移。
    let root = std::env::temp_dir();
    crate::image_collection::ensure_local_directory(&root).map_err(|_| "本机临时目录不可用")?;
    let data = root.join(format!("raishot-ocr-{}-{}", std::process::id(), now_ms()));
    std::fs::create_dir(&data).map_err(|_| "无法建立临时设置目录")?;
    let state = Progress {
        output: Output::WindowsText(None),
        stop_at: start + Duration::from_secs(22),
        image: None,
        attempted: false,
        error: None,
    };
    let worker = capture(state, data.clone());
    // 只移除本次建立的空目录，不递归清除可能出现的设置文件。
    let _ = std::fs::remove_dir(&data);
    let worker_ok = worker?;
    let image = {
        let mut progress = STATE
            .get()
            .expect("已绑定本次请求")
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        progress.take_text_image(worker_ok, Instant::now())?
    };
    text_result(image, recognize_windows)
}

fn recognize_windows(image: Image) -> Result<String> {
    // 截图窗口在 STA。关闭窗口后交给独立 MTA 线程，避免在界面线程初始化 Windows OCR。
    std::thread::Builder::new()
        .spawn(move || {
            crate::recognition::recognize_windows(image)
                .ok()
                .map(|result| result.text)
        })?
        .join()
        .ok()
        .flatten()
        .ok_or_else(|| "系统文字识别失败".into())
}

fn text_result(
    image: Option<Image>,
    recognize: impl FnOnce(Image) -> Result<String>,
) -> Result<(i32, serde_json::Value)> {
    let text = image.map(recognize).transpose()?;
    let (code, status) = if text.is_some() {
        (0, "completed")
    } else {
        (1, "cancelled")
    };
    Ok((
        code,
        serde_json::json!({"kind":"capture_ocr","provider":"windows","status":status,"text":text}),
    ))
}

impl Progress {
    fn take_text_image(&mut self, worker_ok: bool, now: Instant) -> Result<Option<Image>> {
        let Output::WindowsText(image) = &mut self.output else {
            return Err("截图类型不符".into());
        };
        if !worker_ok || self.error.is_some() || (image.is_none() && now >= self.stop_at) {
            return Err("框选识字失败或超时".into());
        }
        Ok(image.take())
    }
}

pub(crate) fn publish(image: Image) -> Result<()> {
    let lock = STATE.get().ok_or("结果请求未绑定")?;
    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
    if !active() {
        return Err("结果请求已经终止".into());
    }
    publish_to(&mut state, image)
}

fn publish_to(state: &mut Progress, image: Image) -> Result<()> {
    if state.complete() || state.attempted || state.error.is_some() {
        return Err("结果请求已经终止".into());
    }
    if Instant::now() >= state.stop_at {
        return Err("结果请求已到期".into());
    }
    if image.width == 0
        || image.height == 0
        || image.width > 65_535
        || image.height > 65_535
        || u64::from(image.width) * u64::from(image.height) > MAX_PIXELS
    {
        return Err("结果图像尺寸超过限额".into());
    }
    let request = match &mut state.output {
        Output::WindowsText(slot) => {
            *slot = Some(image);
            state.attempted = true;
            return Ok(());
        }
        Output::File(request) => request,
    };
    crate::image_collection::ensure_local_directory(&request.directory)
        .map_err(|_| "结果目录已变化")?;
    let target = request.directory.join("image.png");
    state.attempted = true;
    let (bytes, digest) =
        crate::export::capture_result::save_new_png(&image, &target, MAX_BYTES, state.stop_at)?;
    state.image = Some(ImageDescriptor {
        file_name: "image.png".into(),
        format: "png",
        width: image.width,
        height: image.height,
        byte_length: bytes.to_string(),
        sha256: digest,
    });
    Ok(())
}
pub(crate) fn failed() {
    if let Some(state) = STATE.get() {
        let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
        if !state.complete() && Instant::now() < state.stop_at {
            state.error = Some("image_result_failed");
        }
    }
}
/// 一次已存在截图窗上的期限任务；不建立常驻监听、请求队列或另一截图工作进程。
pub(crate) fn schedule_deadline(window: &mut Window, cx: &mut App) {
    if !active() {
        return;
    }
    let until = STATE
        .get()
        .expect("已绑定请求")
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .stop_at;
    let own = window
        .window_handle()
        .downcast::<crate::capture_view::CaptureView>()
        .expect("截图窗类型");
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(until.saturating_duration_since(Instant::now()))
            .await;
        let _ = own.update(cx, |view, window, _| {
            let pending = STATE
                .get()
                .is_some_and(|s| !s.lock().unwrap_or_else(|e| e.into_inner()).complete());
            if active() && pending {
                view.finish_output("", window);
            }
        });
    })
    .detach();
}
/// 结果模式只允许原选区/标注/确认；其它输出入口不隐式改变本次文件结果范围。
pub(crate) fn allows(action: &crate::capture_view::Action) -> bool {
    use crate::capture_view::Action::*;
    !active()
        || matches!(
            action,
            Tool(_)
                | Undo
                | Redo
                | Delete
                | DeleteNode
                | ApplyLasso
                | ClearLasso
                | StraightenArrow
                | Clear
                | Current
                | All
                | Reselect
                | FollowToolbar
                | Confirm
                | Copy
                | Cancel
                | Magnifier
                | Guides
                | Cursor
                | Duplicate
                | Group
                | Ungroup
                | EnterGroup
                | ExitGroup
                | RootGroup
                | Rotate(_)
                | ResetRotation
                | Front
                | Back
                | EditText
                | Panel(_)
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request() -> Request {
        Request {
            id: "0123456789abcdef0123456789abcdef".into(),
            directory: PathBuf::from("unused"),
            deadline: 2000,
        }
    }
    #[test]
    fn terminal_preserves_commit_after_deadline_or_cleanup_error() {
        let p = Progress {
            output: Output::File(request()),
            stop_at: Instant::now(),
            image: Some(ImageDescriptor {
                file_name: "image.png".into(),
                format: "png",
                width: 1,
                height: 1,
                byte_length: "70".into(),
                sha256: "a".repeat(64),
            }),
            attempted: true,
            error: None,
        };
        assert_eq!(p.report(false, true)["status"], "completed");
        assert_eq!(
            p.report(false, true)["warning_code"],
            "worker_cleanup_failed"
        );
    }
    #[test]
    fn cancel_failure_and_possible_file_are_not_success() {
        let mut p = Progress {
            output: Output::File(request()),
            stop_at: Instant::now(),
            image: None,
            attempted: false,
            error: None,
        };
        assert_eq!(p.report(true, false)["error_code"], "user_cancelled");
        assert_eq!(p.report(true, true)["error_code"], "deadline_elapsed");
        p.attempted = true;
        p.error = Some("image_result_failed");
        assert_eq!(p.report(true, false)["image_effect_state"], "unknown");
        assert_eq!(p.report(true, false)["status"], "failed");
    }
    fn arguments(command: &str) -> Vec<String> {
        let id = request().id;
        vec![
            command.into(),
            "--request-id".into(),
            id.clone(),
            "--session-dir".into(),
            format!("D:\\owned\\capture-{id}"),
            "--deadline-ms".into(),
            "2000".into(),
        ]
    }
    #[test]
    fn fixed_arguments_bind_identity_and_directory() {
        let args = arguments(FLAG);
        assert_eq!(Request::parse(&args, FLAG, 1000).unwrap().id, request().id);
        assert!(Request::parse(&args, FLAG, 2000).is_err());
        let mut extra = args.clone();
        extra.push("--capture-copy-json".into());
        assert!(Request::parse(&extra, FLAG, 1000).is_err());
        let mut wrong = args.clone();
        wrong[4] = "D:\\owned\\other".into();
        assert!(Request::parse(&wrong, FLAG, 1000).is_err());
    }

    fn assert_check(args: &[String], error: Option<&str>) {
        let (code, report) = argument_check(args, 1000).expect("预检必须独占本次调用");
        assert_eq!(code, i32::from(error.is_some()));
        assert_eq!(
            report,
            serde_json::json!({
                "protocol": "raishot.capture-result-check-json",
                "version": 1,
                "scope": "arguments_only",
                "capture_started": false,
                "valid": error.is_none(),
                "error_code": error
            })
        );
    }

    #[test]
    fn argument_check_matches_execution_without_echoing_request_data() {
        let id = request().id;
        for (index, value, error) in [
            (6, "1001".into(), None),
            (6, "31000".into(), None),
            (6, "1000".into(), Some("deadline_out_of_range")),
            (6, "31001".into(), Some("deadline_out_of_range")),
            (6, "bad".into(), Some("invalid_deadline")),
            (2, id.to_ascii_uppercase(), Some("invalid_request_id")),
            (2, String::new(), Some("invalid_request_id")),
            (4, "missing".into(), Some("invalid_session_directory")),
            (
                4,
                r"D:\owned\wrong".into(),
                Some("invalid_session_directory"),
            ),
            (
                4,
                format!(r"D:\{}\capture-{id}", "x".repeat(2048)),
                Some("invalid_session_directory"),
            ),
            (
                4,
                format!(r"\\server\share\capture-{id}"),
                Some("non_local_directory"),
            ),
            (
                4,
                format!(r"D:\OneDrive\capture-{id}"),
                Some("forbidden_directory"),
            ),
            (
                4,
                format!(r"D:\owned\..\capture-{id}"),
                Some("relative_directory"),
            ),
            (4, format!(r"D:\示例 目录\capture-{id}"), None),
        ] {
            let mut args = arguments(CHECK);
            args[index] = value;
            assert_check(&args, error);
            args[0] = FLAG.into();
            let real_error = Request::parse(&args, FLAG, 1000).err();
            assert_eq!(serde_json::json!(real_error), serde_json::json!(error));
        }
    }

    #[test]
    fn argument_check_never_falls_through_to_another_command() {
        let args = arguments(CHECK);
        for len in 1..args.len() {
            assert_check(&args[..len], Some("invalid_arguments"));
        }
        let mut swapped = args.clone();
        swapped.swap(1, 3);
        assert_check(&swapped, Some("invalid_arguments"));
        for command in [
            CHECK,
            FLAG,
            CAPS,
            "--capture-copy-json",
            "--capture-copy-capabilities",
            "--capture",
            "--output",
            "--ocr-file",
            "--help",
        ] {
            let mut before = args.clone();
            before.insert(0, command.into());
            assert_check(&before, Some("invalid_arguments"));
            let mut after = args.clone();
            after.push(command.into());
            assert_check(&after, Some("invalid_arguments"));
        }
        let mut real = arguments(FLAG);
        assert!(argument_check(&real, 1000).is_none());
        real.push(CHECK.into());
        assert_check(&real, Some("invalid_arguments"));
        assert!(argument_check(&[CAPS.into()], 1000).is_none());
        assert_eq!(capabilities().as_object().unwrap().len(), 8);
    }

    #[test]
    fn screen_text_is_exclusive_and_never_dispatches_conflicting_actions() {
        assert_check(&[CHECK.into(), OCR_FLAG.into()], Some("invalid_arguments"));
        assert_check(&[OCR_FLAG.into(), CHECK.into()], Some("invalid_arguments"));
        for other in [OCR_FLAG, "--help", "--capture", "--ocr-file", FLAG, CAPS] {
            for args in [[other, OCR_FLAG], [OCR_FLAG, other]] {
                assert!(dispatch(&args.map(String::from)).is_err());
            }
        }
    }

    fn text_state() -> Progress {
        Progress {
            output: Output::WindowsText(None),
            stop_at: Instant::now() + Duration::from_secs(22),
            image: None,
            attempted: false,
            error: None,
        }
    }

    fn white() -> Image {
        Image {
            width: 256,
            height: 80,
            bgra: vec![255; 256 * 80 * 4],
            readback_ms: 0.0,
        }
    }

    #[test]
    fn screen_text_moves_selected_pixels_once_and_preserves_original_lines() {
        let mut p = text_state();
        let src = white();
        let pixels = src.bgra.as_ptr();
        publish_to(&mut p, src).unwrap();
        assert!(p.complete() && p.image.is_none());
        assert!(publish_to(&mut p, white()).is_err());
        let captured = p.take_text_image(true, Instant::now()).unwrap();
        let body = "  行一 🖼\r\n 行二\t";
        let (code, json) = text_result(captured, |image| {
            assert_eq!(image.bgra.as_ptr(), pixels);
            Ok(body.to_owned())
        })
        .unwrap();
        assert_eq!(code, 0);
        assert_eq!(
            json,
            serde_json::json!({"kind":"capture_ocr","provider":"windows","status":"completed","text":body})
        );
        assert!(publish_to(&mut p, white()).is_err());
    }

    #[test]
    fn screen_text_distinguishes_cancel_empty_expiry_worker_and_ocr_errors() {
        let mut p = text_state();
        let image = p.take_text_image(true, Instant::now()).unwrap();
        let (code, json) = text_result(image, |_| panic!("取消不能进入识别")).unwrap();
        assert_eq!(code, 1);
        assert_eq!(
            json,
            serde_json::json!({"kind":"capture_ocr","provider":"windows","status":"cancelled","text":null})
        );
        assert!(p.take_text_image(true, p.stop_at).is_err());
        assert!(p.take_text_image(false, Instant::now()).is_err());
        p.stop_at = Instant::now();
        assert!(publish_to(&mut p, white()).is_err());
        let mut failed = text_state();
        failed.error = Some("image_result_failed");
        assert!(failed.take_text_image(true, Instant::now()).is_err());
        let mut invalid = white();
        invalid.width = 0;
        assert!(publish_to(&mut text_state(), invalid).is_err());
        let (code, json) = text_result(Some(white()), |_| Ok(String::new())).unwrap();
        assert_eq!(code, 0);
        assert_eq!(json["text"], "");
        let (code, json) =
            screen_report(text_result(Some(white()), |_| Err("不回传的错误".into())));
        assert_eq!(code, 2);
        assert_eq!(
            json,
            serde_json::json!({"kind":"capture_ocr","provider":"windows","status":"failed","text":null})
        );
    }

    #[test]
    #[ignore = "需要本机 Windows OCR 语言包，输入为内存合成的空白图片"]
    fn screen_text_windows_recognizes_synthetic_selection() {
        let mut p = text_state();
        publish_to(&mut p, white()).unwrap();
        let (code, json) = text_result(
            p.take_text_image(true, Instant::now()).unwrap(),
            recognize_windows,
        )
        .unwrap();
        assert_eq!(code, 0);
        assert_eq!(json["text"], "");
    }

    #[test]
    fn unreadable_directory_is_not_an_empty_session() {
        let denied = std::io::ErrorKind::PermissionDenied;
        assert!(directory_is_empty(Ok(std::iter::empty::<()>())));
        assert!(!directory_is_empty(Ok(std::iter::once(()))));
        assert!(!directory_is_empty(Err::<std::iter::Empty<()>, _>(
            denied.into()
        )));
        assert!(!directory_is_empty(Ok(std::iter::once(Err::<(), _>(
            denied
        )))));
    }
}
