//! Opening one document from a list chip is distinct from selecting it in
//! Finder. Never interpret a label, display summary, or URL as a file name.
use super::*;
use std::ffi::{c_char, c_void, CString};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::ptr::NonNull;

unsafe extern "C" {
    fn eaclip_inline_file_reference(fd: i32, name: *const c_char, directory: bool) -> *mut c_void;
    fn eaclip_inline_file_release(reference: *mut c_void);
    fn eaclip_inline_file_open(reference: *const c_void, fd: i32, name: *const c_char) -> bool;
}

struct Reference(NonNull<c_void>);

impl Drop for Reference {
    fn drop(&mut self) {
        unsafe { eaclip_inline_file_release(self.0.as_ptr()) }
    }
}

#[derive(Clone, Copy)]
struct InlineFile<'a> {
    id: &'a str,
    favorite: bool,
    raw: &'a str,
    displayed: DateTime<Utc>,
    revision: Option<&'a str>,
    mask_epoch: u64,
    request: &'a NativeClipboardActionRequest,
    clicked: Instant,
}

enum Target<'a> {
    Folder(Command),
    Document(&'a Reference, &'a File, &'a CString),
}

fn unsupported() -> String {
    tr(
        "只能打开受支持的本地文档、图片、视频和普通文件夹。可在 Finder 中定位其他项目。",
        "Only supported local documents, images, videos and ordinary folders can be opened. Locate other items in Finder.",
    )
    .into()
}

impl HostState {
    /// Worker only. The caller must pass the original list ticket. History
    /// rows expose creation time, favorite rows update time and tree revision.
    #[allow(clippy::too_many_arguments)]
    pub fn macos_open_inline_file(
        &self,
        id: &str,
        favorite: bool,
        raw: &str,
        displayed: DateTime<Utc>,
        revision: Option<&str>,
        mask_epoch: u64,
        request: &NativeClipboardActionRequest,
        clicked: Instant,
    ) -> Result<Value, String> {
        self.allow_finder()?;
        InlineFile { id, favorite, raw, displayed, revision, mask_epoch, request, clicked }
            .dispatch(self, || {}, |target| match target {
                Target::Folder(command) => Self::run_finder(command),
                Target::Document(reference, pin, path) => {
                    // The only handoff. No generic Shell, URL or Finder fallback.
                    if unsafe {
                        eaclip_inline_file_open(reference.0.as_ptr(), pin.as_raw_fd(), path.as_ptr())
                    } {
                        Ok(())
                    } else {
                        Err(tr("无法打开该本地文件。", "Could not open this local file.").into())
                    }
                }
            })
    }
}

