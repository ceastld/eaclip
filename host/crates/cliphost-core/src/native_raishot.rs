//! GPUI 图片交接。入口只接受页面上的记录标识，不接受外部提供的文件路径或命令行。
use super::{HostState, NativeClipboardActionRequest};
use crate::i18n::tr;
use serde_json::Value;

#[cfg(all(target_os = "macos", test, feature = "fusion"))]
#[test]
fn macos_editor_image_checks_library_lease_and_revision_without_launching() {
    use crate::{
        model::{sha256_hex, ClipKind, ClipRecord, FavorRecord},
        paths::AppPaths,
    };
    use serde_json::json;
    use std::{fs, os::unix::fs::symlink, path::Path};

    crate::clipboard::force_headless(true);
    // The isolated host only accepts children of the repository's .tmp.
    // This also avoids the /var symlink on macOS.
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .join(".tmp");
    fs::create_dir_all(&base).unwrap();
    let root = tempfile::Builder::new().prefix("macos-editor-").tempdir_in(base).unwrap();
    let data = root.path().join("data");
    fs::create_dir(&data).unwrap();
    let paths = AppPaths::from_data_root(data);
    let history_path = paths.image_temp.join("history.png");
    let favorite_path = paths.image_library.join("favorite.png");
    let host = HostState::open_isolated_visual(paths, 29065).unwrap();
    host.set_window_runtime_ready(true);
    host.set_clipboard_web_view_ready(true);
    {
        let mut inner = host.inner.lock();
        inner.host_hwnd = 100;
        inner.window_visible = true;
        inner.ui.clipboard_editing = true;
        inner.spa_modal_open = true;
    }
    assert!(host.capture_native_clipboard_action(None).is_err());
    let session = host.create_session();
    let token = session["sessionId"].as_str().unwrap();
    let presentation = host.native_clipboard_presentation_stamp();
    assert!(host.editor_image_session_current(token, presentation));
    let png = |red| {
        let mut buffer = std::io::Cursor::new(Vec::new());
        let image = image::RgbImage::from_pixel(3, 2, image::Rgb([red, 0, 1]));
        image.write_to(&mut buffer, image::ImageFormat::Png).unwrap();
        buffer.into_inner()
    };
    let (first, second) = (png(12), png(230));
    fs::write(&history_path, &first).unwrap();
    fs::write(&favorite_path, &second).unwrap();
    let mut history = ClipRecord::new_text("", "editor");
    history.kind = ClipKind::ImageClipItem;
    history.image_path = Some(history_path.to_str().unwrap().to_owned());
    history.content_hash = sha256_hex(&first);
    host.store().lock().insert_clip(&history, true).unwrap();
    let mut favorite = FavorRecord::from_clip(&history, None);
    favorite.id.clone_from(&history.id);
    favorite.source_clip_id = None;
    favorite.image_path = Some(favorite_path.to_str().unwrap().to_owned());
    host.store().lock().insert_favor_checked(&favorite).unwrap();
    let query = json!({"id": history.id});
    let h = host.detail(&query).unwrap();
    let f = host.favor_get(&query).unwrap();
    let read = |fav: bool, detail: &Value| {
        host.macos_editor_image(&history.id, fav, detail["revision"].as_str().unwrap(), token)
    };
    assert_eq!(read(false, &h).unwrap(), (first, None));
    assert_eq!(read(true, &f).unwrap(), (second.clone(), None));
    assert!(read(false, &f).is_err());
    assert!(read(true, &h).is_err());
    fs::write(&history_path, &second).unwrap();
    assert!(read(false, &h).is_err());
    fs::remove_file(&favorite_path).unwrap();
    symlink(&history_path, &favorite_path).unwrap();
    assert!(read(true, &f).is_err());
    fs::remove_file(&favorite_path).unwrap();
    fs::write(&favorite_path, &second).unwrap();
    host.inner.lock().window_visible = false;
    assert!(!host.editor_image_session_current(token, presentation));
    host.inner.lock().window_visible = true;
    host.delete_session(&session).unwrap();
    assert!(!host.editor_image_session_current(token, presentation));
    assert!(read(true, &f).is_err());
}

#[cfg(all(windows, not(feature = "fusion")))]
#[path = "raishot_install.rs"]
mod install;

// The embedded worker lives in this image. Never search the registry, PATH,
// or a second product's installation when running the embedded worker.
#[cfg(all(windows, feature = "fusion"))]
mod install {
    use super::tr;
    use crate::storage_core::resources::{hold_local_directory, open_local_read_only};
    use std::{
        fs::File,
        path::{Path, PathBuf},
    };

    pub(super) struct Install {
        image: PathBuf,
        _guards: Vec<File>,
    }

    impl Install {
        pub(super) fn cli(&self) -> &Path {
            &self.image
        }
    }

    pub(super) fn available() -> bool {
        std::env::current_exe().is_ok_and(|path| path.is_absolute())
    }

    pub(super) fn is_current(exe: &Path) -> bool {
        std::env::current_exe().is_ok_and(|current| current == exe && exe.is_absolute())
    }

    pub(super) fn acquire() -> Result<Install, String> {
        let invalid = tr(
            "无法访问 EaClip，请确认程序位于本机目录。",
            "Cannot access the EaClip executable. Check its local folder.",
        );
        let image = std::env::current_exe().map_err(|_| invalid)?;
        let (_, mut guards) =
            hold_local_directory(image.parent().ok_or(invalid)?).map_err(|_| invalid)?;
        guards.push(open_local_read_only(&image).map_err(|_| invalid)?);
        Ok(Install {
            image,
            _guards: guards,
        })
    }
}

#[cfg(windows)]
#[path = "raishot_ocr.rs"]
mod ocr;

// 历史与收藏菜单受剪贴板列表的输入票据保护。编辑器和浮窗用自己的会话，
// 不能临时解除输入保护或重新打开剪贴板来通过检查。
#[cfg(windows)]
trait ImageTicket: Send {
    fn verify(&self, host: &HostState) -> Result<(), String>;
}

#[cfg(windows)]
impl ImageTicket for NativeClipboardActionRequest {
    fn verify(&self, host: &HostState) -> Result<(), String> {
        host.verify_native_shell_request(self)
    }
}

#[cfg(any(windows, feature = "fusion"))]
type ImageGuard = std::sync::Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

#[cfg(windows)]
impl ImageTicket for ImageGuard {
    fn verify(&self, _: &HostState) -> Result<(), String> {
        self()
    }
}

impl HostState {
    /// Standalone RaiShot is an external provider. Only built-in pins depend
    /// on the capture module; image editing, conversion and OCR stay available.
    pub fn image_pin_enabled(&self) -> bool {
        !cfg!(all(windows, feature = "fusion")) || self.capture_enabled()
    }

