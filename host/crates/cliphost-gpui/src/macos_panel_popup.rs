//! Detached favorites panels use the same no-activate card as the history
//! list. The host's "panel" lease remains authoritative throughout.
use super::*;
use crate::menu::SelectHandler;

fn panel_groups(entries: Vec<MenuEntry>) -> Groups {
    let mut groups = Groups::new(entries);
    // A folder (or mixed selection) cannot be copied as clipboard content.
    // Keep Remove at the end so that Enter never defaults to it.
    if !groups.primary.iter().any(|action| action.key == "copy-only") {
        groups.rows.append(&mut groups.primary);
    }
    groups
}

impl ContextMenuPopup {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show_mac_panel(
        host: &HostState,
        lease: u64,
        anchor: Option<InlineAnchor>,
        snapshot: popup::Anchor,
        entries: Vec<MenuEntry>,
        count: usize,
        tokens: DesignTokens,
        dark: bool,
        on_select: SelectHandler,
        cx: &mut App,
    ) -> Option<MacMenu> {
        let display = cx
            .displays()
            .into_iter()
            .find(|d| u32::from(d.id()) == snapshot.display)?
            .id();
        let groups = panel_groups(entries);
        let keys: Vec<_> = groups.actions().map(|action| action.key).collect();
        if keys.is_empty() {
            return None;
        }
        let context = HistoryMenuContext {
            title: tr("收藏面板", "Favorites panel").into(),
            kind_label: tr("所选收藏", "Selected favorites").into(),
            icon: "star".into(),
            count,
        };
        let selected: HistorySelectHandler = Rc::new(move |active, selection, cx| {
            if active != lease {
                return;
            }
            let key = match selection {
                MenuSelection::Action(key) if keys.contains(&key) => key,
                _ => "",
            };
            on_select(active, key, cx);
        });
        Self::present_mac_cards(
            host,
            lease,
            None,
            display,
            anchor,
            snapshot,
            groups,
            context,
            Vec::new(),
            tokens,
            dark,
            selected,
            cx,
        )
    }

