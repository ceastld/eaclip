//! The gallery owns the selected media and the actual operations. Only a
//! localized command list and an index into that list cross this boundary.
use super::*;
use std::sync::Weak;

type GalleryReply = oneshot::Sender<Option<usize>>;

struct GalleryOffer {
    groups: Groups,
    context: HistoryMenuContext,
    indices: BTreeMap<&'static str, usize>,
}

impl GalleryOffer {
    fn new(cards: Vec<Option<MenuAction>>, count: usize) -> Option<Self> {
        if !(1..=128).contains(&count) {
            return None;
        }
        let media = cards
            .iter()
            .flatten()
            .any(|action| matches!(action.key, "image-view" | "preview-video"));
        let pins = cards
            .iter()
            .flatten()
            .any(|action| action.key == "raishot-pin");
        let mut groups = Groups::default();
        let mut indices = BTreeMap::new();
        let mut tools = Vec::new();
        for (index, action) in cards.into_iter().enumerate() {
            let Some(mut action) = action else { continue };
            if action.key.is_empty()
                || action.label.is_empty()
                || matches!(action.key, "image-tools" | "lan-share" | "delete")
                || indices.insert(action.key, index).is_some()
            {
                return None;
            }
            match action.key {
                "image-adjust" | "image-measure" | "image-compare" | "image-collage"
                | "gallery-gif" | "image-pdf" | "image-batch" | "image-split" => {
                    tools.push(action);
                }
                // A single image's supplemental "choose more" commands stay
                // visible at the root, distinct from tools ready to run.
                "image-view" | "preview-video" | "copy-only" | "raishot-pin" | "raishot-edit"
                    if media =>
                {
                    action.tile = true;
                    groups.primary.push(action);
                }
                "reveal-folder" | "raishot-pin" if count > 1 && pins => {
                    action.tile = true;
                    groups.primary.push(action);
                }
                _ => groups.rows.push(action),
            }
        }
        if indices.is_empty() {
            return None;
        }
        if !tools.is_empty() {
            groups.rows.push(MenuAction::new(
                "image-tools",
                tr("图片工具", "Image tools"),
            ));
            groups.submenus.insert("image-tools", tools);
        }
        let context = HistoryMenuContext {
            title: tr("截图与贴图", "Captures and pins").to_owned(),
            kind_label: tr("按选择顺序", "In selection order").to_owned(),
            icon: "image".into(),
            count,
        };
        Some(Self {
            groups,
            context,
            indices,
        })
    }
}

