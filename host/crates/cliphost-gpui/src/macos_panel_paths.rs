//! Mac panel pickers run on the foreground executor. Only accepted references
//! pass to the existing panel worker and the core's checked local-path write.
use super::{text, PanelActionReply, PanelWindow};
use crate::native_dialog::PathPicker;
use cliphost_core::i18n::tr;
use gpui::{prelude::*, Context};
use serde_json::Value;

pub(crate) fn picked_paths(reply: Value, folder: bool) -> Result<Vec<String>, String> {
    if reply["cancelled"] == true {
        return Ok(Vec::new());
    }
    let invalid = || tr("无法读取所选路径。", "Unable to read the selected paths.").to_string();
    let paths = if folder {
        vec![reply["path"].as_str().ok_or_else(invalid)?.to_owned()]
    } else {
        serde_json::from_value::<Vec<String>>(reply["paths"].clone()).map_err(|_| invalid())?
    };
    // Native batches accept at most 50 entries. Never silently
    // drop a tail or send a relative or trimmed path to the wrong location.
    if paths.len() > 50 {
        return Err(tr(
            "请一次选择不超过 50 项。",
            "Select up to 50 items at a time.",
        )
        .into());
    }
    if paths.iter().any(|path| {
        !std::path::Path::new(path).is_absolute() || path.trim() != path || path.contains('\0')
    }) {
        return Err(invalid());
    }
    Ok(paths)
}

#[derive(Debug, PartialEq, Eq)]
struct Destination {
    parent: String,
    revision: String,
}

impl Destination {
    fn from_page(page: &Value, tree: &Value) -> Option<Self> {
        let parent = text(page, "currentFavorId");
        let revision = text(tree, "dragRevision");
        if parent.is_empty() || parent.trim() != parent || revision.is_empty() {
            return None;
        }
        // Keep the detached-orphans key as a real destination here. Core
        // resolves it to a parentless record only when preparing the write.
        Some(Self { parent, revision })
    }

    fn accepts(&self, page: &Value, tree: &Value) -> bool {
        page["currentFavorId"].as_str() == Some(self.parent.as_str())
            && tree["dragRevision"].as_str() == Some(self.revision.as_str())
    }
}

impl PanelWindow {
    pub(super) fn macos_pick_paths(&mut self, folder: bool, cx: &mut Context<Self>) {
        if !self.action_available()
            || self.dialog.is_some()
            || self.settings_forms.is_some()
            || cliphost_core::NATIVE_ACCEPTANCE_BUILD
            || std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() == Ok("1")
            || !self.host.native_path_dialogs_enabled()
        {
            return;
        }
        let Some(target) = Destination::from_page(&self.page, &self.tree) else {
            self.error = Some(tr("请刷新收藏后重试。", "Refresh favorites and try again.").into());
            cx.notify();
            return;
        };
        let request = match self.host.capture_native_picker_window(self.hwnd) {
            Ok(request) => request,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        let lifetime = self.lifetime();
        self.operation_generation = self.operation_generation.wrapping_add(1);
        let reply = PanelActionReply {
            operation: self.operation_generation,
            owner_hwnd: self.hwnd,
            presentation: self.presentation,
        };
        self.busy = true;
        self.copied = false;
        self.error = None;
        self.picker_guard = true;
        self.host
            .apply_window_action_for("setSpaOverlayOpen", true, "panel");
        let picker = if folder {
            PathPicker::Folder
        } else {
            PathPicker::Files
        };
        let selection = picker.prompt(&self.host, cx);
        cx.spawn(async move |panel, cx| {
            let result = selection.await;
            let _ = panel.update(cx, |panel, cx| {
                let accepts = panel.accepts(&lifetime)
                    && panel.picker_guard
                    && !panel.loading
                    && panel.dialog.is_none()
                    && panel.settings_forms.is_none()
                    && target.accepts(&panel.page, &panel.tree)
                    && panel.host.native_picker_window_is_current(&request);
                let snapshot = panel.host.panel_native_snapshot();
                let Some(settled) = reply.settle(
                    panel.operation_generation,
                    &mut panel.picker_guard,
                    &snapshot,
                    accepts,
                    result,
                ) else {
                    return;
                };
                panel.busy = false;
                if settled.release_picker_overlay {
                    match settled
                        .result
                        .map(|value| value.and_then(|v| picked_paths(v, folder)))
                    {
                        Some(Ok(paths)) if !paths.is_empty() => {
                            // Hand off the overlay to run(). Its normal reply
                            // handles success, failure and stale pages alike.
                            panel.picker_guard = true;
                            panel.run(true, cx, move |host| {
                                host.macos_panel_add_paths(
                                    &paths,
                                    folder,
                                    &target.parent,
                                    &target.revision,
                                    &request,
                                )
                            });
                            if panel.busy {
                                return;
                            }
                            panel.picker_guard = false;
                        }
                        Some(Err(error)) => panel.error = Some(error),
                        _ => {}
                    }
                    panel
                        .host
                        .apply_window_action_for("setSpaOverlayOpen", false, "panel");
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::ORPHANS;
    use serde_json::json;

    #[test]
    fn macos_panel_picker_requires_the_same_folder_and_tree_including_orphans() {
        let tree = json!({"dragRevision":"v1"});
        for parent in ["docs", ORPHANS] {
            let page = json!({"currentFavorId":parent});
            let target = Destination::from_page(&page, &tree).unwrap();
            assert_eq!(target.parent, parent);
            assert!(target.accepts(&page, &tree));
            assert!(!target.accepts(&json!({"currentFavorId":"elsewhere"}), &tree));
            assert!(!target.accepts(&page, &json!({"dragRevision":"v2"})));
            assert!(Destination::from_page(&page, &Value::Null).is_none());
        }
        assert!(Destination::from_page(&Value::Null, &tree).is_none());
        assert!(Destination::from_page(&json!({"currentFavorId":""}), &tree).is_none());
    }

    #[test]
    fn macos_panel_picker_keeps_file_order_and_folder_replies_distinct() {
        let files = ["/test/二", "/test/a.txt"];
        assert_eq!(picked_paths(json!({"paths":files}), false).unwrap(), files);
        assert_eq!(
            picked_paths(json!({"path":"/test"}), true).unwrap(),
            ["/test"]
        );
        assert!(picked_paths(json!({"paths":files}), true).is_err());
        assert!(picked_paths(json!({"path":"/test"}), false).is_err());
        for folder in [true, false] {
            let cancelled = json!({"cancelled":true, "paths":files, "path":"/test"});
            assert!(picked_paths(cancelled, folder).unwrap().is_empty());
        }
    }
}
