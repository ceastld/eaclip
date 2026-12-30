//! 外部文件查看、编辑与贴图入口，不依赖启动宿主或读取桌面。
use crate::{geometry::ScreenRect, Result};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Debug, PartialEq, Eq)]
enum Launch {
    PinFile {
        path: PathBuf,
        at: Option<(i32, i32)>,
    },
    PinFiles(Vec<PathBuf>),
    EditFile(PathBuf),
    /// 图库从鼠标位置打开，悬停预览传入原位标注的物理像素矩形。
    PinEditFile {
        path: PathBuf,
        preview: Option<ScreenRect>,
    },
    ViewVideo(Vec<PathBuf>),
    ViewImage(Option<PathBuf>),
    AdjustImage(PathBuf),
    PinClipboard {
        at: Option<(i32, i32)>,
    },
    /// 不经主界面，用给定文件直接打开图库里的同名工具。
    OpenTool {
        tool: crate::tool_registry::ToolId,
        paths: Vec<PathBuf>,
    },
}

fn preview_bounds(value: &str) -> Option<ScreenRect> {
    let mut parts = value.split(',');
    let bounds = ScreenRect {
        left: parts.next()?.parse().ok()?,
        top: parts.next()?.parse().ok()?,
        width: parts.next()?.parse().ok()?,
        height: parts.next()?.parse().ok()?,
    };
    let valid = |start: i32, extent: u32| {
        (1..=crate::pin_model::MAX_PIN_WINDOW_SIDE).contains(&extent)
            && start.checked_add(extent as i32).is_some()
    };
    (parts.next().is_none() && valid(bounds.left, bounds.width) && valid(bounds.top, bounds.height))
        .then_some(bounds)
}

