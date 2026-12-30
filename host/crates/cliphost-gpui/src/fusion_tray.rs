//! 融合版托盘。每次打开时从当前注册状态构建，菜单关闭后丢弃本次命令映射。
use super::commands::*;
use crate::{
    fusion_tools::{shortcut, TOOLS},
    fusion_tray_icons::MenuIcons,
    tray_theme::ThemeMode,
};
use cliphost_core::{host::FusionTraySettings, i18n::tr};
use serde_json::Value;
use windows::{
    core::{Result, PCWSTR},
    Win32::{Foundation::POINT, UI::WindowsAndMessaging::*},
};

// Clip 的固定命令占用 1..=10。截图和动态动作共用一个连续的 ID 区间。
const FIRST_ACTION: usize = 100;

fn quick_icon(id: &str) -> &'static str {
    match id {
        "capture" => "region-rect",
        "copy" => "copy",
        "pin" | "copy-pin" => "pin",
        "quick-save" | "copy-save" | "window-save" => "save",
        "ocr-copy" => "ocr",
        "table-copy" => "table",
        "translate-pin" => "translate",
        "qr-copy" | "qr-open" => "qr",
        "last-copy" => "history",
        "screen-save" => "monitor",
        _ => "play",
    }
}

pub(super) struct FusionMenu {
    actions: Vec<String>,
    icons: MenuIcons,
}

impl FusionMenu {
    pub(super) fn new(point: POINT, mode: ThemeMode) -> Self {
        Self {
            actions: Vec::new(),
            icons: MenuIcons::new(point, mode),
        }
    }

    pub(super) fn action(&self, id: usize) -> Option<&str> {
        self.actions
            .get(id.checked_sub(FIRST_ACTION)?)
            .map(String::as_str)
    }

    unsafe fn item(
        &mut self,
        menu: HMENU,
        id: usize,
        icon: &'static str,
        label: &str,
        key: Option<String>,
    ) -> Result<()> {
        let mut label = label
            .replace('&', "&&")
            .replace(['\0', '\r', '\n', '\t'], " ");
        if let Some(key) = key {
            label.push('\t');
            label.push_str(&key.replace('&', "&&"));
        }
        let text: Vec<_> = label.encode_utf16().chain(Some(0)).collect();
        AppendMenuW(menu, MF_STRING, id, PCWSTR(text.as_ptr()))?;
        self.icons.apply_last(menu, icon);
        Ok(())
    }

    unsafe fn group(&mut self, parent: HMENU, icon: &'static str, label: &str) -> Result<HMENU> {
        let text: Vec<_> = label.encode_utf16().chain(Some(0)).collect();
        let sub = CreatePopupMenu()?;
        // Attach first so destroying the root also cleans up a partly populated submenu.
        if let Err(error) = AppendMenuW(parent, MF_POPUP, sub.0 as usize, PCWSTR(text.as_ptr())) {
            let _ = DestroyMenu(sub);
            return Err(error);
        }
        self.icons.apply_last(parent, icon);
        Ok(sub)
    }

    unsafe fn command(
        &mut self,
        menu: HMENU,
        action: &str,
        icon: &'static str,
        label: &str,
        key: Option<String>,
    ) -> Result<()> {
        self.item(menu, FIRST_ACTION + self.actions.len(), icon, label, key)?;
        self.actions.push(action.to_owned());
        Ok(())
    }

    unsafe fn tool(
        &mut self,
        menu: HMENU,
        statuses: &Value,
        action: &str,
        icon: &'static str,
    ) -> Result<()> {
        let tool = TOOLS
            .iter()
            .find(|t| t.action == action)
            .expect("known capture tool");
        let title = match action {
            "fullscreen" => tr("当前屏幕", "Current display"),
            "all-screens" => tr("所有屏幕", "All displays"),
            _ => tool.title(),
        };
        self.command(menu, action, icon, title, tool.shortcut(statuses))
    }

    unsafe fn extra(
        &mut self,
        menu: HMENU,
        action: &str,
        icon: &'static str,
        label: &str,
    ) -> Result<()> {
        self.command(
            menu,
            action,
            icon,
            label,
            rustshot::embedded_resident::shortcut_label(action),
        )
    }

