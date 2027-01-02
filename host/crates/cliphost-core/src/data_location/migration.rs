//! Called only after the desktop singleton is held. Keep custom and WPF roots in place.
use super::*;
use crate::paths::PRODUCT_FOLDER;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

const OLD: &str = "BetterClipTauri";
const PENDING: &str = ".eaclip-directory-upgrade-v1";
const UNSAFE_ATTRIBUTES: u32 = 0x400 | 0x1000 | 0x40000 | 0x400000;

fn plain(path: &Path, directory: bool) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|m| m.is_dir() == directory && m.file_attributes() & UNSAFE_ATTRIBUTES == 0)
}

fn absent(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

fn has_state(path: &Path) -> bool {
    !absent(&path.join(DATA_ROOT_SIDECAR_FILE)) || !absent(&path.join("userdata.db"))
}

pub(crate) fn settings_root(local: &Path) -> PathBuf {
    let current = local.join(PRODUCT_FOLDER);
    let old = local.join(OLD);
    if absent(&current.join(DATA_ROOT_SIDECAR_FILE))
        && !absent(&old)
        && has_state(&old)
        && !alias(&old, &current)
    {
        return old;
    }
    current
}

// Absolute image references predate this change. Only treat the historical path
// as managed when it actually points to this library.
fn alias(old: &Path, current: &Path) -> bool {
    junction::get_target(old).is_ok_and(|target| same_path(&target, current))
}

pub(crate) fn image_path(root: &Path, path: PathBuf) -> PathBuf {
    if root
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case(PRODUCT_FOLDER))
    {
        let old = root.with_file_name(OLD);
        if let Some(prefix) = path
            .ancestors()
            .find(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(OLD)))
        {
            if same_path(prefix, &old) && alias(&old, root) {
                return root.join(path.strip_prefix(prefix).expect("ancestor is a prefix"));
            }
        }
    }
    path
}

pub(crate) fn upgrade(local: &Path) -> Result<(), String> {
    if !local.is_absolute() {
        return Err("LOCALAPPDATA 必须是绝对路径。".into());
    }
    let old = local.join(OLD);
    let current = local.join(PRODUCT_FOLDER);
    if plain(&current, true) && pending(&current) {
        return finish(&old, &current);
    }
    // Never merge two folders, follow a redirected directory, or move a
    // custom selection (including an unavailable drive with a fallback DB).
    if !absent(&current) || !plain(&old, true) || !plain(&old.join("userdata.db"), false) {
        return Ok(());
    }
    let record = old.join(DATA_ROOT_SIDECAR_FILE);
    if !absent(&record) {
        if !plain(&record, false) {
            return Ok(());
        }
        let Some(choice) = DataLocation::read_choice_at(&record)? else {
            return Ok(());
        };
        if !same_path(&choice.root, &old) {
            return Ok(());
        }
    }
    if std::env::current_exe().is_ok_and(|exe| same_or_under(&exe, &old)) {
        return Ok(());
    }
    // A legacy host may use a different singleton. Do not rename its live DB
    // even on filesystems that allow the parent of an open file to move.
    if fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(old.join("userdata.db"))
        .is_err()
    {
        return Ok(());
    }
    let marker = old.join(PENDING);
    if !pending(&old) {
        use std::io::Write;
        let Ok(mut file) = fs::File::create_new(&marker) else {
            return Ok(());
        };
        if file
            .write_all(PENDING.as_bytes())
            .and_then(|_| file.sync_all())
            .is_err()
        {
            return Ok(());
        }
    }
    // A single NTFS rename keeps the DB, WAL, blobs and settings together.
    // A sharing violation leaves the old location active for this launch.
    if fs::rename(&old, &current).is_err() {
        let _ = fs::remove_file(marker);
        return Ok(());
    }
    finish(&old, &current)
}

fn pending(root: &Path) -> bool {
    let path = root.join(PENDING);
    plain(&path, false)
        && fs::metadata(&path).is_ok_and(|m| m.len() == PENDING.len() as u64)
        && fs::read(path).is_ok_and(|bytes| bytes == PENDING.as_bytes())
}