fn parse(args: &[String]) -> Result<Option<Launch>> {
    let modes = [
        "--pin-file",
        "--pin-files",
        "--edit-file",
        "--pin-edit-file",
        "--pin-clipboard",
        "--view-video",
        "--view-image",
        "--open-tool",
    ];
    if !args.iter().any(|arg| {
        modes.contains(&arg.as_str()) || matches!(arg.as_str(), "--at" | "--preview-bounds")
    }) {
        return Ok(None);
    }
    let mode = args.first().map(String::as_str).unwrap_or_default();
    if !modes.contains(&mode) {
        return Err(tr!(
            "文件查看、编辑或贴图入口必须放在首个参数，不能与其它入口混用",
            "File viewing, editing or pinning must be the first argument and can't be combined"
        )
        .into());
    }
    if mode == "--pin-files" {
        let paths = &args[1..];
        if !crate::pin_app::PIN_SET_SIZE.contains(&paths.len())
            || paths
                .iter()
                .any(|path| path.is_empty() || path.starts_with("--") || path.contains('\0'))
        {
            return Err(tr!(
                "多图贴图需要 2 至 8 张本地图片，不能与其它参数混用",
                "Pin 2 to 8 local images without other options"
            )
            .into());
        }
        return Ok(Some(Launch::PinFiles(
            paths.iter().map(PathBuf::from).collect(),
        )));
    }
    if mode == "--view-video" {
        let paths = &args[1..];
        if paths.len() > crate::video_file_queue::MAX_VIDEO_FILES {
            return Err(tr!(
                "一次最多打开128个视频文件",
                "Open up to 128 video files at a time"
            )
            .into());
        }
        if paths
            .iter()
            .any(|path| path.is_empty() || path.starts_with("--") || path.contains('\0'))
        {
            return Err(tr!(
                "视频入口只接受有效文件路径，不能与其它入口或参数混用",
                "Use valid video paths without other commands or options"
            )
            .into());
        }
        return Ok(Some(Launch::ViewVideo(
            paths.iter().map(PathBuf::from).collect(),
        )));
    }
    if mode == "--open-tool" {
        let invalid_tool = tr!(
            "--open-tool 需要工具名：adjust、compare、collage、pdf、batch、split、measure 或 barcode",
            "--open-tool needs a tool: adjust, compare, collage, pdf, batch, split, measure or barcode"
        );
        let [_, id, paths @ ..] = args else {
            return Err(invalid_tool.into());
        };
        if paths.is_empty()
            || paths
                .iter()
                .any(|path| path.is_empty() || path.starts_with("--") || path.contains('\0'))
        {
            return Err(tr!(
                "工具入口只接受有效文件路径，不能与其它入口或参数混用",
                "Use valid file paths without other commands or options"
            )
            .into());
        }
        // 图片调整原本从查看器打开，与图库工具共用独立窗口协议。
        if id == "adjust" {
            let [path] = paths else {
                return Err(tr!("图片调整只接受 1 张图片", "Adjust takes exactly 1 image").into());
            };
            return Ok(Some(Launch::AdjustImage(path.into())));
        }
        let tool = crate::tool_registry::ToolId::from_id(id)
            .filter(|tool| tool.opens_files())
            .ok_or(invalid_tool)?;
        return Ok(Some(Launch::OpenTool {
            tool,
            paths: paths.iter().map(PathBuf::from).collect(),
        }));
    }
    let optional_path = mode == "--view-image";
    let (path, mut index) = if mode == "--pin-clipboard" || (optional_path && args.len() == 1) {
        (None, 1)
    } else {
        let path = args
            .get(1)
            .filter(|path| !path.is_empty() && !path.starts_with("--") && !path.contains('\0'))
            .ok_or(tr!("文件入口缺少有效路径", "A valid file path is required"))?;
        (Some(PathBuf::from(path)), 2)
    };
    if mode == "--pin-edit-file" {
        let invalid = tr!(
            "预览位置应为 --preview-bounds x,y,宽,高，使用屏幕物理像素",
            "Expected --preview-bounds x,y,width,height in physical screen pixels"
        );
        let preview = match &args[index..] {
            [] => None,
            [flag, value] if flag == "--preview-bounds" => {
                Some(preview_bounds(value).ok_or(invalid)?)
            }
            _ => return Err(invalid.into()),
        };
        return Ok(Some(Launch::PinEditFile {
            path: path.unwrap(),
            preview,
        }));
    }
    let mut at = None;
    while index < args.len() {
        if args[index] != "--at"
            || !matches!(mode, "--pin-file" | "--pin-clipboard")
            || at.is_some()
        {
            return Err(format!("文件入口不支持或重复指定参数：{}", args[index]).into());
        }
        let value = args.get(index + 1).ok_or("--at 缺少 x,y 位置")?;
        let (x, y) = value
            .split_once(',')
            .ok_or("--at 格式应为 x,y，使用屏幕物理像素")?;
        at = Some((x.parse()?, y.parse()?));
        index += 2;
    }
    Ok(Some(match mode {
        "--pin-file" => Launch::PinFile {
            path: path.unwrap(),
            at,
        },
        "--edit-file" => Launch::EditFile(path.unwrap()),
        "--view-image" => Launch::ViewImage(path),
        _ => Launch::PinClipboard { at },
    }))
}

