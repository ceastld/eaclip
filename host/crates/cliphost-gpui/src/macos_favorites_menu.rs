//! Project the already-authorized favorites choices onto the same cards as history.
//! The original favorite, paste destination and file grants stay with the caller.
use super::*;
use crate::favorites::macos_favorites::{image_command, Choice};

type FavoriteReply = oneshot::Sender<Option<(usize, i64, Instant)>>;

struct FavoriteOffer {
    groups: Groups,
    // Separators count in the native response. Never derive the original
    // index from a translated label, tile position or submenu position.
    indices: BTreeMap<&'static str, usize>,
}

impl FavoriteOffer {
    fn new(items: &[Choice], labels: &[String]) -> Option<Self> {
        if labels.len() != items.len() {
            return None;
        }
        let mut groups = Groups::default();
        let mut indices = BTreeMap::new();
        let mut tools = Vec::new();
        for (index, (&(raw, _), label)) in items.iter().zip(labels).enumerate() {
            if raw.is_empty() && label.is_empty() {
                continue;
            }
            let key = match image_command(raw) {
                Some(command) => image_menu_key(command)?,
                None => raw,
            };
            if key.is_empty()
                || label.is_empty()
                || key == "image-tools"
                || indices.insert(key, index).is_some()
            {
                return None;
            }
            let mut action = MenuAction::new(key, label.clone());
            match raw {
                "copy-only" | "pin" | "edit" | "delete" => {
                    action.danger = raw == "delete";
                    action.tile = true;
                    groups.primary.push(action);
                }
                "adjust" | "inspect" | "measure" | "barcode" | "table" | "split" | "pdf" => {
                    if tools.is_empty() {
                        groups.rows.push(MenuAction::new(
                            "image-tools",
                            tr("图片工具", "Image tools"),
                        ));
                    }
                    tools.push(action);
                }
                // The return app, URL site, Finder action and OCR destination
                // must stay legible. Do not turn them into icon-only tiles.
                _ => groups.rows.push(action),
            }
        }
        if !tools.is_empty() {
            groups.submenus.insert("image-tools", tools);
        }
        (!indices.is_empty()).then_some(Self { groups, indices })
    }
}

fn choose(
    indices: &BTreeMap<&'static str, usize>,
    clipboard: [i32; 2],
    selection: MenuSelection,
    version: impl FnOnce() -> Option<i64>,
) -> Option<(usize, i64, Instant)> {
    let MenuSelection::Action(key) = selection else {
        return None;
    };
    let index = *indices.get(key)?;
    let clicked = Instant::now();
    let slot = match key {
        "add-clipboard-text" | "copy-selected" => Some(0),
        "add-clipboard-media" => Some(1),
        _ => None,
    };
    let stamp = if let Some(slot) = slot {
        if usize::try_from(clipboard[slot]).ok()? != index {
            return None;
        }
        version().unwrap_or(-1)
    } else {
        -1
    };
    Some((index, stamp, clicked))
}

