//! Both archives come from isolated native hosts. No OS clipboard, HTTP,
//! personal data or real file reference is used to build the samples.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};

const NOTE: &str = "参考 🐚\r\n第二行\tCafe\u{301}";
const HTML: &str = "<p><b>图文</b> &amp; café</p>";
const WIN_PATH: &str = r"C:\EaClip-Example\图 1.txt";
const MAC_PATH: &str = "/private/tmp/EaClip-Example/图 2.txt";

fn item(sequence: i64, body: &str, source: &str) -> ClipRecord {
    let mut row = ClipRecord::new_text(body, source);
    let timestamp =
        chrono::DateTime::from_timestamp(1_740_671_999 + sequence, 123_000_000).unwrap();
    row.create_time = timestamp;
    row.update_time = timestamp;
    row
}

fn paths(sequence: i64, path: &str) -> ClipRecord {
    let mut files = item(sequence, "", "Example files");
    files.kind = ClipKind::FileClipItem;
    files.body_text = None;
    files.file_paths = vec![path.into()];
    files.content_hash = hash_files(&files.file_paths);
    files
}

#[cfg(windows)]
fn windows_sample(dir: &Path, source: &HostState) -> Vec<u8> {
    let mut note = item(0, NOTE, "Example 编辑器");
    note.is_top = true;
    note.title = Some("固定项".into());
    note.description = "备注".into();
    note.sub_index = 2;
    note.usage_count = 3;
    note.last_access = Some(note.update_time);
    put(source, &note);
    let mut html = item(1, "图文 & café", "Example HTML");
    html.kind = ClipKind::HtmlClipItem;
    html.html_data = Some(HTML.into());
    html.html_source_url = Some("https://example.test/article".into());
    put(source, &html);
    let path = source.inner.lock().paths.image_library.join("portable.png");
    image::RgbaImage::from_pixel(7, 3, image::Rgba([19u8, 132, 107, 180]))
        .save(&path)
        .unwrap();
    let mut picture = item(2, "", "Example image");
    picture.body_text = None;
    picture.kind = ClipKind::ImageClipItem;
    picture.content_hash = crate::model::sha256_hex(&fs::read(&path).unwrap());
    picture.image_path = Some(path.to_str().unwrap().into());
    put(source, &picture);
    put(source, &paths(3, WIN_PATH));
    let bytes = fs::read(export(source, dir)).unwrap();
    assert!(bytes.starts_with(b"EaClip History 1\nwindows\n"));
    assert!(!String::from_utf8_lossy(&bytes).contains("portable.png"));
    bytes
}

fn compare_rows(host: &HostState, returned: bool) {
    let records = host.store().lock().list_clips().unwrap();
    assert_eq!(records.len(), if returned { 6 } else { 4 });
    assert!(records[1..]
        .windows(2)
        .all(|pair| pair[0].create_time > pair[1].create_time));
    let note = &records[0];
    assert!(note.is_top);
    assert_eq!(note.sub_index, 2);
    assert_eq!(note.title.as_deref(), Some("固定项"));
    assert_eq!(note.description, "备注");
    assert_eq!(note.usage_count, 3);
    assert_eq!(note.source_process_name, "Example 编辑器");
    assert_eq!(note.body_text.as_deref(), Some(NOTE));
    assert_eq!(note.create_time, item(0, "", "").create_time);
    let html = records
        .iter()
        .find(|r| r.kind == ClipKind::HtmlClipItem)
        .unwrap();
    assert_eq!(html.html_data.as_deref(), Some(HTML));
    assert_eq!(
        html.html_source_url.as_deref(),
        Some("https://example.test/article")
    );
    let picture = records
        .iter()
        .find(|r| r.kind == ClipKind::ImageClipItem)
        .unwrap();
    let path = Path::new(picture.image_path.as_deref().unwrap());
    assert!(path.starts_with(&host.inner.lock().paths.image_library));
    let image = image::open(path).unwrap().to_rgba8();
    assert_eq!(image.dimensions(), (7, 3));
    assert!(image.pixels().all(|p| p.0 == [19, 132, 107, 180]));
    assert!(records.iter().all(|r| r.file_paths.is_empty()));
    for text in [WIN_PATH, MAC_PATH, "从 Mac 带回"] {
        let count = records
            .iter()
            .filter(|r| r.kind == ClipKind::TextClipItem && r.body_text.as_deref() == Some(text))
            .count();
        assert_eq!(count, usize::from(returned || text == WIN_PATH));
    }
}