impl Launch {
    #[cfg(test)]
    fn worker_command(&self, worker: PathBuf) -> Command {
        self.configure_worker(Command::new(worker))
    }
    fn configure_worker(&self, mut command: Command) -> Command {
        let at = match self {
            Self::PinFile { path, at } => {
                command.arg("--pin-file").arg(path);
                *at
            }
            Self::PinFiles(paths) => {
                command.arg("--pin-files").args(paths);
                None
            }
            Self::EditFile(path) => {
                command.arg("--edit-file").arg(path);
                None
            }
            Self::PinEditFile { path, preview } => {
                command.arg("--pin-edit-file").arg(path);
                if let Some(bounds) = preview {
                    command.arg("--preview-bounds").arg(format!(
                        "{},{},{},{}",
                        bounds.left, bounds.top, bounds.width, bounds.height
                    ));
                }
                None
            }
            Self::ViewVideo(paths) => {
                command.arg("--view-video").args(paths);
                None
            }
            Self::ViewImage(path) => {
                command.arg("--view-image");
                if let Some(path) = path {
                    command.arg(path);
                }
                None
            }
            Self::AdjustImage(path) => {
                command.args(["--open-tool", "adjust"]).arg(path);
                None
            }
            Self::PinClipboard { at } => {
                command.arg("--pin-clipboard");
                *at
            }
            Self::OpenTool { tool, paths } => {
                command.arg("--open-tool").arg(tool.id()).args(paths);
                None
            }
        };
        if let Some((x, y)) = at {
            command.arg("--at").arg(format!("{x},{y}"));
        }
        command
    }

    fn validate_file(&self) -> Result<()> {
        let path = match self {
            Self::PinFile { path, .. }
            | Self::EditFile(path)
            | Self::PinEditFile { path, .. }
            | Self::AdjustImage(path)
            | Self::ViewImage(Some(path)) => path,
            Self::PinFiles(paths) | Self::OpenTool { paths, .. } => {
                return paths.iter().try_for_each(|path| validate_file_path(path))
            }
            // 视频队列由窗口后台逐项预检，坏项不能阻止其它明确输入打开。
            Self::PinClipboard { .. } | Self::ViewVideo(_) | Self::ViewImage(None) => return Ok(()),
        };
        validate_file_path(path)
    }
}

fn validate_file_path(path: &Path) -> Result<()> {
    if !std::fs::metadata(path)?.is_file() {
        return Err(tr!("输入路径必须是文件", "The input path must be a file").into());
    }
    Ok(())
}

/// 在独立工作进程查看文件；调用方不等待播放器关闭。
pub(crate) fn open_video(path: &Path) -> Result<()> {
    validate_file_path(path)?;
    open_file_viewer(Launch::ViewVideo(vec![path.to_owned()]))
}

/// 历史图片沿普通查看入口打开，不占用常驻进程的 GPU 会话。
pub(crate) fn open_image(path: &Path) -> Result<()> {
    validate_file_path(path)?;
    open_file_viewer(Launch::ViewImage(Some(path.to_owned())))
}

pub(crate) fn choose_video() -> Result<()> {
    open_file_viewer(Launch::ViewVideo(Vec::new()))
}

pub(crate) fn choose_image() -> Result<()> {
    open_file_viewer(Launch::ViewImage(None))
}

fn open_file_viewer(launch: Launch) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let worker = crate::brand::worker_command()?;
    let child = launch
        .configure_worker(worker)
        .creation_flags(0x08000000)
        .spawn()?;
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(child.id());
    }
    Ok(())
}

/// 图片工作进程沿用启动它时的功能选择，不读取剪贴板宿主的配置目录。
pub(crate) fn clipboard_only() -> bool {
    static VALUE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *VALUE.get_or_init(|| {
        cfg!(feature = "embedded-host")
            && std::env::var("EACLIP_CLIPBOARD_ONLY").as_deref() == Ok("1")
    })
}

/// 尚未通过人工验收的高级录屏与恢复操作，只在显式启用的本机实验环境显示。
pub(crate) fn experimental_media_enabled() -> bool {
    std::env::var("RUSTSHOT_EXPERIMENTAL_MEDIA").is_ok_and(|value| value == "1")
}

/// CLI 全部参数检查成功后才启动独立工作进程，不使用 shell 拼接。
pub(crate) fn execute_cli(args: &[String]) -> Result<bool> {
    let Some(launch) = parse(args)? else {
        return Ok(false);
    };
    launch.validate_file()?;
    let worker = crate::brand::worker_command()?;
    let status = launch.configure_worker(worker).status()?;
    if !status.success() {
        return Err(tr!(
            "文件查看、编辑或贴图工作进程失败",
            "The file viewing, editing or pinning process failed"
        )
        .into());
    }
    Ok(true)
}

