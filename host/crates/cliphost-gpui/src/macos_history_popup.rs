//! Command adapter for the shared GPUI history menu. The native history
//! task still owns the clipboard snapshot, paste target and file permissions.
use super::*;
use crate::platform::popup;
use gpui::DisplayId;
use rustshot::macos_pin::{menu_site, HistoryMenuSummary, ItemAction};
use tokio::sync::oneshot;

#[path = "macos_favorites_menu.rs"]
mod favorites;

pub(crate) fn image_menu_key(action: ItemAction) -> Option<&'static str> {
    use ItemAction::*;
    Some(match action {
        Pin | PinImages => "raishot-pin",
        Annotate => "raishot-edit",
        Adjust => "image-adjust",
        Compare => "image-compare",
        Compose => "image-collage",
        Recognize => "raishot-ocr",
        Inspect => "image-view",
        Measure => "image-measure",
        Barcode => "image-barcode",
        Table => "image-table",
        SplitImage => "image-split",
        CopyGif => "copy-as-gif",
        ExportPdf => "image-pdf",
        ExportBatch => "image-batch",
        _ => return None,
    })
}

struct Offer {
    entries: Vec<MenuEntry>,
    choices: BTreeMap<&'static str, ItemAction>,
    context: HistoryMenuContext,
}

fn command(
    action: ItemAction,
    target: Option<&str>,
    site: Option<&str>,
    summary: HistoryMenuSummary,
) -> Option<MenuAction> {
    use cliphost_core::trf;
    use ItemAction::*;
    let subset = summary.texts > 0 && summary.texts < summary.count;
    let (key, label) = match action {
        Copy => ("copy-only", tr("复制", "Copy")),
        CopyPlain if subset => {
            return Some(MenuAction::new(
                "copy-plain",
                trf!("仅复制文字（{} 项）", "Copy text only ({})", summary.texts),
            ))
        }
        CopyPlain => ("copy-plain", tr("复制为纯文本", "Copy plain text")),
        CopyReversed => ("copy-reverse", tr("逆序复制", "Copy reversed")),
        PasteQueue => ("fifo-paste", tr("连续粘贴…", "Paste queue…")),
        // Keep the destination visible. The Windows paste icon alone cannot
        // convey the application bound to a one-shot Mac return offer.
        PasteTo => {
            return Some(MenuAction::new(
                "paste-to",
                trf!("粘贴到 {}", "Paste to {}", target?),
            ))
        }
        PastePlainTo if subset => {
            return Some(MenuAction::new(
                "paste-plain-to",
                trf!(
                    "仅粘贴文字（{} 项）到 {}",
                    "Paste text only ({}) to {}",
                    summary.texts,
                    target?
                ),
            ))
        }
        PastePlainTo => {
            return Some(MenuAction::new(
                "paste-plain-to",
                trf!("粘贴纯文本到 {}", "Paste plain text to {}", target?),
            ))
        }
        PasteReversedTo => {
            return Some(MenuAction::new(
                "reverse-to",
                trf!("逆序粘贴到 {}", "Paste reversed to {}", target?),
            ))
        }
        OpenUrl => {
            return Some(MenuAction::new(
                "open-url",
                trf!("打开网址  {}", "Open URL  {}", menu_site(site)?),
            ))
        }
        TextTools => ("text-tools", tr("文本操作…", "Text actions…")),
        Favorite => ("favorite", tr("收藏到总目录", "Save to Favorites")),
        FavoriteTo => ("favorite-to", tr("选择收藏夹…", "Save to folder…")),
        MoveToTop => ("pin-toggle", tr("置顶", "Pin")),
        Unpin => ("pin-toggle", tr("取消置顶", "Unpin")),
        ToggleTop => ("pin-toggle", tr("切换置顶", "Toggle pin")),
        Delete => ("delete", tr("删除", "Delete")),
        Edit => ("edit", tr("编辑内容…", "Edit content…")),
        SplitLines => ("split-lines", tr("按行拆分", "Split by line")),
        SplitFiles => ("split-files", tr("按文件拆分", "Split by file")),
        // The shared two-column grid already has a separate "First" badge.
        Reveal if summary.count > 1 => ("reveal-file", tr("定位文件", "Reveal")),
        RevealFolder if summary.count > 1 => ("reveal-folder", tr("打开目录", "Folder")),
        Reveal => ("reveal-file", tr("在 Finder 中显示", "Show in Finder")),
        RevealFolder => ("reveal-folder", tr("打开所在文件夹", "Open folder")),
        PreviewFiles => (
            "preview-files",
            tr("选择文件预览…", "Choose file to preview…"),
        ),
        PreviewText => ("preview-text", tr("预览文本文件…", "Preview text file…")),
        PreviewImage => ("preview-image", tr("查看图片…", "View image…")),
        PreviewVideo => ("preview-video", tr("预览视频…", "Preview video…")),
        SaveImageToHistory => (
            "save-history-image",
            tr("将图片副本保存到历史…", "Save image copy to history…"),
        ),
        // LAN on Mac always asks for an explicit recipient. Do not dispatch
        // the Windows split button's broadcast command.
        SendToDevice => ("send-to-device", tr("发送到设备…", "Send to device…")),
        ExportFavorites => (
            "export-favorites",
            tr("导出为收藏文件…", "Export as favorites file…"),
        ),
        ImageMenuSettings => (
            "image-menu-settings",
            tr("自定义图片菜单…", "Customize image menu…"),
        ),
        Pin | PinImages | Annotate | Adjust | Compare | Compose | Recognize | Inspect | Measure
        | Barcode | Table | SplitImage | CopyGif | ExportPdf | ExportBatch => {
            let key = image_menu_key(action)?;
            let label = match action {
                PinImages => tr("分别贴到屏幕", "Pin images to screen"),
                Compose => tr("拼图与 GIF…", "Combine images or create GIF…"),
                _ => cliphost_core::image_menu::TOOLS
                    .iter()
                    .find(|tool| tool.key == key)?
                    .label
                    .get(),
            };
            (key, label)
        }
    };
    let mut entry = MenuAction::new(key, label);
    entry.danger = action == Delete;
    Some(entry)
}