fn receive(dir: &Path, host: &HostState, bytes: &[u8], returned: bool) {
    let path = dir.join("example.eaclip-history");
    fs::write(&path, bytes).unwrap();
    let total = if returned { 6 } else { 4 };
    let no = AtomicBool::new(false);
    let filtered = host
        .plan_history_import_scope(
            &path,
            HistoryScope {
                files: false,
                ..HistoryScope::ALL
            },
        )
        .unwrap();
    assert_eq!(filtered.excluded, 1);
    assert_eq!(filtered.files, 0);
    drop(filtered);
    let plan = host.plan_history_import(&path).unwrap();
    assert_eq!(
        plan.source_platform,
        if returned { "macOS" } else { "Windows" }
    );
    assert_eq!(
        (plan.pinned, plan.files, plan.images, plan.duplicates),
        (1, 1, 1, 0)
    );
    assert_eq!(plan.texts, total - 2);
    assert!(!plan.can_restore_file_references());
    assert_eq!(plan.reference_count(), 0);
    assert!(host
        .commit_history_transfer_with_references(plan, &no)
        .is_err());
    assert!(host.store().lock().list_clips().unwrap().is_empty());
    let plan = host.plan_history_import(&path).unwrap();
    host.commit_history_transfer(plan, &no).unwrap();
    compare_rows(host, returned);
    let repeat = host.plan_history_import(&path).unwrap();
    assert_eq!(repeat.duplicates, total);
    assert!(host.commit_history_transfer(repeat, &no).is_err());
    compare_rows(host, returned);
}

#[cfg(target_os = "macos")]
fn mac_sample(windows: &[u8]) -> Vec<u8> {
    let (dir, host) = fixture();
    receive(dir.path(), &host, windows, false);
    put(&host, &item(4, "从 Mac 带回", "Example Mac"));
    put(&host, &paths(5, MAC_PATH));
    let bytes = fs::read(export(&host, dir.path())).unwrap();
    assert!(bytes.starts_with(b"EaClip History 1\nmacos\n"));
    assert!(!String::from_utf8_lossy(&bytes).contains("history-"));
    bytes
}

// Generated by the two native exporters, in order. Windows produced
// history-windows. macOS imported it, appended two local entries, then
// produced history-macos. Compare the actual bytes on each platform, and
// only import the peer's archive. Text checkouts cannot change the PNG.
#[test]
fn macos_history_transfer_native_exchange_roundtrip() {
    let windows = STANDARD
        .decode(include_str!("../tests/history-windows.b64").trim())
        .unwrap();
    let mac = STANDARD
        .decode(include_str!("../tests/history-macos.b64").trim())
        .unwrap();
    #[cfg(windows)]
    {
        let (original_dir, original) = fixture();
        assert_eq!(windows_sample(original_dir.path(), &original), windows);
        let (dir, host) = fixture();
        receive(dir.path(), &host, &mac, true);

        // Import into the original library too. The Windows file group came
        // back as plain text, which must not replace a live file reference.
        let reply = dir.path().join("example.eaclip-history");
        let plan = original.plan_history_import(&reply).unwrap();
        assert_eq!(plan.duplicates, 3); // note, rich HTML, image
        original
            .commit_history_transfer(plan, &AtomicBool::new(false))
            .unwrap();
        let rows = original.store().lock().list_clips().unwrap();
        assert_eq!(rows.len(), 7);
        let files: Vec<_> = rows
            .iter()
            .filter(|r| r.kind == ClipKind::FileClipItem)
            .collect();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].file_paths, [WIN_PATH]);
        assert_eq!(original.plan_history_import(&reply).unwrap().duplicates, 6);
    }
    #[cfg(target_os = "macos")]
    assert_eq!(mac_sample(&windows), mac);
}

