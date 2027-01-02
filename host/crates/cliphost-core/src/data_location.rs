//! The existing data-folder settings flow: validate, confirm, persist, restart.
#[cfg(windows)]
pub(crate) mod migration;
use crate::paths::data_bootstrap::{
    data_root_value, has_database, readable_database, require_existing_database, strip_utf8_bom,
    LegacyDataSources,
};
use crate::paths::{AppPaths, DATA_ROOT_ENV, DATA_ROOT_SIDECAR_FILE, DEFAULT_ROOT_ERROR};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

pub(crate) const CHANGE_PROMPT: &str = "数据文件夹已修改。保存后需重启本程序才能使用新位置（不会自动迁移已有数据）。\n\n是否保存并立即重启？";

#[derive(Clone)]
pub(crate) struct DataLocation {
    pub default_root: Option<PathBuf>,
    pub program_directory: Option<PathBuf>,
    pub environment_override: Option<String>,
    /// Injected sources keep unit tests independent of the user's production directories.
    pub legacy_sources: Option<LegacyDataSources>,
    pub require_explicit_root: bool,
}

struct PersistedChoice {
    root: PathBuf,
    use_default: bool,
    expect_database: bool,
    source: Value,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ApplyResult {
    Unchanged,
    Cancelled,
    Saved { restart_requested: bool },
}

impl DataLocation {
    pub fn from_environment() -> Self {
        Self {
            default_root: AppPaths::default_sidecar_dir(),
            program_directory: std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(Path::to_path_buf)),
            environment_override: std::env::var(DATA_ROOT_ENV)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
            legacy_sources: cfg!(test).then(LegacyDataSources::default),
            require_explicit_root: cfg!(feature = "native-acceptance"),
        }
    }

    pub fn sidecar_path(&self) -> Result<PathBuf, String> {
        self.default_root
            .as_ref()
            .map(|p| p.join(DATA_ROOT_SIDECAR_FILE))
            .ok_or_else(|| DEFAULT_ROOT_ERROR.into())
    }

    pub fn override_path(&self) -> Result<Option<PathBuf>, String> {
        Ok(self
            .read_choice()?
            .filter(|choice| !choice.use_default && !self.default_root.as_deref()
                .is_some_and(|default| same_path(default, &choice.root)))
            .map(|choice| choice.root))
    }

    fn read_choice(&self) -> Result<Option<PersistedChoice>, String> {
        Self::read_choice_at(&self.sidecar_path()?)
    }

