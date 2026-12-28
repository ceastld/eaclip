//! Bounded host logs and C# `ClipHostLogFileHelper` compatible export.

use std::cmp::Reverse;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use chrono::Local;

/// GPUI and Tauri share the historical Rust host log filename.
pub const LOG_FILE_BASE_NAME: &str = "cliphost-tauri";
const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
const BACKUPS: usize = 3;
const ROTATION_RETRY: Duration = Duration::from_secs(60);
/// C# `ClipHostLogFileHelper.MaxExportChars` — applied as a byte seek, not a char count.
pub const MAX_EXPORT_CHARS: u64 = 512 * 1024;

pub fn current_log_file_path(log_folder: &Path) -> PathBuf {
    log_folder.join(format!("{LOG_FILE_BASE_NAME}.log"))
}

/// Both desktop hosts keep one writer behind tracing's per-event mutex.
pub fn open_rolling_log(log_folder: &Path) -> io::Result<impl Write + Send + 'static> {
    RollingLog::open(log_folder, MAX_LOG_BYTES)
}

struct RollingLog {
    path: PathBuf,
    file: File,
    bytes: u64,
    limit: u64,
    retry_at: Option<Instant>,
}

impl RollingLog {
    fn open(folder: &Path, limit: u64) -> io::Result<Self> {
        let path = current_log_file_path(folder);
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let bytes = file.metadata()?.len();
        Ok(Self {
            path,
            file,
            bytes,
            limit,
            retry_at: None,
        })
    }

    fn rotate(&mut self) -> io::Result<()> {
        let folder = self.path.parent().unwrap_or(Path::new(""));
        #[cfg(windows)]
        let _guard = guard_rename(&self.path)?;
        let backup = reserve_backup(folder, 1)?;
        // Windows std files share delete access by default. Keep the original
        // handle writable even if another reader blocks the rename or reopen.
        fs::rename(&self.path, &backup)?;
        match Self::open(folder, self.limit) {
            Ok(next) => {
                *self = next;
                Ok(())
            }
            Err(error) => {
                let _ = fs::rename(backup, &self.path);
                Err(error)
            }
        }
    }
}

// Check for readers denying FILE_SHARE_DELETE before shifting any backups.
// Keep the handle until the rename so an incompatible reader cannot slip in.
#[cfg(windows)]
fn guard_rename(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::DELETE;
    OpenOptions::new().access_mode(DELETE.0).open(path)
}

// Only shuffle this writer's numbered slots. Never prune using the broad
// historical filename pattern supported by the exporter.
fn reserve_backup(folder: &Path, slot: usize) -> io::Result<PathBuf> {
    let path = folder.join(format!("{LOG_FILE_BASE_NAME}.{slot}.log"));
    match fs::symlink_metadata(&path) {
        Ok(meta) if !meta.is_file() => {
            return Err(io::Error::other("Host log backup is not a regular file"));
        }
        Ok(_) if slot < BACKUPS => {
            #[cfg(windows)]
            let _guard = guard_rename(&path)?;
            fs::rename(&path, reserve_backup(folder, slot + 1)?)?;
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    Ok(path)
}

impl Write for RollingLog {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // Rotate before a formatted event, allowing one oversized event to
        // remain intact. A locked log must not cause a retry on every write.
        if !buf.is_empty()
            && self.bytes != 0
            && self.bytes.saturating_add(buf.len() as u64) > self.limit
            && self.retry_at.is_none_or(|at| Instant::now() >= at)
        {
            if let Err(error) = self.rotate() {
                // Using tracing here would recursively lock the same writer.
                if self.retry_at.is_none() {
                    let _ = writeln!(io::stderr(), "Host log rotation deferred: {error}");
                }
                self.retry_at = Some(Instant::now() + ROTATION_RETRY);
            }
        }
        let written = self.file.write(buf)?;
        self.bytes = self.bytes.saturating_add(written as u64);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// C# `Global.GetLogFiles`: `{LogFileBaseName}*.log` by LastWriteTime descending.
pub fn get_latest_log_path(log_folder: &Path) -> Option<PathBuf> {
    let current = current_log_file_path(log_folder);
    fs::read_dir(log_folder)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            if !matches_rolling_log_name(name.to_str()?) {
                return None;
            }
            let meta = entry.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let path = entry.path();
            // During rotation the active file can briefly be empty. For equal
            // timestamps prefer the active file, then .1 before .2 and .3.
            Some((
                meta.len() != 0,
                modified,
                path == current,
                Reverse(name),
                path,
            ))
        })
        .max()
        .map(|(_, _, _, _, path)| path)
}

fn matches_rolling_log_name(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    let prefix = LOG_FILE_BASE_NAME.to_ascii_lowercase();
    lower.starts_with(&prefix) && lower.ends_with(".log")
}

/// C# `TryReadLatestLogText`. Error text includes the log folder (no newline).
pub fn try_read_latest_log_text(log_folder: &Path) -> Result<(String, PathBuf, bool), String> {
    let Some(path) = get_latest_log_path(log_folder) else {
        return Err(format!("未找到日志文件。目录：{}", log_folder.display()));
    };
    match read_log_text(&path) {
        Ok((text, truncated)) => Ok((text, path, truncated)),
        Err(err) => Err(err.to_string()),
    }
}

fn read_log_text(log_path: &Path) -> std::io::Result<(String, bool)> {
    let header = format!(
        "// Log file: {}{nl}// Exported: {}{nl}{nl}",
        log_path.display(),
        Local::now().format("%Y-%m-%d %H:%M:%S %:z"),
        nl = "\r\n",
    );
    let mut stream = open_shared_read(log_path)?;
    let length = stream.seek(SeekFrom::End(0))?;
    // Read one byte of context to distinguish a complete first line from
    // a broken one. Appends during export must not grow this snapshot.
    let start = length.saturating_sub(MAX_EXPORT_CHARS + 1);
    stream.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    stream.take(length - start).read_to_end(&mut bytes)?;
    if length <= MAX_EXPORT_CHARS {
        let body = String::from_utf8_lossy(strip_utf8_bom(&bytes));
        return Ok((header + &body, false));
    }

    let tail = String::from_utf8_lossy(complete_log_tail(&bytes));
    let truncate_note = format!(
        "// [Truncated: last ~{}KB of {}KB]\r\n\r\n",
        MAX_EXPORT_CHARS / 1024,
        length / 1024
    );
    Ok((header + &truncate_note + &tail, true))
}

fn complete_log_tail(bytes: &[u8]) -> &[u8] {
    let Some((&previous, tail)) = bytes.split_first() else {
        return &[];
    };
    if previous == b'\n' {
        return tail;
    }
    if let Some(end) = tail.iter().position(|&b| b == b'\n') {
        if end + 1 < tail.len() {
            return &tail[end + 1..];
        }
    }
    // A single very long line still needs to be inspectable. Skip only
    // continuation bytes of a UTF-8 character split at the byte limit.
    let skip = tail.iter().take_while(|&&b| b & 0xc0 == 0x80).count();
    &tail[skip..]
}

fn strip_utf8_bom(bytes: &[u8]) -> &[u8] {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &bytes[3..]
    } else {
        bytes
    }
}