#[test]
fn macos_history_transfer_scope_checks_full_archive_and_only_stages_selected_media() {
    let (dir, source) = fixture();
    let (out, target) = fixture();
    let note = item(1, NOTE, "Example");
    put(&source, &note);
    seed_picture(&source);
    let file = dir.path().join("private-reference.txt");
    fs::write(&file, "not in backup").unwrap();
    seed_paths(&source, &file);
    let archive = export(&source, dir.path());
    let off = HistoryScope {
        text: false,
        images: false,
        files: false,
    };
    assert!(target.plan_history_import_scope(&archive, off).is_err());
    assert!(source.plan_history_export_scope(dir.path(), off).is_err());
    let picture = HistoryScope {
        images: true,
        ..off
    };
    let text = HistoryScope { text: true, ..off };
    let no = AtomicBool::new(false);
    let only = target.plan_history_import_scope(&archive, picture).unwrap();
    assert_eq!(
        (only.excluded, only.texts, only.files, only.images),
        (2, 0, 0, 1)
    );
    assert!(!only.can_restore_file_references());
    assert_eq!(only.reference_count(), 0);
    target.commit_history_transfer(only, &no).unwrap();
    let preview = target.plan_history_import_scope(&archive, picture).unwrap();
    assert_eq!(preview.duplicates, 1);
    let rows = target.store().lock().list_clips().unwrap();
    assert_eq!(rows.len(), 1);
    let path = rows[0].image_path.as_ref().unwrap();
    assert!(Path::new(path).starts_with(out.path()));
    assert_eq!(image::image_dimensions(path).unwrap(), (7, 3));
    let txt = target.plan_history_import_scope(&archive, text).unwrap();
    assert_eq!((txt.excluded, txt.texts, txt.duplicates), (2, 1, 0));
    assert_eq!(txt.copied, Some((note.create_time, note.create_time)));
    target.commit_history_transfer(txt, &no).unwrap();
    assert_eq!(target.store().lock().list_clips().unwrap().len(), 2);
    let no_files = HistoryScope {
        files: false,
        ..HistoryScope::ALL
    };
    let plan = source
        .plan_history_export_scope(dir.path(), no_files)
        .unwrap();
    let safe = plan.path().to_owned();
    assert_eq!((plan.images, plan.texts, plan.excluded), (1, 1, 1));
    source.commit_history_transfer(plan, &no).unwrap();
    assert!(!String::from_utf8_lossy(&fs::read(&safe).unwrap()).contains("private-reference"));
    assert!(target
        .plan_history_import_scope(&safe, HistoryScope { files: true, ..off })
        .is_err());
    let files = target
        .plan_history_import_scope(&archive, HistoryScope { files: true, ..off })
        .unwrap();
    assert_eq!((files.files, files.excluded, files.duplicates), (1, 2, 0));
    assert!(files.can_restore_file_references());
    assert_eq!(files.reference_count(), 2);
    target
        .commit_history_transfer_with_references(files, &no)
        .unwrap();
    assert_eq!(target.plan_history_import(&archive).unwrap().duplicates, 3);

    // An excluded image is still a frame inside an untrusted file. Even a
    // recomputed trailer cannot make a corrupt PNG a valid text-only input.
    let mut bytes = fs::read(archive).unwrap();
    bytes.truncate(bytes.len() - 64);
    let at = bytes
        .windows(8)
        .position(|p| p == b"\x89PNG\r\n\x1a\n")
        .unwrap();
    bytes[at] = 0;
    assert!(archive::decode(text, &seal(bytes)).is_err());
}

#[test]
fn macos_history_transfer_excluded_image_never_enters_the_export_reader() {
    let mut picture = item(0, "", "synthetic");
    picture.kind = ClipKind::ImageClipItem;
    let scope = HistoryScope {
        text: true,
        images: false,
        files: false,
    };
    let output = archive::encode(
        scope,
        [
            Ok(picture),
            Ok(item(1, NOTE, "synthetic")),
            Ok(paths(2, WIN_PATH)),
        ],
        |_| panic!("must not read an excluded image"),
    )
    .unwrap();
    assert_eq!(output.counts.excluded, 2);
    let decoded = archive::decode(HistoryScope::ALL, &output.bytes).unwrap();
    assert_eq!(decoded.rows.len(), 1);
    assert_eq!(decoded.rows[0].body_text.as_deref(), Some(NOTE));
}
