use super::*;

fn row(name: &str, owner: Option<&FavorRecord>) -> FavorRecord {
    let mut row = FavorRecord::from_clip(
        &ClipRecord::new_text(name, "not-exported.app"),
        owner.map(|r| r.id.clone()),
    );
    row.name = name.to_owned();
    row
}

fn folder(name: &str) -> FavorRecord {
    let mut folder = row(name, None);
    folder.is_folder = true;
    folder.kind = ClipKind::FavoriteClipItem;
    folder
}

fn html_row(body: &str, html: &str) -> FavorRecord {
    let mut item = row(body, None);
    item.kind = ClipKind::HtmlClipItem;
    item.html_data = Some(html.to_owned());
    item
}

#[test]
fn macos_transfer_rich_formats_preserve_shared_edges_web_links_and_cf_html() {
    let source = "https://example.org/doc";
    let fragment = r#"<table><tr><th>项目</th><td style="font-weight:bold;color:rgb(1, 2, 3)">报表</td></tr></table><p><a href="https://example.org/a?a=1&amp;b=2">说明 &amp; 详情</a></p>"#;
    let raw = crate::cf_html::build_clipboard_html(fragment, Some(source));
    let rich = html_row("项目\t报表\n说明 & 详情", &raw);
    let mut link = row("https://example.org/剪贴板", None);
    link.kind = ClipKind::LinkClipItem;
    let mut a = folder("A");
    let mut b = folder("B");
    a.children = vec![rich.id.clone(), link.id.clone()];
    b.children = vec![rich.id.clone()];
    let (package, skipped) =
        Package::collect(&[a, b, rich, link], &[], |_| unreachable!()).unwrap();
    assert_eq!(
        (package.formats(), package.flattened, skipped),
        ((1, 1), 0, 0)
    );
    let encoded = package.encode().unwrap();
    assert!(encoded.starts_with(MAGIC_RICH));
    assert!(!String::from_utf8_lossy(&encoded).contains("StartFragment:"));
    let package = Package::decode(&encoded).unwrap();
    assert_eq!(package.formats(), (1, 1));
    let rows = package.materialize(|_| unreachable!()).unwrap();
    assert_eq!(rows[1].children[0], rows[3].id);
    assert_eq!(rows[2].children[0], rows[3].id);
    assert_eq!(rows[3].kind, ClipKind::HtmlClipItem);
    assert_eq!(
        rows[3].body_text.as_deref(),
        Some("项目\t报表\n说明 & 详情")
    );
    assert_eq!(rows[3].html_source_url.as_deref(), Some(source));
    assert_eq!(rows[3].html_data.as_deref(), Some(raw.as_str()));
    assert_eq!(rows[4].kind, ClipKind::LinkClipItem);
    assert_eq!(
        rows[4].body_text.as_deref(),
        Some("https://example.org/剪贴板")
    );
    assert!(rows
        .iter()
        .all(|r| r.source_clip_id.is_none() && r.execute_param.is_empty()));
}

#[test]
fn macos_transfer_unsafe_or_oversized_formatting_downgrades_to_v1_text() {
    let mut items = vec![
        html_row("plain", "<img src='file:///private/x'>plain"),
        html_row("plain", "<script>bad()</script>plain"),
        html_row("plain", "<p onclick='bad()'>plain</p>"),
        html_row("plain", "<b>different text</b>"),
        html_row(
            "plain",
            "<a href='https://example.org/?token=demo'>plain</a>",
        ),
        html_row("plain", &"x".repeat(MAX_LINE + 1)),
        html_row(
            "plain",
            &format!("<b title='{}'>plain</b>", "\"".repeat(MAX_LINE / 2)),
        ),
    ];
    let mut source = html_row("plain", "<b>plain</b>");
    source.html_source_url = Some("file:///private/x".into());
    items.push(source);
    let mut link = row("https://user:demo@example.org", None);
    link.kind = ClipKind::LinkClipItem;
    items.push(link);
    let (package, skipped) = Package::collect(&items, &[], |_| unreachable!()).unwrap();
    assert_eq!((package.flattened, skipped), (items.len(), 0));
    let bytes = package.encode().unwrap();
    assert!(bytes.starts_with(MAGIC));
    assert!(!String::from_utf8_lossy(&bytes).contains("private/x"));
    let rows = Package::decode(&bytes)
        .unwrap()
        .materialize(|_| unreachable!())
        .unwrap();
    for (saved, original) in rows[1..].iter().zip(&items) {
        assert_eq!(saved.kind, ClipKind::TextClipItem);
        assert_eq!(saved.body_text, original.body_text);
        assert!(saved.html_data.is_none() && saved.html_source_url.is_none());
    }
}

