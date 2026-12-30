//! On-demand, read-only adapters for visible Windows file managers. No hooks,
//! clipboard, input simulation, activation or title-based path guesses.
use super::{snapshot, OpenedFolder};
use std::cell::RefCell;
use std::collections::HashSet;
use std::io::Read;
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::{
    Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM},
    Storage::FileSystem::GetDriveTypeW,
    System::{
        Com::CoTaskMemFree, DataExchange::COPYDATASTRUCT, LibraryLoader::GetModuleHandleW,
        Threading::CREATE_NO_WINDOW,
    },
    UI::{
        Shell::{
            FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, SHGetKnownFolderPath,
            KF_FLAG_DONT_VERIFY,
        },
        WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowW, IsChild, RegisterClassW,
            SendMessageTimeoutW, HWND_MESSAGE, SMTO_ABORTIFHUNG, WM_COPYDATA, WM_GETTEXT, WM_USER,
            WNDCLASSW,
        },
    },
};

const MAX_FOLDERS: usize = 128;
const QUERY_TIME: Duration = Duration::from_millis(200);
const MANAGER_CLASSES: &[PCWSTR] = &[
    w!("DOpus.ParentWindow"),
    w!("ThunderRT6FormDC"),
    w!("TTOTAL_CMD"),
];

pub(super) struct Pending {
    cache: &'static snapshot::ExplorerSnapshots,
    deadline: Instant,
}

pub(super) fn start_query() -> Option<Pending> {
    // Class-only lookup does not send WM_GETTEXT. Avoid even starting the
    // worker on machines without one of the target applications running.
    if !MANAGER_CLASSES
        .iter()
        .any(|class| unsafe { FindWindowW(*class, None).is_ok() })
    {
        return None;
    }
    static MANAGERS: OnceLock<snapshot::ExplorerSnapshots> = OnceLock::new();
    let cache = MANAGERS.get_or_init(|| snapshot::ExplorerSnapshots::new(|| Ok(read_folders())));
    let deadline = Instant::now() + QUERY_TIME;
    // Run in parallel with the existing Explorer COM query. Both workers
    // share the original caller's budget, including when a provider hangs.
    let _ = cache.snapshot(Duration::ZERO);
    Some(Pending { cache, deadline })
}

pub(super) fn finish_query(
    mut folders: Vec<OpenedFolder>,
    pending: Option<Pending>,
) -> Vec<OpenedFolder> {
    if let Some(Pending { cache, deadline }) = pending {
        let extra = cache.snapshot(deadline.saturating_duration_since(Instant::now()));
        append_paths(&mut folders, extra);
    }
    folders
}

fn append_paths(folders: &mut Vec<OpenedFolder>, extra: Vec<OpenedFolder>) {
    let key = |path: &str| path.trim_end_matches('\\').to_lowercase();
    let mut seen: HashSet<String> = folders.iter().map(|f| key(&f.path)).collect();
    folders.extend(extra.into_iter().filter(|f| seen.insert(key(&f.path))));
}

fn read_folders() -> Vec<OpenedFolder> {
    let deadline = Instant::now() + QUERY_TIME;
    let mut folders = Vec::new();
    let mut seen = HashSet::new();
    let mut opus_queried = false;
    for hwnd in super::enum_windows_front_to_back() {
        if Instant::now() >= deadline || folders.len() >= MAX_FOLDERS {
            break;
        }
        let class = super::window_class_name(hwnd);
        if !matches!(
            class.as_str(),
            "DOpus.ParentWindow" | "ThunderRT6FormDC" | "TTOTAL_CMD"
        ) || !crate::window_menu::is_window_visible(hwnd as isize)
        {
            continue;
        }
        let Some(info) = crate::window_menu::inspect_raw(hwnd) else {
            continue;
        };
        if info.class_name != class || info.pid == 0 || info.pid == std::process::id() {
            continue;
        }
        let exe = Path::new(&info.exe_path);
        let name = exe
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let handle = HWND(hwnd as *mut _);
        let paths = match (class.as_str(), name.as_str()) {
            ("DOpus.ParentWindow", "dopus.exe") if !opus_queried => {
                opus_queried = true;
                opus_paths(exe, deadline).unwrap_or_default()
            }
            ("ThunderRT6FormDC", "xyplorer.exe" | "xyplorer64.exe") => {
                xy_paths(handle, deadline).unwrap_or_default()
            }
            ("TTOTAL_CMD", "totalcmd.exe" | "totalcmd64.exe") => total_paths(handle, deadline),
            _ => continue,
        };
        for path in paths {
            if Instant::now() >= deadline || folders.len() >= MAX_FOLDERS {
                break;
            }
            let Some(path) = local_path(&path) else {
                continue;
            };
            if !seen.insert(path.to_lowercase()) || !fixed_drive(path) || !Path::new(path).is_dir()
            {
                continue;
            }
            // Multiple tabs share a window. The menu should use the exact
            // path instead of activating whichever tab happens to be visible.
            folders.push(OpenedFolder {
                hwnd: 0,
                path: path.to_owned(),
                title: super::folder_title(path),
            });
        }
    }
    folders
}

