//! Process candidates for the clipboard settings. Only names go into the config.
#[cfg(any(not(target_os = "macos"), test))]
use std::collections::BTreeMap;
use std::collections::HashSet;

use cliphost_core::clipboard::split_process_names;
#[cfg(not(target_os = "macos"))]
use cliphost_core::{window_menu, HostState};

use crate::process_filters::strip_exe_suffix;
#[cfg(not(target_os = "macos"))]
use crate::process_filters::SourceProcess;

#[derive(Clone, Debug)]
pub(super) struct ProcessOption {
    pub name: String,
    pub title: String,
    pub running: bool,
}

fn entry(raw: &str) -> &str {
    if cfg!(target_os = "macos") { raw.trim() } else { strip_exe_suffix(raw) }
}

pub(super) fn names(raw: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    split_process_names(raw)
        .into_iter()
        .filter_map(|raw| {
            let name = entry(&raw).trim();
            (!name.is_empty() && seen.insert(name.to_ascii_lowercase())).then(|| name.to_owned())
        })
        .collect()
}

/// Snapshot AppKit metadata on the main thread, only on an explicit open.
#[cfg(target_os = "macos")]
pub(super) fn running_apps() -> Vec<(String, String)> {
    use std::ffi::c_void;
    unsafe extern "C" {
        fn eaclip_settings_running_apps(
            context: *mut c_void,
            emit: unsafe extern "C" fn(*mut c_void, *const u8, usize, *const u8, usize),
        );
    }
    unsafe extern "C" fn receive(
        context: *mut c_void,
        label: *const u8,
        label_len: usize,
        bundle: *const u8,
        bundle_len: usize,
    ) {
        let read = |bytes: *const u8, len: usize| {
            if bytes.is_null() || len == 0 || len > 4096 {
                return String::new();
            }
            // NSData remains alive until this synchronous callback returns.
            let bytes = unsafe { std::slice::from_raw_parts(bytes, len) };
            std::str::from_utf8(bytes).unwrap_or_default().to_owned()
        };
        let apps = unsafe { &mut *context.cast::<Vec<(String, String)>>() };
        apps.push((read(label, label_len), read(bundle, bundle_len)));
    }
    let mut apps = Vec::new();
    if !cfg!(test)
        && !cliphost_core::NATIVE_ACCEPTANCE_BUILD
        && !cliphost_core::is_headless()
        && std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() != Ok("1")
    {
        // The bridge never retains the callback or its context.
        unsafe { eaclip_settings_running_apps(std::ptr::from_mut(&mut apps).cast(), receive) };
    }
    apps
}

#[cfg(any(target_os = "macos", test))]
pub(super) fn app_options(
    mut running: Vec<(String, String)>,
    history: Vec<String>,
) -> Vec<ProcessOption> {
    // An app label may be localized, shared with another app or contain a
    // list separator. Prefer the stable ID for the saved value when possible.
    fn valid(value: &str) -> bool {
        !value.is_empty() && !value.contains([',', '，', ';', '；']) && !value.contains(char::is_control)
    }
    running.sort_by_cached_key(|(label, id)| (label.to_lowercase(), id.to_ascii_lowercase()));
    let mut seen = HashSet::new();
    let mut options = Vec::new();
    for (label, id) in running {
        let label = label.trim();
        let name = if valid(id.trim()) { id.trim() } else { label };
        if !valid(name) || !seen.insert(name.to_ascii_lowercase()) {
            continue;
        }
        let title = if label.eq_ignore_ascii_case(name) || label.contains(char::is_control) {
            String::new()
        } else {
            label.to_owned()
        };
        options.push(ProcessOption { name: name.to_owned(), title, running: true });
    }
    // History stores raw names. Keep them independently selectable, including
    // when a running app also offers a narrower bundle-ID exclusion.
    for source in history {
        let name = source.trim();
        if valid(name) && crate::history_sync_source::icon_name(name).is_none()
            && seen.insert(name.to_ascii_lowercase())
        {
            options.push(ProcessOption { name: name.to_owned(), title: String::new(), running: false });
        }
    }
    options
}

