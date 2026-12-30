// Shared with the private-board fixtures in macos_clipboard_write.rs.
fn mixed_png(red: u8, blue: u8) -> Vec<u8> {
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, 2, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .add_text_chunk("Comment".into(), "sensitive-metadata".into())
            .unwrap();
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[red, 0, blue, 255, 10, 33, 99, 0])
            .unwrap();
    }
    assert!(png.windows(18).any(|part| part == b"sensitive-metadata"));
    png
}

fn mixed_photo(name: &str) -> ClipRecord {
    let mut row = record(ClipKind::ImageClipItem, "hidden OCR");
    row.image_path = Some(name.to_owned());
    row
}

fn ordered_html(items: &[Item]) -> &str {
    let (_, bytes) = items[0].iter().find(|(kind, _)| *kind == HTML).unwrap();
    std::str::from_utf8(bytes).unwrap()
}

fn mixed_tokens(html: &str) -> Vec<String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    html.strip_prefix("<meta charset=\"utf-8\"><div>")
        .unwrap()
        .strip_suffix("</div>")
        .unwrap()
        .split("<br>")
        .map(|part| {
            if let Some(payload) = part.strip_prefix("<img alt=\"\" src=\"data:image/png;base64,") {
                let png = STANDARD
                    .decode(payload.strip_suffix("\">").unwrap())
                    .unwrap();
                assert!(!png.windows(18).any(|p| p == b"sensitive-metadata"));
                let pixels = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
                    .unwrap()
                    .into_rgba8();
                assert_eq!(pixels.dimensions(), (2, 1));
                assert_eq!(pixels.get_pixel(1, 0).0, [0; 4]);
                match pixels.get_pixel(0, 0).0 {
                    [255, 0, 0, 255] => "red".to_owned(),
                    [0, 0, 255, 255] => "blue".to_owned(),
                    other => panic!("unexpected pixel {other:?}"),
                }
            } else {
                part.strip_prefix("<span style=\"white-space:pre-wrap\">")
                    .unwrap()
                    .strip_suffix("</span>")
                    .unwrap()
                    .to_owned()
            }
        })
        .collect()
}

#[test]
fn macos_mixed_private_board_keeps_text_red_text_blue_text_and_native_items() {
    let root = tempfile::tempdir().unwrap();
    // macOS may place TMPDIR under /var, an alias of /private/var. Resolve
    // only the fixture directory before constructing the history paths.
    let folder = root.path().canonicalize().unwrap();
    let red_path = folder.join("private-red.png");
    let blue_path = folder.join("private-blue.png");
    let red = mixed_png(255, 0);
    let blue = mixed_png(0, 255);
    std::fs::write(&red_path, &red).unwrap();
    std::fs::write(&blue_path, &blue).unwrap();
    let rows = [
        record(ClipKind::TextClipItem, "甲"),
        mixed_photo(red_path.to_str().unwrap()),
        record(ClipKind::TextClipItem, "乙"),
        mixed_photo(blue_path.to_str().unwrap()),
        record(ClipKind::TextClipItem, "丙"),
    ];
    let prepared = prepare_on_board(Board::new(), || records(&rows, false, false, false))
        .unwrap()
        .macos
        .unwrap();
    assert_ne!(prepared.board.0, 0);
    assert_eq!(prepared.items.len(), 3);
    let html = ordered_html(&prepared.items);
    assert_eq!(mixed_tokens(html), ["甲", "red", "乙", "blue", "丙"]);
    assert!(!html.contains("private-") && !html.contains("hidden OCR"));
    prepared.write(None, || Ok(())).unwrap();
    expect(&prepared, 0, HTML, html.as_bytes());
    expect(&prepared, 0, TEXT, "甲\r\n乙\r\n丙".as_bytes());
    expect(&prepared, 0, RTF, &[]);
    expect(&prepared, 0, c"cc.alinko.eaclip.internal", b"1");
    expect(&prepared, 1, PNG, &red);
    expect(&prepared, 2, PNG, &blue);
    for index in 0..3 {
        expect(&prepared, index, FILE, &[]);
    }
}

#[test]
fn macos_mixed_refuses_linked_images_before_publishing() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().canonicalize().unwrap();
    let image = folder.join("original.png");
    let link = folder.join("linked.png");
    std::fs::write(&image, mixed_png(255, 0)).unwrap();
    std::os::unix::fs::symlink(&image, &link).unwrap();
    let rows = [
        record(ClipKind::TextClipItem, "caption"),
        mixed_photo(link.to_str().unwrap()),
    ];
    assert_eq!(
        record_items(&rows, false, false, false, None).unwrap_err(),
        "resource_link_refused"
    );
}