    fn read_choice_at(path: &Path) -> Result<Option<PersistedChoice>, String> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("读取数据位置配置 {} 失败: {error}", path.display())),
        };
        let value: Value = serde_json::from_slice(strip_utf8_bom(&bytes))
            .map_err(|e| format!("数据位置配置无效: {e}"))?;
        let raw = data_root_value(&value).ok_or("数据位置配置缺少有效路径；请修复配置后重试。")?;
        let root = PathBuf::from(raw);
        let use_default = match value.get("useDefault") {
            None => false,
            Some(Value::Bool(value)) => *value,
            Some(_) => return Err("数据位置配置的默认目录标记无效。".into()),
        };
        if use_default
            && !path
                .parent()
                .is_some_and(|default| same_path(&root, default))
        {
            return Err("数据位置配置的默认目录路径不一致。".into());
        }
        let expect_database = match value.get("expectDatabase") {
            Some(Value::Bool(value)) => *value,
            // Previously only automatic adoption of an existing database wrote this marker.
            None => value.get("useDefault") == Some(&Value::Bool(false)),
            Some(_) => return Err("数据位置配置的数据库标记无效。".into()),
        };
        Ok(Some(PersistedChoice {
            root,
            use_default,
            expect_database,
            source: value,
        }))
    }

    /// A new folder can start empty until its store opens successfully. Re-read
    /// the saved choice so a late startup cannot overwrite a newer selection.
    pub(crate) fn confirm_opened_database(paths: &AppPaths) -> Result<(), String> {
        let Some(path) = &paths.pending_database_choice else {
            return Ok(());
        };
        let Some(mut choice) = Self::read_choice_at(path)? else {
            return Ok(());
        };
        if choice.expect_database
            || !same_path(&normalize_absolute(&choice.root)?, &paths.data_root)
            || !has_database(&paths.data_root)?
        {
            return Ok(());
        }
        choice.source["expectDatabase"] = Value::Bool(true);
        crate::config_file::save(path, &choice.source)
    }

    pub fn normalize_root(&self, root: &Path) -> Result<PathBuf, String> {
        self.checked_root(root, false)
    }

    fn checked_root(&self, root: &Path, expect_database: bool) -> Result<PathBuf, String> {
        let root = normalize_absolute(root)?;
        // Resolve existing ancestors so junctions cannot redirect into GPUI or program files.
        let physical = resolve_physical_path(&root, expect_database)?;
        // The executable lives in Contents/MacOS. Protect the entire signed
        // bundle, including Resources and paths reached through symlinks.
        #[cfg(target_os = "macos")]
        if inside_app_bundle(&root) || inside_app_bundle(&physical) {
            return Err("数据文件夹不能位于 macOS 应用包内。".into());
        }
        if !AppPaths::from_data_root(root.clone()).is_isolated_from_csharp()
            || !AppPaths::from_data_root(physical.clone()).is_isolated_from_csharp()
        {
            return Err("不能把 EaClip 数据目录设为 GPUI BetterClipRs 的数据目录。".into());
        }
        if let Some(program) = &self.program_directory {
            let program = physical_path(&normalize_absolute(program)?)?;
            if same_or_under(&physical, &program) {
                return Err("数据文件夹不能使用程序所在目录或其子目录。".into());
            }
        }
        Ok(root)
    }

    #[cfg(test)]
    pub fn resolve(&self) -> Result<PathBuf, String> {
        self.resolve_paths().map(|paths| paths.data_root)
    }

    fn startup_paths(&self, root: &Path, expect_database: bool) -> Result<AppPaths, String> {
        if expect_database && !readable_database(root)? {
            let default = self.default_root.as_deref().ok_or(DEFAULT_ROOT_ERROR)?;
            let default = self.normalize_root(default)?;
            // An alias of the original folder is not a safe fallback: opening
            // a new database there would also mask a temporarily missing file.
            if same_path(
                &resolve_physical_path(root, true)?,
                &physical_path(&default)?,
            ) {
                return Err(format!(
                    "默认数据目录 {} 中没有 userdata.db。请恢复原数据库后再启动。",
                    default.display()
                ));
            }
            let mut paths = AppPaths::from_data_root(default);
            paths.fallback_from = Some(root.to_path_buf());
            return Ok(paths);
        }
        let mut paths = AppPaths::from_data_root(root.to_path_buf());
        if !expect_database {
            paths.pending_database_choice = Some(self.sidecar_path()?);
        }
        Ok(paths)
    }

    pub fn resolve_paths(&self) -> Result<AppPaths, String> {
        if let Some(raw) = &self.environment_override {
            return self
                .normalize_root(Path::new(raw))
                .map(AppPaths::from_data_root);
        }
        if self.require_explicit_root {
            return Err(format!(
                "隔离测试必须显式设置 {DATA_ROOT_ENV}，不会探测真实用户数据。"
            ));
        }
        // An existing but unreadable/invalid pointer must never silently select an empty database.
        if let Some(choice) = self.read_choice()? {
            let root = self
                .checked_root(&choice.root, choice.expect_database)
                .map_err(|error| {
                    format!(
                        "无法使用已保存的数据目录 {}：{error}",
                        choice.root.display()
                    )
                })?;
            return self.startup_paths(&root, choice.expect_database);
        }
        let default = self.default_root.as_ref().ok_or(DEFAULT_ROOT_ERROR)?;
        // Early Rust releases could use the built-in database without writing a sidecar.
        let root = if has_database(default)? {
            Some(default.clone())
        } else {
            match &self.legacy_sources {
                Some(sources) => sources.clone(),
                None => LegacyDataSources::from_default_root(default)?,
            }
            .select_candidate()?
        };
        let expect_database = root.is_some();
        let root = self.checked_root(root.as_deref().unwrap_or(default), expect_database)?;
        let paths = self.startup_paths(&root, expect_database)?;
        let use_default = same_path(&root, default);
        // Remember the original choice even during fallback. Otherwise the new default
        // database would permanently mask a restored legacy library on the next launch.
        crate::config_file::save(
            &self.sidecar_path()?,
            &json!({"dataRoot":root,"useDefault":use_default,"expectDatabase":expect_database}),
        )?;
        Ok(paths)
    }

    /// Recheck the old candidates without changing this process's active root or saved choice.
    pub fn legacy_data_root(
        &self,
        already_shown: Option<&Path>,
    ) -> Result<Option<PathBuf>, String> {
        if self.require_explicit_root {
            return Ok(None);
        }
        let sources = match &self.legacy_sources {
            Some(sources) => sources.clone(),
            None => LegacyDataSources::from_default_root(
                self.default_root.as_ref().ok_or(DEFAULT_ROOT_ERROR)?,
            )?,
        };
        sources
            .select_candidate()?
            // During fallback the settings page already shows this folder with
            // restart instructions. Don't offer a duplicate switch or error.
            .filter(|root| !already_shown.is_some_and(|shown| same_path(root, shown)))
            .map(|root| {
                let root = self.normalize_root(&root)?;
                require_existing_database(&root)?;
                Ok(root)
            })
            .transpose()
    }

    pub fn same_data_root(&self, a: &Path, b: &Path) -> bool {
        let physical = |path: &Path| self.normalize_root(path).and_then(|p| physical_path(&p));
        match (physical(a), physical(b)) {
            (Ok(a), Ok(b)) => same_path(&a, &b),
            _ => false,
        }
    }

    pub fn write_override(&self, root: Option<&Path>) -> Result<(), String> {
        let path = self.sidecar_path()?;
        if let Some(root) = root {
            let root = self.normalize_root(root)?;
            fs::create_dir_all(&root)
                .map_err(|e| format!("无法创建数据文件夹 {}: {e}", root.display()))?;
            // Catch read-only or inaccessible destinations before saving the next startup path.
            tempfile::NamedTempFile::new_in(&root)
                .map_err(|e| format!("数据文件夹不可写 {}: {e}", root.display()))?;
            let expect_database = has_database(&root)?;
            crate::config_file::save(
                &path,
                &json!({"dataRoot":root,"expectDatabase":expect_database}),
            )
        } else {
            let root =
                self.normalize_root(self.default_root.as_ref().ok_or(DEFAULT_ROOT_ERROR)?)?;
            let expect_database = has_database(&root)?;
            crate::config_file::save(
                &path,
                &json!({"dataRoot":root,"useDefault":true,"expectDatabase":expect_database}),
            )
            .map_err(|e| format!("恢复默认数据位置失败: {e}"))
        }
    }

    #[cfg(test)]
    pub fn apply(
        &self,
        values: &Value,
        confirm: impl FnOnce() -> bool,
        restart: impl FnOnce() -> Result<bool, String>,
    ) -> Result<ApplyResult, String> {
        self.apply_for_current(values, None, confirm, restart)
    }

    pub fn apply_for_current(
        &self,
        values: &Value,
        current_root: Option<&Path>,
        confirm: impl FnOnce() -> bool,
        restart: impl FnOnce() -> Result<bool, String>,
    ) -> Result<ApplyResult, String> {
        let use_legacy = match values.get("useLegacyDataRoot") {
            Some(value) => value.as_bool().ok_or("旧版数据目录选项必须是布尔值。")?,
            None => false,
        };
        let value = values
            .get("dataFolder")
            .or_else(|| values.get("overrideDataRoot"))
            .or_else(|| values.get("DataRoot"));
        if !use_legacy && value.is_none() {
            return Ok(ApplyResult::Unchanged);
        }
        if self.environment_override.is_some() {
            return Err("环境变量已覆盖数据路径，无法在界面修改。".into());
        }
        let requested = if use_legacy {
            let root = self
                .legacy_data_root(None)?
                .ok_or("没有检测到含 userdata.db 的旧版数据目录。")?;
            if current_root.is_some_and(|current| self.same_data_root(&root, current)) {
                return Ok(ApplyResult::Unchanged);
            }
            Some(root)
        } else {
            let raw = value
                .and_then(Value::as_str)
                .ok_or("数据文件夹必须是路径文本。")?
                .trim();
            if raw.is_empty() {
                None
            } else {
                Some(self.normalize_root(Path::new(raw))?)
            }
        };
        let previous = self.override_path()?;
        let same = match (&requested, &previous) {
            (None, None) => true,
            (Some(requested), Some(previous)) => self
                .normalize_root(previous)
                .is_ok_and(|old| same_path(requested, &old)),
            _ => false,
        };
        if same {
            return Ok(ApplyResult::Unchanged);
        }
        if !confirm() {
            return Ok(ApplyResult::Cancelled);
        }
        if use_legacy {
            // The folder may disappear while the confirmation dialog is open. Do not recreate it.
            require_existing_database(requested.as_deref().expect("legacy root was selected"))?;
        }
        self.write_override(requested.as_deref())?;
        let restart_requested = restart().map_err(|e| {
            format!("数据位置已保存，但重启失败，当前程序继续使用原位置。请手动重启。{e}")
        })?;
        Ok(ApplyResult::Saved { restart_requested })
    }
}

