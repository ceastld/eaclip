//! 在 Clip 单实例和数据初始化之前分派。工作进程绝不加载 Clip 数据或注册热键。
use cliphost_core::fusion;
use std::process::{Command, ExitCode};

pub(super) fn dispatch() -> Option<ExitCode> {
    let mut args = std::env::args_os().skip(1);
    let arg = args.next()?;
    if arg == "--fusion-check" {
        return Some(if args.next().is_none() && check().is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        });
    }
    // 剪贴板图片识别沿用管道上的 Windows OCR 文件协议，失败只回非零退出码。
    if arg == "--ocr-file" {
        let Some(file) = args.next() else {
            return Some(ExitCode::FAILURE);
        };
        let valid = std::path::Path::new(&file).is_absolute()
            && file.to_str().is_some()
            && args.eq(["--ocr-provider", "windows"].map(std::ffi::OsString::from));
        return Some(if valid && rustshot::cli::run().is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        });
    }
    if arg != fusion::WORKER_ARG {
        return None;
    }
    let args: Result<Vec<_>, _> = args.map(|s| s.into_string()).collect();
    let Ok(args) = args else {
        return Some(ExitCode::FAILURE);
    };
    let result = fusion::wait_until_hidden()
        .map_err(Box::<dyn std::error::Error>::from)
        .and_then(|_| rustshot::embedded::run(&args));
    Some(match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("RaiShot: {err}");
            if args != ["--check"] {
                rustshot::report_error(&err.to_string());
            }
            ExitCode::FAILURE
        }
    })
}

fn check() -> Result<(), Box<dyn std::error::Error>> {
    if rustshot::embedded::WORKER_ARG != fusion::WORKER_ARG {
        return Err("截图工作进程协议不匹配".into());
    }
    let status = Command::new(std::env::current_exe()?)
        .args([fusion::WORKER_ARG, "--check"])
        .status()?;
    if !status.success() {
        return Err("截图工作进程自检失败".into());
    }
    Ok(())
}