impl ContextMenuPopup {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show_mac_favorites(
        host: &HostState,
        lease: u64,
        anchor: popup::ContextAnchor,
        items: &[Choice],
        labels: &[String],
        clipboard: [i32; 2],
        count: usize,
        tokens: DesignTokens,
        dark: bool,
        reply: FavoriteReply,
        cx: &mut App,
    ) -> Option<WindowHandle<Self>> {
        let snapshot = anchor.anchor();
        let display = cx
            .displays()
            .into_iter()
            .find(|d| u32::from(d.id()) == snapshot.display)?
            .id();
        Self::present_mac_favorites(
            host,
            lease,
            display,
            Some(anchor),
            snapshot,
            FavoriteOffer::new(items, labels)?,
            clipboard,
            count,
            tokens,
            dark,
            reply,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn present_mac_favorites(
        host: &HostState,
        lease: u64,
        display: DisplayId,
        anchor: Option<popup::ContextAnchor>,
        snapshot: popup::Anchor,
        offer: FavoriteOffer,
        clipboard: [i32; 2],
        count: usize,
        tokens: DesignTokens,
        dark: bool,
        reply: FavoriteReply,
        cx: &mut App,
    ) -> Option<WindowHandle<Self>> {
        let FavoriteOffer { groups, indices } = offer;
        let tx = RefCell::new(Some(reply));
        let selected: HistorySelectHandler = Rc::new(move |active, selection, _| {
            if active != lease {
                return;
            }
            if let Some(tx) = tx.borrow_mut().take() {
                let result = choose(
                    &indices,
                    clipboard,
                    selection,
                    HostState::macos_quick_version,
                );
                let _ = tx.send(result);
            }
        });
        let context = HistoryMenuContext {
            title: tr("收藏", "Favorites").to_owned(),
            kind_label: String::new(),
            icon: "star".to_owned(),
            count,
        };
        Self::present_mac_cards(
            host, lease, None, display, anchor, snapshot, groups, context, Vec::new(), tokens, dark, selected, cx,
        )
    }

    #[cfg(debug_assertions)]
    pub(super) async fn exercise_mac_favorites(
        host: &HostState,
        tokens: &DesignTokens,
        cx: &mut gpui::AsyncApp,
    ) {
        Self::exercise_mac_favorite_menu(host, tokens, false, cx).await;
        Self::exercise_mac_favorite_menu(host, tokens, true, cx).await;
    }

    #[cfg(debug_assertions)]
    async fn exercise_mac_favorite_menu(
        host: &HostState,
        tokens: &DesignTokens,
        folder: bool,
        cx: &mut gpui::AsyncApp,
    ) {
        assert!(cliphost_core::is_headless());
        let row = if folder { ("Favorites", true) } else { ("Image", false) };
        let items = crate::favorites::macos_favorites::choices(Some(row), true, false, None);
        let labels: Vec<_> = items.iter().map(|item| item.1.to_owned()).collect();
        let (tx, rx) = oneshot::channel();
        let lease = crate::menu::next_lease();
        let handle = cx
            .update(|app| {
                let display = app.primary_display().unwrap().id();
                host.request_show();
                assert!(host.acquire_native_context_menu(lease, "clipboard"));
                let snapshot = popup::Anchor {
                    work: popup::Rect(0, 0, 990, 660),
                    trigger: popup::Rect(120, 82, 1, 1),
                    display: u32::from(display),
                };
                let handle = Self::present_mac_favorites(
                    host,
                    lease,
                    display,
                    None,
                    snapshot,
                    FavoriteOffer::new(&items, &labels).unwrap(),
                    [-1, -1],
                    1,
                    tokens.clone(),
                    false,
                    tx,
                    app,
                )
                .unwrap();
                let draw = |app: &mut App| {
                    gpui::AnyWindowHandle::from(handle)
                        .update(app, |_, window, cx| {
                            window.refresh();
                            window.draw(cx).clear();
                        })
                        .unwrap();
                };
                draw(app);
                handle
                    .update(app, |view, window, cx| {
                        let history = view.history.as_ref().unwrap();
                        assert!(history.groups.primary.iter().any(|a| a.key == "edit"));
                        if folder {
                            assert_eq!(history.groups.rows[0].key, "open-panel");
                            assert!(view.history_key("ctrl-c", window, cx));
                            assert!(!view.history.as_ref().unwrap().finished);
                            view.history_pointer_focus(Target::Action("open-panel"), window, cx);
                        } else {
                            assert_eq!(history.active, Some(Target::Action("copy-only")));
                            view.history_pointer_focus(Target::Action("image-tools"), window, cx);
                            assert!(view.history_key("right", window, cx));
                        }
                    })
                    .unwrap();
                draw(app);
                handle
            })
            .unwrap();
        if folder {
            Self::exercise_card_click(
                handle, Target::Action("open-panel"), "favorites-folder-menu-light.png", cx,
            ).await;
        } else {
            Self::exercise_child_click(handle, "image-measure", "favorites-menu-light.png", cx).await;
        }
        let (index, version, _) = Self::exercise_reply(handle, lease, rx, cx, |_| {
            host.native_context_menu_is_current(lease)
        }).await.unwrap().unwrap();
        assert_eq!(items[index].0, if folder { "open-panel" } else { "measure" });
        assert_eq!(version, -1);
        assert!(host.release_native_context_menu(lease));
        if folder {
            println!("Shared GPUI favorites menu opened the folder command on Metal without touching the clipboard.");
        } else {
            println!("Shared GPUI favorites menu drew a live Metal card and preserved favorite action identity.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::favorites::macos_favorites::choices;

    fn project(items: &[Choice]) -> FavoriteOffer {
        let labels: Vec<_> = items.iter().map(|item| item.1.to_owned()).collect();
        FavoriteOffer::new(items, &labels).unwrap()
    }

    #[test]
    fn macos_finder_favorites_menu_opens_the_first_member_by_original_index() {
        use crate::favorites::macos_favorites::FinderChoices;
        for full in [true, false] {
            for (kind, files, open) in [
                ("File", vec!["/Users/user/工作/a,b.pdf"], true),
                ("File", vec!["/work/a.txt", "/work/b.jpg"], true),
                ("File", vec!["/work/a.command", "/work/b.txt"], false),
                ("File", vec!["/work/a.txt", "/work/a.txt"], false),
                ("File", vec!["/work/secret.txt"], false),
                ("Directory", vec!["/work/folder"], false),
                ("Directory", vec!["/a", "/b"], true),
                ("Image", vec![], false),
            ] {
                let mut items = choices(Some((kind, false)), full, false, None);
                let choice = FinderChoices::new(kind, false, files.len() as i32, files.len(), Some(2))
                    .unwrap().with_paths(files.iter().copied());
                FinderChoices::project(&mut items, Some(choice));
                let FavoriteOffer { groups, indices } = project(&items);
                let picked = choose(&indices, [-1; 2], MenuSelection::Action("open-file"), || {
                    panic!("opening a document must not access the clipboard")
                });
                assert_eq!(picked.is_some(), open, "{kind} {files:?}");
                if let Some((index, version, _)) = picked {
                    assert_eq!(version, -1);
                    assert_eq!(items[index].0, "open-file");
                    assert!(groups.actions().any(|action| action.key == "open-file"
                        && !action.label.contains(files[0])));
                }
                assert!(indices.contains_key("reveal-file"));
            }
        }
    }

    #[test]
    fn macos_finder_favorites_menu_matches_sidebar_card_and_native_indices() {
        use crate::favorites::macos_favorites::FinderChoices;
        for full in [true, false] {
            for (kind, count, epoch, expected) in [
                ("File", 1, Some(12), 2),
                ("Directory", 1, Some(12), 2),
                ("Image", 0, Some(12), 2),
                ("File", 2, Some(12), 1),
                ("Directory", 128, Some(12), 1),
                ("File", 0, Some(12), 0),
                ("File", 129, Some(12), 0),
                ("Image", 0, None, 0),
                ("File", 1, None, 0),
                ("Link", 1, Some(12), 0),
            ] {
                let mut items = choices(Some((kind, false)), full, false, None);
                let offer = FinderChoices::new(kind, false, count, count as usize, epoch);
                FinderChoices::project(&mut items, offer);
                let FavoriteOffer { groups, indices } = project(&items);
                assert!(!indices.contains_key("open-file"));
                for (i, key) in ["reveal-file", "reveal-folder"].into_iter().enumerate() {
                    let chosen = choose(&indices, [-1; 2], MenuSelection::Action(key), || {
                        panic!("Finder must never sample the clipboard")
                    });
                    assert_eq!(chosen.is_some(), i < expected);
                    if let Some((index, stamp, _)) = chosen {
                        assert_eq!(items[index].0, key);
                        assert_eq!(stamp, -1);
                        assert_eq!(offer.unwrap().folder_for(key), (i == 1).then_some(kind));
                        assert!(groups.actions().any(|action| action.key == key && action.label == items[index].1));
                    }
                }
            }
        }
        assert!(FinderChoices::new("File", false, 2, 1, Some(3)).is_none());
        assert!(FinderChoices::new("Directory", true, 1, 1, Some(3)).is_none());
    }

    #[test]
    fn macos_favorites_menu_preserves_authorized_actions_and_original_indices() {
        for row in [
            Some(("Image", false)),
            Some(("Text", false)),
            Some(("File", false)),
            Some(("Directory", false)),
            Some(("Folder", true)),
            None,
        ] {
            for full_page in [true, false] {
                let items = choices(row, full_page, true, None);
                if items.is_empty() {
                    assert!(FavoriteOffer::new(&items, &[]).is_none());
                    continue;
                }
                let FavoriteOffer { groups, indices } = project(&items);
                assert_eq!(
                    indices.len(),
                    items.iter().filter(|i| !i.0.is_empty()).count()
                );
                let mut mapped = Vec::new();
                for action in groups.actions().chain(groups.submenus.values().flatten()) {
                    if action.key == "image-tools" {
                        assert!(!indices.contains_key(action.key));
                        continue;
                    }
                    let (index, version, _) =
                        choose(&indices, [0, 1], MenuSelection::Action(action.key), || {
                            Some(81)
                        })
                        .unwrap();
                    assert_eq!(action.label, items[index].1);
                    assert_eq!(action.danger, items[index].0 == "delete");
                    assert_eq!(
                        version,
                        if items[index].0.starts_with("add-clipboard-") {
                            81
                        } else {
                            -1
                        }
                    );
                    assert!(!mapped.contains(&index));
                    mapped.push(index);
                }
                assert_eq!(mapped.len(), indices.len());
                if row.is_some_and(|(_, folder)| folder) {
                    assert_eq!(groups.primary[0].key, "edit");
                    assert!(!indices.contains_key("copy-only"));
                    assert_eq!(groups.rows[0].key, "open-panel");
                    let (index, version, _) = choose(
                        &indices, [-1, -1], MenuSelection::Action("open-panel"),
                        || panic!("opening a folder cannot read the clipboard"),
                    ).unwrap();
                    assert_eq!(items[index].0, "open-panel");
                    assert_eq!(version, -1);
                } else {
                    assert!(!indices.contains_key("open-panel"));
                }
            }
        }
        let mut items = choices(Some(("Image", false)), false, false, None);
        items.retain(|(key, _)| image_command(key).is_none());
        let offer = project(&items);
        assert!(offer.groups.submenus.is_empty());
        assert!(!offer.indices.contains_key("raishot-pin"));
        assert!(!offer.indices.contains_key("image-view"));
    }

    #[test]
    fn macos_favorites_menu_batch_copy_requires_the_displayed_version_slot() {
        let offer = project(&[("copy-selected", "Copy"), ("move-selected", "Move")]);
        let copy = || MenuSelection::Action("copy-selected");
        let never_read = || -> Option<i64> { panic!("Unexpected pasteboard access") };
        assert!(choose(&offer.indices, [-1, -1], copy(), never_read).is_none());
        assert_eq!(choose(&offer.indices, [0, -1], copy(), || Some(28))
            .map(|(i, v, _)| (i, v)), Some((0, 28)));
        assert_eq!(choose(&offer.indices, [0, -1], MenuSelection::Action("move-selected"), never_read)
            .map(|(i, v, _)| (i, v)), Some((1, -1)));
        assert!(choose(&offer.indices, [0, -1], MenuSelection::Action("delete"), never_read).is_none());
    }

    #[test]
    fn macos_favorites_menu_clipboard_version_requires_exact_add_slot() {
        let items = [
            ("add-text", "Add"),
            ("", ""),
            ("add-clipboard-media", "Save"),
            ("add-clipboard-text", "Save"),
        ];
        let offer = project(&items);
        let choose_key = |key| {
            choose(&offer.indices, [3, 2], MenuSelection::Action(key), || {
                Some(217)
            })
            .map(|(index, version, _)| (index, version))
        };
        assert_eq!(choose_key("add-clipboard-text"), Some((3, 217)));
        assert_eq!(choose_key("add-clipboard-media"), Some((2, 217)));
        let never_read = || -> Option<i64> { panic!("Unexpected pasteboard access") };
        for slot in [[-1, -1], [2, 3]] {
            assert!(choose(
                &offer.indices,
                slot,
                MenuSelection::Action("add-clipboard-text"),
                never_read
            )
            .is_none());
            assert!(choose(
                &offer.indices,
                slot,
                MenuSelection::Action("add-clipboard-media"),
                never_read
            )
            .is_none());
        }
        assert!(choose(&offer.indices, [3, 2], MenuSelection::Dismiss, never_read).is_none());
        assert!(choose(
            &offer.indices,
            [3, 2],
            MenuSelection::Action("delete"),
            never_read
        )
        .is_none());
        assert_eq!(
            choose(
                &offer.indices,
                [0, 1],
                MenuSelection::Action("add-text"),
                never_read
            )
            .unwrap()
            .1,
            -1
        );
    }

    #[test]
    fn macos_favorites_menu_return_destination_and_site_remain_visible() {
        let items = [
            ("copy-only", "Copy"),
            ("paste-to", "Paste to"),
            ("paste-plain-to", "Paste plain text to"),
            ("open-url", "Open URL"),
        ];
        let labels = [
            "Copy",
            "Paste to Notes  ⌘↩",
            "Paste plain text to Notes  ⇧⌘↩",
            "Open URL  example.org",
        ]
        .map(str::to_owned);
        let offer = FavoriteOffer::new(&items, &labels).unwrap();
        let rows = offer
            .groups
            .rows
            .iter()
            .map(|row| row.label.clone())
            .collect::<Vec<_>>();
        assert_eq!(rows.as_slice(), &labels[1..]);
        assert!(FavoriteOffer::new(&items, &labels[1..]).is_none());
        assert!(FavoriteOffer::new(&[items[1], items[1]], &labels[1..3]).is_none());
    }
}
