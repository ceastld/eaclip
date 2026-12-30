use std::{env, fmt::Write, fs, path::PathBuf};

#[path = "src/fa_vector_data.rs"]
mod fa_vector_data;

fn main() {
    #[cfg(target_os = "macos")]
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/macos_clipboard.m");
        println!("cargo:rerun-if-changed=src/macos_clipboard_write.m");
        println!("cargo:rerun-if-changed=src/macos_clipboard_target.m");
        println!("cargo:rerun-if-changed=src/macos_link.m");
        cc::Build::new()
            .files(["src/macos_clipboard.m", "src/macos_clipboard_write.m", "src/macos_clipboard_target.m"])
            .file("src/macos_link.m")
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .compile("eaclip_macos_clipboard");
        for framework in ["AppKit", "Foundation", "ImageIO", "CoreGraphics", "ApplicationServices"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
        println!("cargo:rustc-link-lib=objc");
    }
    println!("cargo:rerun-if-changed=src/fa_vector_data.rs");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut icons = fa_vector_data::ICONS.iter().collect::<Vec<_>>();
    icons.sort_by_cached_key(|e| e.icon.to_ascii_lowercase());
    assert!(icons
        .windows(2)
        .all(|w| !w[0].icon.eq_ignore_ascii_case(w[1].icon)));

    // 按名称分块，让首次查图标只解压命中的一小段。原表只编入构建脚本和测试。
    let blocks = icons.chunks(64);
    let mut index = format!(
        "const ICON_COUNT: usize = {};\nstatic BLOCKS: [Block; {}] = [\n",
        icons.len(),
        blocks.len()
    );
    for (id, group) in blocks.enumerate() {
        let rows = group
            .iter()
            .map(|e| {
                serde_json::json!({
                    "icon": e.icon, "style": e.style, "path": e.path,
                    "width": e.width, "height": e.height,
                })
            })
            .collect::<Vec<_>>();
        let json = serde_json::to_vec(&rows).unwrap();
        let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&json, 9);
        let name = format!("icons-{id}.z");
        fs::write(out.join(&name), compressed).unwrap();
        let last = group.last().unwrap().icon.to_ascii_lowercase();
        writeln!(
            index,
            r#"Block {{
            last: {last:?}, len: {}, entries: OnceLock::new(),
            data: include_bytes!(concat!(env!("OUT_DIR"), "/{name}")),
        }},"#,
            json.len()
        )
        .unwrap();
    }
    index.push_str("];\n");
    fs::write(out.join("icon_blocks.rs"), index).unwrap();
}