impl InlineFile<'_> {
    fn dispatch(
        &self,
        host: &HostState,
        after_pin: impl FnOnce(),
        send: impl FnOnce(Target<'_>) -> Result<(), String>,
    ) -> Result<Value, String> {
        if self.id.trim().is_empty()
            || self.favorite != self.revision.is_some()
            || !can_reveal_member(self.raw.strip_suffix('/').unwrap_or(self.raw))
        {
            return Err(unavailable());
        }
        let _hold = host.hold_native_reveal(self.request.clone(), None)?;
        let (store, paths) = {
            let inner = host.inner.lock();
            (inner.store.clone(), inner.paths.clone())
        };
        let verify = || {
            let inner = host.inner.lock();
            let route = &inner.ui.clipboard_route;
            let list = is_clipboard_chrome_route(route);
            let valid_route = if self.favorite {
                list || route.strip_prefix("/favorites").is_some_and(|tail| {
                    tail.is_empty() || tail.starts_with(['/', '?', '#'])
                })
            } else {
                list && macos_fifo::visible(&inner, self.id)
            };
            if !valid_route || !Arc::ptr_eq(&store, &inner.store)
                || inner.macos_isolated_core || inner.config.mask_sensitive_text
                || self.mask_epoch != inner.macos_mask_epoch || inner.native_context_menu.is_some()
                || inner.ole_drag_active || inner.native_incoming_drag.is_some()
                || inner.native_reveal_in_flight != 1
                || !Instant::now().checked_duration_since(self.clicked)
                    .is_some_and(|age| age < Duration::from_secs(5))
            {
                return Err(unavailable());
            }
            host.verify_native_clipboard_action_locked(&inner, self.request).map_err(|_| unavailable())
        };
        verify()?;
        let (source, changes, roots) = if let Some(revision) = self.revision {
            let menu = FavoriteMenu { revision, mask: self.mask_epoch, folder_for: None };
            let _settings = host.settings_operation.try_lock().ok_or_else(unavailable)?;
            let (changes, roots) = menu.snapshot(&store.lock(), &paths, self.id, None)?;
            (Source::Favorite(self.id), changes, Some(roots))
        } else {
            let db = store.lock();
            if db.is_core_store() {
                return Err(unavailable());
            }
            (Source::History(self.id), db.change_stamp().map_err(|_| unavailable())?, None)
        };
        let read = || {
            let db = store.lock();
            if db.change_stamp().map_err(|_| unavailable())? != changes {
                return Err(unavailable());
            }
            let row = source.read(&db, None).map_err(|_| unavailable())?;
            if db.change_stamp().map_err(|_| unavailable())? != changes {
                return Err(unavailable());
            }
            Ok(row)
        };
        let row = read()?;
        let displayed = if self.favorite { row.updated } else { row.created };
        if row.kind != ClipKind::FileClipItem || displayed != self.displayed {
            return Err(unavailable());
        }
        // A filtered history chip may refer to the Nth original member. Compare
        // exact bytes, including case and whitespace. Never probe the siblings.
        let mut matches = row.files.iter().filter(|path| path.as_str() == self.raw);
        let raw = matches.next().ok_or_else(unavailable)?;
        if matches.next().is_some() {
            return Err(unavailable());
        }
        verify()?;
        let pin = macos_local_paths::pin_paths(std::slice::from_ref(raw), None)?
            .pop().ok_or_else(unavailable)?;
        let stamp = macos_local_paths::Stamp::read(&pin)?;
        let meta = pin.metadata().map_err(|_| unavailable())?;
        let folder = meta.is_dir();
        if !folder && (!meta.is_file() || meta.mode() & 0o111 != 0) {
            return Err(unsupported());
        }
        let name = CString::new(raw.strip_suffix('/').unwrap_or(raw)).map_err(|_| unavailable())?;
        let reference = Reference(NonNull::new(unsafe {
            eaclip_inline_file_reference(pin.as_raw_fd(), name.as_ptr(), folder)
        }).ok_or_else(unsupported)?);
        if !folder {
            verify()?;
            check_document(Path::new(raw), &stamp)?;
        }
        after_pin();
        verify()?;
        if let Some(roots) = roots {
            let _settings = host.settings_operation.try_lock().ok_or_else(unavailable)?;
            if favorites_drag::has_pending_recovery(&paths)
                || macos_favorite_clipboard::root_order(&paths).map_err(|_| unavailable())? != roots
            {
                return Err(unavailable());
            }
        }
        if row != read()? {
            return Err(unavailable());
        }
        macos_local_paths::verify_pin(raw, &pin).map_err(|_| unavailable())?;
        if stamp != macos_local_paths::Stamp::read(&pin)? {
            return Err(unavailable());
        }
        let target = if folder {
            // A directory opens in Finder itself, never its parent or a
            // handler chosen by its extension. The original pin stays alive.
            let directory = (raw.as_str(), pin.try_clone().map_err(|_| unavailable())?);
            Target::Folder(HostState::finder_folder_command(&directory)?)
        } else {
            Target::Document(&reference, &pin, &name)
        };
        verify()?;
        send(target)?;
        Ok(json!({"ok":true}))
    }
}

// Bound work independently of a movie's length. Only open the already
// selected local file, through the same component walk as file preview.
fn check_document(path: &Path, stamp: &macos_local_paths::Stamp) -> Result<(), String> {
    let suffix = path.extension().and_then(|s| s.to_str())
        .ok_or_else(unsupported)?.to_ascii_lowercase();
    let kind = document_kind(&suffix).ok_or_else(unsupported)?;
    let reader = macos_local_paths::open_local(path, false, false).ok_or_else(unavailable)?;
    if &macos_local_paths::Stamp::read(&reader)? != stamp {
        return Err(unavailable());
    }
    let mut bytes = Vec::with_capacity(512);
    reader.take(512).read_to_end(&mut bytes).map_err(|_| unavailable())?;
    if header_matches(kind, &bytes) {
        Ok(())
    } else {
        Err(unsupported())
    }
}

