//! History-specific action availability and immutable menu-source projection.
use super::*;
use crate::menu::{HistoryMenuContext, HistoryMenuPeer};
use cliphost_core::{
    dto::ClipboardItemDto,
    image_menu::{Placement, TOOLS},
};

fn text_like(kind: &str) -> bool {
    matches!(kind, "TextClipItem" | "HtmlClipItem" | "QQRichTextItem")
}

pub(super) fn can_pin_text(item: &ClipboardItemDto) -> bool {
    !item.id.is_empty() && text_like(&item.kind)
}

fn images_only(items: &[&ClipboardItemDto], count: usize) -> bool {
    count > 0
        && items.len() == count
        && items
            .iter()
            .all(|item| item.kind == "ImageClipItem" && !item.id.is_empty())
}

fn image_actions(
    count: usize,
    available: bool,
    pin_enabled: bool,
    config: &Value,
    entries: &mut Vec<MenuEntry>,
    more: &mut Vec<MenuAction>,
) {
    let mut tools = Vec::new();
    for tool in TOOLS {
        let usable = match tool.key {
            "copy-as-gif" => count == 1,
            "image-batch" if count < 2 => false,
            "raishot-pin" if !pin_enabled => false,
            "raishot-pin" if count > 1 => {
                available && HostState::history_image_tool_available("pin", count)
            }
            key if MenuAction::raishot_mode(key).is_some() => count == 1 && available,
            key => {
                available
                    && key
                        .strip_prefix("image-")
                        .is_some_and(|id| HostState::history_image_tool_available(id, count))
            }
        };
        if !usable {
            continue;
        }
        let label = if tool.key == "raishot-pin" && count > 1 {
            tr("分别贴到屏幕", "Pin images to screen")
        } else {
            tool.label.get()
        };
        let action = MenuAction::new(tool.key, label);
        match tool.placement(config) {
            Placement::Primary => entries.push(MenuEntry::Action(action)),
            Placement::Secondary => tools.push(action),
            Placement::Hidden => {}
        }
    }
    let settings = MenuAction::new(
        "image-menu-settings",
        tr("自定义图片菜单…", "Customize image menu…"),
    );
    if tools.is_empty() {
        // Keep a way back to settings without an otherwise empty flyout.
        more.push(settings);
    } else {
        tools.push(settings);
        entries.push(MenuAction::submenu(
            "image-tools",
            tr("图片工具", "Image tools"),
            tools,
        ));
    }
}