// Only ordinary absolute drive paths. Reject virtual, device, UNC, archive
// filters, streams, multiline output and Win32 path normalization surprises.
fn local_path(path: &str) -> Option<&str> {
    let [drive, b':', b'\\', ..] = path.as_bytes() else {
        return None;
    };
    if !drive.is_ascii_alphabetic() || path.len() > 32_767 {
        return None;
    }
    let rest = path[3..].trim_end_matches('\\');
    if !rest.is_empty()
        && rest.split('\\').any(|part| {
            part.is_empty()
                || part.ends_with([' ', '.'])
                || part
                    .chars()
                    .any(|c| c.is_control() || "<>:\"/|?*".contains(c))
        })
    {
        return None;
    }
    Some(&path[..3 + rest.len()])
}

fn fixed_drive(path: &str) -> bool {
    let root = [path.as_bytes()[0] as u16, b':' as u16, b'\\' as u16, 0];
    unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) == 3 }
}

// https://docs.dopus.com/doku.php?id=reference:dopusrt_reference:retrieving_file_and_folder_information
// https://resource.dopus.com/t/parsing-the-content-of-filelist-txt/19162
// Never search PATH, app paths, or a user-writable portable installation.
fn opus_helper(image: &Path) -> Option<PathBuf> {
    for id in [FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86] {
        let Ok(root) =
            (unsafe { SHGetKnownFolderPath(&id, KF_FLAG_DONT_VERIFY, HANDLE::default()) })
        else {
            continue;
        };
        let decoded = unsafe { root.to_string() };
        unsafe { CoTaskMemFree(Some(root.0.cast())) };
        let root = PathBuf::from(decoded.ok()?);
        let vendor = root.join("GPSoftware");
        let install = vendor.join("Directory Opus");
        let expected = install.join("dopus.exe");
        if !image.to_str()?.eq_ignore_ascii_case(expected.to_str()?) {
            continue;
        }
        let helper = install.join("dopusrt.exe");
        if !fixed_drive(local_path(root.to_str()?)?) {
            return None;
        }
        for path in [&root, &vendor, &install, &expected, &helper] {
            let meta = path.symlink_metadata().ok()?;
            // No junctions, symlinks, placeholders or offline files.
            if meta.file_attributes() & 0x0044_1400 != 0 {
                return None;
            }
        }
        return helper.is_file().then_some(helper);
    }
    None
}

fn opus_paths(image: &Path, deadline: Instant) -> Option<Vec<String>> {
    let helper = opus_helper(image)?;
    let root = std::env::temp_dir();
    let root = local_path(root.to_str()?)?;
    if root.contains(',') || !fixed_drive(root) {
        return None;
    }
    let temp = tempfile::tempdir_in(root).ok()?;
    let output = temp.path().join("paths.xml");
    if Instant::now() >= deadline {
        return None;
    }
    let mut child = Command::new(&helper)
        .current_dir(helper.parent()?)
        .arg("/info")
        .arg(format!("{},paths", output.display()))
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return None,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(4)),
            _ => {
                // On Windows dropping Child closes our process handle. Never
                // block the shared reader waiting on a failed termination.
                let _ = child.kill();
                return None;
            }
        }
    }
    const LIMIT: u64 = 1024 * 1024;
    let mut xml = String::new();
    let bytes = std::fs::File::open(output)
        .ok()?
        .take(LIMIT + 1)
        .read_to_string(&mut xml)
        .ok()?;
    if bytes as u64 > LIMIT {
        return None;
    }
    parse_opus(&xml)
}

fn parse_opus(xml: &str) -> Option<Vec<String>> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let root = doc.root_element();
    if !root.has_tag_name("results")
        || root.attribute("command") != Some("paths")
        || root.attribute("result") != Some("1")
    {
        return None;
    }
    let mut paths: Vec<_> = root.children().filter(|e| e.has_tag_name("path")).collect();
    paths.sort_by_key(|e| {
        (
            e.attribute("active_lister") != Some("1"),
            e.attribute("tab_state") != Some("1"),
            !matches!(e.attribute("active_tab"), Some("1" | "2")),
        )
    });
    Some(
        paths
            .into_iter()
            .filter_map(|e| e.text().map(str::to_owned))
            .take(MAX_FOLDERS)
            .collect(),
    )
}