impl Offer {
    fn new(
        actions: &[ItemAction],
        secondary: &[ItemAction],
        target: Option<&str>,
        site: Option<&str>,
        summary: HistoryMenuSummary,
    ) -> Option<Self> {
        if summary.count == 0 {
            return None;
        }
        let target = target.filter(|s| !s.trim().is_empty() && !s.chars().any(char::is_control));
        let mut entries = Vec::new();
        let mut choices = BTreeMap::new();
        let mut tools = Vec::new();
        let mut extra = Vec::new();
        for &action in actions {
            let Some(entry) = command(action, target, site, summary) else {
                continue;
            };
            if choices.insert(entry.key, action).is_some() {
                return None;
            }
            if secondary.contains(&action) {
                tools.push(entry);
            } else if matches!(
                action,
                ItemAction::ExportFavorites | ItemAction::SendToDevice
            ) || (summary.images > 0 && action == ItemAction::Edit)
            {
                extra.push(entry);
            } else {
                entries.push(MenuEntry::Action(entry));
            }
        }
        if choices.is_empty() {
            return None;
        }
        if !tools.is_empty() {
            entries.push(MenuAction::submenu(
                "image-tools",
                tr("图片工具", "Image tools"),
                tools,
            ));
        }
        if !extra.is_empty() {
            entries.push(MenuAction::submenu(
                "more-actions",
                tr("更多操作", "More actions"),
                extra,
            ));
        }
        let count = summary.count;
        let icon = if count == summary.images {
            "image"
        } else if count == summary.files {
            "file"
        } else if count == summary.texts {
            "text"
        } else {
            "list"
        };
        let title = if summary.images + summary.files + summary.texts == count {
            cliphost_core::trf!(
                "文字 {} · 图片 {} · 文件 {}",
                "Text {} · Images {} · Files {}",
                summary.texts,
                summary.images,
                summary.files
            )
        } else {
            tr("剪贴板历史", "Clipboard history").to_owned()
        };
        let context = HistoryMenuContext {
            title,
            icon: icon.into(),
            count,
            kind_label: cliphost_core::trf!("已选 {} 项", "{} selected", count),
        };
        Some(Self {
            entries,
            choices,
            context,
        })
    }
}

type Reply = oneshot::Sender<(Option<ItemAction>, Instant)>;

fn command_groups() -> Groups {
    let mut groups = Groups::default();
    let mut global = false;
    for (key, label) in crate::menu::history_commands() {
        if key.is_empty() {
            global = true;
            continue;
        }
        let mut action = MenuAction::new(key, label);
        action.danger = key == "clear-history";
        if global {
            groups.rows.push(action);
        } else {
            // The two compact commands share the same row as history's
            // secondary actions. The destructive group has full-width labels.
            groups.paste.push(action);
        }
    }
    groups
}

