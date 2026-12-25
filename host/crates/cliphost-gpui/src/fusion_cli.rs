// RaiShot 1da9dab, MIT. 只调整入口名，子命令沿用原参数。
pub(super) fn run() {
    if let Err(error) = rustshot::cli::run() {
        eprintln!("{}：{error}", rustshot::brand::NAME);
        std::process::exit(1);
    }
}