/// GPUI 二次核验；只有托盘原有的裸 --pin-file 保留图片选择对话框。
pub(crate) fn execute_worker(args: &[String]) -> Result<bool> {
    if args == ["--pin-file"] {
        return Ok(false);
    }
    let Some(launch) = parse(args)? else {
        return Ok(false);
    };
    launch.validate_file()?;
    match launch {
        Launch::PinFile { path, at } => crate::pin_app::run_file(path, at)?,
        Launch::PinFiles(paths) => crate::pin_app::run_files(paths)?,
        Launch::EditFile(path) => crate::image_editor::run(Some(path), false)?,
        Launch::PinEditFile { path, preview } => crate::pin_app::run_edit_file(path, preview)?,
        Launch::ViewVideo(paths) => crate::video_view::run_paths(paths)?,
        Launch::ViewImage(path) => crate::image_viewer::run(path)?,
        Launch::AdjustImage(path) => crate::image_tool_view::run_adjust(path)?,
        Launch::PinClipboard { at } => crate::pin_app::run_clipboard(at)?,
        Launch::OpenTool { tool, paths } => crate::image_tool_view::run_files(tool, paths)?,
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|s| (*s).into()).collect()
    }

    #[test]
    fn file_launch_keeps_native_path_argument_and_negative_physical_position() {
        let path = r"C:\测试 图片\A & $() ; report.png";
        let launch = parse(&args(&["--pin-file", path, "--at", "-1920,120"]))
            .unwrap()
            .unwrap();
        assert_eq!(
            launch,
            Launch::PinFile {
                path: path.into(),
                at: Some((-1920, 120))
            }
        );
        let command = launch.worker_command(crate::brand::GPUI_EXE.into());
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            ["--pin-file", path, "--at", "-1920,120"]
                .map(std::ffi::OsStr::new)
                .to_vec()
        );
        assert_eq!(
            parse(&args(&["--edit-file", path])).unwrap(),
            Some(Launch::EditFile(path.into()))
        );
        assert_eq!(
            parse(&args(&["--pin-edit-file", path])).unwrap(),
            Some(Launch::PinEditFile {
                path: path.into(),
                preview: None
            })
        );
        assert_eq!(
            parse(&args(&["--pin-clipboard", "--at", "0,-1080"])).unwrap(),
            Some(Launch::PinClipboard {
                at: Some((0, -1080))
            })
        );
        assert!(parse(&args(&["--ocr-file", "input.png"]))
            .unwrap()
            .is_none());
    }

    #[test]
    fn history_image_tool_preview_bounds_are_physical_and_only_for_pin_edit() {
        let path = r"C:\测试 图片\Image-001.jpg";
        let flag = "--preview-bounds";
        let input = args(&["--pin-edit-file", path, flag, "-1920,-55,961,1"]);
        let launch = parse(&input).unwrap().unwrap();
        assert_eq!(
            launch,
            Launch::PinEditFile {
                path: path.into(),
                preview: Some(ScreenRect {
                    left: -1920,
                    top: -55,
                    width: 961,
                    height: 1
                }),
            }
        );
        let command = launch.worker_command(crate::brand::GPUI_EXE.into());
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            input.iter().map(std::ffi::OsStr::new).collect::<Vec<_>>()
        );
        for value in [
            "",
            "0,0,1",
            "0,0,1,1,",
            "0,0,1,1,1",
            "0,0,1,0",
            "0,0,-1,1",
            "0,0,1.2,2",
            "0,0,16385,1",
            "0,0,1,16385",
            "2147483647,0,1,1",
            "0,2147483646,1,2",
            "-2147483649,0,1,1",
        ] {
            assert!(
                parse(&args(&["--pin-edit-file", path, flag, value])).is_err(),
                "{value:?}"
            );
        }
        for values in [
            vec![flag, "0,0,1,1"],
            vec!["--pin-edit-file", path, flag],
            vec!["--pin-edit-file", path, flag, "0,0,1,1", flag, "0,0,1,1"],
            vec!["--pin-edit-file", path, "--at", "0,0"],
            vec!["--pin-file", path, flag, "0,0,1,1"],
            vec!["--edit-file", path, flag, "0,0,1,1"],
            vec!["--pin-clipboard", flag, "0,0,1,1"],
        ] {
            assert!(parse(&args(&values)).is_err(), "{values:?}");
        }
    }

    #[test]
    fn invalid_file_launch_never_falls_through_to_screenshot_or_clipboard() {
        for values in [
            vec!["--at", "-1920,120"],
            vec!["--pin-file"],
            vec!["--edit-file"],
            vec!["--pin-file", ""],
            vec!["--pin-file", "--capture"],
            vec!["--pin-files"],
            vec!["--pin-files", "one.png"],
            vec!["--pin-files", "one.png", "--capture"],
            vec!["--pin-files", "one.png", "two.png", "--at", "0,0"],
            vec!["--capture", "--pin-file", "image.png"],
            vec!["--pin-file", "image.png", "--pin-clipboard"],
            vec!["--pin-clipboard", "--output", "x.png"],
            vec!["--edit-file", "image.png", "--at", "1,2"],
            vec!["--pin-file", "image.png", "--at"],
            vec!["--pin-file", "image.png", "--at", "1,2,3"],
            vec!["--pin-file", "image.png", "--at", "1.5,2"],
            vec!["--pin-file", "image.png", "--at", "2147483648,0"],
            vec!["--pin-clipboard", "--at", "1,2", "--at", "3,4"],
        ] {
            assert!(parse(&args(&values)).is_err(), "{values:?}");
        }
        assert!(!execute_worker(&args(&["--pin-file"])).unwrap());
        // 不创建 App、Window，也不读取真实剪贴板或桌面。
    }

    #[test]
    fn open_tool_launch_keeps_tool_and_paths_and_rejects_others() {
        let path = r"C:\测试 图片\A & $() ; report.png";
        let launch = parse(&args(&["--open-tool", "collage", path, "b.png"]))
            .unwrap()
            .unwrap();
        assert_eq!(
            launch,
            Launch::OpenTool {
                tool: crate::tool_registry::ToolId::Collage,
                paths: vec![path.into(), "b.png".into()],
            }
        );
        let command = launch.worker_command(crate::brand::GPUI_EXE.into());
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            ["--open-tool", "collage", path, "b.png"].map(std::ffi::OsStr::new)
        );
        for values in [
            vec!["--open-tool"],
            vec!["--open-tool", "adjust"],
            vec!["--open-tool", "adjust", "--capture"],
            vec!["--open-tool", "adjust", "a.png", "b.png"],
            vec!["--open-tool", "collage"],
            vec!["--open-tool", "gif", "a.mp4"],
            vec!["--open-tool", "view", "a.png"],
            vec!["--open-tool", "split", "--capture"],
            vec!["--capture", "--open-tool", "split", "a.png"],
        ] {
            assert!(parse(&args(&values)).is_err(), "{values:?}");
        }
    }

    #[cfg(feature = "embedded-host")]
    #[test]
    fn history_image_tool_worker_round_trips_viewer_and_every_file_tool() {
        let a = r"C:\测试 图片\Image-001.jpg";
        let b = r"C:\测试 图片\Image-002.png";
        for task in [
            vec!["--pin-edit-file", a],
            vec!["--pin-edit-file", a, "--preview-bounds", "-1452,60,640,480"],
            vec!["--pin-files", a, b],
            vec!["--view-image", a],
            vec!["--open-tool", "adjust", a],
            vec!["--open-tool", "measure", a],
            vec!["--open-tool", "split", a],
            vec!["--open-tool", "barcode", a],
            vec!["--open-tool", "compare", a, b],
            vec!["--open-tool", "collage", a, b],
            vec!["--open-tool", "pdf", a, b],
            vec!["--open-tool", "batch", a, b],
        ] {
            let launch = parse(&args(&task)).unwrap().unwrap();
            let command = launch.configure_worker(crate::brand::worker_command().unwrap());
            let worker: Vec<_> = command
                .get_args()
                .map(|arg| arg.to_str().unwrap())
                .collect();
            assert_eq!(worker[0], "--raishot-worker");
            assert_eq!(&worker[1..], task.as_slice());
            // 外层宿主在单实例检查前消费第一个参数，文件解析器只接收余下参数。
            assert_eq!(parse(&args(&worker[1..])).unwrap(), Some(launch));
        }
    }

    #[test]
    fn viewer_launch_preserves_optional_and_native_file_arguments() {
        let path = r"C:\测试 图片\A & $() ; report.mp4";
        for (mode, bare, with_path) in [
            (
                "--view-video",
                Launch::ViewVideo(Vec::new()),
                Launch::ViewVideo(vec![path.into()]),
            ),
            (
                "--view-image",
                Launch::ViewImage(None),
                Launch::ViewImage(Some(path.into())),
            ),
        ] {
            assert_eq!(parse(&args(&[mode])).unwrap(), Some(bare));
            let launch = parse(&args(&[mode, path])).unwrap().unwrap();
            assert_eq!(launch, with_path);
            let command = launch.worker_command(crate::brand::GPUI_EXE.into());
            assert_eq!(
                command.get_args().collect::<Vec<_>>(),
                [mode, path].map(std::ffi::OsStr::new)
            );
        }
    }

    #[test]
    fn viewer_launch_rejects_mixed_modes_and_pin_coordinates() {
        for mode in ["--view-video", "--view-image"] {
            for values in [
                vec![mode, ""],
                vec![mode, "a\0b"],
                vec![mode, "--capture"],
                vec!["--capture", mode, "input.mp4"],
                vec!["--settings", mode, "input.mp4"],
                vec![mode, "input.mp4", "--view-image"],
                vec![mode, "input.mp4", "--view-video"],
                vec![mode, "input.mp4", "--pin-file", "input.png"],
                vec![mode, "input.mp4", "--edit-file", "input.png"],
                vec![mode, "input.mp4", "--output", "output.mp4"],
                vec![mode, "input.mp4", "--at", "1,2"],
                vec![mode, "--at", "1,2"],
            ] {
                assert!(parse(&args(&values)).is_err(), "{values:?}");
            }
        }
        assert!(parse(&args(&["--view-image", "input.png", "extra.png"])).is_err());
    }

    #[test]
    fn viewer_launch_video_queue_keeps_order_duplicates_and_native_paths_with_a_limit() {
        let first = r"C:\测试 视频\A & $() ; clip.mp4";
        let second = r"D:\另一个目录\second.webm";
        let launch = parse(&args(&["--view-video", first, second, first]))
            .unwrap()
            .unwrap();
        assert_eq!(
            launch,
            Launch::ViewVideo(vec![first.into(), second.into(), first.into()])
        );
        assert_eq!(
            launch
                .worker_command(crate::brand::GPUI_EXE.into())
                .get_args()
                .collect::<Vec<_>>(),
            ["--view-video", first, second, first].map(std::ffi::OsStr::new)
        );
        let mut many = vec!["--view-video".to_owned()];
        many.extend(std::iter::repeat_n(
            first.to_owned(),
            crate::video_file_queue::MAX_VIDEO_FILES,
        ));
        assert!(parse(&many).is_ok());
        many.push(second.to_owned());
        assert!(parse(&many).is_err());
    }
}
