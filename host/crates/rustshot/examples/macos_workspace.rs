//! AppKit tests run on the main thread, outside the threaded Rust test harness.
#[cfg(target_os = "macos")]
fn check_languages() {
    use rustshot::i18n::{self, Language, LanguageMode};

    type Switch = extern "C" fn(bool) -> bool;
    unsafe extern "C" {
        fn rustshot_gallery_language_smoke(choose: Switch) -> i32;
        fn rustshot_table_markdown_smoke(choose: Switch) -> i32;
        fn rustshot_pin_language_smoke(choose: Switch) -> i32;
        fn rustshot_quick_save_language_smoke(choose: Switch) -> i32;
    }

    extern "C" fn choose(chinese: bool) -> bool {
        i18n::apply(if chinese {
            LanguageMode::Chinese
        } else {
            LanguageMode::English
        });
        i18n::current() == Language::Chinese
    }

    let original = i18n::current() == Language::Chinese;
    let qa = std::env::var("RUSTSHOT_LANGUAGE").unwrap_or_default();
    let forced = match qa.trim().to_ascii_lowercase().as_str() {
        "zh" | "zh-cn" | "chinese" => Some(true),
        "en" | "en-us" | "english" => Some(false),
        "system" => Some(original),
        _ => None,
    };
    for chinese in [true, false, true] {
        assert_eq!(choose(chinese), forced.unwrap_or(chinese));
    }
    let checks = unsafe {
        [
            ("table preview", rustshot_table_markdown_smoke(choose)),
            ("gallery language", rustshot_gallery_language_smoke(choose)),
            ("pin language", rustshot_pin_language_smoke(choose)),
            (
                "quick save language",
                rustshot_quick_save_language_smoke(choose),
            ),
        ]
    };
    assert_eq!(choose(original), original);
    for (name, code) in checks {
        if code != 0 {
            eprintln!("::error::Offscreen {name} check failed with code {code}");
        }
    }
    assert!(checks.iter().all(|(_, code)| *code == 0), "{checks:?}");
    println!("RustShot language checks passed for the gallery, pins and Quick Save drafts");
}

#[cfg(target_os = "macos")]
fn main() {
    unsafe extern "C" {
        fn rustshot_movie_countdown_smoke() -> i32;
        fn rustshot_favorite_region_check() -> i32;
        fn rustshot_inspect_controls_smoke() -> i32;
        fn rustshot_batch_naming_controls_smoke() -> i32;
        fn rustshot_read_only_video_smoke() -> i32;
        fn rustshot_movie_playback_smoke() -> i32;
        fn rustshot_editor_demo() -> i32;
        fn rustshot_compare_demo() -> i32;
        fn rustshot_pins_demo() -> i32;
        fn rustshot_save_demo() -> i32;
    }
    if std::env::var_os("EACLIP_DEMO_FRAMES").is_some() {
        rustshot::i18n::apply(rustshot::i18n::LanguageMode::Chinese);
        let editor = unsafe { rustshot_editor_demo() };
        let compare = unsafe { rustshot_compare_demo() };
        let pins = unsafe { rustshot_pins_demo() };
        let save = unsafe { rustshot_save_demo() };
        assert_eq!(
            (editor, compare, pins, save),
            (0, 0, 0, 0),
            "editor, comparison, pins and save settings recording"
        );
        return;
    }
    // Collect independent diagnostics on the AppKit thread. A canvas error
    // must not mask a failure in another tool or starve the Vision index test.
    let checks = [
        (
            "capture switch",
            rustshot::macos_capture::check_offscreen_capture_switch(),
        ),
        ("canvas", rustshot::macos_editor::check_offscreen_canvas()),
        ("favorite selection", unsafe { rustshot_favorite_region_check() }),
        ("pins", rustshot::macos_pin::check_offscreen_pin_shortcuts()),
        ("comparison", unsafe { rustshot_inspect_controls_smoke() }),
        ("batch naming", unsafe { rustshot_batch_naming_controls_smoke() }),
        ("read-only video", unsafe { rustshot_read_only_video_smoke() }),
        ("movie playback", unsafe { rustshot_movie_playback_smoke() }),
        ("countdown", unsafe { rustshot_movie_countdown_smoke() }),
    ];
    for (name, code) in checks {
        if code != 0 {
            eprintln!("::error::Offscreen {name} check failed with code {code}");
        }
    }
    if let Some(file) = std::env::args_os().nth(1) {
        use std::io::Write;
        let list = rustshot::macos_editor::sample_text_png(true);
        std::fs::File::create_new(file)
            .expect("new fixture file")
            .write_all(&list)
            .unwrap();
    }
    assert!(checks.iter().all(|(_, code)| *code == 0), "{checks:?}");
    println!("Capture switch rejected hidden pins and pending work and allowed idle shutdown");
    println!("Offscreen image comparison controls and swap passed");
    println!("Batch output names followed format, dimensions and naming controls.");
    println!("Read-only image and video previews kept navigation and blocked output tools");
    println!("Offscreen recording countdown, cancellation and resume passed");
    println!("Image pin adjustments, OCR find and highlight checks passed");
    println!("Offscreen RustShot canvas, spotlight, magnifier, pin shortcuts, undo, redo and PNG export passed");
    check_languages();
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
