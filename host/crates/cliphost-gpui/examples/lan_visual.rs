//! Isolated, offline rendering of the production LAN management page.
//! 在 host/ 下运行 `cargo run -p cliphost-gpui --example lan_visual -- --help` 查看参数。

#[cfg(not(all(windows, debug_assertions)))]
fn main() {
    eprintln!("lan_visual requires a Windows Debug build");
    std::process::exit(2);
}

#[cfg(all(windows, debug_assertions))]
fn main() -> anyhow::Result<()> {
    cliphost_gpui::management::lan_fixture::run(std::env::args().skip(1))
}