#[test]
fn macos_transfer_rejects_forged_rich_archives_even_with_valid_checksum() {
    fn sealed(magic: &[u8], content: serde_json::Value) -> Vec<u8> {
        let mut bytes = magic.to_vec();
        let mut root = Entry::folder(String::new());
        root.append(1).unwrap();
        serde_json::to_writer(&mut bytes, &root).unwrap();
        bytes.push(b'\n');
        serde_json::to_writer(&mut bytes, &json!({"name":"x","owner":0,"content":content}))
            .unwrap();
        bytes.push(b'\n');
        bytes.extend_from_slice(sha256_hex(&bytes).as_bytes());
        bytes
    }
    let safe = json!({"html":{"body":"ok","fragment":"<b>ok</b>"}});
    assert!(Package::decode(&sealed(MAGIC_RICH, safe.clone())).is_ok());
    assert!(Package::decode(&sealed(MAGIC, safe)).is_err());
    assert!(Package::decode(&sealed(MAGIC_RICH, json!({"text":"ok"}))).is_err());
    for fragment in [
        "<svg><title>ok</title></svg>",
        "<a href='javascript&#58;bad()'>ok</a>",
        "<a href='https://user:demo@example.org'>ok</a>",
        "<a href='//example.org/'>ok</a>",
        "<img src='https://example.org/a.png'>ok",
        "<img src='data:image/png;base64,TQ=='>ok",
        "<p style='background-image:url(file:///private/x)'>ok</p>",
        "<p style='background:image(\"https://example.org/a\")'>ok</p>",
        "<p style='font-size:1px' onload='bad()'>ok</p>",
        "<p data-src='file:///private/x'>ok</p>",
        "<!--StartFragment--><b>ok</b><!--EndFragment-->",
        "<b>other</b>",
        "<b>ok</i>",
        "Version:0.9\n<b>ok</b>",
    ] {
        let archive = sealed(
            MAGIC_RICH,
            json!({"html":{"body":"ok","fragment":fragment}}),
        );
        assert!(Package::decode(&archive).is_err(), "{fragment}");
    }
    for content in [
        json!({"link":"file:///private/x"}),
        json!({"link":"https://example.org/?token=demo"}),
        json!({"link":"https://example.org/ extra"}),
        json!({"html":{"body":"ok","fragment":"<b>ok</b>","source":"file:///private/x"}}),
        json!({"html":{"body":"ok","fragment":"<b>ok</b>","command":"run"}}),
    ] {
        assert!(Package::decode(&sealed(MAGIC_RICH, content)).is_err());
    }
}

fn png() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        2,
        2,
        image::Rgba([5, 10, 20, 55]),
    ))
    .write_to(&mut out, image::ImageFormat::Png)
    .unwrap();
    out.into_inner()
}

#[test]
fn macos_selected_export_keeps_only_descendants_and_internal_shared_edges() {
    let mut parent = folder("outside owner");
    let mut sub = folder("selected");
    sub.parent_id = Some(parent.id.clone());
    let mut nested = folder("nested");
    nested.parent_id = Some(sub.id.clone());
    let shared = row("shared", Some(&parent));
    let legacy = row("legacy", Some(&nested));
    let secret = row("other private row", Some(&parent));
    nested.children = vec![shared.id.clone()];
    sub.children = vec![shared.id.clone(), nested.id.clone()];
    parent.children = vec![sub.id.clone(), shared.id.clone(), secret.id.clone()];
    let mut rows = [sub, parent, nested, shared, legacy, secret];
    let selected = favorites_drag::selected_subtree(&rows, &rows[0].id).unwrap();
    assert_eq!(selected.len(), 4);
    assert!(selected[0].parent_id.is_none());
    let (archive, skipped) = Package::collect(&selected, &[], |_| unreachable!()).unwrap();
    assert_eq!((archive.counts(), skipped), ((2, 2, 0), 0));
    let encoded = archive.encode().unwrap();
    let display = String::from_utf8_lossy(&encoded);
    assert!(!display.contains("outside owner") && !display.contains("other private row"));
    let restored = archive.materialize(|_| unreachable!()).unwrap();
    let nested = restored.iter().find(|row| row.name == "nested").unwrap();
    let start = restored.iter().find(|row| row.name == "selected").unwrap();
    assert_eq!(restored[0].children, [start.id.clone()]);
    assert_eq!(start.children[0], nested.children[0]);
    let one = favorites_drag::selected_subtree(&rows, &rows[3].id).unwrap();
    assert_eq!(one.len(), 1);
    assert!(one[0].parent_id.is_none());
    let other = rows[5].id.clone();
    rows[3].children.push(other);
    assert!(favorites_drag::selected_subtree(&rows, &rows[3].id).is_err());
}