pub(crate) fn entries(
    items: &[&ClipboardItemDto],
    count: usize,
    providers: (bool, bool),
    raishot_available: bool,
    pin_enabled: bool,
    config: &Value,
    has_peers: bool,
) -> Vec<MenuEntry> {
    let images = images_only(items, count);
    let single = count == 1;
    let multi = count > 1;
    let first = items.first().copied().filter(|_| items.len() == count);
    let has_text = items.iter().any(|item| text_like(&item.kind));
    let locate =
        first.is_some_and(|item| matches!(item.kind.as_str(), "FileClipItem" | "ImageClipItem"));
    let all_pinned = !items.is_empty() && items.iter().all(|item| item.is_top);
    let any_pinned = items.iter().any(|item| item.is_top);
    let mut more = Vec::new();
    let mut entries = vec![
        MenuAction::tile(
            "paste",
            if multi {
                tr("按选择顺序粘贴", "Paste in order")
            } else {
                tr("粘贴", "Paste")
            },
        ),
        MenuAction::tile("copy-only", tr("复制", "Copy")),
        MenuAction::tile("favorite", tr("收藏", "Favorites")),
        MenuAction::tile(
            "pin-toggle",
            if all_pinned {
                tr("取消置顶", "Unpin")
            } else if any_pinned {
                tr("切换置顶", "Toggle pin")
            } else {
                tr("置顶", "Pin")
            },
        ),
        MenuAction::danger_tile("delete", tr("删除", "Delete")),
    ];
    // The native normalized action aliases plain text; expose that capability once.
    if has_text {
        entries.push(MenuAction::tile(
            "paste-plain-text",
            tr("纯文本粘贴", "Paste plain text"),
        ));
    }
    if multi {
        entries.push(MenuAction::tile(
            "reverse-paste",
            tr("逆序粘贴", "Paste reversed"),
        ));
    }
    let queue = MenuAction::new("fifo-paste", tr("连续粘贴…", "Paste queue…"));
    if images && single {
        more.push(MenuAction::new(
            "edit",
            tr("标题与属性…", "Title & properties…"),
        ));
        more.push(queue);
    } else {
        entries.push(MenuEntry::Action(queue));
    }
    if locate {
        let reveal = [
            MenuAction::new("reveal-file", tr("定位文件", "Reveal file")),
            MenuAction::new("reveal-folder", tr("定位文件夹", "Reveal folder")),
        ];
        if images || multi {
            more.extend(reveal);
        } else {
            entries.extend(reveal.map(MenuEntry::Action));
        }
    }
    if images {
        image_actions(count, raishot_available, pin_enabled, config, &mut entries, &mut more);
    } else if single {
        if first.is_some_and(can_pin_text) {
            entries.push(MenuAction::row(
                "text-pin",
                tr("贴为文本悬浮窗", "Pin editable text"),
            ));
        }
        entries.push(MenuAction::row("edit", tr("编辑内容", "Edit")));
    }
    if let Some(item) = first.filter(|_| single) {
        let text = if item.summary.is_empty() {
            &item.display_text
        } else {
            &item.summary
        };
        if text_like(&item.kind) && text.contains('\n') {
            entries.push(MenuAction::row(
                "split-lines",
                tr("按行拆分", "Split by line"),
            ));
        }
        if item.kind == "FileClipItem" && item.file_count > 1 {
            entries.push(MenuAction::row(
                "split-files",
                tr("按文件拆分", "Split by file"),
            ));
        }
    }
    let can_pin_overlay = items.iter().any(|item| {
        text_like(&item.kind) || matches!(item.kind.as_str(), "ImageClipItem" | "FileClipItem")
    });
    if can_pin_overlay && providers.0 {
        more.push(MenuAction::new(
            "pin-snipaste",
            tr("Snipaste贴图", "Pin with Snipaste"),
        ));
    }
    if can_pin_overlay && providers.1 {
        more.push(MenuAction::new(
            "pin-pixpin",
            tr("PixPin贴图", "Pin with PixPin"),
        ));
    }
    if has_peers && count <= 100 {
        entries.push(MenuAction::row(
            "lan-share",
            tr("发送到局域网", "Send to device"),
        ));
    }
    if more.len() == 1 && !images {
        entries.extend(more.into_iter().map(MenuEntry::Action));
    } else if !more.is_empty() {
        entries.push(MenuAction::submenu(
            "more-actions",
            tr("更多操作", "More actions"),
            more,
        ));
    }
    entries
}

pub(crate) fn context(items: &[&ClipboardItemDto], count: usize) -> HistoryMenuContext {
    if count != 1 {
        let images = images_only(items, count);
        return HistoryMenuContext {
            title: tr("按选择顺序", "In selection order").into(),
            kind_label: if images {
                cliphost_core::trf!("已选 {} 张图片", "{} images", count)
            } else {
                cliphost_core::trf!("已选 {} 项", "{} selected", count)
            },
            icon: if images { "image" } else { "list" }.into(),
            count,
        };
    }
    let first = items.first().copied();
    let (kind_label, icon) = match first.map(|item| item.kind.as_str()).unwrap_or_default() {
        "FileClipItem" => (tr("文件", "Files"), "file"),
        "ImageClipItem" => (tr("图片", "Image"), "image"),
        "HtmlClipItem" | "QQRichTextItem" => (tr("富文本", "Rich"), "text"),
        _ => (tr("文本", "Text"), "text"),
    };
    let title = first
        .and_then(|item| {
            [&item.title, &item.summary, &item.display_text]
                .into_iter()
                .find(|value| !value.trim().is_empty())
        })
        .cloned()
        .unwrap_or_default();
    HistoryMenuContext {
        title,
        kind_label: kind_label.into(),
        icon: icon.into(),
        count,
    }
}