fn open_shared_read(path: &Path) -> std::io::Result<std::fs::File> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE — Serilog keeps the file open.
        opts.share_mode(0x0000_0007);
    }
    opts.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn rotates_live_by_bytes_and_keeps_only_three_numbered_backups() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let unrelated = [
            "cliphost-tauri20260918.log",
            "cliphost-tauri.notes.log",
            "cloud-sync.jsonl",
        ];
        for name in unrelated {
            fs::write(root.join(name), "keep").unwrap();
        }
        let mut log = RollingLog::open(root, 4).unwrap();
        for event in ["a\n", "b\n", "two\n", "三\n", "four\n", "5\n"] {
            log.write_all(event.as_bytes()).unwrap();
        }
        log.flush().unwrap();
        assert_eq!(
            fs::read_to_string(current_log_file_path(root)).unwrap(),
            "5\n"
        );
        for (slot, expected) in [(1, "four\n"), (2, "三\n"), (3, "two\n")] {
            let backup = root.join(format!("cliphost-tauri.{slot}.log"));
            assert_eq!(fs::read_to_string(backup).unwrap(), expected);
        }
        for name in unrelated {
            assert_eq!(fs::read_to_string(root.join(name)).unwrap(), "keep");
        }
        assert_eq!(fs::read_dir(root).unwrap().count(), unrelated.len() + 4);
    }

    #[test]
    fn rolls_existing_large_log_on_first_event_with_export_reader_open() {
        let dir = tempdir().unwrap();
        let path = current_log_file_path(dir.path());
        File::create(&path).unwrap().set_len(MAX_LOG_BYTES).unwrap();
        let reader = open_shared_read(&path).unwrap();
        let mut log = open_rolling_log(dir.path()).unwrap();
        log.write_all(b"new\n").unwrap();
        assert_eq!(reader.metadata().unwrap().len(), MAX_LOG_BYTES);
        assert_eq!(fs::read(&path).unwrap(), b"new\n");
        assert_eq!(
            fs::metadata(dir.path().join("cliphost-tauri.1.log"))
                .unwrap()
                .len(),
            MAX_LOG_BYTES
        );
    }

    #[test]
    fn rotation_failure_appends_and_backs_off_then_recovers() {
        let dir = tempdir().unwrap();
        let path = current_log_file_path(dir.path());
        let backup = dir.path().join("cliphost-tauri.1.log");
        fs::create_dir(&backup).unwrap();
        let mut log = RollingLog::open(dir.path(), 1).unwrap();
        log.write_all(b"a").unwrap();
        log.write_all(b"b").unwrap();
        fs::remove_dir(&backup).unwrap();
        log.write_all(b"c").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"abc");
        log.retry_at = Some(Instant::now());
        log.write_all(b"d").unwrap();
        assert_eq!(fs::read(&backup).unwrap(), b"abc");
        assert_eq!(fs::read(&path).unwrap(), b"d");
        assert!(log.retry_at.is_none());
    }

    #[cfg(windows)]
    #[test]
    fn reader_without_delete_sharing_keeps_the_current_writer_live() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempdir().unwrap();
        let path = current_log_file_path(dir.path());
        let backup = |slot| dir.path().join(format!("cliphost-tauri.{slot}.log"));
        for slot in 1..=BACKUPS {
            fs::write(backup(slot), slot.to_string()).unwrap();
        }
        let mut log = RollingLog::open(dir.path(), 1).unwrap();
        log.write_all(b"a").unwrap();
        let reader = OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(&path)
            .unwrap();
        log.write_all(b"b").unwrap();
        assert!(log.retry_at.is_some());
        assert_eq!(fs::read(&path).unwrap(), b"ab");
        for slot in 1..=BACKUPS {
            assert_eq!(fs::read_to_string(backup(slot)).unwrap(), slot.to_string());
        }
        drop(reader);
        log.retry_at = Some(Instant::now());
        log.write_all(b"c").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"c");
        assert_eq!(fs::read(backup(1)).unwrap(), b"ab");
        assert_eq!(fs::read(backup(2)).unwrap(), b"1");
        assert_eq!(fs::read(backup(3)).unwrap(), b"2");
    }

    #[test]
    fn export_prefers_nonempty_logs_then_active_on_equal_timestamps() {
        let dir = tempdir().unwrap();
        let path = current_log_file_path(dir.path());
        let first = dir.path().join("cliphost-tauri.1.log");
        let second = dir.path().join("cliphost-tauri.2.log");
        let time = SystemTime::now() - Duration::from_secs(60);
        for file in [&second, &first, &path] {
            fs::write(file, "content").unwrap();
            File::options()
                .write(true)
                .open(file)
                .unwrap()
                .set_modified(time)
                .unwrap();
        }
        assert_eq!(get_latest_log_path(dir.path()), Some(path.clone()));
        File::create(&path).unwrap();
        assert_eq!(get_latest_log_path(dir.path()), Some(first));
    }

    #[test]
    fn missing_log_includes_folder_like_csharp() {
        let dir = tempdir().unwrap();
        let err = try_read_latest_log_text(dir.path()).unwrap_err();
        assert!(err.starts_with("未找到日志文件。目录："), "{err}");
        assert!(err.contains(&dir.path().display().to_string()), "{err}");
    }

    #[test]
    fn ignores_jsonl_and_picks_latest_rolling_log() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("cloud-sync.jsonl"), "jsonl").unwrap();
        fs::write(dir.path().join("other.log"), "nope").unwrap();
        let active = current_log_file_path(dir.path());
        fs::write(&active, "older").unwrap();
        File::options()
            .write(true)
            .open(active)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(60))
            .unwrap();
        fs::write(dir.path().join("cliphost-tauri20260918.log"), "newer").unwrap();
        let path = get_latest_log_path(dir.path()).unwrap();
        assert_eq!(
            path.file_name().and_then(|n| n.to_str()),
            Some("cliphost-tauri20260918.log")
        );
        let (text, _, truncated) = try_read_latest_log_text(dir.path()).unwrap();
        assert!(!truncated);
        assert!(text.contains("// Log file:"));
        assert!(text.contains("// Exported:"));
        assert!(text.contains("newer"));
        assert!(!text.contains("jsonl"));
        assert!(!text.contains("nope"));
    }

    #[test]
    fn export_preserves_line_and_utf8_boundaries() {
        assert_eq!(complete_log_tail(b"\nfirst\nsecond\n"), b"first\nsecond\n");
        assert_eq!(complete_log_tail(b"xpartial\r\nnext\n"), b"next\n");
        assert_eq!(
            complete_log_tail("中尾行\n".as_bytes()),
            "尾行\n".as_bytes()
        );
        assert_eq!(complete_log_tail(&[]), b"");
    }

    #[test]
    fn truncates_last_512kb_by_byte_seek() {
        let dir = tempdir().unwrap();
        let extra = 3000u64;
        let mut body = vec![b'H'; extra as usize];
        body.extend(std::iter::repeat(b'T').take(MAX_EXPORT_CHARS as usize));
        let path = dir.path().join("cliphost-tauri.log");
        fs::write(&path, &body).unwrap();
        let (text, _, truncated) = try_read_latest_log_text(dir.path()).unwrap();
        assert!(truncated);
        assert!(text.contains("// [Truncated: last ~512KB of 514KB]"));
        let tail = text.rsplit("\r\n\r\n").next().unwrap_or("");
        assert!(
            !tail.contains('H'),
            "prefix bytes leaked into tail; {tail:.32}"
        );
        assert!(tail.contains('T'));
    }
}