    unsafe fn capture_items(
        &mut self,
        root: HMENU,
        statuses: &Value,
        recipes: Vec<(String, String)>,
        visibility: &FusionTraySettings,
    ) -> Result<()> {
        let separator = |menu| AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let visible = |key: &str| visibility.visible(key).unwrap_or(true);
        if visible("capture") {
            self.tool(root, statuses, "capture", "region-rect")?;
            let _ = SetMenuDefaultItem(root, FIRST_ACTION as u32, 0);
        }
        if visible("fullscreen") || visible("all-screens") {
            let screens = self.group(root, "monitor", tr("全屏截图", "Capture screen"))?;
            if visible("fullscreen") {
                self.tool(screens, statuses, "fullscreen", "monitor")?;
            }
            if visible("all-screens") {
                self.tool(screens, statuses, "all-screens", "monitors")?;
            }
        }
        for (action, icon) in [("record", "record"), ("ocr", "ocr")] {
            if visible(action) {
                self.tool(root, statuses, action, icon)?;
            }
        }
        if !recipes.is_empty() {
            let quick = self.group(root, "sparkle", tr("动作流程", "Workflows"))?;
            for (id, title) in &recipes {
                self.extra(quick, &format!("quick:{id}"), quick_icon(id), title)?;
            }
        }

        if !self.actions.is_empty() {
            separator(root)?;
        }
        if visible("pin") {
            self.tool(root, statuses, "pin", "copy")?;
        }
        let pins = self.group(root, "pin", tr("贴图", "Pins"))?;
        if visible("pins") {
            self.tool(pins, statuses, "pins", "layers")?;
        }
        self.extra(
            pins,
            "pin-file",
            "folder",
            tr("打开图片贴图…", "Pin image file…"),
        )?;
        self.extra(
            pins,
            "pin-restore",
            "undo",
            tr("恢复最近关闭的贴图", "Restore last closed pin"),
        )?;
        separator(pins)?;
        #[rustfmt::skip]
        let pin_groups = [
            ("pin-toggle", "group", "显示或隐藏当前分组", "Show or hide current group"),
            ("pin-previous", "chevron-left", "上一个分组", "Previous group"),
            ("pin-next", "chevron-right", "下一个分组", "Next group"),
            ("pin-interact", "click-through", "恢复贴图交互", "Restore interaction"),
        ];
        for (action, icon, zh, en) in pin_groups {
            self.extra(pins, action, icon, tr(zh, en))?;
        }
        separator(pins)?;
        self.extra(
            pins,
            "pin-show-all",
            "eye",
            tr("显示全部贴图", "Show all pins"),
        )?;
        self.extra(
            pins,
            "pin-hide-all",
            "eye-off",
            tr("隐藏全部贴图", "Hide all pins"),
        )?;
        self.extra(
            pins,
            "pin-close-all",
            "close",
            tr("关闭全部贴图", "Close all pins"),
        )?;
        if visible("history") {
            self.tool(root, statuses, "history", "images")?;
        }
        self.extra(root, "tools", "apps", tr("图片工具", "Image tools"))?;
        Ok(())
    }