    #[cfg(debug_assertions)]
    pub(crate) async fn exercise_mac_panel_menu(
        host: &HostState,
        tokens: &DesignTokens,
        cx: &mut gpui::AsyncApp,
    ) {
        use crate::panel::macos_menu::item_entries;
        assert!(cliphost_core::is_headless());
        assert_eq!(std::env::var("EACLIP_MAC_WORKSPACE_VISUAL").as_deref(), Ok("1"));
        let create = |app: &mut App, has_folder| {
            let lease = crate::menu::next_lease();
            assert!(host.acquire_native_context_menu(lease, "panel"));
            let snapshot = popup::Anchor {
                work: popup::Rect(0, 0, 990, 660),
                trigger: popup::Rect(943, 616, 1, 1),
                display: u32::from(app.primary_display().unwrap().id()),
            };
            let (tx, rx) = oneshot::channel();
            let tx = RefCell::new(Some(tx));
            let select: SelectHandler = Rc::new(move |id, key, _| {
                assert_eq!(id, lease);
                let _ = tx.borrow_mut().take().unwrap().send(key);
            });
            let handle = Self::show_mac_panel(
                host, lease, None, snapshot, item_entries(3, has_folder), 3,
                tokens.clone(), false, select, app,
            ).unwrap().fixture();
            gpui::AnyWindowHandle::from(handle).update(app, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear();
            }).unwrap();
            (handle, lease, rx)
        };
        let (handle, lease, mut rx) = cx.update(|app| create(app, false)).unwrap();
        Self::exercise_card_click(
            handle, Target::Action("move"), "panel-menu-light.png", cx,
        ).await;
        assert_eq!(rx.try_recv().unwrap(), "move");
        assert!(host.release_native_context_menu(lease));
        let (handle, mixed, mut rx) = cx.update(|app| {
            Self::hide(handle, app);
            let result = create(app, true);
            result.0.update(app, |view, window, cx| {
                assert_eq!(view.history.as_ref().unwrap().active, Some(Target::Action("move")));
                assert!(view.history_key("ctrl-c", window, cx));
                assert!(!view.history.as_ref().unwrap().finished);
                assert!(view.history_key("escape", window, cx));
            }).unwrap();
            result
        }).unwrap();
        Timer::after(Duration::from_millis(30)).await;
        assert_eq!(rx.try_recv().unwrap(), "");
        assert!(host.release_native_context_menu(mixed));
        cx.update(|app| {
            Self::hide(handle, app);
            let (stale, old, mut reply) = create(app, false);
            let next = crate::menu::next_lease();
            assert!(host.acquire_native_context_menu(next, "panel"));
            assert!(!Self::handle_history_key(stale, old, "delete", app));
            assert!(reply.try_recv().is_err());
            Self::hide(stale, app);
            assert!(host.native_context_menu_is_current(next));
            assert!(host.release_native_context_menu(next));
        }).unwrap();
        println!("Shared GPUI panel menu routed a multi-selection, dismissed safely and rejected retired commands on Metal.");
        for expected in ["add-clipboard-text", "add-clipboard-media", "open-file", "reveal-file", "reveal-folder"] {
            use crate::panel::macos_menu::{shell_entries, versioned_select, PanelFinder};
            let finder = expected == "open-file" || expected.starts_with("reveal-");
            let (handle, lease, mut rx) = cx.update(|app| {
                let lease = crate::menu::next_lease();
                assert!(host.acquire_native_context_menu(lease, "panel"));
                let snapshot = popup::Anchor {
                    work: popup::Rect(0, 0, 990, 660),
                    trigger: popup::Rect(943, 616, 1, 1),
                    display: u32::from(app.primary_display().unwrap().id()),
                };
                let (tx, rx) = oneshot::channel();
                let tx = RefCell::new(Some(tx));
                let version = Rc::new(std::cell::Cell::new(41));
                let sample = version.clone();
                let select = versioned_select(
                    move |id, key, count, _| {
                        assert_eq!(id, lease);
                        let _ = tx.borrow_mut().take().unwrap().send((key, count));
                    },
                    move || Some(sample.replace(42)),
                );
                let entries = if finder {
                    let tree = serde_json::json!({"dragRevision":"fixture","items":{
                        "a":{"id":"a","kind":"File","fileCount":1,"filePaths":["/synthetic/one.pdf"],"isFolder":false}
                    }});
                    let mut entries = item_entries(1, false);
                    PanelFinder::from_tree(&tree, "p", &["a".into()], Some(1)).unwrap().offer(&mut entries);
                    entries
                } else {
                    shell_entries(false)
                };
                let handle = Self::show_mac_panel(
                    host, lease, None, snapshot, entries, usize::from(finder),
                    tokens.clone(), false, select, app,
                ).unwrap().fixture();
                gpui::AnyWindowHandle::from(handle).update(app, |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear();
                }).unwrap();
                handle.update(app, |view, window, cx| {
                    for _ in 0..10 {
                        if view.history.as_ref().unwrap().active == Some(Target::Action(expected)) {
                            break;
                        }
                        assert!(view.history_key("down", window, cx));
                    }
                    assert_eq!(view.history.as_ref().unwrap().active, Some(Target::Action(expected)));
                    assert_eq!(version.get(), 41);
                    assert!(view.history_key("enter", window, cx));
                    assert_eq!(version.replace(99), if finder { 41 } else { 42 });
                }).unwrap();
                (handle, lease, rx)
            }).unwrap();
            Timer::after(Duration::from_millis(30)).await;
            assert_eq!(rx.try_recv().unwrap(), (expected, if finder { -1 } else { 41 }));
            assert!(host.release_native_context_menu(lease));
            cx.update(|app| Self::hide(handle, app)).unwrap();
        }
        println!("Shared GPUI panel menu routed both clipboard import commands without reading the system clipboard.");
        println!("Shared GPUI panel menu routed Finder selection and folder commands without launching Finder.");
        println!("Shared GPUI panel opened the first document command without reading or replacing the clipboard.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_panel_menu_never_defaults_to_removal() {
        use crate::panel::macos_menu::item_entries;
        let mixed = panel_groups(item_entries(2, true));
        assert!(mixed.primary.is_empty());
        assert_eq!(mixed.actions().next().unwrap().key, "move");
        assert!(mixed.rows.last().unwrap().danger);
        let regular = panel_groups(item_entries(3, false));
        assert_eq!(regular.primary[0].key, "copy-only");
        assert!(regular.primary[1].danger);
    }
}