#[test]
fn macos_transfer_roundtrip_preserves_shared_order_and_clears_provenance() {
    let mut a = folder("a");
    let mut b = folder("b");
    let mut text = row("夜景\n🦉\tEnd", Some(&b));
    text.kind = ClipKind::HtmlClipItem;
    text.html_data = Some("<img src='file:///secret/token'>".into());
    text.html_source_url = Some("https://invalid.test/token".into());
    text.execute_param = "hidden-action".into();
    text.icon = "C:\\private\\icon.png".into();
    let leaf = row("legacy owner", Some(&a));
    let mut picture = row(r"  C:\private\secret.png ", Some(&a));
    picture.image_path = Some("moved.png".into());
    picture.kind = ClipKind::ImageClipItem;
    a.children = vec![picture.id.clone(), text.id.clone()];
    b.children = vec![text.id.clone()];
    let roots = vec![b.id.clone(), a.id.clone()];
    let items = [a, b, text, leaf, picture];
    let (package, skipped) = Package::collect(&items, &roots, |_| Ok(Some(png()))).unwrap();
    assert_eq!((package.counts(), skipped), ((2, 2, 1), 0));
    let encoded = package.encode().unwrap();
    let view = String::from_utf8_lossy(&encoded);
    for forbidden in [
        "not-exported.app",
        "private",
        "secret",
        "token",
        "hidden-action",
        &items[2].id,
    ] {
        assert!(!view.contains(forbidden));
    }
    let package = Package::decode(&encoded).unwrap();
    let rows = package
        .materialize(|pic| {
            assert_eq!(pic.extension, "png");
            assert_eq!(pic.bytes, png());
            Ok("new.png".into())
        })
        .unwrap();
    assert_eq!(rows[0].children, [rows[2].id.clone(), rows[1].id.clone()]);
    assert_eq!(
        rows[1].children,
        [rows[5].id.clone(), rows[3].id.clone(), rows[4].id.clone()]
    );
    assert_eq!(rows[2].children, [rows[3].id.clone()]);
    assert_eq!(rows[3].parent_id.as_deref(), Some(rows[2].id.as_str()));
    assert_eq!(rows[3].kind, ClipKind::TextClipItem);
    assert_eq!(rows[3].body_text, items[2].body_text);
    assert!(rows.iter().all(|r| r.source_clip_id.is_none()
        && r.source_process_name.is_empty()
        && r.html_data.is_none()
        && r.icon.is_empty()
        && r.execute_param.is_empty()));
    assert_eq!(rows[5].image_path.as_deref(), Some("new.png"));
    let second = package.materialize(|_| Ok("second.png".into())).unwrap();
    assert!(!second.iter().any(|r| rows.iter().any(|s| s.id == r.id)));
}