#[cfg(target_os = "macos")]
fn inside_app_bundle(path: &Path) -> bool {
    path.ancestors().any(|part| {
        part.extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
    })
}

fn normalize_absolute(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() || path.as_os_str().to_string_lossy().contains('\0') {
        return Err("数据文件夹必须是有效的绝对路径。".into());
    }
    let mut result = PathBuf::new();
    for part in std::path::absolute(path)
        .map_err(|e| e.to_string())?
        .components()
    {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if !result.pop() {
                    return Err("无效的数据文件夹路径。".into());
                }
            }
            _ => result.push(part.as_os_str()),
        }
    }
    Ok(result)
}

fn physical_path(path: &Path) -> Result<PathBuf, String> {
    resolve_physical_path(path, false)
}

fn resolve_physical_path(path: &Path, allow_missing_drive: bool) -> Result<PathBuf, String> {
    let mut ancestor = path.to_path_buf();
    let mut suffix = Vec::new();
    loop {
        match fs::canonicalize(&ancestor) {
            Ok(mut resolved) => {
                for name in suffix.into_iter().rev() {
                    resolved.push(name);
                }
                return Ok(resolved);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                // A saved library on a detached drive has no existing ancestor.
                // Keep its absolute name for retry only. Manual paths must resolve.
                if allow_missing_drive
                    && ancestor.parent().is_none()
                    && matches!(ancestor.components().next(), Some(Component::Prefix(prefix))
                        if matches!(prefix.kind(), std::path::Prefix::Disk(_)))
                {
                    return Ok(path.to_owned());
                }
                suffix.push(
                    ancestor
                        .file_name()
                        .ok_or("无效的数据文件夹路径。")?
                        .to_os_string(),
                );
                if !ancestor.pop() {
                    return Err("无效的数据文件夹路径。".into());
                }
            }
            Err(error) => return Err(format!("无法读取数据文件夹 {}: {error}", path.display())),
        }
    }
}