enum Document<'a> {
    Text,
    Pdf,
    Rtf,
    Office,
    Image(&'a str),
    Heif,
    Video(&'a str),
}

fn document_kind(suffix: &str) -> Option<Document<'_>> {
    Some(match suffix {
        "txt" | "text" | "log" | "csv" | "tsv" | "md" | "markdown" | "srt" | "json" => Document::Text,
        "pdf" => Document::Pdf,
        "rtf" => Document::Rtf,
        "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "pages" | "numbers" => Document::Office,
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "tif" | "tiff" => Document::Image(suffix),
        "heic" | "heif" | "avif" => Document::Heif,
        "mp4" | "m4v" | "mov" => Document::Video(suffix),
        _ => return None,
    })
}

fn header_matches(kind: Document<'_>, bytes: &[u8]) -> bool {
    let atom = bytes.get(4..8).unwrap_or_default();
    let brand = bytes.get(8..12).unwrap_or_default();
    match kind {
        Document::Text => {
            if bytes.is_empty() {
                return true;
            }
            // The bounded prefix may end midway through the last character.
            let end = match std::str::from_utf8(bytes) {
                Err(err) if bytes.len() == 512 && err.error_len().is_none() => err.valid_up_to(),
                _ => bytes.len(),
            };
            decode::text(bytes[..end].to_vec()).is_some_and(|text| {
                let first = text.trim_start().to_ascii_lowercase();
                !["#!", "[internetshortcut]", "[desktop entry]", "bplist00", "<!doctype html",
                  "<html", "<script", "<?xml", "{\\rtf"].iter().any(|s| first.starts_with(*s))
            })
        }
        Document::Pdf => bytes.starts_with(b"%PDF-"),
        Document::Rtf => bytes.starts_with(b"{\\rtf"),
        Document::Office => bytes.starts_with(b"PK\x03\x04"),
        Document::Image(suffix) => {
            image::guess_format(bytes).is_ok_and(|format| {
                image::ImageFormat::from_extension(suffix) == Some(format)
            })
        }
        Document::Heif => atom == b"ftyp"
            && matches!(brand, b"heic" | b"heix" | b"hevc" | b"hevx" | b"mif1" | b"msf1" | b"avif" | b"avis"),
        Document::Video(suffix) => {
            (atom == b"ftyp" && (brand.starts_with(b"iso")
                || matches!(brand, b"mp41" | b"mp42" | b"avc1" | b"qt  " | b"M4V " | b"MSNV" | b"dash")))
                || (suffix == "mov" && matches!(atom, b"moov" | b"wide" | b"mdat"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{favorite_ref, files, fixture, path_str};
    use super::*;
    use std::ffi::OsStr;
    use std::fs;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn entry<'a>(
        host: &HostState,
        id: &'a str,
        path: &'a str,
        request: &'a NativeClipboardActionRequest,
        revision: Option<&'a str>,
    ) -> InlineFile<'a> {
        let displayed = if revision.is_some() {
            host.store().lock().get_favor(id).unwrap().update_time
        } else {
            host.store().lock().get_clip(id).unwrap().create_time
        };
        InlineFile {
            id,
            favorite: revision.is_some(),
            displayed,
            raw: path,
            revision,
            mask_epoch: host.macos_finder_epoch().unwrap(),
            request,
            clicked: Instant::now(),
        }
    }

    fn reject(_: Target<'_>) -> Result<(), String> {
        panic!("a rejected click must never reach a document application or Finder")
    }

    #[test]
    fn macos_inline_file_opens_the_exact_member_or_directory_only_once() {
        let (root, host) = fixture();
        host.inner.lock().config.mask_sensitive_text = false;
        let directory = root.path().join("作品 #1");
        let file = directory.join("-示例 %2F.txt");
        fs::create_dir(&directory).unwrap();
        fs::write(&file, "本地文档").unwrap();
        let raw = path_str(&file);
        let folder = path_str(&directory);
        // A filtered row need not start with the original first member.
        let mut paths: Vec<_> = (0..12).map(|n| path_str(&root.path().join(format!("absent-{n}")))).collect();
        paths.extend([raw.clone(), folder.clone()]);
        let history = files(&host, paths.clone());
        let favorite = favorite_ref(&host, paths, None);
        let revision = host.favorite_drag_revision().unwrap();
        let request = host.capture_native_clipboard_action(None).unwrap();
        for (id, rev) in [(&history.id, None), (&favorite, Some(revision.as_str()))] {
            let click = entry(&host, id, &raw, &request, rev);
            let mut calls = 0;
            click.dispatch(&host, || {}, |target| {
                calls += 1;
                let Target::Document(_, pin, name) = target else { panic!("opened Finder") };
                assert_eq!(name.to_bytes(), raw.as_bytes());
                assert_eq!(pin.metadata().unwrap().ino(), fs::metadata(&file).unwrap().ino());
                Ok(())
            }).unwrap();
            assert_eq!(calls, 1);
            let open_folder = InlineFile { raw: &folder, ..click };
            open_folder.dispatch(&host, || {}, |target| {
                calls += 1;
                let Target::Folder(cmd) = target else { panic!("launched a folder") };
                assert_eq!(cmd.get_program(), OsStr::new("/usr/bin/open"));
                assert_eq!(cmd.get_args().collect::<Vec<_>>(), [
                    OsStr::new("-b"), OsStr::new("com.apple.finder"), directory.as_os_str()
                ]);
                Ok(())
            }).unwrap();
            assert_eq!(calls, 2);
            assert!(click.dispatch(&host, || {}, |_| {
                calls += 1;
                Err("simulated app rejection".into())
            }).is_err());
            assert_eq!(calls, 3);
            assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
            // The real entry is forbidden in all isolated tests.
            assert!(host.macos_open_inline_file(
                id, rev.is_some(), &raw, click.displayed, rev, click.mask_epoch, &request, click.clicked,
            ).is_err());
        }
    }

    #[test]
    fn macos_inline_file_rejects_unsafe_types_aliases_and_replacements() {
        let (root, host) = fixture();
        host.inner.lock().config.mask_sensitive_text = false;
        let file = root.path().join("original.txt");
        fs::write(&file, "document").unwrap();
        let raw = path_str(&file);
        let alias = root.path().join("alias.txt");
        symlink(&file, &alias).unwrap();
        let hard = root.path().join("hard.txt");
        let original = root.path().join("second.txt");
        fs::write(&original, "document").unwrap();
        fs::hard_link(&original, &hard).unwrap();
        let package = root.path().join("test.app");
        fs::create_dir(&package).unwrap();
        let executable = root.path().join("marked.txt");
        fs::write(&executable, "not a script").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
        let mut blocked = vec![
            path_str(&alias), path_str(&hard), path_str(&package), path_str(&executable),
            format!("file://{raw}"), format!("{raw}/"), format!("{raw} "),
            path_str(&root.path().join("CloudStorage/remote.txt")),
        ];
        for (name, data) in [
            ("shortcut.webloc", "document"), ("fake.pdf", "#!/bin/sh"),
            ("macro.xlsm", "document"), ("sample.command", "document"),
            ("program.txt", "#!/bin/sh"), ("disguised.txt", "[InternetShortcut]"),
        ] {
            let path = root.path().join(name);
            fs::write(&path, data).unwrap();
            blocked.push(path_str(&path));
        }
        let mut all = blocked.clone();
        all.push(raw.clone());
        let row = files(&host, all);
        let request = host.capture_native_clipboard_action(None).unwrap();
        let click = entry(&host, &row.id, &raw, &request, None);
        blocked.extend([raw.to_uppercase(), path_str(&root.path().join("not-in-row.txt"))]);
        for path in &blocked {
            let invalid = InlineFile { raw: path, ..click };
            assert!(invalid.dispatch(&host, || {}, reject).is_err(), "{path}");
        }
        assert!(click.dispatch(&host, || {
            fs::rename(&file, root.path().join("old.txt")).unwrap();
            fs::write(&file, "document").unwrap();
        }, reject).is_err());
        assert!(click.dispatch(&host, || fs::write(&file, "changed size").unwrap(), reject).is_err());
        let dup = files(&host, vec![raw.clone(), raw.clone()]);
        assert!(entry(&host, &dup.id, &raw, &request, None).dispatch(&host, || {}, reject).is_err());
    }

    #[test]
    fn macos_inline_file_requires_current_record_tree_and_visible_owner() {
        let (root, host) = fixture();
        host.inner.lock().config.mask_sensitive_text = false;
        let file = root.path().join("document.txt");
        fs::write(&file, "local").unwrap();
        let raw = path_str(&file);
        let row = files(&host, vec![raw.clone()]);
        let favorite = favorite_ref(&host, vec![raw.clone()], None);
        let revision = host.favorite_drag_revision().unwrap();
        let request = host.capture_native_clipboard_action(None).unwrap();
        let click = entry(&host, &row.id, &raw, &request, None);
        let fav = entry(&host, &favorite, &raw, &request, Some(&revision));
        for invalid in [
            InlineFile { displayed: click.displayed + chrono::Duration::seconds(1), ..click },
            InlineFile { clicked: click.clicked - Duration::from_secs(6), ..click },
            InlineFile { clicked: click.clicked + Duration::from_secs(30), ..click },
            InlineFile { revision: Some(&revision), ..click },
            InlineFile { revision: None, ..fav },
        ] {
            assert!(invalid.dispatch(&host, || panic!("rejected after pin"), reject).is_err());
        }
        assert!(click.dispatch(&host, || {
            host.inner.lock().deferred_hidden.lock().insert(row.id.clone());
        }, reject).is_err());
        host.inner.lock().deferred_hidden.lock().clear();
        assert!(click.dispatch(&host, || {
            let mut updated = row.clone();
            updated.title = Some("updated".into());
            host.store().lock().save_clip(&updated).unwrap();
        }, reject).is_err());
        assert!(fav.dispatch(&host, || {
            host.favor_folder_create(&json!({"title":"new sibling"})).unwrap();
        }, reject).is_err());
        assert!(fav.dispatch(&host, || panic!("stale favorite read a file"), reject).is_err());
        host.inner.lock().config.mask_sensitive_text = true;
        assert!(click.dispatch(&host, || panic!("masked click read a file"), reject).is_err());
        host.inner.lock().config.mask_sensitive_text = false;
        assert!(click.dispatch(&host, || host.inner.lock().macos_mask_epoch += 2, reject).is_err());
        let click = entry(&host, &row.id, &raw, &request, None);
        assert!(click.dispatch(&host, || {
            host.window_hide();
            host.request_show();
        }, reject).is_err());
        assert_eq!(host.inner.lock().native_reveal_in_flight, 0);
    }

    #[test]
    fn macos_inline_file_dispatch_preserves_default_document_types() {
        let document_header = |suffix: &str, prefix: &[u8]| {
            document_kind(suffix).is_some_and(|kind| header_matches(kind, prefix))
        };
        for (suffix, prefix) in [
            ("txt", "中文".as_bytes()), ("csv", b"a,b\nc,d"), ("pdf", b"%PDF-1.7"),
            ("docx", b"PK\x03\x04"), ("png", b"\x89PNG\r\n\x1a\n"), ("gif", b"GIF89a"),
            ("jpg", b"\xff\xd8\xff"), ("heic", b"\x00\x00\x00\x18ftypheic"),
            ("mov", b"\x00\x00\x00\x14ftypqt  "), ("mp4", b"\x00\x00\x00\x20ftypmp42"),
        ] {
            assert!(document_header(suffix, prefix), "{suffix}");
        }
        for extension in ["app", "sh", "alias", "exe", "js", "html", "url", "svg", "pkg", "webloc"] {
            assert!(!document_header(extension, b"data"));
        }
        for extension in ["png", "mp4", "pdf", "docx", "txt"] {
            assert!(!document_header(extension, b"#!/bin/sh"));
        }
    }
}
