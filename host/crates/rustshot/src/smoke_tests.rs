//! 开发版和显式验收构建共用同一组开关。入口和界面回调都需要编译期常量，
//! 否则即使命令行拒绝了请求，普通窗口仍会把验收回调链接进发布程序。
pub const ENABLED: bool = cfg!(any(debug_assertions, feature = "smoke-tests"));

pub fn is_switch(arg: &str) -> bool {
    matches!(arg, "--smoke" | "--startup-probe" | "--long-clip-preview")
        || (arg.starts_with("--") && arg.ends_with("-smoke"))
}

pub fn check(args: &[String]) -> Result<(), &'static str> {
    if !ENABLED && args.iter().any(|arg| is_switch(arg)) {
        return Err("此构建不含冒烟测试，请使用开发版或启用 smoke-tests 功能");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_switches_do_not_fall_through_to_capture() {
        for arg in [
            "--smoke",
            "--ui-smoke",
            "--pin-smoke",
            "--long-browser-native-stress-smoke",
            "--startup-probe",
            "--long-clip-preview",
        ] {
            assert!(is_switch(arg));
            assert_eq!(check(&["--fullscreen".into(), arg.into()]).is_ok(), ENABLED);
        }
        for arg in [
            "--capture",
            "--capture-standby",
            "--pin-file",
            "photo-smoke",
            "--self-test",
            "--ocr-file",
        ] {
            assert!(!is_switch(arg));
            assert!(check(&[arg.into()]).is_ok());
        }
    }
}
