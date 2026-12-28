//! GPUI 单图交接。入口只接受页面上的记录标识，不接受外部提供的文件路径或命令行。
use super::{HostState, NativeClipboardActionRequest};
use crate::i18n::tr;
use serde_json::Value;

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

// 历史与收藏受剪贴板窗口的输入票据保护。浮窗持有各自的生命周期，
// 不能借用（或重新打开）剪贴板窗口来通过检查。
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

#[cfg(feature = "fusion")]
type OverlayGuard = std::sync::Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

#[cfg(all(windows, feature = "fusion"))]
impl ImageTicket for OverlayGuard {
    fn verify(&self, _: &HostState) -> Result<(), String> {
        self()
    }
}

impl HostState {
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
        guard: OverlayGuard,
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

    pub fn send_image_to_raishot_native(
        &self,
        id: &str,
        favorite: bool,
        mode: &str,
        request: &NativeClipboardActionRequest,
    ) -> Result<Value, String> {
        #[cfg(windows)]
        {
            let mode = native::Mode::parse(mode)?;
            let install = self.checked_raishot(request)?;
            let program = install.cli().to_owned();
            let transfer = native::Transfer::prepare(
                self,
                id,
                favorite,
                mode,
                request,
                &std::env::temp_dir(),
            )?;
            // 在工作进程整个生命周期内保留只读副本。只将进程创建结果发回菜单，
            // 不在 UI 或 GPUI 的后台执行器中等待用户关闭贴图。
            native::start(self.clone(), request.clone(), transfer, program, install)
        }
        #[cfg(not(windows))]
        {
            let _ = (id, favorite, mode, request);
            Err(tr("仅支持 Windows。", "Windows only.").into())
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

    // 只给独占的新文件设置 DELETE_ON_CLOSE，绝不按路径清理或递归删目录。
    // RaiShot 的 File::open 共享读、写和删除，能读这份禁止他人写入、替换的副本。
    struct Snapshot {
        path: PathBuf,
        _file: File,
        _ancestors: Vec<File>,
    }
    impl Snapshot {
        fn create(dir: &Path, bytes: &[u8], suffix: &str) -> Result<Self, String> {
            let (directory, guards) =
                resources::hold_local_directory(dir).map_err(|_| temporary_error())?;
            let path = directory.join(format!(
                "eaclip-{}.{}",
                uuid::Uuid::new_v4().simple(),
                suffix
            ));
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
                _ancestors: guards,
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
            let snapshot = Snapshot::create(dir, &bytes, suffix)?;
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
        image: ImageInput,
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
                image: ImageInput::prepare(host, id, favorite, request, dir)?,
            })
        }

        #[cfg(feature = "fusion")]
        pub(super) fn prepare_overlay(
            host: &HostState,
            item: &crate::model::ClipRecord,
            guard: &OverlayGuard,
            dir: &Path,
        ) -> Result<Self, String> {
            if item.kind != ClipKind::ImageClipItem || item.id.is_empty() {
                return Err(invalid());
            }
            let transfer = Self::prepare(host, &item.id, false, Mode::Pin, guard, dir)?;
            // 便捷粘贴在按下时选择，松开时才执行。期间同 ID 的替换也须拒绝。
            let source = &transfer.image.source;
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
        ) -> Result<(Command, Snapshot), String> {
            let mut cmd = Command::new(exe);
            #[cfg(feature = "fusion")]
            {
                if !install::is_current(exe) {
                    return Err(invalid());
                }
                cmd.arg(crate::fusion::WORKER_ARG);
            }
            cmd.current_dir(exe.parent().ok_or_else(invalid)?)
                .arg(self.mode.flag())
                .arg(&self.image.snapshot.path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(0x0800_0000); // CREATE_NO_WINDOW：只隐藏控制台。
            self.image.verify(host, request)?;
            Ok((cmd, self.image.snapshot))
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
                let pin = transfer.mode == Mode::Pin;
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
                let path = transfer.image.snapshot.path.clone();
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
            let path = transfer.image.snapshot.path.clone();
            f.host.favor_delete(&json!({"id":f.favorite.id})).unwrap();
            assert!(transfer.checked_command(&f.host, &f.request, &exe).is_err());
            assert!(!path.exists());
            let transfer = f.prepare(false, Mode::Edit).unwrap();
            let path = transfer.image.snapshot.path.clone();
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
            let path = transfer.image.snapshot.path.clone();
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
            let guard: OverlayGuard = Arc::new(move || {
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
            let path = transfer.image.snapshot.path.clone();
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
            let path = transfer.image.snapshot.path.clone();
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
            let copy = transfer.image.snapshot.path.clone();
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
                let path = transfer.image.snapshot.path.clone();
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
