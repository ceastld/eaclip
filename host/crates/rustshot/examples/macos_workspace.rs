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

    let table = rustshot::macos_editor::sample_table_png();
    let rows = std::thread::spawn(move || rustshot::macos_editor::recognize_table(&table))
        .join()
        .expect("Table worker")
        .expect("Vision should recognize the synthetic table");
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert!(rows.iter().all(|row| row.len() == 2), "{rows:?}");
    assert_eq!(rows[0][0].trim().to_ascii_uppercase(), "SAMPLE");
    assert_eq!(rows[1][1].trim(), "4286");
    assert_eq!(rows[2][1].trim(), "7395");
    println!("Vision recovered three rows and two columns from the synthetic table");
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("The RustShot AppKit workspace check requires macOS");
    std::process::exit(1);
}
