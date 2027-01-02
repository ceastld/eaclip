//! The detached favorites panel owns the operation and its item IDs. Neither
//! the GPUI card nor the accessibility fallback sees any favorite content.
use super::*;
use crate::favorites::macos_favorites::{
    clipboard_choices, clipboard_slots, interactive, popup_with_version, FinderChoices,
};
use crate::menu::InlineAnchor;

#[path = "macos_panel_clipboard.rs"]
mod clipboard;

pub(crate) fn versioned_select(
    reply: impl Fn(u64, &'static str, i64, &mut App) + 'static,
    version: impl Fn() -> Option<i64> + 'static,
) -> SelectHandler {
    let reply = Rc::new(reply);
    Rc::new(move |active, key, cx| {
        // The shared card delivers imports before deferring. Bind the click
        // now, then dismiss outside the popup's GPUI entity update.
        if clipboard::is_text_import(key).is_some() {
            let version = version().unwrap_or(-1);
            let reply = reply.clone();
            cx.defer(move |cx| reply(active, key, version, cx));
        } else {
            reply(active, key, -1, cx);
        }
    })
}

pub(crate) fn shell_entries(undo: bool) -> Vec<MenuEntry> {
    // Unlike the Windows shell there is no implicit clipboard inspection.
    let mut entries = vec![
        MenuAction::row("add-text", tr("添加文本…", "Add Text…")),
        MenuAction::row("new-folder", tr("添加收藏夹…", "Add Folder…")),
        MenuAction::row("add-batch-text", tr("批量添加文本…", "Add Text Lines…")),
    ];
    entries.extend(clipboard_choices().map(|(key, label)| MenuAction::row(key, label)));
    entries.extend([
        MenuAction::row("add-link", tr("添加网址…", "Add URL…")),
        MenuAction::row("add-files", tr("添加文件引用…", "Add File References…")),
        MenuAction::row("add-directories", tr("添加文件夹引用…", "Add Folder Reference…")),
        MenuEntry::Separator,
        MenuAction::row("refresh", tr("刷新", "Refresh")),
    ]);
    if undo {
        entries.push(MenuAction::row("undo-drag", tr("撤销上次整理", "Undo reorder")));
    }
    entries
}

pub(crate) fn item_entries(count: usize, has_folder: bool) -> Vec<MenuEntry> {
    if count == 0 {
        return Vec::new();
    }
    let mut entries = Vec::new();
    if macos_panel_copy_error(count, has_folder).is_none() {
        entries.push(MenuAction::tile("copy-only", tr("复制", "Copy")));
    }
    if count == 1 {
        entries.push(MenuAction::row("rename", tr("编辑…", "Edit…")));
    }
    entries.push(MenuAction::row("move", tr("移动到…", "Move to…")));
    entries.push(MenuAction::danger_tile("delete", tr("移除", "Remove")));
    entries
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PanelFinder {
    id: String,
    folder: String,
    revision: String,
    choices: FinderChoices,
}

impl PanelFinder {
    pub(crate) fn from_tree(
        tree: &Value,
        folder: &str,
        ids: &[String],
        epoch: Option<u64>,
    ) -> Option<Self> {
        let [id] = ids else { return None };
        let row = &tree["items"][id];
        let revision = tree["dragRevision"].as_str()?;
        if id.is_empty() || row["id"].as_str()? != id.as_str() || folder.is_empty() || revision.is_empty() {
            return None;
        }
        let files = row["filePaths"].as_array()?;
        let choices = FinderChoices::new(
            row["kind"].as_str()?,
            row["isFolder"].as_bool()?,
            i32::try_from(row["fileCount"].as_i64()?).ok()?,
            files.len(),
            epoch,
        )?;
        if !files.iter().all(|path| path.as_str().is_some_and(FinderChoices::local_reference)) {
            return None;
        }
        let choices = choices.with_paths(files.iter().filter_map(Value::as_str));
        Some(Self { id: id.clone(), folder: folder.into(), revision: revision.into(), choices })
    }

    pub(crate) fn offer(&self, entries: &mut Vec<MenuEntry>) {
        entries.extend(self.choices.actions().map(|(key, label)| MenuAction::row(key, label)));
    }

    fn dispatch(&self, panel: &mut PanelWindow, key: &'static str, ids: &[String], cx: &mut Context<PanelWindow>) {
        if !self.choices.accepts(key, &panel.host, cx)
            || panel.selected.len() != 1 || !panel.selected.contains(&self.id)
            || Self::from_tree(&panel.tree, &text(&panel.page, "currentFavorId"), ids, Some(self.choices.epoch))
                .as_ref() != Some(self)
        {
            return;
        }
        // This ticket can only be issued after the menu lease was released.
        // It belongs to the panel, even if the clipboard window is hidden.
        match panel.host.capture_native_panel_action(None) {
            Ok(request) => {
                let binding = self.clone();
                let clicked = std::time::Instant::now();
                panel.run(false, cx, move |host| {
                    if key == "open-file" {
                        return host.macos_open_panel_file(
                            &binding.id, &binding.folder, &binding.revision, binding.choices.epoch,
                            binding.choices.opens_directory(), &request, clicked,
                        );
                    }
                    host.macos_reveal_panel_favorite(
                        &binding.id, &binding.folder, &binding.revision, binding.choices.epoch,
                        binding.choices.folder_for(key), &request,
                    )
                });
            }
            Err(_) => {
                panel.error = Some(tr("面板已失效，请重新选择。", "Panel expired. Select again.").into());
                cx.notify();
            }
        }
    }
}

fn selected_items(
    items: &[Value],
    selected: &HashSet<String>,
    id: &str,
) -> Option<(usize, Vec<String>, bool)> {
    if id.is_empty() || id == ORPHANS {
        return None;
    }
    let index = items.iter().position(|item| item["id"].as_str() == Some(id))?;
    let (ids, has_folder) = if selected.contains(id) {
        macos_panel_selection(items, selected)?
    } else {
        macos_panel_selection(items, &HashSet::from([id.to_owned()]))?
    };
    Some((index, ids, has_folder))
}

impl PanelWindow {
    fn menu_available(&self, window: &Window, cx: &App) -> bool {
        window.is_window_active()
            && self.action_available()
            && !self.refresh_needed
            && self.dialog.is_none()
            && self.settings_forms.is_none()
            && !self.search.read(cx).is_composing()
            && !self.dragging
            && !self.native_dragging
            && !cx.has_active_drag()
    }

    pub(super) fn shell_menu(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.open_menu(Vec::new(), shell_entries(self.drag_undo.is_some()), window, cx);
    }

    pub(super) fn add_menu(
        &mut self,
        bounds: gpui::Bounds<gpui::Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.open_menu_from(Vec::new(), shell_entries(self.drag_undo.is_some()), Some(bounds), window, cx);
    }

    pub(super) fn item_menu(&mut self, id: String, window: &Window, cx: &mut Context<Self>) {
        if !self.menu_available(window, cx) {
            return;
        }
        let Some((index, ids, has_folder)) = selected_items(&self.items, &self.selected, &id) else {
            return;
        };
        if !self.selected.contains(&id) {
            self.select(index, false, false, cx);
        }
        let entries = item_entries(ids.len(), has_folder);
        self.open_menu(ids, entries, window, cx);
    }

    pub(super) fn open_menu(
        &mut self,
        ids: Vec<String>,
        entries: Vec<MenuEntry>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.open_menu_from(ids, entries, None, window, cx);
    }

    fn open_menu_from(
        &mut self,
        ids: Vec<String>,
        mut entries: Vec<MenuEntry>,
        trigger: Option<gpui::Bounds<gpui::Pixels>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !interactive() || !self.menu_available(window, cx) || entries.is_empty() {
            return;
        }
        self.close_menu(cx);
        let lease = crate::menu::next_lease();
        if !self.host.acquire_native_context_menu(lease, "panel") {
            return;
        }
        self.cancel_native_hover();
        let count = ids.len();
        let finder = if count == 1 && !crate::macos_menu_url::masked(cx)
            && entries.iter().any(|entry| matches!(entry, MenuEntry::Action(a) if a.key == "copy-only"))
        {
            PanelFinder::from_tree(
                &self.tree, &text(&self.page, "currentFavorId"), &ids, self.host.macos_finder_epoch(),
            )
        } else {
            None
        };
        if let Some(binding) = &finder {
            binding.offer(&mut entries);
        }
        self.menu_lease = Some((lease, ids));
        let selected = self.selected.clone();
        let generation = self.lifetime();
        let query = self.filtered_query.clone();
        let input = input_generation(&self.host.panel_native_snapshot());
        let owner = self.window;
        let view = cx.weak_entity();
        let select = move |active: u64, key: &'static str, version: i64, cx: &mut App| {
            let _ = owner.update(cx, |_, window, cx| {
                let _ = view.update(cx, |panel, cx| {
                    if active != lease || panel.menu_lease.as_ref().map(|v| v.0) != Some(lease) {
                        return;
                    }
                    if key.is_empty()
                        || !panel.menu_available(window, cx)
                        || panel.lifetime() != generation
                        || panel.selected != selected
                        || panel.filtered_query != query
                        || input_generation(&panel.host.panel_native_snapshot()) != input
                        || !panel.host.native_context_menu_is_current(lease)
                    {
                        panel.close_menu(cx);
                        return;
                    }
                    if let Some(text) = clipboard::is_text_import(key) {
                        if panel.take_menu_selection(lease, cx).is_some_and(|ids| ids.is_empty()) {
                            panel.import_panel_clipboard(text, version, window, cx);
                        }
                    } else if matches!(key, "open-file" | "reveal-file" | "reveal-folder") {
                        if let (Some(binding), Some(ids)) = (&finder, panel.take_menu_selection(lease, cx)) {
                            binding.dispatch(panel, key, &ids, cx);
                        }
                    } else {
                        panel.menu_selected(lease, key, cx);
                    }
                });
            });
        };
        // Context clicks follow the pointer. Only Add follows the footer
        // button, even when the same entries are opened on empty space.
        let anchor = match trigger {
            Some(bounds) => InlineAnchor::button(window, cx, bounds),
            None => InlineAnchor::capture(window, cx),
        };
        let Some(anchor) = anchor else {
            let (keys, labels): (Vec<_>, Vec<_>) = entries
                .into_iter()
                .map(|entry| match entry {
                    MenuEntry::Action(action) => (action.key, action.label),
                    _ => ("", String::new()),
                })
                .unzip();
            let reply = popup_with_version(&labels, clipboard_slots(keys.iter().copied()));
            cx.spawn(async move |_, cx| {
                let (key, version) = reply.await
                    .and_then(|(i, version, _)| Some((*keys.get(i)?, version)))
                    .unwrap_or(("", -1));
                let _ = cx.update(|app| select(lease, key, version, app));
            })
            .detach();
            return;
        };
        let select = versioned_select(select, HostState::macos_quick_version);
        let view = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = view.update(cx, |panel, cx| {
                if panel.menu_lease.as_ref().map(|v| v.0) != Some(lease) {
                    return;
                }
                let snapshot = anchor.anchor();
                panel.inline_menu = ContextMenuPopup::show_mac_panel(
                    &panel.host, lease, Some(anchor), snapshot, entries, count,
                    panel.tokens.clone(), panel.dark, select, cx,
                );
                if panel.inline_menu.is_none() {
                    panel.close_menu(cx);
                }
                cx.notify();
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_panel_menu_open_has_no_path_fallback_or_clipboard_slot() {
        let mut tree = json!({"dragRevision":"one","items":{
            "x":{"id":"x","kind":"File","fileCount":2,"filePaths":["/work/a.txt","/work/b.txt"],"isFolder":false}
        }});
        let keys = |tree: &Value| {
            let mut entries = item_entries(1, false);
            let ids = ["x".to_owned()];
            if let Some(binding) = PanelFinder::from_tree(tree, "p", &ids, Some(17)) {
                binding.offer(&mut entries);
            }
            entries.into_iter().filter_map(|entry| match entry {
                MenuEntry::Action(a) => Some(a.key),
                _ => None,
            }).collect::<Vec<_>>()
        };
        let actions = keys(&tree);
        assert!(actions.contains(&"open-file"));
        assert!(actions.contains(&"reveal-file"));
        assert_eq!(clipboard_slots(actions.iter().copied()), [-1, -1]);
        for first in ["/work/a.app", "/work/a.sh", "/work/b.txt", "/work/secret.txt", ""] {
            tree["items"]["x"]["filePaths"][0] = json!(first);
            assert!(!keys(&tree).contains(&"open-file"), "{first}");
        }
        tree["items"]["x"]["summary"] = json!("/work/show-me.txt");
        tree["items"]["x"]["filePaths"] = json!([]);
        assert!(!keys(&tree).contains(&"open-file"));
    }

    #[test]
    fn macos_panel_menu_finder_binds_one_unmasked_reference_and_folder() {
        let tree = json!({"dragRevision":"one","items":{
            "a":{"id":"a","kind":"File","fileCount":1,"filePaths":["/synthetic/one"],"isFolder":false},
            "b":{"id":"b","kind":"Directory","fileCount":2,"filePaths":["/a","/b"],"isFolder":false},
            "c":{"id":"c","kind":"Image","fileCount":0,"filePaths":[],"isFolder":false},
            "d":{"id":"d","kind":"Link","fileCount":1,"filePaths":["/a"],"isFolder":false},
            "e":{"id":"e","kind":"Directory","fileCount":1,"filePaths":["/b"],"isFolder":true},
            "f":{"id":"f","kind":"File","fileCount":1,"filePaths":["/a/credentials.txt"],"isFolder":false},
            "g":{"id":"g","kind":"File","fileCount":2,"filePaths":["/a","https://example.invalid"],"isFolder":false},
        }});
        let binding = |id: &str| PanelFinder::from_tree(&tree, "p", &[id.into()], Some(2));
        let keys = |id| {
            let mut entries = item_entries(1, false);
            binding(id).unwrap().offer(&mut entries);
            entries.iter().filter_map(|entry| match entry {
                MenuEntry::Action(a) if a.key.starts_with("reveal-") => Some(a.key),
                _ => None,
            }).collect::<Vec<_>>()
        };
        assert_eq!(keys("a"), ["reveal-file", "reveal-folder"]);
        assert_eq!(keys("b"), ["reveal-file"]);
        assert_eq!(keys("c"), ["reveal-file", "reveal-folder"]);
        for id in ["d", "e", "f", "g", "missing"] {
            assert!(binding(id).is_none());
        }
        let ids = ["a".to_owned()];
        assert!(PanelFinder::from_tree(&tree, "p", &ids, None).is_none());
        assert!(PanelFinder::from_tree(&tree, "p", &["a".into(), "b".into()], Some(2)).is_none());
        assert_ne!(binding("a"), PanelFinder::from_tree(&tree, "p", &ids, Some(4)));
        assert_ne!(binding("a"), PanelFinder::from_tree(&tree, "q", &ids, Some(2)));
        let mut updated = tree.clone();
        updated["dragRevision"] = json!("two");
        assert_ne!(binding("a"), PanelFinder::from_tree(&updated, "p", &ids, Some(2)));
    }

    #[test]
    fn macos_panel_menu_clipboard_slots_are_explicit_and_keep_fallback_indices() {
        let slots = |items: &[MenuEntry]| clipboard_slots(items.iter().map(|entry| match entry {
            MenuEntry::Action(action) => action.key,
            _ => "",
        }));
        assert_eq!(slots(&item_entries(1, false)), [-1, -1]);
        assert_eq!(slots(&panel_folder_entries(true)), [-1, -1]);
        for undo in [false, true] {
            let mut items = shell_entries(undo);
            assert_eq!(slots(&items), [3, 4]);
            items.insert(0, MenuEntry::Separator);
            assert_eq!(slots(&items), [4, 5]);
        }
        assert_eq!(clipboard::is_text_import("add-clipboard-text"), Some(true));
        assert_eq!(clipboard::is_text_import("add-clipboard-media"), Some(false));
        for key in ["", "add-clipboard", "clipboard-files", "add-text", "add-link", "add-directories"] {
            assert_eq!(clipboard::is_text_import(key), None);
        }
    }

    #[test]
    fn macos_panel_menu_control_click_cannot_activate_on_modifier_release() {
        let mut click = gpui::MouseClickEvent::default();
        click.down.button = MouseButton::Left;
        click.up.button = MouseButton::Left;
        assert!(!panel_selection_release(&gpui::ClickEvent::Mouse(click.clone())));
        click.down.modifiers.platform = true;
        assert!(!panel_context_click(&click.down));
        assert!(panel_selection_release(&gpui::ClickEvent::Mouse(click.clone())));
        click.down.modifiers.platform = false;
        click.down.modifiers.shift = true;
        assert!(!panel_context_click(&click.down));
        assert!(panel_selection_release(&gpui::ClickEvent::Mouse(click.clone())));
        click.down.modifiers.shift = false;
        click.down.modifiers.control = true;
        assert!(panel_context_click(&click.down));
        assert!(!click.up.modifiers.control);
        assert!(panel_context_release(&gpui::ClickEvent::Mouse(click.clone())));
        click.down.modifiers.control = false;
        click.down.button = MouseButton::Right;
        assert!(panel_context_click(&click.down));
        click.down.button = MouseButton::Middle;
        assert!(!panel_context_click(&click.down));
    }

    #[test]
    fn macos_panel_menu_selection_keeps_visible_order_and_excludes_stale_rows() {
        let rows = vec![
            json!({"id":"b","isFolder":false}),
            json!({"id":"a","isFolder":false}),
            json!({"id":"folder","isFolder":true}),
        ];
        let mut selected = HashSet::from(["a".into(), "b".into()]);
        assert_eq!(selected_items(&rows, &selected, "a"), Some((1, vec!["b".into(), "a".into()], false)));
        assert_eq!(selected_items(&rows, &selected, "folder"), Some((2, vec!["folder".into()], true)));
        assert_eq!(selected_items(&rows, &selected, "gone"), None);
        selected.insert("gone".into());
        assert_eq!(selected_items(&rows, &selected, "a"), None);
        selected.remove("gone");
        selected.insert("folder".into());
        assert!(selected_items(&rows, &selected, "a").unwrap().2);
        assert_eq!(selected_items(&[rows[0].clone(), rows[0].clone()], &HashSet::new(), "b"), None);
    }

    #[test]
    fn macos_panel_menu_commands_are_scoped_to_rows_folders_and_empty_space() {
        let keys = |entries: Vec<MenuEntry>| entries.into_iter().filter_map(|e| match e {
            MenuEntry::Action(a) => Some(a.key),
            _ => None,
        }).collect::<Vec<_>>();
        assert_eq!(keys(item_entries(1, false)), ["copy-only", "rename", "move", "delete"]);
        assert_eq!(keys(item_entries(2, false)), ["copy-only", "move", "delete"]);
        assert_eq!(keys(item_entries(50, false)), ["copy-only", "move", "delete"]);
        assert_eq!(keys(item_entries(51, false)), ["move", "delete"]);
        assert_eq!(keys(item_entries(2, true)), ["move", "delete"]);
        assert_eq!(keys(item_entries(1, true)), ["rename", "move", "delete"]);
        assert!(keys(item_entries(0, false)).is_empty());
        assert_eq!(keys(panel_folder_entries(true)), ["new-folder", "new-root-folder"]);
        assert_eq!(keys(panel_folder_entries(false)), ["rename", "new-folder", "new-root-folder", "delete"]);
        assert_eq!(keys(shell_entries(false)), ["add-text", "new-folder", "add-batch-text",
            "add-clipboard-text", "add-clipboard-media", "add-link", "add-files", "add-directories", "refresh"]);
        assert_eq!(keys(shell_entries(true)).last(), Some(&"undo-drag"));
    }
}
