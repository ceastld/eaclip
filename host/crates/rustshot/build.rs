fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let mut build = cc::Build::new();
        for source in [
            "src/macos_capture.m",
            "src/macos_editor.m",
            "src/macos_pin.m",
            "src/macos_record.m",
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