pub(super) fn peers(value: &Value) -> Vec<HistoryMenuPeer> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|peer| {
            let id = peer["deviceId"].as_str()?;
            if id.trim().is_empty()
                || peer["paired"] != true
                || peer["supportsManualTransfer"] == false
            {
                return None;
            }
            Some(HistoryMenuPeer {
                id: id.into(),
                name: peer["alias"]
                    .as_str()
                    .filter(|value| !value.trim().is_empty())
                    .unwrap_or(id)
                    .into(),
                icon: match peer["deviceKind"].as_str().unwrap_or_default() {
                    "laptop" => "laptop",
                    "phone" => "phone",
                    _ => "desktop",
                }
                .into(),
                online: peer["online"] == true,
                paired: true,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cliphost_core::{dto::clip_to_dto, model::ClipRecord};

    fn item(kind: &str, pinned: bool) -> ClipboardItemDto {
        let mut dto = clip_to_dto(&ClipRecord::new_text("sample".to_owned(), "fixture"), None);
        dto.kind = kind.into();
        dto.is_top = pinned;
        dto
    }
    fn entries(
        items: &[&ClipboardItemDto],
        count: usize,
        providers: (bool, bool),
        available: bool,
    ) -> Vec<MenuEntry> {
        super::entries(items, count, providers, available, true, &Value::Null, false)
    }
    fn keys(entries: &[MenuEntry]) -> Vec<&'static str> {
        let mut keys = Vec::new();
        for entry in entries {
            match entry {
                MenuEntry::Action(action) => keys.push(action.key),
                MenuEntry::Submenu(_, children) => keys.extend(children.iter().map(|a| a.key)),
                _ => {}
            }
        }
        keys
    }

    fn root(entries: &[MenuEntry]) -> Vec<&'static str> {
        entries
            .iter()
            .filter_map(|entry| match entry {
                MenuEntry::Action(a) | MenuEntry::Submenu(a, _) => Some(a.key),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn mixed_selection_reveal_uses_the_actual_first_item_and_keeps_text_paste_once() {
        let text = item("TextClipItem", false);
        let file = item("FileClipItem", false);
        let text_first = keys(&entries(&[&text, &file], 2, (false, false), false));
        assert!(!text_first.contains(&"reveal-file"));
        assert!(!text_first.contains(&"edit"));
        assert!(text_first.contains(&"reverse-paste"));
        assert_eq!(
            text_first
                .iter()
                .filter(|key| **key == "paste-plain-text")
                .count(),
            1
        );
        assert!(!text_first.contains(&"paste-standard-text"));
        let file_first = keys(&entries(&[&file, &text], 2, (false, false), false));
        assert!(file_first.contains(&"reveal-file"));
        assert!(file_first.contains(&"reveal-folder"));
        let files = keys(&entries(&[&file], 1, (false, false), false));
        assert!(!files.contains(&"paste-plain-text"));
        assert!(files.contains(&"fifo-paste"));
    }

    #[test]
    fn mixed_pin_state_and_optional_native_tools_keep_their_real_semantics() {
        let pinned = item("ImageClipItem", true);
        let plain = item("TextClipItem", false);
        for (items, label) in [
            (vec![&pinned], tr("取消置顶", "Unpin")),
            (vec![&plain], tr("置顶", "Pin")),
            (vec![&pinned, &plain], tr("切换置顶", "Toggle pin")),
        ] {
            let result = entries(&items, items.len(), (true, false), false);
            assert!(result.iter().any(|entry| matches!(entry, MenuEntry::Action(action) if action.key == "pin-toggle" && action.label == label)));
            assert!(keys(&result).contains(&"pin-snipaste"));
            assert!(!keys(&result).contains(&"pin-pixpin"));
        }
    }

    #[test]
    fn text_pin_requires_one_resolved_text_item_and_no_external_tools() {
        for kind in ["TextClipItem", "HtmlClipItem", "QQRichTextItem"] {
            let text = item(kind, true);
            let actions = root(&entries(&[&text], 1, (false, false), false));
            assert!(actions.contains(&"text-pin"));
            assert!(actions.contains(&"pin-toggle"));
            assert!(actions.contains(&"edit"));
        }
        let text = item("TextClipItem", false);
        let image = item("ImageClipItem", false);
        let file = item("FileClipItem", false);
        let mut missing = item("TextClipItem", false);
        missing.id.clear();
        for (items, count) in [
            (vec![&missing], 1),
            (vec![&image], 1),
            (vec![&file], 1),
            (vec![&text, &text], 2),
            (vec![&text, &image], 2),
            (vec![&text], 2),
            (vec![], 1),
        ] {
            assert!(!keys(&entries(&items, count, (true, true), true)).contains(&"text-pin"));
        }
    }

    #[test]
    fn raishot_history_requires_a_resolved_image_selection_and_available_tool() {
        let image = item("ImageClipItem", false);
        let mut file = item("FileClipItem", false);
        file.file_paths = vec!["image.png".into()];
        let text = item("TextClipItem", false);
        let mut missing = item("ImageClipItem", false);
        missing.id.clear();
        for (items, count, available, shown) in [
            (vec![&image], 1, true, true),
            (vec![&image], 1, false, false),
            (vec![&file], 1, true, false),
            (vec![&text], 1, true, false),
            (vec![&missing], 1, true, false),
            (vec![&image, &text], 2, true, false),
            (vec![&image], 2, true, false),
            (vec![], 1, true, false),
        ] {
            let actions = keys(&entries(&items, count, (false, false), available));
            assert_eq!(actions.contains(&"raishot-pin"), shown);
            assert_eq!(actions.contains(&"raishot-edit"), shown);
            assert_eq!(actions.contains(&"raishot-ocr"), shown);
        }
    }

    #[test]
    fn history_menu_moves_rare_actions_and_hides_unavailable_devices() {
        let image = item("ImageClipItem", false);
        let result = entries(&[&image], 1, (true, true), true);
        let mut expected = vec![
            "paste",
            "copy-only",
            "favorite",
            "pin-toggle",
            "delete",
            "raishot-pin",
            "raishot-edit",
        ];
        if cfg!(all(windows, feature = "fusion")) {
            expected.push("image-adjust");
        }
        expected.extend(["image-tools", "more-actions"]);
        assert_eq!(root(&result), expected);
        for key in [
            "edit",
            "fifo-paste",
            "raishot-ocr",
            "reveal-file",
            "reveal-folder",
            "copy-as-gif",
            "pin-snipaste",
            "pin-pixpin",
            "image-menu-settings",
        ] {
            assert!(keys(&result).contains(&key));
        }
        assert!(!keys(&result).contains(&"distinct"));
        let mut text = item("TextClipItem", false);
        text.summary = "one\ntwo".into();
        let result = super::entries(&[&text], 1, (false, false), true, true, &Value::Null, true);
        assert_eq!(
            root(&result),
            [
                "paste",
                "copy-only",
                "favorite",
                "pin-toggle",
                "delete",
                "paste-plain-text",
                "fifo-paste",
                "text-pin",
                "edit",
                "split-lines",
                "lan-share"
            ]
        );
    }

    #[cfg(all(windows, feature = "fusion"))]
    #[test]
    fn image_menu_follows_the_entire_selection_and_tool_limits() {
        let a = item("ImageClipItem", false);
        let b = item("ImageClipItem", false);
        let c = item("ImageClipItem", false);
        let text = item("TextClipItem", false);
        let one = keys(&entries(&[&a], 1, (false, false), true));
        for key in [
            "image-view",
            "image-pdf",
            "image-split",
            "image-measure",
            "image-barcode",
        ] {
            assert!(one.contains(&key));
        }
        assert!(!one.contains(&"image-batch"));
        let two = entries(&[&b, &a], 2, (false, false), true);
        assert_eq!(
            root(&two),
            [
                "paste",
                "copy-only",
                "favorite",
                "pin-toggle",
                "delete",
                "reverse-paste",
                "fifo-paste",
                "raishot-pin",
                "image-compare",
                "image-collage",
                "image-tools",
                "more-actions"
            ]
        );
        let three = keys(&entries(&[&a, &b, &c], 3, (false, false), true));
        assert!(!three.contains(&"image-compare"));
        for selected in [keys(&two), three] {
            for key in ["raishot-pin", "image-collage", "image-pdf", "image-batch"] {
                assert!(selected.contains(&key));
            }
            for key in [
                "edit",
                "raishot-edit",
                "image-split",
                "copy-as-gif",
                "image-view",
                "raishot-ocr",
            ] {
                assert!(!selected.contains(&key));
            }
        }
        for (items, count, available) in [
            (vec![&a, &text], 2, true),
            (vec![&a, &b], 3, true),
            (vec![&a, &b], 2, false),
            (vec![&a; 129], 129, true),
        ] {
            let result = entries(&items, count, (false, false), available);
            assert!(!root(&result).contains(&"image-tools"));
            assert!(!keys(&result)
                .iter()
                .any(|k| TOOLS.iter().any(|t| t.key == *k)));
        }
    }

    #[test]
    #[cfg(all(windows, feature = "fusion"))]
    fn clipboard_only_image_menu_keeps_external_pins_ocr_and_editing() {
        let a = item("ImageClipItem", false);
        let b = item("ImageClipItem", false);
        for selection in [&[&a][..], &[&a, &b][..]] {
            let actions = keys(&super::entries(
                selection, selection.len(), (true, true), true, false,
                &json!({"imageMenu":{"raishot-pin":"primary"}}), false,
            ));
            assert!(!actions.contains(&"raishot-pin"));
            for key in ["pin-snipaste", "pin-pixpin", "pin-toggle", "copy-only"] {
                assert!(actions.contains(&key));
            }
            if selection.len() == 1 {
                assert!(actions.contains(&"raishot-ocr"));
                assert!(actions.contains(&"raishot-edit"));
            } else {
                assert!(actions.contains(&"image-collage"));
            }
        }
    }

    #[test]
    #[cfg(all(windows, feature = "fusion"))]
    fn screen_pin_follows_the_same_placement_for_one_and_many_images() {
        let images = (0..9)
            .map(|_| item("ImageClipItem", false))
            .collect::<Vec<_>>();
        let menu = |count, placement| {
            let selected = images.iter().take(count).collect::<Vec<_>>();
            super::entries(
                &selected,
                count,
                (false, false),
                true,
                true,
                &json!({"imageMenu":{"raishot-pin":placement}}),
                false,
            )
        };
        for count in [1, 2, 8] {
            assert!(root(&menu(count, "primary")).contains(&"raishot-pin"));
            let folded = menu(count, "secondary");
            assert!(!root(&folded).contains(&"raishot-pin"));
            assert_eq!(
                keys(&folded)
                    .iter()
                    .filter(|&&key| key == "raishot-pin")
                    .count(),
                1
            );
            assert!(!keys(&menu(count, "hidden")).contains(&"raishot-pin"));
        }
        assert!(!keys(&menu(9, "primary")).contains(&"raishot-pin"));
    }

    #[test]
    fn image_menu_preferences_move_without_duplicates_and_keep_settings_reachable() {
        let image = item("ImageClipItem", false);
        let menu = |cfg: &Value| super::entries(&[&image], 1, (false, false), true, true, cfg, false);
        let result = menu(&json!({"imageMenu": {
            "raishot-edit":"hidden", "raishot-pin":"secondary", "copy-as-gif":"primary"
        }}));
        let all = keys(&result);
        assert!(!all.contains(&"raishot-edit"));
        assert!(!root(&result).contains(&"raishot-pin") && all.contains(&"raishot-pin"));
        assert!(root(&result).contains(&"copy-as-gif"));
        assert_eq!(
            all.iter().collect::<std::collections::HashSet<_>>().len(),
            all.len()
        );
        let mut config = json!({"imageMenu": {}});
        for tool in TOOLS {
            config["imageMenu"][tool.key] = json!("hidden");
        }
        let result = menu(&config);
        assert!(!root(&result).contains(&"image-tools"));
        assert!(keys(&result).contains(&"image-menu-settings"));
    }

    #[test]
    fn device_projection_keeps_offline_paired_targets_and_rejects_unpaired_or_empty_ids() {
        let result = peers(&json!([
            {"deviceId":"a","alias":"Laptop","deviceKind":"laptop","paired":true,"online":false},
            {"deviceId":"b","paired":false,"online":true},
            {"deviceId":"phone","paired":true,"online":true,"supportsManualTransfer":false},
            {"deviceId":"","paired":true},
            {"deviceId":"c","deviceKind":"future","paired":true,"online":true}
        ]));
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].id, "a");
        assert!(!result[0].online);
        assert_eq!(result[0].icon, "laptop");
        assert_eq!(result[1].name, "c");
        assert_eq!(result[1].icon, "desktop");
    }
}
