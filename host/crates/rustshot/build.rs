fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let mut build = cc::Build::new();
        println!("cargo:rerun-if-changed=src/macos_display_filter.h");
        println!("cargo:rerun-if-changed=src/macos_scroll_trim.h");
        println!("cargo:rerun-if-changed=src/macos_editor_wheel.h");
        println!("cargo:rerun-if-changed=src/macos_editor_parameter.h");
        println!("cargo:rerun-if-changed=src/macos_editor_typography.h");
        println!("cargo:rerun-if-changed=src/macos_editor_smooth.h");
        println!("cargo:rerun-if-changed=src/macos_editor_blend.h");
        println!("cargo:rerun-if-changed=src/macos_language.h");
        println!("cargo:rerun-if-changed=src/macos_record_overlay.h");
        println!("cargo:rerun-if-changed=src/macos_record_store.h");
        println!("cargo:rerun-if-changed=src/macos_record_sync_test.h");
        println!("cargo:rerun-if-changed=src/macos_local_file.h");
        println!("cargo:rerun-if-changed=src/macos_gallery_gif.h");
        println!("cargo:rerun-if-changed=src/macos_movie_subtitles.h");
        println!("cargo:rerun-if-changed=src/macos_movie_controls.h");
        println!("cargo:rerun-if-changed=src/macos_movie_preview_smoke.h");
        println!("cargo:rerun-if-changed=src/macos_gallery_search.h");
        println!("cargo:rerun-if-changed=src/macos_gallery_embedded.h");
        println!("cargo:rerun-if-changed=src/macos_quick_save.h");
        println!("cargo:rerun-if-changed=src/macos_pin_ocr.h");
        println!("cargo:rerun-if-changed=src/macos_pin_direct.h");
        println!("cargo:rerun-if-changed=src/macos_pin_find.h");
    println!("cargo:rerun-if-changed=src/macos_pin_loupe.h");
        println!("cargo:rerun-if-changed=src/macos_pin_manager.h");
        println!("cargo:rerun-if-changed=src/macos_pin_embedded.h");
        println!("cargo:rerun-if-changed=src/macos_pin_document.h");
        println!("cargo:rerun-if-changed=src/macos_pin_scan.h");
        println!("cargo:rerun-if-changed=src/macos_pin_session.h");
        println!("cargo:rerun-if-changed=src/macos_pin_resume.h");
        println!("cargo:rerun-if-changed=src/macos_table.h");
        println!("cargo:rerun-if-changed=src/macos_editor_recognition_actions.h");
        println!("cargo:rerun-if-changed=src/macos_image_adjust.h");
    println!("cargo:rerun-if-changed=src/macos_image_tools_collage.h");
        println!("cargo:rerun-if-changed=src/macos_watermark.h");
        println!("cargo:rerun-if-changed=src/macos_selection.h");
        println!("cargo:rerun-if-changed=src/macos_editor_arrow.h");
        println!("cargo:rerun-if-changed=src/macos_editor_colour.h");
        println!("cargo:rerun-if-changed=src/macos_editor_loupe.h");
        println!("cargo:rerun-if-changed=src/macos_editor_corners.h");
        println!("cargo:rerun-if-changed=src/macos_editor_corners_smoke.h");
        println!("cargo:rerun-if-changed=src/macos_editor_presets.h");
        println!("cargo:rerun-if-changed=src/macos_editor_preset_store.h");
        println!("cargo:rerun-if-changed=src/macos_editor_finish.h");
        println!("cargo:rerun-if-changed=src/macos_editor_find.h");
        println!("cargo:rerun-if-changed=src/macos_editor_ocr_filter.h");
        println!("cargo:rerun-if-changed=src/macos_editor_ocr_filter_smoke.h");
        println!("cargo:rerun-if-changed=src/macos_editor_document.h");
        println!("cargo:rerun-if-changed=src/macos_editor_groups.h");
        println!("cargo:rerun-if-changed=src/macos_editor_text_style.h");
        println!("cargo:rerun-if-changed=src/macos_editor_text_selection.h");
        println!("cargo:rerun-if-changed=src/macos_editor_resize.h");
        println!("cargo:rerun-if-changed=src/macos_editor_smart.h");
        println!("cargo:rerun-if-changed=src/macos_editor_eraser.h");
        println!("cargo:rerun-if-changed=src/macos_editor_vertices.h");
        println!("cargo:rerun-if-changed=src/macos_editor_vertices_smoke.h");
        println!("cargo:rerun-if-changed=src/macos_editor_lasso.h");
        println!("cargo:rerun-if-changed=src/macos_editor_toolbar.h");
        println!("cargo:rerun-if-changed=src/macos_editor_strip.h");
        println!("cargo:rerun-if-changed=src/macos_editor_capture_bar.h");
        println!("cargo:rerun-if-changed=src/macos_editor_image_bar.h");
        if std::env::var_os("CARGO_FEATURE_SMOKE_TESTS").is_some() {
            build.define("RUSTSHOT_SMOKE", None);
            for header in ["frames.h", "editor.h", "compare.h", "pins.h", "save.h"] {
                println!("cargo:rerun-if-changed=../../scripts/macos_demo/{header}");
            }
        }
        for source in [
            "src/macos_capture.m",
            "src/macos_editor.m",
            "src/macos_watermark.m",
            "src/macos_selection_size.m",
            "src/macos_multiscreen.m",
            "src/macos_gallery.m",
            "src/macos_gallery_gif.m",
            "src/macos_quick_save.m",
            "src/macos_pin.m",
            "src/macos_pin_ocr.m",
            "src/macos_record.m",
            "src/macos_record_overlay.m",
            "src/macos_scroll.m",
            "src/macos_image_tools.m",
            "src/macos_image_adjust.m",
            "src/macos_image_inspect.m",
            "src/macos_image_batch.m",
            "src/macos_table_preview.m",
        ] {
            println!("cargo:rerun-if-changed={source}");
            build.file(source);
        }
        build
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .compile("rustshot_macos_capture");
        for framework in [
            "AppKit",
            "Foundation",
            "CoreFoundation",
            "CoreGraphics",
            "CoreText",
            "ImageIO",
            "ScreenCaptureKit",
            "Vision",
            "UniformTypeIdentifiers",
            "QuartzCore",
            "AVFoundation",
            "CoreMedia",
            "CoreVideo",
        ] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
        println!("cargo:rustc-link-lib=objc");
    }
}