fn send(hwnd: HWND, msg: u32, param: usize, data: isize, deadline: Instant) -> Option<usize> {
    let wait = deadline
        .saturating_duration_since(Instant::now())
        .as_millis()
        .min(40) as u32;
    if wait == 0 {
        return None;
    }
    // Do not use SMTO_BLOCK: XYplorer answers with a synchronous WM_COPYDATA.
    let mut result = 0;
    let status = unsafe {
        SendMessageTimeoutW(
            hwnd,
            msg,
            WPARAM(param),
            LPARAM(data),
            SMTO_ABORTIFHUNG,
            wait,
            Some(&mut result),
        )
    };
    (status.0 != 0).then_some(result)
}

// https://www.ghisler.ch/wiki/index.php?title=WM_USER
// WM_USER+50 queries controls; +51 would execute commands and is never used.
fn total_paths(hwnd: HWND, deadline: Instant) -> Vec<String> {
    let controls = match send(hwnd, WM_USER + 50, 1000, 0, deadline) {
        Some(1) => [9, 10],
        Some(2) => [10, 9],
        _ => return Vec::new(),
    };
    controls
        .into_iter()
        .filter_map(|id| {
            let handle = send(hwnd, WM_USER + 50, id, 0, deadline)?;
            let child = HWND(handle as *mut _);
            if handle == 0 || !unsafe { IsChild(hwnd, child).as_bool() } {
                return None;
            }
            let mut buf = vec![0u16; 32_768];
            let n = send(
                child,
                WM_GETTEXT,
                buf.len(),
                buf.as_mut_ptr() as isize,
                deadline,
            )?;
            if n >= buf.len() - 1 {
                return None;
            }
            let text = String::from_utf16(&buf[..n]).ok()?;
            total_path(&text).map(str::to_owned)
        })
        .collect()
}

fn total_path(text: &str) -> Option<&str> {
    local_path(
        text.strip_suffix(r"\*.*")
            .map_or(text, |p| &text[..p.len() + 1]),
    )
}

// https://www.xyplorer.com/download/XYplorerHelp.pdf (CopyData, Get Tabs_sf)
// Mode 2 only resolves native variables; mode 1 runs a script. The request
// is a constant, even when a returned folder name contains shell syntax.
const XY_QUERY: &str = "<hwnd>|<curpath>|<get tabs_sf>\0";
const XY_RESOLVE: usize = 0x0040_0002;
const XY_TEXT: usize = 0x0040_0000;

#[derive(Default)]
struct Reply {
    sender: usize,
    receiver: usize,
    text: Option<String>,
}

thread_local! {
    static XY_REPLY: RefCell<Reply> = RefCell::new(Reply::default());
}

unsafe extern "system" fn receive_xy(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg != WM_COPYDATA {
        return unsafe { DefWindowProcW(hwnd, msg, w, l) };
    }
    XY_REPLY.with(|slot| {
        let mut state = slot.borrow_mut();
        if w.0 == 0
            || w.0 != state.sender
            || hwnd.0 as usize != state.receiver
            || state.text.is_some()
            || l.0 == 0
        {
            return LRESULT(0);
        }
        // The system marshals WM_COPYDATA for the lifetime of this callback.
        let data = unsafe { &*(l.0 as *const COPYDATASTRUCT) };
        if data.dwData != XY_TEXT
            || data.lpData.is_null()
            || data.cbData == 0
            || data.cbData > 256 * 1024
            || data.cbData % 2 != 0
        {
            return LRESULT(0);
        }
        let bytes =
            unsafe { std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize) };
        let wide: Vec<_> = bytes
            .chunks_exact(2)
            .map(|v| u16::from_le_bytes([v[0], v[1]]))
            .collect();
        state.text = String::from_utf16(&wide).ok();
        LRESULT(state.text.is_some() as isize)
    })
}