/// Run on a worker. Each source is optional so a snapshot failure still leaves
/// clipboard history and visible windows available for selection.
#[cfg(not(target_os = "macos"))]
pub(super) fn load_options(host: &HostState) -> Vec<ProcessOption> {
    let (windows, processes) = if cliphost_core::is_headless() {
        (Vec::new(), Vec::new())
    } else {
        (window_menu::list_windows(0, false), window_menu::collect_process_entries().unwrap_or_default())
    };
    let history = host
        .source_processes()
        .ok()
        .and_then(|rows| serde_json::from_value::<Vec<SourceProcess>>(rows).ok())
        .unwrap_or_default();
    merge_options(
        windows.into_iter().filter_map(|entry| match entry {
            window_menu::WindowEntry::Single(info) => Some((info.exe_file_name(), info.title)),
            window_menu::WindowEntry::Group(_) => None,
        }),
        history.into_iter().map(|row| row.exe_name),
        processes.into_iter().map(|(_, exe)| exe),
    )
}

#[cfg(any(not(target_os = "macos"), test))]
fn merge_options(
    windows: impl IntoIterator<Item = (String, String)>,
    history: impl IntoIterator<Item = String>,
    processes: impl IntoIterator<Item = String>,
) -> Vec<ProcessOption> {
    // Preserve window Z order and history recency. Only the background tail
    // needs sorting, and a process may have several PIDs.
    let mut background = BTreeMap::new();
    for exe in processes {
        let name = strip_exe_suffix(&exe);
        if name.len() < exe.trim().len() {
            background.entry(name.to_ascii_lowercase()).or_insert(exe);
        }
    }
    let mut seen = HashSet::new();
    let mut options = Vec::new();
    let mut add = |exe: &str, title: String, running: bool| {
        let name = strip_exe_suffix(exe).trim();
        // These characters cannot round-trip through the process list format.
        if name.is_empty() || name.contains([',', '，', ';', '；', '\r', '\n']) {
            return;
        }
        if seen.insert(name.to_ascii_lowercase()) {
            options.push(ProcessOption { name: name.to_owned(), title, running });
        }
    };
    for (exe, title) in windows {
        add(&exe, title, true);
    }
    for exe in history {
        let name = strip_exe_suffix(&exe);
        if crate::history_sync_source::icon_name(name).is_none() {
            add(&exe, String::new(), background.contains_key(&name.to_ascii_lowercase()));
        }
    }
    for exe in background.values() {
        add(exe, String::new(), true);
    }
    options
}

fn matches(options: &[ProcessOption], query: &str) -> Vec<usize> {
    let query = entry(query).to_lowercase();
    if query.is_empty() {
        return (0..options.len()).collect();
    }
    let mut buckets = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for (index, option) in options.iter().enumerate() {
        let name = option.name.to_lowercase();
        // A localized app label has the same priority as its bundle ID.
        let label = cfg!(target_os = "macos").then(|| option.title.to_lowercase());
        let rank = if name == query || label.as_ref() == Some(&query) {
            0
        } else if name.starts_with(&query) || label.as_ref().is_some_and(|s| s.starts_with(&query)) {
            1
        } else if name.contains(&query) || label.as_ref().is_some_and(|s| s.contains(&query)) {
            2
        } else if label.is_none() && option.title.to_lowercase().contains(&query) {
            3
        } else {
            continue;
        };
        buckets[rank].push(index);
    }
    buckets.into_iter().flatten().collect()
}

#[derive(Default)]
pub(super) struct Choices {
    pub selected: Vec<String>,
    pub options: Vec<ProcessOption>,
    pub visible: Vec<usize>,
    pub custom: Vec<String>,
    pub active: usize,
}

impl Choices {
    pub(super) fn selected(&self, name: &str) -> bool {
        self.selected.iter().any(|s| s.eq_ignore_ascii_case(name))
    }

    pub(super) fn load(&mut self, mut options: Vec<ProcessOption>, query: &str) {
        // Keep saved entries accessible even if they have no open window or
        // clipboard history. Freeze this order during multi-selection.
        for name in self.selected.iter().rev() {
            let option = options
                .iter()
                .position(|o| name.eq_ignore_ascii_case(&o.name))
                .map(|i| options.remove(i))
                .unwrap_or_else(|| ProcessOption {
                    name: name.clone(),
                    title: String::new(),
                    running: false,
                });
            options.insert(0, option);
        }
        self.options = options;
        self.filter(query);
    }