fn comparison(path: &Path) -> String {
    let path = path.to_string_lossy().replace('/', "\\");
    let path = path
        .strip_prefix(r"\\?\")
        .unwrap_or(&path)
        .trim_end_matches('\\');
    if cfg!(windows) {
        path.to_ascii_lowercase()
    } else {
        path.into()
    }
}

pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    comparison(a) == comparison(b)
}
fn same_or_under(path: &Path, parent: &Path) -> bool {
    let parent = comparison(parent);
    let path = comparison(path);
    path == parent || path.starts_with(&(parent + "\\"))
}

pub(crate) fn confirm_change(owner_hwnd: isize) -> bool {
    #[cfg(test)]
    if let Some(answer) = TEST_CONFIRMATION.with(|v| v.get()) {
        return answer;
    }
    if crate::clipboard::is_headless() || !crate::clipboard::native_dialogs_enabled() {
        return false;
    }
    #[cfg(windows)]
    {
        use windows::{
            core::{w, HSTRING, PCWSTR},
            Win32::{
                Foundation::HWND,
                UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONQUESTION, MB_YESNO},
            },
        };
        let text = HSTRING::from(CHANGE_PROMPT);
        unsafe {
            MessageBoxW(
                HWND(owner_hwnd as *mut _),
                PCWSTR(text.as_ptr()),
                w!("EaClip"),
                MB_YESNO | MB_ICONQUESTION,
            ) == IDYES
        }
    }
    #[cfg(not(windows))]
    {
        let _ = owner_hwnd;
        false
    }
}

#[cfg(test)]
thread_local! { static TEST_CONFIRMATION: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) }; }

#[cfg(test)]
pub(crate) fn with_confirmation<T>(answer: bool, work: impl FnOnce() -> T) -> T {
    struct Reset(Option<bool>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_CONFIRMATION.with(|v| v.set(self.0));
        }
    }
    let _reset = Reset(TEST_CONFIRMATION.with(|v| v.replace(Some(answer))));
    work()
}