fn xy_paths(hwnd: HWND, deadline: Instant) -> Option<Vec<String>> {
    let class = w!("EaClipXYFolderReply");
    let instance = unsafe { GetModuleHandleW(None) }.ok()?;
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    if !*REGISTERED.get_or_init(|| unsafe {
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(receive_xy),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        }) != 0
    }) {
        return None;
    }
    let receiver = unsafe {
        CreateWindowExW(
            Default::default(),
            class,
            None,
            Default::default(),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            instance,
            None,
        )
    }
    .ok()?;
    XY_REPLY.set(Reply {
        sender: hwnd.0 as usize,
        receiver: receiver.0 as usize,
        text: None,
    });
    let mut query: Vec<u16> = XY_QUERY.encode_utf16().collect();
    let data = COPYDATASTRUCT {
        dwData: XY_RESOLVE,
        cbData: (query.len() * 2) as u32,
        lpData: query.as_mut_ptr().cast(),
    };
    let sent = send(
        hwnd,
        WM_COPYDATA,
        receiver.0 as usize,
        &data as *const _ as isize,
        deadline,
    );
    let response = XY_REPLY.take();
    unsafe {
        let _ = DestroyWindow(receiver);
    }
    sent?;
    let text = response.text?;
    xy_reply(&text, hwnd.0 as usize)
}

fn xy_reply(text: &str, sender: usize) -> Option<Vec<String>> {
    let (source, paths) = text.trim_end_matches('\0').split_once('|')?;
    if source.parse::<usize>().ok()? != sender {
        return None;
    }
    Some(
        paths
            .split('|')
            .filter_map(local_path)
            .take(MAX_FOLDERS)
            .map(str::to_owned)
            .collect(),
    )
}

#[cfg(test)]
#[path = "explorer_manager_messages.rs"]
mod messages;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managers_only_accept_concrete_local_directories() {
        assert_eq!(local_path(r"C:\"), Some(r"C:\"));
        assert_eq!(local_path(r"D:\新建 文件夹\"), Some(r"D:\新建 文件夹"));
        for s in [
            "",
            r"\\server\share",
            r"\\.\pipe\read",
            r"\\?\C:\dir",
            r"C:relative",
            r"coll://Collection",
            r"shell:Desktop",
            r"C:\..\run",
            r"C:\.\run",
            r"C:\path:stream",
            r"C:\files\*.bat",
            r"C:\folder.",
            r"C:\name | C:\another",
            "C:\\dir\ncommand",
            "C:\\dir\0.exe",
            "C:\\dir\" & anything",
            r"C:\dir/child",
        ] {
            assert_eq!(local_path(s), None, "{s:?}");
        }
    }

    #[test]
    fn managers_keep_native_tabs_first_and_emit_one_extra_row_per_directory() {
        let row = |hwnd, path: &str| OpenedFolder {
            hwnd,
            path: path.into(),
            title: String::new(),
        };
        let mut folders = vec![row(42, r"D:\A\"), row(43, r"D:\A")];
        append_paths(
            &mut folders,
            vec![row(0, r"d:\a"), row(0, r"D:\B"), row(0, r"D:\b\")],
        );
        assert_eq!(
            folders.iter().map(|f| f.hwnd).collect::<Vec<_>>(),
            [42, 43, 0]
        );
        assert_eq!(folders[2].path, r"D:\B");
    }

    #[test]
    fn opus_orders_source_before_other_tabs_and_ignores_failed_or_unrelated_xml() {
        let xml = r#"<results command="paths" result="1">
            <path>C:\Other</path>
            <path active_lister="1" active_tab="2" tab_state="2">D:\Dual</path>
            <path active_lister="1" active_tab="1" tab_state="1">D:\A &amp; B</path>
            <item>C:\file</item>
        </results>"#;
        assert_eq!(
            parse_opus(xml).unwrap(),
            [r"D:\A & B", r"D:\Dual", r"C:\Other"]
        );
        assert!(parse_opus(&xml.replace("paths", "list")).is_none());
        assert!(parse_opus(&xml.replace("result=\"1\"", "result=\"0\"")).is_none());
        assert!(parse_opus("<results").is_none());
    }

    #[test]
    fn xy_query_never_runs_scripts_and_parses_unicode_tabs() {
        assert_eq!(XY_RESOLVE, 0x0040_0002);
        assert_eq!(XY_QUERY, "<hwnd>|<curpath>|<get tabs_sf>\0");
        assert!(xy_reply("12|D:\\folder", 13).is_none());
        assert_eq!(
            xy_reply(
                "12|D:\\文档|E:\\space here|<get tabs_sf>|shell:desktop\0",
                12
            )
            .unwrap(),
            [r"D:\文档", r"E:\space here"]
        );
    }

    #[test]
    fn total_panel_only_strips_the_standard_file_mask() {
        assert_eq!(total_path(r"D:\*.*"), Some(r"D:\"));
        assert_eq!(total_path(r"D:\音乐\*.*"), Some(r"D:\音乐"));
        assert_eq!(total_path(r"D:\project"), Some(r"D:\project"));
        assert_eq!(total_path(r"C:\foo*.*"), None);
        assert_eq!(total_path(r"\\Network\*.*"), None);
    }
}