fn command_choice(selection: MenuSelection) -> Option<&'static str> {
    let MenuSelection::Action(key) = selection else { return None };
    (!key.is_empty() && crate::menu::history_commands().iter().any(|(k, _)| *k == key))
        .then_some(key)
}

impl ContextMenuPopup {
    pub(crate) fn show_mac_history_commands(
        host: &HostState,
        lease: u64,
        anchor: popup::ContextAnchor,
        tokens: DesignTokens,
        dark: bool,
        reply: oneshot::Sender<Option<&'static str>>,
        cx: &mut App,
    ) -> Option<WindowHandle<Self>> {
        let snapshot = anchor.anchor();
        Self::present_mac_commands(host, lease, Some(anchor), snapshot, tokens, dark, reply, cx)
    }

    #[allow(clippy::too_many_arguments)]
    fn present_mac_commands(
        host: &HostState,
        lease: u64,
        anchor: Option<popup::ContextAnchor>,
        snapshot: popup::Anchor,
        tokens: DesignTokens,
        dark: bool,
        reply: oneshot::Sender<Option<&'static str>>,
        cx: &mut App,
    ) -> Option<WindowHandle<Self>> {
        let display = cx.displays().into_iter()
            .find(|d| u32::from(d.id()) == snapshot.display)?.id();
        let tx = RefCell::new(Some(reply));
        let handler: HistorySelectHandler = Rc::new(move |current, selection, _| {
            if current == lease {
                if let Some(tx) = tx.borrow_mut().take() {
                    let _ = tx.send(command_choice(selection));
                }
            }
        });
        let context = HistoryMenuContext {
            title: tr("剪贴板历史", "Clipboard history").to_owned(),
            kind_label: String::new(),
            icon: "list".to_owned(),
            count: 0,
        };
        Self::present_mac_cards(
            host, lease, display, anchor, snapshot, command_groups(), context, tokens,
            dark, handler, cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show_mac_history(
        host: &HostState,
        lease: u64,
        anchor: popup::ContextAnchor,
        actions: &[ItemAction],
        submenu: &[ItemAction],
        target: Option<&str>,
        site: Option<&str>,
        summary: HistoryMenuSummary,
        tokens: DesignTokens,
        dark: bool,
        reply: Reply,
        cx: &mut App,
    ) -> Option<WindowHandle<Self>> {
        let snapshot = anchor.anchor();
        let display = cx
            .displays()
            .into_iter()
            .find(|d| u32::from(d.id()) == snapshot.display)?
            .id();
        let offer = Offer::new(actions, submenu, target, site, summary)?;
        Self::present_mac_history(
            host,
            lease,
            display,
            Some(anchor),
            snapshot,
            offer,
            tokens,
            dark,
            reply,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn present_mac_history(
        host: &HostState,
        lease: u64,
        display: DisplayId,
        anchor: Option<popup::ContextAnchor>,
        snapshot: popup::Anchor,
        offer: Offer,
        tokens: DesignTokens,
        dark: bool,
        reply: Reply,
        cx: &mut App,
    ) -> Option<WindowHandle<Self>> {
        let Offer {
            entries,
            choices,
            context,
        } = offer;
        let groups = Groups::new(entries);
        let tx = RefCell::new(Some(reply));
        let selected: HistorySelectHandler = Rc::new(move |current, selection, _| {
            if current != lease {
                return;
            }
            let choice = match selection {
                MenuSelection::Action(key) => choices.get(key).copied(),
                MenuSelection::Dismiss | MenuSelection::LanDevice(_) => None,
            };
            if let Some(tx) = tx.borrow_mut().take() {
                let _ = tx.send((choice, Instant::now()));
            }
        });
        Self::present_mac_cards(
            host, lease, display, anchor, snapshot, groups, context, tokens, dark, selected, cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn present_mac_cards(
        host: &HostState,
        lease: u64,
        display: DisplayId,
        anchor: Option<popup::ContextAnchor>,
        snapshot: popup::Anchor,
        groups: Groups,
        context: HistoryMenuContext,
        tokens: DesignTokens,
        dark: bool,
        selected: HistorySelectHandler,
        cx: &mut App,
    ) -> Option<WindowHandle<Self>> {
        if !host.native_context_menu_is_current(lease) {
            return None;
        }
        let layout = Layout::place(
            (snapshot.trigger.0, snapshot.trigger.1),
            snapshot.work.tuple(),
            1.,
            groups.height(model::ROOT_WIDTH, context.count > 1),
            groups.max_child_height(0),
        );
        let mut handle = None;
        if Self::show_history_layout(
            &mut handle,
            host,
            HistoryOwner::Attached(display, anchor),
            lease,
            groups,
            context,
            Vec::new(),
            layout,
            tokens,
            dark,
            selected,
            cx,
        )
        .is_err()
        {
            if let Some(handle) = handle {
                Self::hide(handle, cx);
            }
            return None;
        }
        handle
    }
}

#[cfg(debug_assertions)]
impl ContextMenuPopup {
    /// Draw the production menu and select a real card in an isolated Metal window.
    #[doc(hidden)]
    pub async fn exercise_mac_history(
        host: &HostState,
        tokens: &DesignTokens,
        cx: &mut gpui::AsyncApp,
    ) {
        use gpui::AnyWindowHandle;
        use ItemAction::*;
        assert!(cliphost_core::is_headless());
        assert_eq!(
            std::env::var("EACLIP_MAC_WORKSPACE_VISUAL").as_deref(),
            Ok("1")
        );
        let create = |app: &mut App| {
            let display = app.primary_display().unwrap().id();
            host.request_show();
            let lease = crate::menu::next_lease();
            assert!(host.acquire_native_context_menu(lease, "clipboard"));
            let offer = Offer::new(
                &[
                    Copy,
                    CopyReversed,
                    PasteQueue,
                    Favorite,
                    FavoriteTo,
                    MoveToTop,
                    PinImages,
                    Compose,
                    Compare,
                    ExportPdf,
                    ExportBatch,
                    ImageMenuSettings,
                    Reveal,
                    RevealFolder,
                    SendToDevice,
                    ExportFavorites,
                    Delete,
                ],
                &[ExportPdf, ExportBatch, ImageMenuSettings],
                None,
                None,
                HistoryMenuSummary {
                    count: 2,
                    images: 2,
                    ..Default::default()
                },
            )
            .unwrap();
            let snap = popup::Anchor {
                work: popup::Rect(0, 0, 990, 660),
                trigger: popup::Rect(120, 82, 1, 1),
                display: u32::from(display),
            };
            let (tx, rx) = oneshot::channel();
            let handle = Self::present_mac_history(
                host,
                lease,
                display,
                None,
                snap,
                offer,
                tokens.clone(),
                false,
                tx,
                app,
            )
            .unwrap();
            (handle, lease, rx)
        };
        let (handle, lease, mut rx) = cx.update(&create).unwrap();
        let draw = |app: &mut App| {
            AnyWindowHandle::from(handle)
                .update(app, |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear();
                })
                .unwrap();
        };
        cx.update(|app| {
            draw(app);
            handle
                .update(app, |view, window, cx| {
                    let history = view.history.as_ref().unwrap();
                    assert_eq!(history.layout.scale, 1.);
                    assert_eq!(history.context.count, 2);
                    assert_eq!(history.active, Some(Target::Action("copy-only")));
                    assert!(view.history_key("down", window, cx));
                    assert_eq!(
                        view.history.as_ref().unwrap().active,
                        Some(Target::Action("raishot-pin"))
                    );
                    view.history_pointer_focus(Target::Action("image-tools"), window, cx);
                    assert!(view.history_key("right", window, cx));
                    assert!(view.history_key("escape", window, cx));
                    assert!(!view.history.as_ref().unwrap().finished);
                    assert!(view.history_key("right", window, cx));
                })
                .unwrap();
            draw(app);
        })
        .unwrap();
        Self::exercise_child_click(handle, "image-pdf", "history-menu-light.png", cx).await;
        assert_eq!(rx.try_recv().unwrap().0, Some(ExportPdf));
        assert!(host.release_native_context_menu(lease));
        cx.update(|app| {
            Self::hide(handle, app);
            let (handle, lease, mut rx) = create(app);
            assert!(host.release_native_context_menu(lease));
            assert!(!Self::handle_history_key(handle, lease, "delete", app));
            assert!(rx.try_recv().is_err());
            Self::hide(handle, app);
        })
        .unwrap();
        println!("Shared GPUI history menu drew both cards, routed an image command and rejected a retired lease on Metal.");
        Self::exercise_mac_favorites(host, tokens, cx).await;
        Self::exercise_mac_commands(host, tokens, cx).await;
    }

    async fn exercise_mac_commands(
        host: &HostState,
        tokens: &DesignTokens,
        cx: &mut gpui::AsyncApp,
    ) {
        assert!(cliphost_core::is_headless());
        let create = |app: &mut App| {
            host.request_show();
            let lease = crate::menu::next_lease();
            assert!(host.acquire_native_context_menu(lease, "clipboard"));
            let (tx, rx) = oneshot::channel();
            let snapshot = popup::Anchor {
                work: popup::Rect(0, 0, 990, 660),
                trigger: popup::Rect(815, 621, 1, 1),
                display: u32::from(app.primary_display().unwrap().id()),
            };
            let handle = Self::present_mac_commands(
                host, lease, None, snapshot, tokens.clone(), false, tx, app,
            ).unwrap();
            gpui::AnyWindowHandle::from(handle).update(app, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear();
            }).unwrap();
            (handle, lease, rx)
        };
        let (handle, lease, mut rx) = cx.update(&create).unwrap();
        cx.update(|app| {
            handle.update(app, |view, window, cx| {
                let history = view.history.as_ref().unwrap();
                assert_eq!(history.active, Some(Target::Action("scroll-top")));
                assert!(view.history_key("delete", window, cx));
                assert!(!view.history.as_ref().unwrap().finished);
                assert!(view.history_key("down", window, cx));
                assert_eq!(view.history.as_ref().unwrap().active, Some(Target::Action("add-text")));
            }).unwrap();
        }).unwrap();
        Self::exercise_card_click(
            handle, Target::Action("add-text"), "history-commands-light.png", cx,
        ).await;
        assert_eq!(rx.try_recv().unwrap(), Some("add-text"));
        assert!(host.release_native_context_menu(lease));
        cx.update(|app| {
            Self::hide(handle, app);
            let (handle, lease, mut rx) = create(app);
            assert!(host.release_native_context_menu(lease));
            assert!(!Self::handle_history_key(handle, lease, "enter", app));
            assert!(rx.try_recv().is_err());
            Self::hide(handle, app);
        }).unwrap();
        println!("Shared GPUI history commands rendered and ignored a retired command on Metal.");
    }

    async fn exercise_child_click(
        handle: WindowHandle<Self>,
        key: &'static str,
        filename: &'static str,
        cx: &mut gpui::AsyncApp,
    ) {
        Self::exercise_card_click(handle, Target::Child(key), filename, cx).await;
    }

    async fn exercise_card_click(
        handle: WindowHandle<Self>,
        target: Target,
        filename: &'static str,
        cx: &mut gpui::AsyncApp,
    ) {
        use gpui::{
            point, px, AnyWindowHandle, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
            PlatformInput,
        };
        assert!(cliphost_core::is_headless());
        assert_eq!(std::env::var("EACLIP_MAC_WORKSPACE_VISUAL").as_deref(), Ok("1"));
        Timer::after(Duration::from_millis(420)).await;
        let position = cx
            .update(|app| {
                AnyWindowHandle::from(handle)
                    .update(app, |_, window, cx| {
                        window.refresh();
                        window.draw(cx).clear();
                    })
                    .unwrap();
                handle
                    .update(app, |view, window, _| {
                        let history = view.history.as_ref().unwrap();
                        assert_eq!(history.card_regions.borrow().len(), if target.is_child() { 2 } else { 1 });
                        let rect = history.row_bounds.borrow()[&format!("{target:?}")];
                        assert!(rect.2 > 60. && rect.3 > 10.);
                        if std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true") {
                            let id =
                                popup::fixture_panel_id(window).expect("isolated GPUI menu panel");
                            let root =
                                std::path::PathBuf::from(std::env::var_os("RUNNER_TEMP").unwrap());
                            assert!(root.is_absolute() && id > 0);
                            let folder = root.join("mac-history");
                            std::fs::create_dir_all(&folder).unwrap();
                            let file = folder.join(filename);
                            assert!(!file.exists());
                            let status = std::process::Command::new("/usr/sbin/screencapture")
                                .args(["-x", "-o", &format!("-l{id}")])
                                .arg(&file)
                                .status()
                                .unwrap();
                            assert!(
                                status.success() && std::fs::metadata(file).unwrap().len() > 1500
                            );
                        }
                        point(px(rect.0 + rect.2 / 2.), px(rect.1 + rect.3 / 2.))
                    })
                    .unwrap()
            })
            .unwrap();
        AnyWindowHandle::from(handle)
            .update(cx, |_, window, cx| {
                for event in [
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        ..Default::default()
                    }),
                    PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                ] {
                    window.dispatch_input(event, cx);
                    window.refresh();
                    window.draw(cx).clear();
                }
            })
            .unwrap();
        Timer::after(Duration::from_millis(30)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ItemAction::*;
    #[test]
    fn macos_history_commands_match_footer_and_reject_item_commands() {
        let groups = command_groups();
        assert_eq!(groups.actions().map(|a| a.key).collect::<Vec<_>>(),
            ["scroll-top", "add-text", "distinct", "clear-history"]);
        assert!(groups.primary.is_empty() && groups.submenus.is_empty());
        assert_eq!(groups.paste.len(), 2);
        for action in groups.actions() {
            assert_eq!(command_choice(MenuSelection::Action(action.key)), Some(action.key));
            assert_eq!(action.danger, action.key == "clear-history");
        }
        for key in ["", "delete", "copy-only", "favorite", "pin-toggle"] {
            assert_eq!(command_choice(MenuSelection::Action(key)), None);
        }
        assert_eq!(command_choice(MenuSelection::Dismiss), None);
    }

    #[test]
    fn macos_history_popup_preserves_actions_visibility_and_device_confirmation() {
        let offer = Offer::new(
            &[
                Copy,
                CopyReversed,
                PasteQueue,
                PinImages,
                Compose,
                SendToDevice,
                ExportPdf,
                ImageMenuSettings,
                Delete,
            ],
            &[ExportPdf, ImageMenuSettings, Barcode],
            None,
            None,
            HistoryMenuSummary {
                count: 2,
                images: 2,
                ..Default::default()
            },
        )
        .unwrap();
        let groups = Groups::new(offer.entries);
        assert_eq!(
            groups.primary.iter().map(|a| a.key).collect::<Vec<_>>(),
            ["copy-only", "raishot-pin", "delete"]
        );
        assert_eq!(
            groups.submenus["image-tools"]
                .iter()
                .map(|a| a.key)
                .collect::<Vec<_>>(),
            ["image-pdf", "image-menu-settings"]
        );
        assert_eq!(offer.choices.get("send-to-device"), Some(&SendToDevice));
        assert!(!offer.choices.contains_key("lan-share"));
        assert!(!offer.choices.contains_key("image-barcode"));
        assert!(groups.primary.last().unwrap().danger);
        assert!(groups
            .actions()
            .chain(groups.submenus.values().flatten())
            .all(|a| a.icon().is_some()));
    }

    #[test]
    fn macos_history_popup_requires_bound_targets_and_never_substitutes_a_paste() {
        let summary = HistoryMenuSummary {
            count: 5,
            texts: 2,
            images: 3,
            ..Default::default()
        };
        let actions = [
            Copy,
            CopyPlain,
            PasteTo,
            PasteReversedTo,
            PastePlainTo,
            OpenUrl,
        ];
        for bad in [None, Some(""), Some("Fake\nApp")] {
            let offer = Offer::new(
                &actions,
                &[],
                bad,
                Some("https://example.org/path"),
                summary,
            )
            .unwrap();
            assert_eq!(offer.choices.len(), 2);
            assert_eq!(offer.choices["copy-plain"], CopyPlain);
        }
        let offer = Offer::new(&actions, &[], Some("Pages"), Some("example.org"), summary).unwrap();
        let groups = Groups::new(offer.entries);
        assert_eq!(offer.choices["paste-plain-to"], PastePlainTo);
        assert_eq!(offer.choices["reverse-to"], PasteReversedTo);
        assert_eq!(offer.choices["open-url"], OpenUrl);
        assert!(groups
            .rows
            .iter()
            .any(|a| a.label.contains("Pages") && a.label.contains('2')));
        assert!(groups.rows.iter().any(|a| a.label.contains("example.org")));
        assert!(Offer::new(&[Unpin, MoveToTop], &[], None, None, summary).is_none());
        let masked = HistoryMenuSummary {
            count: 5,
            ..Default::default()
        };
        let offer = Offer::new(&[Copy, CopyPlain], &[], None, None, masked).unwrap();
        assert_eq!(offer.context.icon, "list");
        assert!(!offer.context.title.contains('2'));
    }
}