    pub(super) fn filter(&mut self, query: &str) {
        self.active = 0;
        self.visible = matches(&self.options, query);
        self.custom = names(query);
        if self.custom.len() == 1
            && self.visible.iter().any(|&i| self.options[i].name.eq_ignore_ascii_case(&self.custom[0]))
        {
            self.custom.clear();
        } else {
            self.custom.retain(|s| !self.selected.iter().any(|n| n.eq_ignore_ascii_case(s)));
        }
    }

    pub(super) fn len(&self) -> usize {
        self.visible.len() + usize::from(!self.custom.is_empty())
    }

    pub(super) fn toggle(&mut self, index: usize) -> bool {
        if let Some(&i) = self.visible.get(index) {
            self.active = index;
            let name = &self.options[i].name;
            if let Some(pos) = self.selected.iter().position(|s| s.eq_ignore_ascii_case(name)) {
                self.selected.remove(pos);
            } else {
                self.selected.push(name.clone());
            }
        } else if index == self.visible.len() && !self.custom.is_empty() {
            self.selected.append(&mut self.custom);
            let options = std::mem::take(&mut self.options);
            self.load(options, "");
        } else {
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_settings_excluded_apps_merge_ids_and_recent_sources() {
        let apps = app_options(
            [
                ("Work App", "org.example.two"),
                ("Work App", "org.example.one"),
                ("Work App", "org.example.ONE"),
                ("No ID", ""),
                ("Bad; Label", "org.example.valid"),
                ("Too,Many", ""),
                ("", "org.example.exe"),
                ("", ""),
            ].map(|(name, id)| (name.into(), id.into())).into(),
            ["Recent App", "NO ID", "Work App", "Older", "older", "ClipHost Sync",
             "ClipHost Device Sync", "x，y", "Split\nName", "org.EXAMPLE.valid"]
                .map(String::from).into(),
        );
        assert_eq!(
            apps.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
            ["org.example.exe", "org.example.valid", "No ID", "org.example.one",
             "org.example.two", "Recent App", "Work App", "Older"]
        );
        assert!(apps[..5].iter().all(|a| a.running));
        assert!(!apps[5..].iter().any(|a| a.running));
        assert_eq!(apps[3].title, "Work App");
        assert_eq!(apps[4].title, "Work App");
        assert_eq!(matches(&apps, "org.EXAMPLE.two"), [4]);
        #[cfg(target_os = "macos")]
        assert_eq!(matches(&apps, "work APP"), [3, 4, 6]);
    }

    #[test]
    fn macos_settings_excluded_apps_select_ids_and_keep_manual_names() {
        let options = app_options(
            vec![("示例 App".into(), "org.sample.Writer".into())],
            vec!["历史来源".into()],
        );
        let mut picker = Choices { selected: names("Offline App"), ..Default::default() };
        picker.load(options, "示例");
        assert_eq!(picker.selected, ["Offline App"]);
        assert!(picker.toggle(0));
        assert_eq!(picker.selected, ["Offline App", "org.sample.Writer"]);
        picker.filter("Org.Sample.WRITER，My Other App；org.example.Beta;my other APP");
        assert_eq!(picker.custom, ["My Other App", "org.example.Beta"]);
        assert!(picker.toggle(0));
        picker.filter("历史");
        assert!(picker.toggle(0));
        picker.filter("org.sample.Writer");
        assert!(picker.toggle(0));
        assert_eq!(picker.selected.join(";"), "Offline App;My Other App;org.example.Beta;历史来源");
        #[cfg(target_os = "macos")]
        {
            assert_eq!(
                names(" Test.exe，test; My App.app；org.example.exe,ORG.EXAMPLE.EXE;"),
                ["Test.exe", "test", "My App.app", "org.example.exe"]
            );
            picker.filter("My Other App.exe");
            assert!(picker.visible.is_empty());
            assert_eq!(picker.custom, ["My Other App.exe"]);
        }
    }

    #[test]
    fn names_keep_first_spelling_and_accept_the_existing_separators() {
        let selected = names(" Cursor.EXE，cursor; My App.exe； ,Foo.Bar.eXe,foo.bar;");
        if cfg!(target_os = "macos") {
            assert_eq!(selected, ["Cursor.EXE", "cursor", "My App.exe", "Foo.Bar.eXe", "foo.bar"]);
        } else {
            assert_eq!(selected, ["Cursor", "My App", "Foo.Bar"]);
            assert!(names(" ; .exe ， ").is_empty());
        }
    }

    #[test]
    fn windows_then_recent_sources_then_other_executables() {
        let options = merge_options(
            [("Code.exe".into(), "project".into()), ("code.exe".into(), "second".into())],
            ["Older.exe", "Code.exe", "Agent.exe", "ClipHost Sync.exe"].map(String::from),
            ["z.exe", "System", "a.exe", "A.exe", "AGENT.EXE", "x,y.exe"].map(String::from),
        );
        assert_eq!(
            options.iter().map(|o| (o.name.as_str(), o.running)).collect::<Vec<_>>(),
            [("Code", true), ("Older", false), ("Agent", true), ("a", true), ("z", true)]
        );
        assert_eq!(options[0].title, "project");
    }

    #[test]
    fn search_ranks_name_before_title_and_keeps_ties_stable() {
        let options = merge_options(
            [("Editor.exe".into(), "Code · 测试".into())],
            ["XCode", "CodeX", "Code", "Code Editor"].map(String::from),
            [],
        );
        assert_eq!(matches(&options, " "), [0, 1, 2, 3, 4]);
        if cfg!(target_os = "macos") {
            assert_eq!(matches(&options, " cOdE "), [3, 0, 2, 4, 1]);
            assert!(matches(&options, " cOdE.ExE ").is_empty());
        } else {
            assert_eq!(matches(&options, " cOdE.ExE "), [3, 2, 4, 1, 0]);
        }
        assert_eq!(matches(&options, "测试"), [0]);
        assert!(matches(&options, "missing").is_empty());
    }

    fn picker() -> Choices {
        let initial = if cfg!(target_os = "macos") { "cursor；Offline;Cursor" } else { "cursor.exe；Offline;Cursor" };
        let mut picker = Choices { selected: names(initial), ..Default::default() };
        picker.load(
            ["Editor", "Cursor", "Code"]
                .map(|name| ProcessOption { name: name.into(), title: String::new(), running: true })
                .into(),
            "",
        );
        picker
    }

    #[test]
    fn selected_apps_include_offline_entries_and_toggling_does_not_move_rows() {
        let mut picker = picker();
        assert_eq!(picker.len(), 4);
        assert_eq!(picker.options[0].name, "Cursor");
        assert_eq!(picker.options[1].name, "Offline");
        assert!(picker.toggle(1));
        assert!(picker.toggle(2));
        assert_eq!(picker.selected.join(";"), "cursor;Editor");
        assert!(picker.toggle(1));
        assert_eq!(picker.selected.join(";"), "cursor;Editor;Offline");
    }

    #[test]
    fn typing_only_filters_and_partial_matches_win_over_manual_add() {
        let mut picker = picker();
        picker.filter("Co");
        assert_eq!(picker.selected, ["cursor", "Offline"]);
        assert_eq!(picker.len(), 2);
        assert!(picker.toggle(0));
        assert_eq!(picker.selected.join(";"), "cursor;Offline;Code");
        picker.filter(if cfg!(target_os = "macos") { "CODE" } else { "CODE.EXE" });
        assert_eq!(picker.len(), 1);
        assert!(picker.toggle(0));
        assert_eq!(picker.selected, ["cursor", "Offline"]);
    }

    #[test]
    fn manual_bulk_entry_preserves_existing_names_and_is_removable() {
        let mut picker = picker();
        picker.filter(if cfg!(target_os = "macos") {
            "Cursor, My App；my app;Other"
        } else {
            "Cursor.EXE, My App.exe；my app;Other"
        });
        assert_eq!(picker.custom, ["My App", "Other"]);
        assert!(picker.toggle(0));
        assert_eq!(picker.selected.join(";"), "cursor;Offline;My App;Other");
        picker.filter("My APP");
        assert!(picker.toggle(0));
        assert_eq!(picker.selected.join(";"), "cursor;Offline;Other");
        picker.filter("，；");
        assert!(!picker.toggle(0));
    }
}