    /// 只在后台刷新菜单快照，执行时再次核验安装。
    pub fn raishot_available(&self) -> bool {
        #[cfg(windows)]
        {
            !self.keyboard_input_qa && !crate::clipboard::is_headless() && install::available()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    #[cfg(windows)]
    fn checked_raishot(&self, request: &impl ImageTicket) -> Result<install::Install, String> {
        request.verify(self)?;
        if self.keyboard_input_qa || crate::clipboard::is_headless() {
            return Err(tr(
                "测试实例不启动图片工具。",
                "Test instances cannot launch image tools.",
            )
            .into());
        }
        install::acquire()
    }

    /// 供 UI 在异步识别完成、申请焦点前再次检查原列表和窗口。
    pub fn is_native_clipboard_action_current(
        &self,
        request: &NativeClipboardActionRequest,
    ) -> bool {
        self.verify_native_shell_request(request).is_ok()
    }

    /// 由 GPUI 后台任务调用。只取受管图片的内存副本，识别结束后确认
    /// 来源记录和原收藏夹未变化。正文留在草稿中，直到用户确认保存。
    #[cfg(all(target_os = "macos", feature = "fusion"))]
    pub fn macos_recognize_image_native(
        &self,
        id: &str,
        favorite: bool,
        request: &NativeClipboardActionRequest,
        recognize: impl FnOnce(&[u8]) -> Result<String, String>,
    ) -> Result<(String, String), String> {
        use crate::model::ClipKind;
        let changed = || {
            tr(
                "原图或收藏夹已变化。",
                "The source image or folder has changed.",
            )
        };
        self.verify_native_shell_request(request)?;
        let store = self.store();
        let source = || -> Result<_, String> {
            let db = store.lock();
            if favorite {
                let item = db.get_favor(id).map_err(|_| changed())?;
                if item.is_folder || item.kind != ClipKind::ImageClipItem {
                    return Err(changed().into());
                }
                Ok((
                    item.parent_id.unwrap_or_default(),
                    item.image_path,
                    item.storage_revision,
                    item.update_time,
                    None,
                ))
            } else {
                let item = db.get_clip(id).map_err(|_| changed())?;
                if item.kind != ClipKind::ImageClipItem {
                    return Err(changed().into());
                }
                Ok((
                    String::new(),
                    item.image_path,
                    item.storage_revision,
                    item.update_time,
                    Some(item.content_hash),
                ))
            }
        };
        let original = source()?;
        let bytes = self.macos_rustshot_item(id, favorite, true, request)?;
        let verify = || -> Result<(), String> {
            self.verify_native_shell_request(request)?;
            if source()? != original {
                return Err(changed().into());
            }
            Ok(())
        };
        verify()?;
        let text = recognize(&bytes)?;
        verify()?;
        if text.trim().is_empty() {
            return Err(tr("图片中没有可识别的文字。", "No text found in this image.").into());
        }
        Ok((original.0, text))
    }

    /// 只返回候选收藏夹和可编辑的正文。直到用户确认才走原有文本收藏的保存流程。
    pub fn recognize_raishot_image_native(
        &self,
        id: &str,
        favorite: bool,
        request: &NativeClipboardActionRequest,
    ) -> Result<(String, String), String> {
        #[cfg(windows)]
        {
            let install = self.checked_raishot(request)?;
            let image =
                native::ImageInput::prepare(self, id, favorite, request, &std::env::temp_dir())?;
            image.recognize(self, request, |path| ocr::recognize(install.cli(), path))
        }
        #[cfg(not(windows))]
        {
            let _ = (id, favorite, request);
            Err(tr("仅支持 Windows。", "Windows only.").into())
        }
    }

    /// 浮窗只允许贴出已接受的单张历史图片，不支持调用方传入任意路径或命令。
    #[cfg(feature = "fusion")]
    pub(in crate::host) fn pin_history_image_guarded(
        &self,
        item: &crate::model::ClipRecord,
        guard: ImageGuard,
    ) -> Result<Value, String> {
        #[cfg(windows)]
        {
            let install = self.checked_raishot(&guard)?;
            let program = install.cli().to_owned();
            let transfer =
                native::Transfer::prepare_overlay(self, item, &guard, &std::env::temp_dir())?;
            native::start(self.clone(), guard, transfer, program, install)
        }
        #[cfg(not(windows))]
        {
            let _ = (item, guard);
            Err(tr("仅支持 Windows。", "Windows only.").into())
        }
    }

    // An editor intentionally keeps the list's input protection active. Its own
    // lease and the original presentation must both survive the image handoff.
    #[cfg(any(windows, all(target_os = "macos", feature = "fusion")))]
    pub fn editor_image_session_current(
        &self,
        session: &str,
        (hwnd, presentation, window, visible): (isize, u64, u64, bool),
    ) -> bool {
        let inner = self.inner.lock();
        visible
            && hwnd != 0
            && inner.sessions.contains(session)
            && inner.host_hwnd == hwnd
            && inner.chrome_presentation_epochs[0] == presentation
            && inner.chrome_input_epochs[0].window == window
            && inner.window_runtime_ready
            && inner.clipboard_web_view_ready
            && inner.window_visible
            && !inner.is_collapsed
            && !inner.edge_tucked
    }

    /// Read on the editor worker, never through an image URL or the pasteboard.
    /// Only live, local library items get an annotation fingerprint. Synced
    /// attachments and isolated previews stay read-only.
    #[cfg(all(target_os = "macos", feature = "fusion"))]
    pub fn macos_editor_image(
        &self,
        id: &str,
        favorite: bool,
        revision: &str,
        session: &str,
    ) -> Result<(Vec<u8>, Option<String>), String> {
        use super::super::{macos_local_paths, validate_edit_revision};
        use crate::model::{sha256_hex, ClipKind};
        use std::{path::PathBuf, sync::Arc};

        let stale = || tr(
            "图片或编辑会话已变化，请重新打开此条目。",
            "The image or edit session changed. Reopen the item.",
        ).to_owned();
        if id.is_empty() || revision.is_empty() || session.is_empty() {
            return Err(stale());
        }
        let (store, paths) = {
            let inner = self.inner.lock();
            if !inner.sessions.contains(session) {
                return Err(stale());
            }
            (inner.store.clone(), inner.paths.clone())
        };
        let expected = serde_json::json!({ "expectedRevision": revision });
        let source = || -> Result<_, String> {
            let db = store.lock();
            let (path, hash) = if favorite {
                let item = db.get_favor(id).map_err(|_| stale())?;
                if item.is_folder || item.kind != ClipKind::ImageClipItem {
                    return Err(stale());
                }
                validate_edit_revision(&expected, &item, item.storage_revision.as_deref())
                    .map_err(|_| stale())?;
                (item.image_path, None)
            } else {
                let item = db.get_clip(id).map_err(|_| stale())?;
                if item.kind != ClipKind::ImageClipItem {
                    return Err(stale());
                }
                validate_edit_revision(&expected, &item, item.storage_revision.as_deref())
                    .map_err(|_| stale())?;
                (item.image_path, Some(item.content_hash))
            };
            Ok((PathBuf::from(path.ok_or_else(stale)?), hash, db.is_core_store()))
        };
        let original = source()?;
        let (path, hash, isolated) = &original;
        let library = path.starts_with(&paths.image_library)
            && paths.is_allowed_image_content_file(path);
        let bytes = if library {
            macos_local_paths::read_local_image(path, 64 * 1024 * 1024).ok_or_else(|| tr(
                "请确认图片位于本机且未超过 64 MiB。",
                "Check that the image is local and no larger than 64 MiB.",
            ).to_owned())?
        } else if favorite && !*isolated
            && path.starts_with(paths.data_root.join("WebDavSync").join("attachments"))
            && macos_local_paths::open_for_reveal(path, true).is_some()
        {
            crate::webdav_favorites::read_synced_image(&paths, path).map_err(|_| stale())?
        } else {
            return Err(stale());
        };
        let digest = sha256_hex(&bytes);
        if hash.as_ref().is_some_and(|stored| {
            stored.len() == 64 && !stored.eq_ignore_ascii_case(&digest)
        }) || source()? != original {
            return Err(stale());
        }
        let eligible = library && !*isolated && !self.keyboard_input_qa
            && !crate::clipboard::is_headless() && !crate::NATIVE_ACCEPTANCE_BUILD
            && std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() != Ok("1");
        let inner = self.inner.lock();
        if !Arc::ptr_eq(&store, &inner.store) || !inner.sessions.contains(session) {
            return Err(stale());
        }
        Ok((bytes, eligible.then_some(digest)))
    }

    #[cfg(windows)]
    fn editor_image_guard(
        &self,
        session: &str,
        is_active: impl Fn() -> bool + Send + Sync + 'static,
    ) -> ImageGuard {
        let host = self.clone();
        let session = session.to_owned();
        let presentation = self.native_clipboard_presentation_stamp();
        std::sync::Arc::new(move || {
            // 列表恢复浏览焦点时会重置共享的编辑标志。编辑器按本条记录的
            // 独立会话和一次性请求核验，换项、关闭或宿主重新呈现后均失效。
            if !is_active() || !host.editor_image_session_current(&session, presentation) {
                return Err(tr(
                    "图片编辑会话已失效。",
                    "The image editing session has ended.",
                )
                .into());
            }
            Ok(())
        })
    }

    /// 右侧编辑器只可标注当前记录的只读副本。调用方在切换记录或关闭时撤销本次请求。
    pub fn edit_image_from_editor_guarded(
        &self,
        id: &str,
        favorite: bool,
        session: &str,
        is_active: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Result<(), String> {
        #[cfg(windows)]
        {
            let guard = self.editor_image_guard(session, is_active);
            self.send_record_image(id, favorite, native::Mode::Edit, guard)
                .map(|_| ())
        }
        #[cfg(not(windows))]
        {
            let _ = (id, favorite, session, is_active);
            Err(tr("仅支持 Windows。", "Windows only.").into())
        }
    }

    #[cfg(windows)]
    fn send_record_image(
        &self,
        id: &str,
        favorite: bool,
        mode: native::Mode,
        request: impl ImageTicket + 'static,
    ) -> Result<Value, String> {
        let install = self.checked_raishot(&request)?;
        let program = install.cli().to_owned();
        let transfer =
            native::Transfer::prepare(self, id, favorite, mode, &request, &std::env::temp_dir())?;
        // 工作进程结束前保留只读副本，UI 和 GPUI 后台执行器只等进程创建。
        native::start(self.clone(), request, transfer, program, install)
    }

    pub fn send_image_to_raishot_native(
        &self,
        id: &str,
        favorite: bool,
        mode: &str,
        request: &NativeClipboardActionRequest,
    ) -> Result<Value, String> {
        #[cfg(windows)]
        {
            self.send_record_image(id, favorite, native::Mode::parse(mode)?, request.clone())
        }
        #[cfg(not(windows))]
        {
            let _ = (id, favorite, mode, request);
            Err(tr("仅支持 Windows。", "Windows only.").into())
        }
    }

    /// 仅供原生悬浮预览使用。沿用列表票据与单图只读副本，按屏幕物理像素定位贴图。
    #[cfg(all(windows, feature = "fusion"))]
    pub fn edit_hover_image_native(
        &self,
        id: &str,
        favorite: bool,
        bounds: [i32; 4],
        request: &NativeClipboardActionRequest,
    ) -> Result<Value, String> {
        // Editing from hover normally opens a pinned editor at the preview.
        // The ordinary editor works without creating a persistent pin.
        let mode = if self.image_pin_enabled() {
            native::Mode::pin_edit(bounds)?
        } else {
            native::Mode::Edit
        };
        self.send_record_image(id, favorite, mode, request.clone())
    }

    /// 菜单和实际交接共用同一份工具与张数限制。非融合版本的外部 CLI 没有这一协议。
    pub fn history_image_tool_available(tool: &str, count: usize) -> bool {
        #[cfg(all(windows, feature = "fusion"))]
        {
            native::Mode::history_tool(tool, count).is_some()
        }
        #[cfg(not(all(windows, feature = "fusion")))]
        {
            let _ = (tool, count);
            false
        }
    }

    /// 保留选择顺序，任一图片不可用时整组拒绝，不能静默丢图或退回桌面采集。
    pub fn open_history_image_tool_native(
        &self,
        ids: &[String],
        tool: &str,
        request: &NativeClipboardActionRequest,
    ) -> Result<Value, String> {
        #[cfg(all(windows, feature = "fusion"))]
        {
            let install = self.checked_raishot(request)?;
            let program = install.cli().to_owned();
            let transfer =
                native::Transfer::prepare_history(self, ids, tool, request, &std::env::temp_dir())?;
            native::start(self.clone(), request.clone(), transfer, program, install)
        }
        #[cfg(not(all(windows, feature = "fusion")))]
        {
            let _ = (ids, tool, request);
            Err(tr("不支持的图片操作。", "Unsupported image operation.").into())
        }
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use crate::{
        model::{sha256_hex, ClipKind},
        storage_core::resources::{self, LocatorBase, ResourceResolver},
    };
    use serde_json::json;
    use std::{
        fs::{File, OpenOptions},
        io::{Cursor, Read, Write},
        os::windows::{fs::OpenOptionsExt, process::CommandExt},
        path::{Path, PathBuf},
        process::{Command, Stdio},
        sync::Arc,
    };

    const MAX_BYTES: u64 = 32 * 1024 * 1024;
    const MAX_PIXELS: u64 = 32_000_000;

    fn invalid() -> String {
        tr(
            "无法读取这张图片，请确认它仍在本机图库中。",
            "This image is no longer readable in the local library.",
        )
        .into()
    }

    fn changed() -> String {
        tr(
            "图片已变更，请重新选择。",
            "The image changed. Select it again.",
        )
        .into()
    }

    fn temporary_error() -> String {
        tr(
            "无法创建只读图片副本，请检查本机临时目录。",
            "Cannot create a read-only image copy. Check the local temporary folder.",
        )
        .into()
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum Mode {
        Pin,
        Edit,
        #[cfg(feature = "fusion")]
        PinEdit([i32; 4]),
        #[cfg(feature = "fusion")]
        PinSet,
        #[cfg(feature = "fusion")]
        View,
        #[cfg(feature = "fusion")]
        Tool(&'static str),
    }
    impl Mode {
        pub(super) fn parse(value: &str) -> Result<Self, String> {
            match value {
                "pin" => Ok(Self::Pin),
                "edit" => Ok(Self::Edit),
                _ => Err(tr("不支持的图片操作。", "Unsupported image operation.").into()),
            }
        }
        fn flag(self) -> &'static str {
            match self {
                Self::Pin => "--pin-file",
                Self::Edit => "--edit-file",
                #[cfg(feature = "fusion")]
                Self::PinEdit(_) => "--pin-edit-file",
                #[cfg(feature = "fusion")]
                Self::PinSet => "--pin-files",
                #[cfg(feature = "fusion")]
                Self::View => "--view-image",
                #[cfg(feature = "fusion")]
                Self::Tool(_) => "--open-tool",
            }
        }

        #[cfg(feature = "fusion")]
        pub(super) fn pin_edit(bounds: [i32; 4]) -> Result<Self, String> {
            let [x, y, width, height] = bounds;
            // Same physical side limit as RustShot's MAX_PIN_WINDOW_SIDE.
            if !(1..=16_384).contains(&width)
                || !(1..=16_384).contains(&height)
                || x.checked_add(width).is_none()
                || y.checked_add(height).is_none()
            {
                return Err(tr("图片预览位置无效。", "Invalid image preview bounds.").into());
            }
            Ok(Self::PinEdit(bounds))
        }

        #[cfg(feature = "fusion")]
        fn is_pin(self) -> bool {
            matches!(self, Self::Pin | Self::PinEdit(_) | Self::PinSet)
        }

        #[cfg(feature = "fusion")]
        pub(super) fn history_tool(tool: &str, count: usize) -> Option<Self> {
            // 对应 RustShot tool_registry。批量导出也限制在一次 128 张，控制临时文件和命令长度。
            match (tool, count) {
                ("pin", 2..=8) => Some(Self::PinSet),
                ("view", 1) => Some(Self::View),
                ("adjust", 1) => Some(Self::Tool("adjust")),
                ("measure", 1) => Some(Self::Tool("measure")),
                ("barcode", 1) => Some(Self::Tool("barcode")),
                ("split", 1) => Some(Self::Tool("split")),
                ("compare", 2) => Some(Self::Tool("compare")),
                ("collage", 2..=128) => Some(Self::Tool("collage")),
                ("pdf", 1..=128) => Some(Self::Tool("pdf")),
                ("batch", 1..=128) => Some(Self::Tool("batch")),
                _ => None,
            }
        }
    }

    // 仍以历史 / 收藏各自的记录为准。两种来源可以有相同 ID。
    #[derive(PartialEq)]
    struct Source {
        locator: String,
        revision: Option<String>,
        content_hash: Option<String>,
        parent: Option<String>,
    }
    impl Source {
        fn lookup(host: &HostState, id: &str, favorite: bool) -> Result<Self, String> {
            if id.is_empty() {
                return Err(invalid());
            }
            let store = host.store();
            let db = store.lock();
            let (path, revision, content_hash, parent) = if favorite {
                let row = db.get_favor(id).map_err(|_| invalid())?;
                if row.is_folder || row.kind != ClipKind::ImageClipItem {
                    return Err(invalid());
                }
                let path = if cfg!(feature = "fusion") && db.is_core_store() {
                    db.core_output_favor(&row)
                        .map_err(|_| invalid())?
                        .image_path
                } else {
                    row.image_path
                };
                (path, row.storage_revision, None, row.parent_id)
            } else {
                let row = db.get_clip(id).map_err(|_| invalid())?;
                if row.kind != ClipKind::ImageClipItem {
                    return Err(invalid());
                }
                // 核心库可能保存相对定位符。只投影到当前数据目录，CAS 仍取原记录。
                let path = if cfg!(feature = "fusion") && db.is_core_store() {
                    db.core_output_clip(&row).map_err(|_| invalid())?.image_path
                } else {
                    row.image_path
                };
                (path, row.storage_revision, Some(row.content_hash), None)
            };
            Ok(Self {
                locator: path.filter(|p| !p.is_empty()).ok_or_else(invalid)?,
                revision,
                content_hash,
                parent,
            })
        }
    }

    fn extension(bytes: &[u8]) -> Result<&'static str, String> {
        // 历史文件有时都叫 .png，即使原始字节实际是 JPEG 或 GIF。按内容
        // 选择后缀，保留原始编码、透明度、元数据和多帧内容。
        use image::ImageFormat;
        let format = image::guess_format(bytes).map_err(|_| invalid())?;
        let suffix = match format {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Gif => "gif",
            ImageFormat::Bmp => "bmp",
            ImageFormat::WebP => "webp",
            ImageFormat::Tiff => "tiff",
            _ => {
                return Err(tr(
                    "暂不支持这种图片格式。",
                    "This image format is not supported.",
                )
                .into())
            }
        };
        let reader = || image::ImageReader::with_format(Cursor::new(bytes), format);
        let (w, h) = reader().into_dimensions().map_err(|_| invalid())?;
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS {
            return Err(tr(
                "图片尺寸超出 3200 万像素限制。",
                "Image exceeds 32 million pixels.",
            )
            .into());
        }
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(MAX_PIXELS * 8);
        let mut decoder = reader();
        decoder.limits(limits);
        decoder.decode().map_err(|_| invalid())?;
        Ok(suffix)
    }

    struct SnapshotDirectory {
        path: PathBuf,
        guards: Vec<File>,
        private: bool,
    }
    impl SnapshotDirectory {
        fn open(dir: &Path) -> Result<Self, String> {
            let (path, guards) =
                resources::hold_local_directory(dir).map_err(|_| temporary_error())?;
            Ok(Self {
                path,
                guards,
                private: false,
            })
        }

        // 查看器会枚举同目录图片，因此不能把整个系统临时目录作为图片来源。
        #[cfg(feature = "fusion")]
        fn private(dir: &Path) -> Result<Self, String> {
            let parent = Self::open(dir)?;
            let path = parent
                .path
                .join(format!("eaclip-{}", uuid::Uuid::new_v4().simple()));
            std::fs::create_dir(&path).map_err(|_| temporary_error())?;
            let mut folder = Self::open(&path).inspect_err(|_| {
                let _ = std::fs::remove_dir(&path);
            })?;
            folder.private = true;
            Ok(folder)
        }
    }
    impl Drop for SnapshotDirectory {
        fn drop(&mut self) {
            if self.private {
                // 仅移除空目录。用户若主动在这里另存文件，绝不能跟随清理。
                drop(self.guards.pop());
                let _ = std::fs::remove_dir(&self.path);
            }
        }
    }

    // 只给独占的新文件设置 DELETE_ON_CLOSE，绝不按路径清理图片或递归删目录。
    // RaiShot 的 File::open 共享读、写和删除，能读这份禁止他人写入、替换的副本。
    struct Snapshot {
        path: PathBuf,
        _file: File,
        _directory: Arc<SnapshotDirectory>,
    }
    impl Snapshot {
        fn create(
            directory: Arc<SnapshotDirectory>,
            stem: &str,
            bytes: &[u8],
            suffix: &str,
        ) -> Result<Self, String> {
            let path = directory.path.join(format!("{stem}.{suffix}"));
            if path.to_str().is_none() {
                return Err(temporary_error());
            }
            let mut file = OpenOptions::new()
                .create_new(true)
                .read(true)
                .write(true)
                .share_mode(1)
                .custom_flags(0x0400_0000 | 0x0020_0000 | 0x0010_0000)
                .open(&path)
                .map_err(|_| temporary_error())?;
            file.write_all(bytes)
                .and_then(|_| file.flush())
                .map_err(|_| temporary_error())?;
            // 与目标进程相同的打开方式，逐块确认落盘字节，无额外整图分配。
            let mut reader = File::open(&path).map_err(|_| temporary_error())?;
            if reader.metadata().map_err(|_| temporary_error())?.len() != bytes.len() as u64 {
                return Err(temporary_error());
            }
            let mut buffer = [0u8; 65536];
            for chunk in bytes.chunks(buffer.len()) {
                reader
                    .read_exact(&mut buffer[..chunk.len()])
                    .map_err(|_| temporary_error())?;
                if &buffer[..chunk.len()] != chunk {
                    return Err(temporary_error());
                }
            }
            Ok(Self {
                path,
                _file: file,
                _directory: directory,
            })
        }
    }

    pub(super) struct ImageInput {
        id: String,
        favorite: bool,
        source: Source,
        _original: File,
        snapshot: Snapshot,
    }
    impl ImageInput {
        pub(super) fn prepare(
            host: &HostState,
            id: &str,
            favorite: bool,
            request: &impl ImageTicket,
            dir: &Path,
        ) -> Result<Self, String> {
            Self::prepare_with(host, id, favorite, request, |bytes, suffix| {
                let directory = Arc::new(SnapshotDirectory::open(dir)?);
                let stem = format!("eaclip-{}", uuid::Uuid::new_v4().simple());
                Snapshot::create(directory, &stem, bytes, suffix)
            })
        }

        fn prepare_with(
            host: &HostState,
            id: &str,
            favorite: bool,
            request: &impl ImageTicket,
            copy: impl FnOnce(&[u8], &str) -> Result<Snapshot, String>,
        ) -> Result<Self, String> {
            request.verify(host)?;
            let source = Source::lookup(host, id, favorite)?;
            let paths = host.inner.lock().paths.clone();
            if !paths.is_allowed_image_content_file(Path::new(&source.locator)) {
                return Err(invalid());
            }
            let (library, _guards) =
                resources::hold_local_directory(&paths.image_library).map_err(|_| invalid())?;
            let resolver = ResourceResolver::new(&library, &[]).map_err(|_| invalid())?;
            let mut original = resolver
                .open_local(&source.locator, LocatorBase::Absolute)
                .map_err(|_| invalid())?;
            let len = original.metadata().map_err(|_| invalid())?.len();
            if len > MAX_BYTES {
                return Err(tr("图片超过 32 MiB。", "Image exceeds 32 MiB.").into());
            }
            let mut bytes = Vec::with_capacity(len as usize);
            Read::by_ref(&mut original)
                .take(MAX_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| invalid())?;
            if bytes.len() as u64 != len {
                return Err(changed());
            }
            // 旧资料可能没有摘要或仅有 MD5。仅将 SHA-256 与原始字节直接对照。
            if let Some(expected) = source.content_hash.as_deref().filter(|v| v.len() == 64) {
                if !expected.eq_ignore_ascii_case(&sha256_hex(&bytes)) {
                    return Err(changed());
                }
            }
            let suffix = extension(&bytes)?;
            request.verify(host)?;
            let snapshot = copy(&bytes, suffix)?;
            Ok(Self {
                id: id.into(),
                favorite,
                source,
                _original: original,
                snapshot,
            })
        }
        fn verify(&self, host: &HostState, request: &impl ImageTicket) -> Result<(), String> {
            if self.source != Source::lookup(host, &self.id, self.favorite)? {
                return Err(changed());
            }
            request.verify(host)
        }

        pub(super) fn recognize(
            self,
            host: &HostState,
            request: &NativeClipboardActionRequest,
            run: impl FnOnce(&Path) -> Result<String, String>,
        ) -> Result<(String, String), String> {
            self.verify(host, request)?;
            let text = run(&self.snapshot.path)?;
            // 识别期间用户可能切页、移动或删除原图。仍持有原文件与副本的句柄。
            self.verify(host, request)?;
            Ok((self.source.parent.unwrap_or_default(), text))
        }
    }

    pub(super) struct Transfer {
        mode: Mode,
        images: Vec<ImageInput>,
    }

    impl Transfer {
        pub(super) fn prepare(
            host: &HostState,
            id: &str,
            favorite: bool,
            mode: Mode,
            request: &impl ImageTicket,
            dir: &Path,
        ) -> Result<Self, String> {
            Ok(Self {
                mode,
                images: vec![ImageInput::prepare(host, id, favorite, request, dir)?],
            })
        }

        #[cfg(feature = "fusion")]
        pub(super) fn prepare_history(
            host: &HostState,
            ids: &[String],
            tool: &str,
            request: &NativeClipboardActionRequest,
            dir: &Path,
        ) -> Result<Self, String> {
            let mode = Mode::history_tool(tool, ids.len()).ok_or_else(|| {
                tr(
                    "所选图片数量不适用于此工具。",
                    "Invalid image selection for this tool.",
                )
                .to_owned()
            })?;
            request.verify(host)?;
            let folder = Arc::new(SnapshotDirectory::private(dir)?);
            let mut remaining = 256 * 1024 * 1024usize;
            let mut images = Vec::with_capacity(ids.len());
            for (index, id) in ids.iter().enumerate() {
                let image = ImageInput::prepare_with(host, id, false, request, |bytes, suffix| {
                    remaining = remaining.checked_sub(bytes.len()).ok_or_else(|| {
                        tr(
                            "所选图片合计超过 256 MiB。",
                            "Selected images exceed 256 MiB in total.",
                        )
                        .to_owned()
                    })?;
                    let stem = format!("Image-{:03}", index + 1);
                    Snapshot::create(folder.clone(), &stem, bytes, suffix)
                })?;
                images.push(image);
            }
            Ok(Self { mode, images })
        }

        #[cfg(feature = "fusion")]
        pub(super) fn prepare_overlay(
            host: &HostState,
            item: &crate::model::ClipRecord,
            guard: &ImageGuard,
            dir: &Path,
        ) -> Result<Self, String> {
            if item.kind != ClipKind::ImageClipItem || item.id.is_empty() {
                return Err(invalid());
            }
            let transfer = Self::prepare(host, &item.id, false, Mode::Pin, guard, dir)?;
            // 便捷粘贴在按下时选择，松开时才执行。期间同 ID 的替换也须拒绝。
            let source = &transfer.images[0].source;
            if source.revision != item.storage_revision
                || source.content_hash.as_deref() != Some(item.content_hash.as_str())
                || (source.revision.is_none()
                    && item.image_path.as_deref() != Some(source.locator.as_str()))
            {
                return Err(changed());
            }
            Ok(transfer)
        }

        fn checked_command(
            self,
            host: &HostState,
            request: &impl ImageTicket,
            exe: &Path,
        ) -> Result<(Command, Vec<Snapshot>), String> {
            let mut cmd = Command::new(exe);
            #[cfg(feature = "fusion")]
            {
                if !host.image_pin_enabled() {
                    if self.mode.is_pin() {
                        return Err(tr("截图与贴图已关闭。", "Capture and pinning are disabled.").into());
                    }
                    // The image worker deliberately has no access to the host's settings.
                    cmd.env("EACLIP_CLIPBOARD_ONLY", "1");
                }
                if !install::is_current(exe) {
                    return Err(invalid());
                }
                cmd.arg(crate::fusion::WORKER_ARG);
            }
            cmd.current_dir(exe.parent().ok_or_else(invalid)?)
                .arg(self.mode.flag())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(0x0800_0000); // CREATE_NO_WINDOW：只隐藏控制台。
            #[cfg(feature = "fusion")]
            if let Mode::Tool(tool) = self.mode {
                cmd.arg(tool);
            }
            cmd.args(self.images.iter().map(|image| &image.snapshot.path));
            #[cfg(feature = "fusion")]
            if let Mode::PinEdit([x, y, width, height]) = self.mode {
                cmd.arg("--preview-bounds")
                    .arg(format!("{x},{y},{width},{height}"));
            }
            #[cfg(feature = "fusion")]
            if matches!(self.mode, Mode::Tool(_) | Mode::View | Mode::PinSet) {
                use std::os::windows::ffi::OsStrExt;
                // 原生路径不含双引号，参数均不以反斜线结尾。每项预留引号和分隔符，末尾含 NUL。
                let units: usize = std::iter::once(cmd.get_program())
                    .chain(cmd.get_args())
                    .map(|arg| arg.encode_wide().count() + 3)
                    .sum();
                if units > 32_767 {
                    return Err(tr(
                        "图片路径总长度超出限制，请减少所选图片。",
                        "Image paths are too long. Select fewer images.",
                    )
                    .into());
                }
                // 工作进程另存结果时不应默认落在这组临时副本旁。
                cmd.env(
                    "EACLIP_HISTORY_IMAGE_DIR",
                    &self.images[0].snapshot._directory.path,
                );
            }
            for image in &self.images {
                image.verify(host, request)?;
            }
            Ok((
                cmd,
                self.images
                    .into_iter()
                    .map(|image| image.snapshot)
                    .collect(),
            ))
        }
    }

    pub(super) fn start(
        host: HostState,
        request: impl ImageTicket + 'static,
        transfer: Transfer,
        exe: PathBuf,
        guard: impl Send + 'static,
    ) -> Result<Value, String> {
        let failed = || tr("无法打开图片工具。", "Could not open the image tool.").to_owned();
        let (sent, received) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("clip-raishot".into())
            .spawn(move || {
                let _program_guard = guard;
                #[cfg(feature = "fusion")]
                let pin = transfer.mode.is_pin();
                let launch = transfer.checked_command(&host, &request, &exe).and_then(
                    |(mut command, snapshot)| {
                        command
                            .spawn()
                            .map(|child| (child, snapshot))
                            .map_err(|_| failed())
                    },
                );
                drop(request);
                drop(host);
                match launch {
                    Err(error) => {
                        let _ = sent.send(Err(error));
                    }
                    Ok((mut child, _snapshot)) => {
                        #[cfg(feature = "fusion")]
                        if pin { crate::fusion::register_pin(child.id()); }
                        #[cfg(feature = "fusion")]
                        unsafe {
                            let _ =
                                windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(
                                    child.id(),
                                );
                        }
                        let _ = sent.send(Ok(json!({"ok":true,"state":"started"})));
                        let _ = child.wait();
                    }
                }
            })
            .map_err(|_| failed())?;
        received.recv().map_err(|_| failed())?
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::{
            model::{ClipRecord, FavorRecord},
            paths::AppPaths,
        };
        use std::fs;
        #[cfg(not(feature = "fusion"))]
        use std::time::{Duration, Instant};

        struct Fixture {
            host: HostState,
            request: NativeClipboardActionRequest,
            history: ClipRecord,
            favorite: FavorRecord,
            root: tempfile::TempDir,
        }
        fn picture(kind: image::ImageFormat, red: u8) -> Vec<u8> {
            let pixels = image::RgbImage::from_pixel(12, 9, image::Rgb([red, 34, 120]));
            let mut data = Cursor::new(Vec::new());
            pixels.write_to(&mut data, kind).unwrap();
            data.into_inner()
        }
        fn fixture() -> Fixture {
            crate::clipboard::force_headless(true);
            let base = Path::new(env!("CARGO_MANIFEST_DIR"))
                .ancestors()
                .nth(3)
                .unwrap()
                .join(".tmp");
            fs::create_dir_all(&base).unwrap();
            let root = tempfile::Builder::new()
                .prefix("raishot-hand-")
                .tempdir_in(base)
                .unwrap();
            let data = root.path().join("data");
            fs::create_dir(&data).unwrap();
            let host =
                HostState::open_isolated_visual(AppPaths::from_data_root(data.clone()), 29065)
                    .unwrap();
            host.set_window_runtime_ready(true);
            host.set_clipboard_web_view_ready(true);
            {
                let mut inner = host.inner.lock();
                inner.host_hwnd = 100;
                inner.window_visible = true;
                inner.ui.clipboard_route = "/clipboard".into();
            }
            let request = host.capture_native_clipboard_action(None).unwrap();
            let mut history = ClipRecord::new_text("", "raishot-fixture");
            history.kind = ClipKind::ImageClipItem;
            let path = data.join("Image/Temp/原始 & #%.png");
            let raw = picture(image::ImageFormat::Jpeg, 100);
            fs::write(&path, &raw).unwrap();
            history.image_path = Some(path.to_str().unwrap().into());
            history.content_hash = sha256_hex(&raw);
            host.store().lock().insert_clip(&history, true).unwrap();

            let mut favorite = FavorRecord::from_clip(&history, None);
            favorite.id.clone_from(&history.id);
            favorite.source_clip_id = None;
            let path = data.join("Image/收藏图.png");
            fs::write(&path, picture(image::ImageFormat::Png, 10)).unwrap();
            favorite.image_path = Some(path.to_str().unwrap().into());
            host.store().lock().insert_favor_checked(&favorite).unwrap();
            Fixture {
                host,
                request,
                history,
                favorite,
                root,
            }
        }
        impl Fixture {
            fn prepare(&self, favorite: bool, mode: Mode) -> Result<Transfer, String> {
                Transfer::prepare(
                    &self.host,
                    &self.history.id,
                    favorite,
                    mode,
                    &self.request,
                    self.root.path(),
                )
            }

            #[cfg(feature = "fusion")]
            fn history_tool(&self, tool: &str, ids: &[String]) -> Result<Transfer, String> {
                Transfer::prepare_history(&self.host, ids, tool, &self.request, self.root.path())
            }
        }

        #[cfg(feature = "fusion")]
        #[test]
        fn clipboard_only_rejects_prepared_pins_but_keeps_the_image_editor() {
            let f = fixture();
            let exe = std::env::current_exe().unwrap();
            let pin = f.prepare(false, Mode::Pin).unwrap();
            let hover = f.prepare(true, Mode::pin_edit([0, 0, 300, 200]).unwrap()).unwrap();
            f.host.set_capture_enabled(false).unwrap();
            for transfer in [pin, hover] {
                assert!(transfer.checked_command(&f.host, &f.request, &exe).is_err());
            }
            let edit = f.prepare(true, Mode::Edit).unwrap();
            let (cmd, _images) = edit.checked_command(&f.host, &f.request, &exe).unwrap();
            assert!(cmd.get_envs().any(|(name, value)| {
                name == "EACLIP_CLIPBOARD_ONLY" && value == Some(std::ffi::OsStr::new("1"))
            }));
        }

        #[cfg(feature = "fusion")]
        #[test]
        fn hover_pin_edit_validates_physical_bounds_and_stays_out_of_menu_commands() {
            assert!(Mode::pin_edit([-1920, -180, 1, 16_384]).unwrap().is_pin());
            assert!(Mode::pin_edit([i32::MAX - 16_384, 0, 16_384, 1]).is_ok());
            for bounds in [
                [0, 0, 0, 1],
                [0, 0, 1, -1],
                [0, 0, 16_385, 1],
                [0, 0, 1, 16_385],
                [i32::MAX, 0, 1, 1],
                [0, i32::MAX - 4, 1, 5],
            ] {
                assert!(Mode::pin_edit(bounds).is_err(), "{bounds:?}");
            }
            for key in ["pin-edit", "--pin-edit-file"] {
                assert!(Mode::parse(key).is_err());
                assert!(Mode::history_tool(key, 1).is_none());
            }
            assert!(!Mode::Edit.is_pin());
            assert!(Mode::Pin.is_pin() && Mode::PinSet.is_pin());
        }

        #[cfg(feature = "fusion")]
        #[test]
        fn hover_pin_edit_uses_the_displayed_library_snapshot_and_original_ticket() {
            use std::ffi::OsStr;
            let f = fixture();
            let exe = std::env::current_exe().unwrap();
            let bounds = [-1720, -24, 640, 480];
            let mode = Mode::pin_edit(bounds).unwrap();
            for (favorite, original) in [
                (false, &f.history.image_path),
                (true, &f.favorite.image_path),
            ] {
                let transfer = f.prepare(favorite, mode).unwrap();
                let path = transfer.images[0].snapshot.path.clone();
                let (cmd, copy) = transfer.checked_command(&f.host, &f.request, &exe).unwrap();
                assert_eq!(
                    cmd.get_args().collect::<Vec<_>>(),
                    [
                        OsStr::new(crate::fusion::WORKER_ARG),
                        OsStr::new("--pin-edit-file"),
                        path.as_os_str(),
                        OsStr::new("--preview-bounds"),
                        OsStr::new("-1720,-24,640,480"),
                    ]
                );
                assert_eq!(
                    fs::read(&path).unwrap(),
                    fs::read(original.as_ref().unwrap()).unwrap()
                );
                assert!(OpenOptions::new().write(true).open(&path).is_err());
                drop(copy);
                assert!(!path.exists());
            }
            // 隔离宿主不能启动工作进程，即使图片和票据有效。
            assert!(f
                .host
                .edit_hover_image_native(&f.history.id, false, bounds, &f.request)
                .is_err());
            let transfer = f.prepare(true, mode).unwrap();
            let path = transfer.images[0].snapshot.path.clone();
            f.host.inner.lock().window_visible = false;
            assert!(transfer.checked_command(&f.host, &f.request, &exe).is_err());
            assert!(!path.exists());
        }

        #[cfg(feature = "fusion")]
        #[test]
        fn history_image_tool_limits_match_the_worker_and_reject_other_commands() {
            for (tool, min, max) in [
                ("pin", 2, 8),
                ("view", 1, 1),
                ("adjust", 1, 1),
                ("split", 1, 1),
                ("measure", 1, 1),
                ("barcode", 1, 1),
                ("compare", 2, 2),
                ("collage", 2, 128),
                ("pdf", 1, 128),
                ("batch", 1, 128),
            ] {
                for count in [0, 1, 2, 3, 8, 9, 128, 129, usize::MAX] {
                    assert_eq!(
                        HostState::history_image_tool_available(tool, count),
                        (min..=max).contains(&count),
                        "{tool} {count}"
                    );
                }
            }
            for tool in ["--capture", "pin", "edit", "gif", "pdf --at", ""] {
                assert!(!HostState::history_image_tool_available(tool, 1));
            }
        }

        #[cfg(feature = "fusion")]
        #[test]
        fn history_image_tool_preserves_order_encoding_and_only_cleans_its_own_copies() {
            use std::ffi::OsStr;
            let f = fixture();
            let mut second = ClipRecord::new_text("", "image-tool");
            second.kind = ClipKind::ImageClipItem;
            let png = picture(image::ImageFormat::Png, 41);
            let original = f.root.path().join("data/Image/Temp/第二张.png");
            fs::write(&original, &png).unwrap();
            second.image_path = Some(original.to_str().unwrap().to_string());
            second.content_hash = sha256_hex(&png);
            f.host.store().lock().insert_clip(&second, true).unwrap();
            let ids = [second.id, f.history.id.clone()];
            let transfer = f.history_tool("compare", &ids).unwrap();
            let exe = std::env::current_exe().unwrap();
            let (cmd, snapshots) = transfer.checked_command(&f.host, &f.request, &exe).unwrap();
            let a = &snapshots[0].path;
            let b = &snapshots[1].path;
            let folder = a.parent().unwrap().to_owned();
            assert_ne!(folder, f.root.path());
            assert_eq!(b.parent(), Some(folder.as_path()));
            assert_eq!(a.file_name().unwrap(), "Image-001.png");
            assert_eq!(b.file_name().unwrap(), "Image-002.jpg");
            assert_eq!(fs::read(a).unwrap(), png);
            assert_eq!(
                fs::read(b).unwrap(),
                fs::read(f.history.image_path.as_ref().unwrap()).unwrap()
            );
            assert_eq!(
                cmd.get_args().collect::<Vec<_>>(),
                [
                    OsStr::new(crate::fusion::WORKER_ARG),
                    OsStr::new("--open-tool"),
                    OsStr::new("compare"),
                    a.as_os_str(),
                    b.as_os_str(),
                ]
            );
            assert!(cmd.get_envs().any(|(name, value)| {
                name == "EACLIP_HISTORY_IMAGE_DIR" && value == Some(folder.as_os_str())
            }));
            drop(snapshots);
            assert!(!folder.exists());
            let pins = f.history_tool("pin", &ids).unwrap();
            let (cmd, snapshots) = pins.checked_command(&f.host, &f.request, &exe).unwrap();
            assert_eq!(
                cmd.get_args().collect::<Vec<_>>(),
                [
                    OsStr::new(crate::fusion::WORKER_ARG),
                    OsStr::new("--pin-files"),
                    snapshots[0].path.as_os_str(),
                    snapshots[1].path.as_os_str(),
                ]
            );
            drop(snapshots);
            assert_eq!(fs::read(original).unwrap(), png);
            let view = f.history_tool("view", &ids[..1]).unwrap();
            let (cmd, snapshots) = view.checked_command(&f.host, &f.request, &exe).unwrap();
            let image = snapshots[0].path.clone();
            assert_eq!(
                cmd.get_args().collect::<Vec<_>>(),
                [
                    OsStr::new(crate::fusion::WORKER_ARG),
                    OsStr::new("--view-image"),
                    image.as_os_str(),
                ]
            );
            let output = image.with_file_name("output.png");
            fs::write(&output, &png).unwrap();
            drop(snapshots);
            assert!(!image.exists());
            assert_eq!(fs::read(output).unwrap(), png);
            assert!(f
                .host
                .open_history_image_tool_native(&ids, "collage", &f.request)
                .is_err());
        }

        #[cfg(feature = "fusion")]
        #[test]
        fn history_image_tool_aborts_whole_selection_on_partial_failure_or_retirement() {
            let f = fixture();
            let text = ClipRecord::new_text("text", "image-tool");
            f.host.store().lock().insert_clip(&text, true).unwrap();
            let entries = || fs::read_dir(f.root.path()).unwrap().count();
            let before = entries();
            for other in [text.id, "missing".into(), String::new()] {
                assert!(f
                    .history_tool("collage", &[f.history.id.clone(), other])
                    .is_err());
                assert_eq!(entries(), before);
            }
            let exe = std::env::current_exe().unwrap();
            let prepare = || {
                f.history_tool("pdf", std::slice::from_ref(&f.history.id))
                    .unwrap()
            };
            let mut too_long = prepare();
            too_long.images[0].snapshot.path = PathBuf::from("文".repeat(32_768));
            assert!(too_long.checked_command(&f.host, &f.request, &exe).is_err());
            assert_eq!(entries(), before);
            let stale = prepare();
            let deleted = prepare();
            f.host.inner.lock().window_visible = false;
            assert!(stale.checked_command(&f.host, &f.request, &exe).is_err());
            f.host.inner.lock().window_visible = true;
            f.host.store().lock().delete_clip(&f.history.id).unwrap();
            assert!(deleted.checked_command(&f.host, &f.request, &exe).is_err());
            assert_eq!(entries(), before);
        }

        #[test]
        fn editor_image_guard_keeps_list_protection_and_selects_the_requested_library() {
            let f = fixture();
            let session = f.host.create_session();
            let id = session["sessionId"].as_str().unwrap();
            {
                let mut inner = f.host.inner.lock();
                inner.ui.clipboard_editing = true;
                inner.spa_modal_open = true;
            }
            assert!(f.host.capture_native_clipboard_action(None).is_err());
            let guard = f.host.editor_image_guard(id, || true);
            for favorite in [false, true] {
                let transfer = Transfer::prepare(
                    &f.host,
                    &f.history.id,
                    favorite,
                    Mode::Edit,
                    &guard,
                    f.root.path(),
                )
                .unwrap();
                let path = transfer.images[0].snapshot.path.clone();
                let exe = std::env::current_exe().unwrap();
                let (cmd, snapshot) = transfer.checked_command(&f.host, &guard, &exe).unwrap();
                assert!(cmd.get_args().any(|arg| arg == "--edit-file"));
                assert_eq!(path.extension().unwrap(), if favorite { "png" } else { "jpg" });
                drop(snapshot);
                assert!(!path.exists());
            }
            assert!(f.host.capture_native_clipboard_action(None).is_err());
            // 隔离实例即使持有有效会话也不得实际启动图片工具。
            assert!(f
                .host
                .edit_image_from_editor_guarded(&f.history.id, false, id, || true)
                .is_err());
        }

        #[test]
        fn editor_image_guard_rejects_retirement_before_launch_and_releases_snapshot() {
            use std::sync::{
                atomic::{AtomicBool, Ordering},
                Arc,
            };

            let f = fixture();
            let session = f.host.create_session();
            let id = session["sessionId"].as_str().unwrap();
            let active = Arc::new(AtomicBool::new(true));
            let check = active.clone();
            let guard = f.host.editor_image_guard(id, move || check.load(Ordering::Acquire));
            let transfer = Transfer::prepare(
                &f.host,
                &f.history.id,
                false,
                Mode::Edit,
                &guard,
                f.root.path(),
            )
            .unwrap();
            let path = transfer.images[0].snapshot.path.clone();
            active.store(false, Ordering::Release);
            assert!(transfer
                .checked_command(&f.host, &guard, &std::env::current_exe().unwrap())
                .is_err());
            assert!(!path.exists());

            let guard = f.host.editor_image_guard(id, || true);
            f.host.inner.lock().chrome_presentation_epochs[0] += 1;
            assert!(guard().is_err());
            let guard = f.host.editor_image_guard(id, || true);
            assert!(guard().is_ok());
            f.host.delete_session(&session).unwrap();
            assert!(guard().is_err());
        }

        #[test]
        fn ocr_draft_is_editable_without_writing_history_or_favorites() {
            let f = fixture();
            let counts = || {
                let store = f.host.store();
                let db = store.lock();
                (
                    db.list_clips().unwrap().len(),
                    db.list_favors().unwrap().len(),
                )
            };
            let before = counts();
            for favorite in [false, true] {
                let image = ImageInput::prepare(
                    &f.host,
                    &f.history.id,
                    favorite,
                    &f.request,
                    f.root.path(),
                )
                .unwrap();
                let path = image.snapshot.path.clone();
                let text = "  测试文本\n另起一行  ";
                let (folder, draft) = image
                    .recognize(&f.host, &f.request, |p| {
                        assert_eq!(p, path);
                        assert!(p.exists());
                        assert_eq!(p.extension().unwrap(), if favorite { "png" } else { "jpg" });
                        Ok(text.into())
                    })
                    .unwrap();
                assert_eq!(draft, text);
                assert!(folder.is_empty());
                assert!(!path.exists());
                assert_eq!(counts(), before);
            }
            let saved = f
                .host
                .save_text_favorite("", "手动校对", "  新正文\n第二行  ")
                .unwrap();
            let id = saved["createdIds"][0].as_str().unwrap();
            let item = f.host.store().lock().get_favor(id).unwrap();
            assert_eq!(item.body_text.as_deref(), Some("  新正文\n第二行  "));
            assert_eq!(counts(), (before.0, before.1 + 1));
        }

        #[test]
        fn ocr_suggests_the_source_folder_but_rejects_moving_the_image_during_recognition() {
            let f = fixture();
            let folder = f
                .host
                .favor_folder_create(&json!({"title":"样图"}))
                .unwrap();
            let parent = folder["id"].as_str().unwrap();
            let id = &f.favorite.id;
            let mut row = f.host.store().lock().get_favor(id).unwrap();
            row.parent_id = Some(parent.to_owned());
            f.host.store().lock().save_favor(&row).unwrap();
            let prepare =
                || ImageInput::prepare(&f.host, id, true, &f.request, f.root.path()).unwrap();
            let (suggested, _) = prepare()
                .recognize(&f.host, &f.request, |_| Ok("第一行".into()))
                .unwrap();
            assert_eq!(suggested, parent);
            let stale = prepare().recognize(&f.host, &f.request, |_| {
                row.parent_id = None;
                f.host.store().lock().save_favor(&row).unwrap();
                Ok("第二行".into())
            });
            assert!(stale.is_err());
        }

        #[test]
        fn ocr_checks_the_list_and_original_after_work_and_cleans_up_on_failure() {
            for case in ["pre", "window", "deleted", "failed"] {
                let f = fixture();
                let image =
                    ImageInput::prepare(&f.host, &f.favorite.id, true, &f.request, f.root.path())
                        .unwrap();
                let path = image.snapshot.path.clone();
                assert!(f.host.is_native_clipboard_action_current(&f.request));
                if case == "pre" {
                    f.host.inner.lock().window_visible = false;
                }
                let result = image.recognize(&f.host, &f.request, |_| {
                    match case {
                        "window" => f.host.inner.lock().window_visible = false,
                        "deleted" => {
                            f.host.favor_delete(&json!({"id":f.favorite.id})).unwrap();
                        }
                        "failed" => return Err("OCR failed".into()),
                        _ => panic!("retired input must not launch OCR"),
                    }
                    Ok("sensitive result".into())
                });
                assert!(!result.unwrap_err().contains("sensitive result"));
                assert!(!path.exists());
            }
        }

        #[test]
        fn source_id_and_record_kind_determine_the_image_not_its_filename() {
            let f = fixture();
            assert!(Mode::parse("--pin-clipboard").is_err());
            for (favorite, mode, expected, original) in [
                (false, Mode::Pin, "jpg", &f.history.image_path),
                (true, Mode::Edit, "png", &f.favorite.image_path),
            ] {
                let transfer = f.prepare(favorite, mode).unwrap();
                let path = transfer.images[0].snapshot.path.clone();
                assert_eq!(path.extension().unwrap(), expected);
                let bytes = fs::read(original.as_ref().unwrap()).unwrap();
                assert_eq!(fs::read(&path).unwrap(), bytes);
                assert!(OpenOptions::new().write(true).open(&path).is_err());
                assert!(fs::rename(&path, f.root.path().join("replaced")).is_err());
                #[cfg(not(feature = "fusion"))]
                let exe = f.root.path().join("RaiShot 工具/raishot-cli.exe");
                #[cfg(feature = "fusion")]
                let exe = std::env::current_exe().unwrap();
                let (cmd, copy) = transfer.checked_command(&f.host, &f.request, &exe).unwrap();
                assert_eq!(cmd.get_program(), exe.as_os_str());
                assert_eq!(cmd.get_current_dir(), exe.parent());
                assert_eq!(
                    cmd.get_args().collect::<Vec<_>>(),
                    [
                        #[cfg(feature = "fusion")]
                        std::ffi::OsStr::new(crate::fusion::WORKER_ARG),
                        std::ffi::OsStr::new(mode.flag()),
                        path.as_os_str(),
                    ]
                );
                drop(copy);
                assert!(!path.exists());
                assert_eq!(fs::read(original.as_ref().unwrap()).unwrap(), bytes);
            }
            // 测试模式的公开入口禁止启动外部程序。
            assert!(f
                .host
                .send_image_to_raishot_native(&f.history.id, false, "pin", &f.request)
                .is_err());
            assert_eq!(f.host.store().lock().list_clips().unwrap().len(), 1);
        }
        #[test]
        fn transfer_uses_content_for_supported_image_formats() {
            use image::ImageFormat::*;
            for (format, suffix) in [
                (Png, "png"),
                (Jpeg, "jpg"),
                (Gif, "gif"),
                (WebP, "webp"),
                (Bmp, "bmp"),
                (Tiff, "tiff"),
            ] {
                assert_eq!(extension(&picture(format, 63)).unwrap(), suffix);
            }
            assert!(extension(b"").is_err());
            assert!(extension(&picture(Png, 9)[..28]).is_err());
        }

        #[test]
        fn reject_retired_page_and_deleted_record_before_launch() {
            let f = fixture();
            #[cfg(not(feature = "fusion"))]
            let exe = f.root.path().join("raishot-cli.exe");
            #[cfg(feature = "fusion")]
            let exe = std::env::current_exe().unwrap();
            let transfer = f.prepare(true, Mode::Pin).unwrap();
            let path = transfer.images[0].snapshot.path.clone();
            f.host.favor_delete(&json!({"id":f.favorite.id})).unwrap();
            assert!(transfer.checked_command(&f.host, &f.request, &exe).is_err());
            assert!(!path.exists());
            let transfer = f.prepare(false, Mode::Edit).unwrap();
            let path = transfer.images[0].snapshot.path.clone();
            f.host.inner.lock().window_visible = false;
            assert!(transfer.checked_command(&f.host, &f.request, &exe).is_err());
            assert!(!path.exists());
            assert!(f.prepare(false, Mode::Pin).is_err());
        }
        #[test]
        fn reject_mismatched_corrupt_and_external_data() {
            let mut f = fixture();
            let original = f.history.image_path.clone().unwrap();
            fs::write(&original, picture(image::ImageFormat::Png, 33)).unwrap();
            assert!(f.prepare(false, Mode::Pin).is_err());
            fs::write(f.favorite.image_path.as_ref().unwrap(), b"not an image").unwrap();
            assert!(f.prepare(true, Mode::Pin).is_err());
            let path = f.root.path().join("outside.png");
            let bytes = picture(image::ImageFormat::Png, 8);
            fs::write(&path, &bytes).unwrap();
            f.history.image_path = Some(path.to_str().unwrap().into());
            f.history.content_hash = sha256_hex(&bytes);
            f.host.store().lock().save_clip(&f.history).unwrap();
            assert!(f.prepare(false, Mode::Edit).is_err());
            assert_eq!(fs::read(path).unwrap(), bytes);
        }

        #[test]
        fn launch_failure_releases_only_the_temporary_copy() {
            let f = fixture();
            let transfer = f.prepare(true, Mode::Pin).unwrap();
            let path = transfer.images[0].snapshot.path.clone();
            let original = fs::read(f.favorite.image_path.as_ref().unwrap()).unwrap();
            assert!(start(
                f.host.clone(),
                f.request.clone(),
                transfer,
                f.root.path().join("absent.exe"),
                ()
            )
            .is_err());
            assert!(!path.exists());
            assert_eq!(
                fs::read(f.favorite.image_path.as_ref().unwrap()).unwrap(),
                original
            );
        }

        #[cfg(feature = "fusion")]
        #[test]
        fn fusion_overlay_snapshot_uses_its_own_ticket_and_rejects_retirement() {
            use std::sync::{
                atomic::{AtomicBool, Ordering},
                Arc,
            };
            let f = fixture();
            let item = f.host.store().lock().get_clip(&f.history.id).unwrap();
            f.host.inner.lock().window_visible = false;
            f.host
                .set_clipboard_ui_runner(|_| panic!("snapshot must not change the clipboard"));
            f.host
                .set_input_runner(|_| panic!("snapshot must not inject input"));
            let live = Arc::new(AtomicBool::new(true));
            let check = live.clone();
            let guard: ImageGuard = Arc::new(move || {
                check
                    .load(Ordering::Acquire)
                    .then_some(())
                    .ok_or_else(|| "retired".into())
            });
            let prepare = |record: &ClipRecord| {
                Transfer::prepare_overlay(&f.host, record, &guard, f.root.path())
            };
            let exe = std::env::current_exe().unwrap();
            let transfer = prepare(&item).unwrap();
            let path = transfer.images[0].snapshot.path.clone();
            let (command, snapshot) = transfer.checked_command(&f.host, &guard, &exe).unwrap();
            assert_eq!(
                command.get_args().collect::<Vec<_>>(),
                [
                    std::ffi::OsStr::new(crate::fusion::WORKER_ARG),
                    std::ffi::OsStr::new("--pin-file"),
                    path.as_os_str(),
                ]
            );
            assert_eq!(
                fs::read(&path).unwrap(),
                fs::read(f.history.image_path.as_ref().unwrap()).unwrap()
            );
            drop(snapshot);
            assert!(!path.exists());

            let mut stale = item.clone();
            stale.content_hash = "different".into();
            assert!(prepare(&stale).is_err());
            let mut stale = item.clone();
            stale.storage_revision = Some("changed".into());
            assert!(prepare(&stale).is_err());
            let mut renamed = item.clone();
            renamed.kind = ClipKind::FileClipItem;
            assert!(prepare(&renamed).is_err());

            let transfer = prepare(&item).unwrap();
            let path = transfer.images[0].snapshot.path.clone();
            live.store(false, Ordering::Release);
            assert!(transfer.checked_command(&f.host, &guard, &exe).is_err());
            assert!(!path.exists());
            assert!(prepare(&item).is_err());
        }

        #[cfg(feature = "fusion")]
        #[test]
        fn fusion_never_uses_a_neighboring_cli_for_clipboard_images() {
            let f = fixture();
            let image = install::acquire().unwrap();
            assert_eq!(image.cli(), std::env::current_exe().unwrap());
            let transfer = f.prepare(false, Mode::Pin).unwrap();
            let copy = transfer.images[0].snapshot.path.clone();
            let cli = image.cli().with_file_name("raishot-cli.exe");
            assert!(transfer.checked_command(&f.host, &f.request, &cli).is_err());
            assert!(!copy.exists());
        }

        #[cfg(not(feature = "fusion"))]
        fn wait_for(check: impl Fn() -> bool) {
            let until = Instant::now() + Duration::from_secs(8);
            while !check() {
                assert!(Instant::now() < until, "测试接收器超时");
                std::thread::sleep(Duration::from_millis(15));
            }
        }

        #[cfg(not(feature = "fusion"))]
        #[test]
        #[ignore = "requires a private test receiver, optionally a development console without its GUI"]
        fn raishot_receiver_reads_guarded_snapshot_until_exit() {
            let program = PathBuf::from(std::env::var_os("CLIP_RAI_TEST_SINK").unwrap());
            assert!(
                program.is_absolute() && program.ends_with("rai-handoff-check/clip-rai-sink.exe")
            );
            let _pin = resources::open_local_read_only(&program).unwrap();
            // 可选的真实控制台只在全新隔离目录中运行。工作程序必须是测试接收器。
            let temp = tempfile::Builder::new()
                .prefix("handoff-cli-")
                .tempdir_in(program.parent().unwrap())
                .unwrap();
            let program = if let Some(input) = std::env::var_os("CLIP_RAI_TEST_CONSOLE") {
                let console = PathBuf::from(input);
                assert!(console.is_absolute() && console.ends_with("debug/raishot-cli.exe"));
                let _cli = resources::open_local_read_only(&console).unwrap();
                let cli = temp.path().join("raishot-cli.exe");
                fs::copy(&console, &cli).unwrap();
                fs::copy(&program, temp.path().join("raishot-gpui.exe")).unwrap();
                println!("receiver via development console");
                cli
            } else {
                program
            };
            for (favorite, mode) in [
                (false, Mode::Pin),
                (false, Mode::Edit),
                (true, Mode::Pin),
                (true, Mode::Edit),
            ] {
                let f = fixture();
                let source = if favorite {
                    &f.favorite.image_path
                } else {
                    &f.history.image_path
                };
                let bytes = fs::read(source.as_ref().unwrap()).unwrap();
                let transfer = f.prepare(favorite, mode).unwrap();
                let path = transfer.images[0].snapshot.path.clone();
                let dir = f.root.path();
                let outcome = start(
                    f.host.clone(),
                    f.request.clone(),
                    transfer,
                    program.clone(),
                    (),
                )
                .unwrap();
                assert_eq!(outcome["state"], "started");
                wait_for(|| {
                    fs::read_to_string(dir.join("ready.txt")).is_ok_and(|s| s.trim() == mode.flag())
                });
                assert_eq!(fs::read(dir.join("observed.bin")).unwrap(), bytes);
                assert_eq!(fs::read(&path).unwrap(), bytes);
                fs::write(dir.join("release.txt"), b"ok").unwrap();
                wait_for(|| !path.exists());
                assert_eq!(
                    fs::read_to_string(dir.join("done.txt")).unwrap().trim(),
                    "ok"
                );
                assert_eq!(fs::read(source.as_ref().unwrap()).unwrap(), bytes);
                assert_eq!(f.host.store().lock().list_clips().unwrap().len(), 1);
                println!(
                    "verified {} {} {} bytes cleanup=ok",
                    if favorite { "favorite" } else { "history" },
                    mode.flag(),
                    bytes.len()
                );
            }
        }
    }
}