    pub(super) unsafe fn populate(
        &mut self,
        root: HMENU,
        statuses: &Value,
        capture_recipes: Option<Vec<(String, String)>>,
        visibility: &FusionTraySettings,
    ) -> Result<()> {
        let separator = |menu| AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let visible = |key: &str| visibility.visible(key).unwrap_or(true);
        // Some(empty) still includes the built-in capture tools. In clipboard-only
        // mode there is no need for an extra submenu level to reach the clipboard.
        let capture = capture_recipes.is_some();
        let clip = if let Some(recipes) = capture_recipes {
            self.capture_items(root, statuses, recipes, visibility)?;
            separator(root)?;
            self.group(root, "layers", tr("剪贴板", "Clipboard"))?
        } else {
            root
        };
        if visible("HotkeyClipToggle") {
            self.item(
                clip,
                SHOW,
                "copy",
                tr("打开剪贴板", "Open clipboard"),
                shortcut(statuses, "HotkeyClipToggle")
                    .or_else(|| shortcut(statuses, "UseWinVShortcut")),
            )?;
        }
        if visible("HotkeyFavorToggle") {
            self.item(
                clip,
                FAVORITES,
                "star",
                tr("收藏", "Favorites"),
                shortcut(statuses, "HotkeyFavorToggle"),
            )?;
        }
        if visible("HotkeySuperMenu") {
            self.item(
                clip,
                SUPER_MENU,
                "grid",
                tr("超级菜单", "Super menu"),
                shortcut(statuses, "HotkeySuperMenu"),
            )?;
        }
        self.item(
            clip,
            LAN_SHARE,
            "globe",
            tr("设备互传", "Device sharing"),
            None,
        )?;
        self.item(root, MAIN, "grid", tr("工作台", "Workspace"), None)?;
        let prefs = self.group(root, "settings", tr("设置与帮助", "Settings & help"))?;
        if capture {
            self.tool(prefs, statuses, "settings", "sliders")?;
        }
        self.item(
            prefs,
            TRIGGERS,
            "keyboard",
            tr("动作与触发", "Actions & triggers"),
            None,
        )?;
        self.item(
            prefs,
            SETTINGS,
            "settings",
            tr("常规设置", "General settings"),
            None,
        )?;
        separator(prefs)?;
        if capture {
            self.extra(prefs, "help", "help", tr("截图帮助", "Capture help"))?;
        }
        self.item(prefs, HELP, "file", tr("使用帮助", "Help"), None)?;
        self.item(root, EXIT, "power", tr("退出", "Exit"), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    // Query the native menus including real DIB handles without ever displaying a popup.
    unsafe fn inspect(menu: HMENU, depth: usize, leaves: &mut BTreeMap<usize, (usize, String)>) {
        let count = GetMenuItemCount(Some(menu));
        assert!(count > 0);
        let mut previous_separator = true;
        for i in 0..count {
            let mut item = MENUITEMINFOW {
                cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_BITMAP | MIIM_FTYPE | MIIM_SUBMENU | MIIM_ID,
                ..Default::default()
            };
            GetMenuItemInfoW(menu, i as u32, true, &mut item).unwrap();
            if item.fType.contains(MFT_SEPARATOR) {
                assert!(!previous_separator);
                previous_separator = true;
                continue;
            }
            previous_separator = false;
            let mut text = [0u16; 256];
            let len = GetMenuStringW(menu, i as u32, Some(&mut text), MF_BYPOSITION);
            assert!(len > 0);
            let text = String::from_utf16_lossy(&text[..len as usize]);
            assert!(!item.hbmpItem.is_invalid(), "missing icon: {text}");
            if !item.hSubMenu.is_invalid() {
                assert_eq!(depth, 0, "nested submenu: {text}");
                inspect(item.hSubMenu, depth + 1, leaves);
            } else {
                assert!(leaves.insert(item.wID as usize, (depth, text)).is_none());
            }
        }
        assert!(!previous_separator);
    }

    #[test]
    fn clipboard_only_tray_promotes_clipboard_actions_and_respects_preferences() {
        let prefs: FusionTraySettings =
            serde_json::from_value(serde_json::json!({ "HiddenActions": ["favorites"] })).unwrap();
        let mut popup = FusionMenu {
            actions: Vec::new(),
            icons: MenuIcons::for_test(16, false),
        };
        let mut items = BTreeMap::new();
        unsafe {
            let root = CreatePopupMenu().unwrap();
            popup.populate(root, &Value::Null, None, &prefs).unwrap();
            inspect(root, 0, &mut items);
            DestroyMenu(root).unwrap();
        }
        assert!(popup.actions.is_empty());
        assert!(!items.contains_key(&FAVORITES));
        for id in [SHOW, SUPER_MENU, LAN_SHARE, MAIN, EXIT] {
            assert_eq!(items[&id].0, 0);
        }
        for id in [TRIGGERS, SETTINGS, HELP] {
            assert_eq!(items[&id].0, 1);
        }
    }

    #[test]
    fn fusion_tray_can_hide_all_action_rows_without_empty_groups_or_dangling_commands() {
        for show_display in [false, true] {
            let mut hidden = vec![
                "capture",
                "fullscreen",
                "record",
                "ocr",
                "pin",
                "pins",
                "history",
                "clipboard",
                "favorites",
                "super-menu",
                "settings",
                "exit",
                "help",
                "tools",
                "pin-file",
            ];
            if !show_display {
                hidden.push("all-screens");
            }
            let prefs: FusionTraySettings =
                serde_json::from_value(serde_json::json!({ "HiddenActions": hidden })).unwrap();
            let mut popup = FusionMenu {
                actions: Vec::new(),
                icons: MenuIcons::for_test(16, false),
            };
            let mut items = BTreeMap::new();
            unsafe {
                let root = CreatePopupMenu().unwrap();
                popup.populate(root, &Value::Null, Some(vec![]), &prefs).unwrap();
                inspect(root, 0, &mut items);
                DestroyMenu(root).unwrap();
            }
            let has = |name: &str| items.keys().any(|id| popup.action(*id) == Some(name));
            for name in [
                "capture",
                "fullscreen",
                "record",
                "ocr",
                "pin",
                "pins",
                "history",
                "quick-actions",
            ] {
                assert!(!has(name), "{name}");
            }
            assert_eq!(has("all-screens"), show_display);
            for name in ["tools", "settings", "pin-file", "help"] {
                assert!(has(name), "{name}");
            }
            for id in [SHOW, FAVORITES, SUPER_MENU] {
                assert!(!items.contains_key(&id));
            }
            for id in [MAIN, EXIT, SETTINGS, TRIGGERS, HELP, LAN_SHARE] {
                assert!(items.contains_key(&id));
            }
        }
    }

    #[test]
    fn fusion_tray_keeps_capture_first_and_every_action_reachable() {
        for (size, dark, actions) in [
            (16, false, vec![]),
            (
                20,
                true,
                vec![("custom".to_string(), "A&B\tC\nD".to_string())],
            ),
        ] {
            let mut popup = FusionMenu {
                actions: Vec::new(),
                icons: MenuIcons::for_test(size, dark),
            };
            let statuses = serde_json::json!([
                {"configKey":"HotkeyCapturePin","chord":"Ctrl+D2","state":"Registered"},
                {"configKey":"HotkeyCaptureOcr","chord":"Alt+O","state":"Failed"}
            ]);
            let mut items = BTreeMap::new();
            let first;
            unsafe {
                let root = CreatePopupMenu().unwrap();
                popup
                    .populate(
                        root,
                        &statuses,
                        Some(actions.clone()),
                        &FusionTraySettings::default(),
                    )
                    .unwrap();
                first = GetMenuItemID(root, 0) as usize;
                inspect(root, 0, &mut items);
                DestroyMenu(root).unwrap();
            }
            assert_eq!(popup.action(first), Some("capture"));
            assert_eq!(popup.action(0), None);
            assert_eq!(popup.action(EXIT), None);
            assert_eq!(popup.action(FIRST_ACTION + popup.actions.len()), None);
            for id in [
                SHOW, FAVORITES, SUPER_MENU, LAN_SHARE, SETTINGS, HELP, TRIGGERS,
            ] {
                assert_eq!(items[&id].0, 1);
            }
            for id in [MAIN, EXIT] {
                assert_eq!(items[&id].0, 0);
            }
            let row = |cmd: &str| {
                let mut hits = items
                    .iter()
                    .filter(|(id, _)| popup.action(**id) == Some(cmd));
                let (_, item) = hits.next().unwrap_or_else(|| panic!("missing {cmd}"));
                assert!(hits.next().is_none(), "duplicate {cmd}");
                item
            };
            for cmd in ["capture", "record", "ocr", "history", "tools", "pin"] {
                assert_eq!(row(cmd).0, 0);
            }
            for cmd in [
                "fullscreen",
                "all-screens",
                "pins",
                "pin-file",
                "pin-restore",
                "pin-toggle",
                "pin-previous",
                "pin-next",
                "pin-interact",
                "pin-show-all",
                "pin-hide-all",
                "pin-close-all",
                "settings",
                "help",
            ] {
                assert_eq!(row(cmd).0, 1);
            }
            assert!(row("pin").1.ends_with("\tCtrl+2"));
            assert!(!row("ocr").1.contains('\t'));
            if !actions.is_empty() {
                assert_eq!(row("quick:custom").1, "A&&B C D");
            }
        }
    }
}
