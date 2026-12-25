// RaiShot 1da9dab, MIT. 只调整入口名，子命令沿用原参数。

pub(super) fn run() {
    if std::env::args().skip(1).eq(["--exit"]) {
        std::process::exit(rustshot::exit_resident());
    }
    rustshot::finish_launch_feedback();
    rustshot::run_gui();
}