#[test]
fn macos_transfer_omits_external_files_commands_and_unavailable_images() {
    let keep = row("keep", None);
    let mut rows = vec![keep];
    for kind in [
        ClipKind::CmdClipItem,
        ClipKind::ActionClipItem,
        ClipKind::StepClipItem,
        ClipKind::FileClipItem,
        ClipKind::ImageClipItem,
    ] {
        let mut item = row("external-only", None);
        item.kind = kind;
        item.file_paths = vec!["/private/never-read".into()];
        item.image_path = Some("unmanaged".into());
        rows.push(item);
    }
    let mut reads = 0;
    let (bundle, skipped) = Package::collect(&rows, &[], |locator| {
        reads += 1;
        assert_eq!(locator, "unmanaged");
        Ok(None)
    })
    .unwrap();
    assert_eq!((reads, skipped, bundle.counts()), (1, 5, (0, 1, 0)));
    let (partial, skipped) =
        Package::collect(&rows, &[], |_| Ok(Some(b"GIF89a".to_vec()))).unwrap();
    assert_eq!((skipped, partial.counts()), (5, (0, 1, 0)));
    assert!(!String::from_utf8(bundle.encode().unwrap())
        .unwrap()
        .contains("external-only"));
}

#[test]
fn macos_transfer_rejects_damaged_unknown_cyclic_or_oversized_packages() {
    fn raw(body: &[u8]) -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(body);
        bytes.extend_from_slice(sha256_hex(&bytes).as_bytes());
        bytes
    }
    let (mut bundle, _) = Package::collect(&[folder("test")], &[], |_| unreachable!()).unwrap();
    let bytes = bundle.encode().unwrap();
    for i in [0, MAGIC.len(), bytes.len() / 2, bytes.len() - 1] {
        let mut damaged = bytes.clone();
        damaged[i] ^= 1;
        assert!(Package::decode(&damaged).is_err());
        assert!(Package::decode(&bytes[..i]).is_err());
    }
    for line in [
        r#"{"name":"app","owner":0,"content":{"command":"open"}}"#,
        r#"{"name":"x","owner":0,"content":{"text":"ok"},"executeParam":"open"}"#,
        r#"{"name":"x","owner":0,"content":{"image":999999999}}"#,
        r#"{"name":"x","owner":0,"content":{"image":2}}"#,
        r#"{"name":"x","owner":0,"content":{"folder":[1]}}"#,
        r#"{"name":"x","owner":0,"content":{"folder":[99]}}"#,
        r#"{"name":"x","owner":1,"content":{"text":"wrong owner"}}"#,
    ] {
        let body = format!(
            "{}\n{line}\n",
            serde_json::to_string(&bundle.entries[0]).unwrap()
        );
        assert!(Package::decode(&raw(body.as_bytes())).is_err());
    }
    bundle.entries[0].append(1).unwrap();
    assert!(Package::decode(&bundle.encode().unwrap()).is_err());
    bundle.entries[0].content = Content::Folder(vec![1]);
    for i in 1..=MAX_DEPTH {
        bundle.entries[i].append(i + 1).unwrap();
        let mut entry = Entry::folder("x".into());
        entry.owner = Some(i);
        bundle.entries.push(entry);
    }
    assert!(bundle.validate().is_err());
    assert!(picture(vec![0; 8], &mut 10).unwrap().is_none());
    assert!(picture(png(), &mut 3).is_err());
}

#[test]
fn macos_transfer_append_uses_one_transaction_and_never_updates_existing_favorites() {
    let tmp = tempfile::tempdir().unwrap();
    let db = AppStore::open(&tmp.path().join("userdata.db")).unwrap();
    let existing = folder("same name");
    db.insert_favor(&existing).unwrap();
    let incoming = folder("same name");
    let child = row("text", Some(&incoming));
    let (bundle, _) = Package::collect(&[incoming, child], &[], |_| unreachable!()).unwrap();
    let mut added = bundle.materialize(|_| unreachable!()).unwrap();
    {
        let _tx = db.connection().unchecked_transaction().unwrap();
        let original = std::mem::replace(&mut added[2].id, existing.id.clone());
        assert!(insert_tree(&db, &added).is_err());
        added[2].id = original;
    }
    assert_eq!(db.list_favors().unwrap().len(), 1);
    let tx = db.connection().unchecked_transaction().unwrap();
    insert_tree(&db, &added).unwrap();
    tx.commit().unwrap();
    assert_eq!(db.list_favors().unwrap().len(), 4);
    assert!(db.get_favor(&existing.id).unwrap().children.is_empty());
    assert_eq!(
        db.get_favor(&added[1].id).unwrap().children,
        [added[2].id.clone()]
    );
    assert_eq!(
        db.get_favor(&added[2].id).unwrap().parent_id.as_deref(),
        Some(added[1].id.as_str())
    );
}