impl ContextMenuPopup {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show_mac_gallery(
        host: &HostState,
        lease: u64,
        window_owner: Option<Weak<()>>,
        anchor: popup::ContextAnchor,
        cards: Vec<Option<MenuAction>>,
        count: usize,
        tokens: DesignTokens,
        dark: bool,
        reply: GalleryReply,
        cx: &mut App,
    ) -> Option<WindowHandle<Self>> {
        let snapshot = anchor.anchor();
        Self::present_mac_gallery(
            host,
            lease,
            window_owner,
            Some(anchor),
            snapshot,
            GalleryOffer::new(cards, count)?,
            tokens,
            dark,
            reply,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn present_mac_gallery(
        host: &HostState,
        lease: u64,
        window_owner: Option<Weak<()>>,
        anchor: Option<popup::ContextAnchor>,
        snapshot: popup::Anchor,
        offer: GalleryOffer,
        tokens: DesignTokens,
        dark: bool,
        reply: GalleryReply,
        cx: &mut App,
    ) -> Option<WindowHandle<Self>> {
        let display = cx
            .displays()
            .into_iter()
            .find(|d| u32::from(d.id()) == snapshot.display)?
            .id();
        let GalleryOffer {
            groups,
            context,
            indices,
        } = offer;
        let tx = RefCell::new(Some(reply));
        let selected: HistorySelectHandler = Rc::new(move |active, selection, _| {
            if active != lease {
                return;
            }
            if let Some(tx) = tx.borrow_mut().take() {
                let picked = match selection {
                    MenuSelection::Action(key) => indices.get(key).copied(),
                    _ => None,
                };
                let _ = tx.send(picked);
            }
        });
        Self::present_mac_cards(
            host,
            lease,
            window_owner,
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

    /// Use real gallery commands from synthetic rows. Stop before dispatching any media operation.
    #[cfg(debug_assertions)]
    pub(super) async fn exercise_mac_gallery(
        host: &HostState,
        tokens: &DesignTokens,
        cx: &mut gpui::AsyncApp,
    ) {
        use std::sync::Arc;
        assert!(cliphost_core::is_headless());
        assert_eq!(
            std::env::var("EACLIP_MAC_WORKSPACE_VISUAL").as_deref(),
            Ok("1")
        );
        let make = |app: &mut App, lease, window_owner| {
            let (cards, expected) = Self::gallery_menu_fixture();
            let offer = GalleryOffer::new(cards, 2).unwrap();
            assert_eq!(offer.indices["gallery-gif"], expected);
            assert!(!offer.indices.contains_key("copy-only"));
            let snapshot = popup::Anchor {
                work: popup::Rect(0, 0, 990, 660),
                trigger: popup::Rect(820, 400, 1, 1),
                display: u32::from(app.primary_display().unwrap().id()),
            };
            let (tx, rx) = oneshot::channel();
            let handle = Self::present_mac_gallery(
                host,
                lease,
                window_owner,
                None,
                snapshot,
                offer,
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
                    assert!(view.history_current());
                    assert!(view.history_key("ctrl-c", window, cx));
                    assert!(!view.history.as_ref().unwrap().finished);
                    view.history_pointer_focus(Target::Action("image-tools"), window, cx);
                    assert!(view.history_key("right", window, cx));
                })
                .unwrap();
            draw(app);
            (handle, rx, expected)
        };
        let lease = crate::menu::next_lease();
        let (handle, rx, expected) = cx
            .update(|app| {
                host.request_show();
                assert!(host.acquire_native_context_menu(lease, "clipboard"));
                make(app, lease, None)
            })
            .unwrap();
        Self::exercise_child_click(handle, "gallery-gif", "gallery-menu-light.png", cx).await;
        let picked = Self::exercise_reply(handle, lease, rx, cx, |_| {
            host.native_context_menu_is_current(lease)
        }).await;
        assert_eq!(picked, Some(Some(expected)));
        let settings = Arc::new(());
        let local = crate::menu::next_lease();
        let (local_handle, local_reply, local_expected) = cx
            .update(|app| {
                let result = make(app, local, Some(Arc::downgrade(&settings)));
                result
                    .0
                    .update(app, |view, window, cx| {
                        assert!(view.host.is_none());
                        view.history_pointer_focus(Target::Child("gallery-gif"), window, cx);
                        assert!(view.history_key("enter", window, cx));
                    })
                    .unwrap();
                result
            })
            .unwrap();
        let valid = Arc::downgrade(&settings);
        let answer = Self::exercise_reply(local_handle, local, local_reply, cx, |_| valid.upgrade().is_some()).await;
        assert_eq!(answer, Some(Some(local_expected)));
        drop(settings);
        cx.update(|app| {
            // A separate settings window cannot consume or retire this lease.
            let owner = Arc::new(());
            let local = crate::menu::next_lease();
            let (handle, mut rx, _) = make(app, local, Some(Arc::downgrade(&owner)));
            assert!(!Self::handle_history_key(handle, lease, "enter", app));
            assert!(Self::handle_history_key(handle, local, "escape", app));
            assert!(rx.try_recv().is_err());
            drop(owner);
            assert!(!Self::handle_history_key(handle, local, "enter", app));
            assert!(rx.try_recv().is_err());
            Self::hide(handle, app);
            assert!(host.native_context_menu_is_current(lease));
            assert!(host.release_native_context_menu(lease));
        })
        .unwrap();
        println!("Shared GPUI gallery menu routed an ordered tool, preserved its independent settings scope and rejected stale clicks on Metal.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_gallery_popup_preserves_indices_across_tiles_separators_and_submenus() {
        let offer = GalleryOffer::new(
            vec![
                Some(MenuAction::new("image-view", "Preview")),
                Some(MenuAction::new("copy-only", "Copy")),
                Some(MenuAction::new("favorite", "Star")),
                None,
                Some(MenuAction::new("image-measure", "Inspect")),
                None,
                Some(MenuAction::new(
                    "gallery-pick-compare",
                    "Choose another image",
                )),
            ],
            1,
        )
        .unwrap();
        assert_eq!(offer.groups.primary.len(), 2);
        assert_eq!(offer.groups.submenus["image-tools"][0].key, "image-measure");
        assert_eq!(offer.indices["image-measure"], 4);
        assert_eq!(offer.indices["gallery-pick-compare"], 6);
        assert!(offer
            .groups
            .rows
            .iter()
            .any(|a| a.key == "gallery-pick-compare"));
        assert!(!offer.indices.contains_key("image-tools"));
        let copy = Some(MenuAction::new("copy-only", "Copy"));
        assert!(GalleryOffer::new(vec![copy.clone(), copy.clone()], 1).is_none());
        assert!(GalleryOffer::new(vec![copy], 129).is_none());
        assert!(GalleryOffer::new(vec![None], 1).is_none());
    }
}