#[test]
fn macos_mixed_private_board_pinned_image_first_repeats_and_stale_paste() {
    let red = mixed_png(255, 0);
    let blue = mixed_png(0, 255);
    let rows = [
        mixed_photo("blue"),
        record(ClipKind::TextClipItem, "丙"),
        mixed_photo("red"),
        record(ClipKind::TextClipItem, "乙"),
        mixed_photo("blue"),
        record(ClipKind::TextClipItem, "甲"),
    ];
    let reads = std::cell::Cell::new(0);
    let (payload, version) = prepare_pinned_records(&rows, &Default::default(), &|row| {
        reads.set(reads.get() + 1);
        Ok(match row.image_path.as_deref() {
            Some("blue") => blue.clone(),
            Some("red") => red.clone(),
            _ => panic!("unexpected image"),
        })
    })
    .unwrap();
    let prepared = payload.macos.unwrap();
    assert_eq!(reads.get(), 3);
    assert_eq!(prepared.items.len(), 4);
    assert_eq!(prepared.items[0][0].0, PNG);
    let html = ordered_html(&prepared.items);
    assert_eq!(
        mixed_tokens(html),
        ["blue", "丙", "red", "乙", "blue", "甲"]
    );
    assert!(prepared
        .write_queue(version + (1i64 << 32), || panic!())
        .is_err());
    assert!(prepared
        .write_queue(version, || Err("retired".into()))
        .is_err());
    assert_eq!(prepared.board.version().unwrap(), version);
    prepared.write_queue(version, || Ok(())).unwrap();
    expect(&prepared, 0, PNG, &blue);
    expect(&prepared, 0, HTML, html.as_bytes());
    expect(&prepared, 0, c"cc.alinko.eaclip.internal", b"1");
    expect(&prepared, 1, TEXT, "丙\r\n乙\r\n甲".as_bytes());
    expect(&prepared, 2, PNG, &red);
    expect(&prepared, 3, PNG, &blue);
    let published = prepared.board.version().unwrap();
    assert!(prepared.write_queue(version, || Ok(())).is_err());
    assert_eq!(prepared.board.version().unwrap(), published);
    expect(&prepared, 0, HTML, html.as_bytes());
}

#[test]
fn macos_mixed_escapes_visible_text_and_drops_hidden_links_and_source_metadata() {
    let visible = "  <img> & '\" 🦀\r\nnext\rlast\n";
    let mut rich = record(ClipKind::HtmlClipItem, "visible");
    rich.html_data = Some(cf_html::build_clipboard_html(
        "<a href=\"https://hidden.invalid\">visible</a><img src=\"file:///private/photo\">",
        Some("https://source.invalid/"),
    ));
    let rows = [
        record(ClipKind::TextClipItem, visible),
        mixed_photo("/private/photo"),
        rich,
    ];
    let read = |_: &ClipRecord| Ok(mixed_png(255, 0));
    let items = record_items(&rows, false, false, false, Some(&read)).unwrap();
    let html = ordered_html(&items);
    assert!(html.contains("  &lt;img&gt; &amp; &#39;&quot; 🦀<br>next<br>last<br>"));
    assert!(html.contains(">visible</span>"));
    assert_eq!(html.matches("<img ").count(), 1);
    for forbidden in [
        "href=",
        "https:",
        "file:",
        "/private/",
        "SourceURL",
        "hidden OCR",
    ] {
        assert!(!html.contains(forbidden));
    }
    assert_eq!(items[0].len(), 2);
    assert_eq!(items[0][1].1, format!("{visible}\r\nvisible").as_bytes());
    let plain = record_items(&rows, true, false, false, Some(&read)).unwrap();
    assert_eq!(plain[0], items[0][1..]);
    assert_eq!(plain[1], items[1]);
    assert_eq!(
        record_items(&rows[..1], false, false, false, Some(&read)).unwrap()[0],
        vec![(TEXT, visible.as_bytes().to_vec())]
    );
    assert_eq!(
        record_items(&rows[1..2], false, false, false, Some(&read)).unwrap()[0],
        items[1]
    );
}

#[test]
fn macos_mixed_over_budget_and_animation_keep_complete_native_items_only() {
    let large = "&".repeat(clipboard::macos_rich::MAX_RICH_BYTES / 5 + 1);
    let mut row = record(ClipKind::HtmlClipItem, &large);
    row.html_data = Some("<img src=\"https://hidden.invalid/\">".into());
    let photo = mixed_photo("image");
    let red = mixed_png(255, 0);
    let items = record_items(
        &[photo.clone(), row],
        false,
        false,
        false,
        Some(&|_| Ok(red.clone())),
    )
    .unwrap();
    assert_eq!(
        items,
        vec![vec![(PNG, red)], vec![(TEXT, large.into_bytes())]]
    );
    let mut gif = Vec::new();
    {
        let mut encoder = image::codecs::gif::GifEncoder::new(&mut gif);
        for red in [0, 255] {
            encoder
                .encode_frame(image::Frame::new(image::RgbaImage::from_pixel(
                    2,
                    2,
                    image::Rgba([red, 0, 0, 255]),
                )))
                .unwrap();
        }
    }
    let rows = [record(ClipKind::TextClipItem, "caption"), photo];
    let items = record_items(&rows, false, false, false, Some(&|_| Ok(gif.clone()))).unwrap();
    assert_eq!(
        items,
        vec![vec![(TEXT, b"caption".to_vec())], vec![(GIF, gif)]]
    );
}

#[test]
fn macos_mixed_corrupt_missing_and_unprojected_sources_fail_before_publish() {
    let mut rows = [
        record(ClipKind::TextClipItem, "one"),
        mixed_photo("missing"),
    ];
    let options = crate::paste::PasteOptions::default();
    assert!(prepare_pinned_records(&rows, &options, &|_| Err("retired".into())).is_err());
    let mut invalid = mixed_png(255, 0);
    invalid.pop();
    assert!(prepare_pinned_records(&rows, &options, &|_| Ok(invalid.clone())).is_err());
    rows[0].storage_revision = Some("core2:unprojected".into());
    assert!(prepare_pinned_records(&rows, &options, &|_| panic!("must not read")).is_err());
}
