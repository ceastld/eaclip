//! The search sheet returns a flat index into a particular tree revision.
//! Folders with multiple parents retain the precise path the user saw.
use super::model::{Choices, Folder};
#[path = "macos_favorite_popup.rs"]
mod cascade;
pub(crate) use cascade::{Loaded, Pending};
use cliphost_core::{
    host::FavoriteSaveSource,
    i18n::{is_english, tr},
    HostState,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde_json::{json, Value};
use std::{collections::HashSet, ffi::c_void};
use tokio::sync::oneshot;

unsafe extern "C" {
    fn eaclip_destination_begin(lease: u64, view: *mut c_void) -> bool;
    fn eaclip_destination_hover(
        lease: u64,
        view: *mut c_void,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        count: u32,
    ) -> bool;
    fn eaclip_destination_close(lease: u64);
    fn eaclip_pick_destination(
        lease: u64,
        data: *const u8,
        length: usize,
        chinese: bool,
        limited: bool,
        context: *mut c_void,
        reply: extern "C" fn(*mut c_void, i32),
    ) -> bool;
}

pub(crate) struct Picker {
    revision: String,
    targets: Vec<Folder>,
    labels: Vec<String>,
    limited: bool,
}

pub(crate) struct Destination {
    revision: String,
    folder: Option<Folder>,
}

fn unavailable() -> String {
    tr(
        "无法显示收藏夹，请返回剪贴板窗口重试。",
        "Return to clipboard history and try choosing a folder again.",
    )
    .to_owned()
}

impl Picker {
    pub(crate) fn begin_hover(
        lease: u64,
        window: &gpui::Window,
        (x, y, width, height): (i32, i32, i32, i32),
        count: usize,
    ) -> bool {
        if width <= 0 || height <= 0 || !(1..=500).contains(&count) {
            return false;
        }
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return false;
        };
        let RawWindowHandle::AppKit(app) = handle.as_raw() else {
            return false;
        };
        // The bridge validates the actual window and pointer synchronously.
        // Only a weak owner and its screen-space anchor outlive this borrow.
        unsafe {
            eaclip_destination_hover(
                lease,
                app.ns_view.as_ptr(),
                x.into(),
                y.into(),
                width.into(),
                height.into(),
                count as u32,
            )
        }
    }

    pub(crate) fn begin(
        lease: u64,
        owner: gpui::AnyWindowHandle,
        cx: &mut gpui::App,
    ) -> Result<(), String> {
        let accepted = owner.update(cx, |_, window, _| {
            crate::platform::popup::with_view(window, |v| unsafe {
                eaclip_destination_begin(lease, v)
            })
            .unwrap_or(false)
        }).unwrap_or(false);
        if accepted {
            Ok(())
        } else {
            Err(unavailable())
        }
    }

    pub(crate) fn close(lease: u64) {
        unsafe { eaclip_destination_close(lease) }
    }

    fn from_choices(choices: Choices) -> Self {
        let mut labels = vec![tr("总目录", "Root").to_owned()];
        let mut targets = Vec::new();
        let mut paths = HashSet::new();
        let recent = choices.recent.len();
        for (index, folder) in choices
            .recent
            .into_iter()
            .chain(choices.folders)
            .enumerate()
        {
            if !paths.insert(folder.path.clone()) {
                continue;
            }
            let title = folder
                .label
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            labels.push(if index < recent {
                format!("{}  ·  {}", tr("最近", "Recent"), title)
            } else if title.is_empty() {
                tr("未命名", "Untitled").into()
            } else {
                title
            });
            targets.push(folder);
        }
        Self {
            revision: choices.revision,
            targets,
            labels,
            limited: choices.truncated,
        }
    }

    fn resolve(mut self, index: i32) -> Result<Option<Destination>, String> {
        let folder = match index {
            -1 => return Ok(None),
            0 => None,
            n if n > 0 && n as usize <= self.targets.len() => {
                Some(self.targets.swap_remove(n as usize - 1))
            }
            _ => return Err(unavailable()),
        };
        Ok(Some(Destination {
            revision: self.revision,
            folder,
        }))
    }

    /// Called on the AppKit thread only after the original selection and
    /// menu ticket are checked again. The sheet never receives item content.
    pub(crate) async fn choose(self, lease: u64) -> Result<Option<Destination>, String> {
        extern "C" fn complete(context: *mut c_void, index: i32) {
            // SAFETY: ownership transfers on successful enqueue. Otherwise
            // the caller completes exactly once below.
            let tx = unsafe { Box::from_raw(context.cast::<oneshot::Sender<i32>>()) };
            let _ = tx.send(index);
        }
        let data = serde_json::to_vec(&self.labels).map_err(|_| unavailable())?;
        let (tx, rx) = oneshot::channel::<i32>();
        let ptr = Box::into_raw(Box::new(tx)).cast();
        // AppKit parses the JSON synchronously, then holds only the reply.
        if !unsafe {
            eaclip_pick_destination(
                lease,
                data.as_ptr(),
                data.len(),
                !is_english(),
                self.limited,
                ptr,
                complete,
            )
        } {
            complete(ptr, -2);
        }
        self.resolve(rx.await.map_err(|_| unavailable())?)
    }
}

impl Destination {
    pub(crate) fn save(
        self,
        host: &HostState,
        ids: Vec<String>,
        source: FavoriteSaveSource,
    ) -> Result<(String, Option<String>), String> {
        let mut request = json!({"ids": ids, "expectedRevision":self.revision,
            "operationId":format!("favorite-save-{}",uuid::Uuid::new_v4())});
        let (result, label) = if let Some(folder) = self.folder {
            request["parentId"] = Value::String(folder.id);
            request["path"] = json!(folder.path);
            (source.save_to_folder(host, &request)?, folder.label)
        } else {
            (
                source.save_to_root(host, &request)?,
                tr("总目录", "Root").to_string(),
            )
        };
        Ok((
            result["savedFolder"]["pathLabel"]
                .as_str()
                .unwrap_or(&label)
                .to_owned(),
            result["undoId"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn macos_destinations_keep_shared_folder_paths_and_explicit_root() {
        let tree = json!({"dragRevision":"r42","orderedRootItems":["a","b"],
            "items":{"a":{"title":"A","isFolder":true},"b":{"title":"B","isFolder":true},
                "sub":{"title":"常用","isFolder":true}},
            "childrenById":{"a":["sub"],"b":["sub"]},
            "recentFolders":[{"id":"sub","path":["b","sub"]}]});
        let picker = || Picker::from_choices(Choices::parse(&tree).unwrap());
        assert_eq!(picker().labels.len(), 5);
        let first = picker().resolve(1).unwrap().unwrap();
        assert_eq!(first.revision, "r42");
        assert_eq!(first.folder.unwrap().path, ["b", "sub"]);
        assert_eq!(
            picker().resolve(3).unwrap().unwrap().folder.unwrap().path,
            ["a", "sub"]
        );
        assert!(picker().resolve(0).unwrap().unwrap().folder.is_none());
        assert!(picker().resolve(-1).unwrap().is_none());
        assert!(picker().resolve(-2).is_err());
        assert!(picker().resolve(5).is_err());
    }

    #[test]
    fn macos_destination_filter_preserves_original_row_numbers() {
        unsafe extern "C" {
            fn eaclip_destination_test() -> bool;
        }
        assert!(unsafe { eaclip_destination_test() });
    }
}
