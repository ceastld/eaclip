//! AppKit tests run on the main thread, outside the threaded Rust test harness.
#[cfg(target_os = "macos")]
fn main() {
    assert_eq!(rustshot::macos_editor::check_offscreen_canvas(), 0);
    println!("Offscreen RustShot canvas, toolbar, undo, redo and PNG export passed");
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("The RustShot AppKit workspace check requires macOS");
    std::process::exit(1);
}