fn finish(old: &Path, current: &Path) -> Result<(), String> {
    if !plain(&current.join("userdata.db"), false) {
        return Err(format!(
            "迁移未完成，请检查 {} 中的 userdata.db。",
            current.display()
        ));
    }
    if !alias(old, current) {
        if !absent(old) {
            return Err(format!(
                "旧目录 {} 已被占用，未合并或覆盖数据。",
                old.display()
            ));
        }
        if let Err(e) = junction::create(current, old) {
            if absent(old) && fs::rename(current, old).is_ok() {
                let _ = fs::remove_file(old.join(PENDING));
                return Ok(());
            }
            return Err(format!("无法恢复旧数据路径 {}：{e}", old.display()));
        }
    }
    let record = current.join(DATA_ROOT_SIDECAR_FILE);
    let mut value = if absent(&record) {
        json!({})
    } else {
        let bytes = fs::read(&record).map_err(|e| e.to_string())?;
        let value: Value =
            serde_json::from_slice(strip_utf8_bom(&bytes)).map_err(|e| e.to_string())?;
        if !data_root_value(&value)
            .is_some_and(|r| same_path(Path::new(r), old) || same_path(Path::new(r), current))
        {
            return Err("迁移期间数据位置已改变，请检查位置记录。".into());
        }
        value
    };
    value["dataRoot"] = json!(current);
    // A previous binary reading through the junction must also accept this path.
    value["useDefault"] = json!(false);
    value["expectDatabase"] = json!(true);
    crate::config_file::save(&record, &value)?;
    fs::remove_file(current.join(PENDING)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrade_keeps_a_single_library_and_old_absolute_images() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path();
        let old = local.join(OLD);
        let new = local.join(PRODUCT_FOLDER);
        assert_eq!(settings_root(local), new);
        fs::create_dir_all(old.join("Image/Temp")).unwrap();
        let image = old.join("Image/Temp/a.png");
        fs::write(&image, b"image").unwrap();
        fs::write(old.join("userdata.db"), b"history").unwrap();
        fs::write(old.join("userdata.db-wal"), b"wal").unwrap();
        crate::config_file::save(
            &old.join(DATA_ROOT_SIDECAR_FILE),
            &json!({"dataRoot":old,"useDefault":true,"extra":1}),
        )
        .unwrap();
        upgrade(local).unwrap();
        upgrade(local).unwrap();
        assert_eq!(settings_root(local), new);
        assert!(alias(&old, &new));
        assert_eq!(fs::read(new.join("userdata.db-wal")).unwrap(), b"wal");
        assert_eq!(fs::read(&image).unwrap(), b"image");
        let paths = AppPaths::from_data_root(new.clone());
        assert!(paths.is_allowed_image_content_file(&image));
        assert!(paths.is_allowed_image_content_file(Path::new(
            &image.display().to_string().to_ascii_uppercase()
        )));
        paths.cleanup_unreferenced_temp_images(
            &paths.referenced_temp_image_paths([image.display().to_string()]),
        );
        assert!(image.exists());
        let choice = DataLocation::read_choice_at(&new.join(DATA_ROOT_SIDECAR_FILE))
            .unwrap()
            .unwrap();
        assert_eq!(choice.root, new);
        assert_eq!(choice.source["extra"], 1);
        assert!(choice.expect_database);
    }

    #[test]
    fn upgrade_skips_custom_wpf_and_conflicting_directories() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path();
        let old = local.join(OLD);
        let new = local.join(PRODUCT_FOLDER);
        fs::create_dir(&old).unwrap();
        fs::write(old.join("userdata.db"), b"fallback").unwrap();
        let record = old.join(DATA_ROOT_SIDECAR_FILE);
        for root in [
            local.join("custom"),
            local.join("Documents/Quicker/Ceastld"),
        ] {
            crate::config_file::save(&record, &json!({"dataRoot":root})).unwrap();
            upgrade(local).unwrap();
            assert_eq!(settings_root(local), old);
            assert!(!new.exists());
            assert!(!root.exists());
        }
        fs::remove_file(record).unwrap();
        fs::create_dir(&new).unwrap();
        fs::write(new.join("unknown"), b"keep").unwrap();
        upgrade(local).unwrap();
        assert_eq!(settings_root(local), old);
        assert_eq!(fs::read(old.join("userdata.db")).unwrap(), b"fallback");
        assert_eq!(fs::read(new.join("unknown")).unwrap(), b"keep");
    }

    #[test]
    fn real_database_reopens_and_reset_keeps_the_migrated_default() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path();
        let old = local.join(OLD);
        fs::create_dir(&old).unwrap();
        let db = rusqlite::Connection::open(old.join("userdata.db")).unwrap();
        db.execute_batch("CREATE TABLE history(value TEXT); INSERT INTO history VALUES ('收藏');")
            .unwrap();
        drop(db);
        upgrade(local).unwrap();
        let location = DataLocation {
            default_root: Some(settings_root(local)),
            program_directory: None,
            environment_override: None,
            legacy_sources: Some(LegacyDataSources::default()),
            require_explicit_root: false,
        };
        assert!(location.override_path().unwrap().is_none());
        location
            .write_override(Some(&local.join("custom")))
            .unwrap();
        location.write_override(None).unwrap();
        let paths = location.resolve_paths().unwrap();
        assert_eq!(paths.data_root, local.join(PRODUCT_FOLDER));
        let db = rusqlite::Connection::open(paths.db).unwrap();
        let value: String = db
            .query_row("SELECT value FROM history", [], |row| row.get(0))
            .unwrap();
        assert_eq!(value, "收藏");
    }

    #[test]
    fn locked_directory_remains_active_until_a_later_launch() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path();
        let old = local.join(OLD);
        fs::create_dir(&old).unwrap();
        fs::write(old.join("userdata.db"), b"history").unwrap();
        let reader = fs::File::open(old.join("userdata.db")).unwrap();
        upgrade(local).unwrap();
        assert_eq!(settings_root(local), old);
        drop(reader);
        let handle = fs::OpenOptions::new()
            .read(true)
            .share_mode(3)
            .custom_flags(0x02000000)
            .open(&old)
            .unwrap();
        upgrade(local).unwrap();
        assert_eq!(settings_root(local), old);
        assert_eq!(fs::read(old.join("userdata.db")).unwrap(), b"history");
        drop(handle);
        upgrade(local).unwrap();
        assert_eq!(settings_root(local), local.join(PRODUCT_FOLDER));
    }

    #[test]
    fn resume_interrupted_rename_without_sidecar() {
        let dir = tempfile::tempdir().unwrap();
        let new = dir.path().join(PRODUCT_FOLDER);
        fs::create_dir(&new).unwrap();
        fs::write(new.join("userdata.db"), b"history").unwrap();
        fs::write(new.join(PENDING), PENDING).unwrap();
        upgrade(dir.path()).unwrap();
        assert!(!new.join(PENDING).exists());
        assert_eq!(
            fs::read(dir.path().join(OLD).join("userdata.db")).unwrap(),
            b"history"
        );
    }
}
