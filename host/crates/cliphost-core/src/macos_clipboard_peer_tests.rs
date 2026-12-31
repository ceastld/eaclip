#[test]
fn macos_private_pasteboard_roundtrips_with_a_separate_appkit_process() {
    use std::process::Command;

    fn publish(items: Vec<Item>) -> Prepared {
        let mut prepared = isolated(items);
        prepared.version = prepared.publish(|| Ok(())).unwrap();
        prepared
    }

    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().canonicalize().unwrap();
    let exe = folder.join("appkit-peer");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/macos_clipboard_peer.m");
    let build = Command::new("/usr/bin/xcrun")
        .args(["clang", "-fobjc-arc", "-fblocks"])
        .arg(source)
        .args(["-framework", "AppKit", "-o"])
        .arg(&exe)
        .status()
        .unwrap();
    assert!(build.success(), "building AppKit peer failed: {build}");

    let mut text = record(ClipKind::HtmlClipItem, "EaClip 中文");
    text.html_data = Some("<b>EaClip</b> 中文".into());
    let rich = publish(records(&[text], false, false, false).unwrap());

    let pixels = image::RgbaImage::from_pixel(7, 5, image::Rgba([0, 0, 255, 255]));
    let mut output = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(pixels)
        .write_to(&mut output, image::ImageFormat::Png)
        .unwrap();
    let picture = publish(vec![image_bytes_item(output.into_inner(), false).unwrap()]);

    let mut selection = record(ClipKind::FileClipItem, "");
    for name in ["附件 #1%.txt", "第二 个.txt"] {
        let path = folder.join(name);
        std::fs::write(&path, b"fixture").unwrap();
        selection.file_paths.push(path.display().to_string());
    }
    let mut reversed = selection.file_paths.clone();
    reversed.reverse();
    let files = publish(records(&[selection], false, false, false).unwrap());
    let hidden = publish(vec![text_item(vec![("first".into(), None)])]);

    let read = |p: &Prepared, version| clipboard::read_peer_fixture(p.board.0, version, &folder);
    let mut peer = Command::new(exe);
    for p in [&rich, &picture, &files, &hidden] {
        assert_ne!(p.board.0, 0);
        assert_eq!(read(p, p.version).0, 0, "must ignore our own writes");
        peer.arg(p.board.0.to_string());
    }
    let status = peer.status().unwrap();
    assert!(status.success(), "AppKit peer failed: {status}");

    // The peer has exited. Its data must survive and a delayed write
    // based on the previous change count must leave it intact.
    assert_eq!(read(&rich, rich.version).0, -2);
    assert!(rich.write(None, || Ok(())).is_err());
    let latest = |p: &Prepared| {
        let version = p.board.version().unwrap();
        assert_ne!(version, p.version);
        read(p, version)
    };
    let text = latest(&rich).1.unwrap();
    assert_eq!(text.kind, ClipKind::HtmlClipItem);
    assert_eq!(text.body_text.as_deref(), Some("回传 🦀"));
    assert!(text.html_data.is_some());
    let image = latest(&picture).1.unwrap();
    assert_eq!(image.kind, ClipKind::ImageClipItem);
    let path = image.image_path.unwrap();
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(
        image::guess_format(&bytes).unwrap(),
        image::ImageFormat::Png
    );
    let decoded = image::load_from_memory(&bytes).unwrap().to_rgba8();
    assert_eq!(decoded.dimensions(), (7, 5));
    assert_eq!(decoded.get_pixel(2, 1).0, [0, 0, 255, 255]);
    let paths = latest(&files).1.unwrap();
    assert_eq!(paths.kind, ClipKind::FileClipItem);
    assert_eq!(paths.file_paths, reversed);
    assert_eq!(latest(&hidden).0, 0, "ignore concealed data");
}
