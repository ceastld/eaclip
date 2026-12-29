//! AppKit tests run on the main thread, outside the threaded Rust test harness.
#[cfg(target_os = "macos")]
fn main() {
    assert_eq!(rustshot::macos_editor::check_offscreen_canvas(), 0);
    assert_eq!(rustshot::macos_pin::check_offscreen_pin_shortcuts(), 0);
    println!("Offscreen RustShot canvas, spotlight, magnifier, pin shortcuts, undo, redo and PNG export passed");
    if let Some(file) = std::env::args_os().nth(1) {
        use std::io::Write;
        let list = rustshot::macos_editor::sample_text_png(true);
        std::fs::File::create_new(file)
            .expect("new fixture file")
            .write_all(&list)
            .unwrap();
    }
    let sample = rustshot::macos_editor::sample_text_png(false);
    let text = std::thread::spawn(move || {
        let text = rustshot::macos_editor::recognize_text(&sample)?;
        let indexed = rustshot::macos_editor::recognize_for_index(&sample);
        assert_eq!(indexed.as_deref(), Some(text.as_str()));
        Ok::<_, String>(text)
    })
    .join()
    .expect("OCR worker")
    .expect("Vision should recognize the synthetic image");
    assert!(
        text.contains("4286") && text.to_ascii_uppercase().contains("SAMPLE"),
        "{text}"
    );
    println!("Vision read the text drawn by the RustShot annotation renderer");
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("The RustShot AppKit workspace check requires macOS");
    std::process::exit(1);
}
