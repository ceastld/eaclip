//! Command adapter for the shared GPUI history menu. The native history
//! task still owns the clipboard snapshot, paste target and file permissions.
use super::*;
use crate::platform::popup;
use gpui::DisplayId;
use rustshot::macos_pin::{menu_site, HistoryMenuSummary, ItemAction};
use tokio::sync::oneshot;

#[path = "macos_favorites_menu.rs"]
mod favorites;
#[path = "macos_gallery_popup.rs"]
mod gallery;
#[path = "macos_panel_popup.rs"]
mod panel;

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
    peers: Vec<HistoryMenuPeer>,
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
        EditableText if summary.count == 1 && summary.texts == 1 =>
            ("text-pin", tr("贴为文本悬浮窗", "Pin editable text")),
        EditableText => return None,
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
        RevealFolder => ("reveal-folder", tr("打开文件夹", "Open folder")),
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
    #[cfg(any(debug_assertions, test))]
    fn new(
        actions: &[ItemAction],
        secondary: &[ItemAction],
        target: Option<&str>,
        site: Option<&str>,
        summary: HistoryMenuSummary,
    ) -> Option<Self> {
        Self::with_devices(actions, secondary, target, site, summary, Vec::new())
    }

    fn with_devices(
        actions: &[ItemAction],
        secondary: &[ItemAction],
        target: Option<&str>,
        site: Option<&str>,
        summary: HistoryMenuSummary,
        peers: Vec<HistoryMenuPeer>,
    ) -> Option<Self> {
        if summary.count == 0 {
            return None;
        }
        if !peers.is_empty() && (!actions.contains(&ItemAction::SendToDevice)
            || peers.iter().enumerate().any(|(i, peer)| !peer.paired || peer.id != i.to_string()))
        {
            return None;
        }
        let target = target.filter(|s| !s.trim().is_empty() && !s.chars().any(char::is_control));
        let mut entries = Vec::new();
        let mut choices = BTreeMap::new();
        let mut tools = Vec::new();
        let mut extra = Vec::new();
        for &action in actions {
            if action == ItemAction::SendToDevice && !peers.is_empty() {
                if choices.insert("lan-share", action).is_some() {
                    return None;
                }
                entries.push(MenuAction::row("lan-share", tr("发送到设备…", "Send to device…")));
                continue;
            }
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
            peers,
        })
    }
}

type Reply = oneshot::Sender<(Option<ItemAction>, Instant, Option<usize>)>;

fn selected_action(
    choices: &BTreeMap<&'static str, ItemAction>,
    peer_count: usize,
    selection: MenuSelection,
) -> Option<(ItemAction, Option<usize>)> {
    let index = match selection {
        MenuSelection::Action("lan-share") if can_choose_all(peer_count) => peer_count,
        MenuSelection::Action("lan-share") => return None,
        MenuSelection::Action(key) => return choices.get(key).copied().map(|action| (action, None)),
        MenuSelection::LanDevice(id) => {
            let index = id.parse::<usize>().ok()?;
            if index >= peer_count || index.to_string() != id {
                return None;
            }
            index
        }
        MenuSelection::Dismiss => return None,
    };
    (choices.get("lan-share") == Some(&ItemAction::SendToDevice))
        .then_some((ItemAction::SendToDevice, Some(index)))
}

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
    /// Wait for this presentation only. An idle menu can outlive its
    /// owner, clipboard snapshot or selection. Check again even when a
    /// reply wins the race with invalidation. The caller retains its host
    /// lease for follow-up dialogs and validation of the chosen command.
    pub(crate) async fn wait_for_selection<T>(
        handle: WindowHandle<Self>,
        lease: u64,
        mut reply: oneshot::Receiver<T>,
        cx: &mut gpui::AsyncApp,
        current: impl Fn(&mut gpui::AsyncApp) -> bool,
    ) -> Option<T> {
        let answer = loop {
            tokio::select! {
                result = &mut reply => break result.ok().filter(|_| current(cx)),
                _ = Timer::after(Duration::from_millis(60)) => {
                    if !current(cx) { break None; }
                }
            }
        };
        // A destroyed owner cannot clean up its children. Use the captured
        // handle, never the owner's potentially newer menu field.
        let closed = cx.update(|app| Self::hide_matching(handle, Some(lease), app)).unwrap_or(false);
        if closed { answer } else { None }
    }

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
            host, lease, None, display, anchor, snapshot, command_groups(), context, Vec::new(), tokens,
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
        peers: Vec<HistoryMenuPeer>,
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
        let offer = Offer::with_devices(actions, submenu, target, site, summary, peers)?;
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
            peers,
        } = offer;
        let groups = Groups::new(entries);
        let peer_count = peers.len();
        let tx = RefCell::new(Some(reply));
        let selected: HistorySelectHandler = Rc::new(move |current, selection, _| {
            if current != lease {
                return;
            }
            let choice = selected_action(&choices, peer_count, selection);
            if let Some(tx) = tx.borrow_mut().take() {
                let _ = tx.send((choice.map(|c| c.0), Instant::now(), choice.and_then(|c| c.1)));
            }
        });
        Self::present_mac_cards(
            host, lease, None, display, anchor, snapshot, groups, context, peers, tokens, dark, selected, cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn present_mac_cards(
        host: &HostState,
        lease: u64,
        window_owner: Option<std::sync::Weak<()>>,
        display: DisplayId,
        anchor: Option<popup::ContextAnchor>,
        snapshot: popup::Anchor,
        groups: Groups,
        context: HistoryMenuContext,
        peers: Vec<HistoryMenuPeer>,
        tokens: DesignTokens,
        dark: bool,
        selected: HistorySelectHandler,
        cx: &mut App,
    ) -> Option<WindowHandle<Self>> {
        let scope = MenuScope { window: window_owner.map(|owner| (lease, owner)) };
        if !scope.current(host, lease) {
            return None;
        }
        let layout = Layout::place(
            (snapshot.trigger.0, snapshot.trigger.1),
            snapshot.work.tuple(),
            1.,
            groups.height(model::ROOT_WIDTH, context.count > 1),
            groups.max_child_height(peers.len()),
        );
        let mut handle = None;
        if Self::show_history_layout(
            &mut handle,
            host,
            HistoryOwner::Attached(display, anchor, scope),
            lease,
            groups,
            context,
            peers,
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

#[cfg(any(debug_assertions, test))]
fn fixture_peers(count: usize) -> Vec<HistoryMenuPeer> {
    (0..count)
        .map(|index| HistoryMenuPeer {
            id: index.to_string(),
            name: match index {
                0 => "工作电脑".into(),
                1 => "设计笔记本".into(),
                _ => format!("移动设备 {}", index + 1),
            },
            icon: match index { 0 => "desktop", 1 => "laptop", _ => "phone" }.into(),
            online: index == 0,
            paired: true,
        })
        .collect()
}

#[cfg(debug_assertions)]
impl ContextMenuPopup {
    /// Draw the production menu and select a real card in an isolated Metal window.
    #[doc(hidden)]
    pub async fn exercise_mac_history(
        host: &std::sync::Arc<HostState>,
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
        let create = |app: &mut App, device_count: usize| {
            let display = app.primary_display().unwrap().id();
            host.request_show();
            let lease = crate::menu::next_lease();
            assert!(host.acquire_native_context_menu(lease, "clipboard"));
            let offer = Offer::with_devices(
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
                fixture_peers(device_count),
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
        let (handle, lease, rx) = cx.update(|app| create(app, 0)).unwrap();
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
        let picked = Self::exercise_reply(handle, lease, rx, cx, |_| {
            host.native_context_menu_is_current(lease)
        }).await.unwrap();
        assert_eq!(picked.0, Some(ExportPdf));
        assert!(host.release_native_context_menu(lease));
        cx.update(|app| {
            let (handle, lease, mut rx) = create(app, 0);
            assert!(host.release_native_context_menu(lease));
            assert!(!Self::handle_history_key(handle, lease, "delete", app));
            assert!(rx.try_recv().is_err());
            Self::hide(handle, app);
        })
        .unwrap();
        println!("Shared GPUI history menu drew both cards, routed an image command and rejected a retired lease on Metal.");

        // Reuse the real menu with synthetic peers. Stop at the review
        // request: no store, device, network or native confirmation sheet.
        for count in [1, 9, 3] {
            let (handle, lease, mut rx) = cx.update(|app| {
                let result = create(app, count);
                let handle = result.0;
                let draw = |app: &mut App| {
                    AnyWindowHandle::from(handle).update(app, |_, window, cx| {
                        window.refresh();
                        window.draw(cx).clear();
                    }).unwrap();
                };
                draw(app);
                handle.update(app, |view, window, cx| {
                    view.history_pointer_focus(Target::Action("lan-share"), window, cx);
                    if count == 3 {
                        assert!(view.history_key("right", window, cx));
                        assert_eq!(view.history.as_ref().unwrap().active, Some(Target::AllDevices));
                        assert!(view.history_key("down", window, cx));
                        assert!(view.history_key("down", window, cx));
                    } else {
                        assert!(view.history_key("enter", window, cx));
                        assert!(!view.history.as_ref().unwrap().finished);
                        assert_eq!(view.history.as_ref().unwrap().active, Some(Target::Peer("0".into())));
                    }
                }).unwrap();
                draw(app);
                result
            }).unwrap();
            assert!(rx.try_recv().is_err());
            if count == 3 {
                Self::exercise_card_click(
                    handle, Target::Peer("1".into()), "history-devices-light.png", cx,
                ).await;
            } else {
                cx.update(|app| {
                    assert!(Self::handle_history_key(handle, lease, "enter", app));
                }).unwrap();
                Timer::after(Duration::from_millis(30)).await;
            }
            let (action, _, index) = rx.try_recv().unwrap();
            assert_eq!(action, Some(SendToDevice));
            assert_eq!(index, Some(if count == 3 { 1 } else { 0 }));
            assert!(host.release_native_context_menu(lease));
            cx.update(|app| Self::hide(handle, app)).unwrap();
        }
        println!("Shared GPUI history devices chose an offline receiver on Metal without sending.");
        Self::exercise_mac_favorites(host, tokens, cx).await;
        Self::exercise_mac_commands(host, tokens, cx).await;
        Self::exercise_mac_gallery(host, tokens, cx).await;
        cx.update(|app| crate::editor::TextPin::exercise_mac(host.clone(), tokens.clone(), app))
            .unwrap();
    }

    // Bound fixture failures without imposing an idle timeout on actual menus.
    async fn exercise_reply<T>(
        handle: WindowHandle<Self>,
        lease: u64,
        rx: oneshot::Receiver<T>,
        cx: &mut gpui::AsyncApp,
        current: impl Fn(&mut gpui::AsyncApp) -> bool,
    ) -> Option<T> {
        tokio::select! {
            answer = Self::wait_for_selection(handle, lease, rx, cx, current) => answer,
            _ = Timer::after(Duration::from_secs(3)) => panic!("menu failed to finish"),
        }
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
        let (handle, lease, rx) = cx.update(&create).unwrap();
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
        let picked = Self::exercise_reply(handle, lease, rx, cx, |_| {
            host.native_context_menu_is_current(lease)
        }).await;
        assert_eq!(picked, Some(Some("add-text")));
        assert!(host.release_native_context_menu(lease));
        // No input will ever arrive for A. Its owner has gone away and
        // B already holds the host lease when A's idle check runs.
        let (old, previous, old_rx) = cx.update(&create).unwrap();
        assert!(host.release_native_context_menu(previous));
        let (next, active, mut next_rx) = cx.update(&create).unwrap();
        assert!(!cx.update(|app| Self::handle_history_key(old, previous, "enter", app)).unwrap());
        assert!(Self::exercise_reply(old, previous, old_rx, cx, |_| {
            host.native_context_menu_is_current(previous)
        }).await.is_none());
        cx.update(|app| {
            assert!(old.update(app, |view, _, _| view.history.is_none()).unwrap_or(true));
            assert!(!Self::hide_matching(next, Some(previous), app));
            assert!(host.native_context_menu_is_current(active));
            assert!(next_rx.try_recv().is_err());
            assert!(Self::handle_history_key(next, active, "enter", app));
        }).unwrap();
        // The owner can change between the click and processing its reply.
        // The queued result must not reach the old selection in that case.
        Timer::after(Duration::from_millis(30)).await;
        assert!(!next_rx.is_empty());
        assert!(Self::exercise_reply(next, active, next_rx, cx, |_| false).await.is_none());
        assert!(host.release_native_context_menu(active));
        println!("Shared GPUI menus retired a stale popup, preserved its replacement and rejected a late selection on Metal.");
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
    fn macos_history_device_menu_preserves_review_and_chooser_fallback() {
        let summary = HistoryMenuSummary { count: 1, texts: 1, ..Default::default() };
        let actions = [Copy, SendToDevice, ExportFavorites];
        let offer = Offer::with_devices(&actions, &[], None, None, summary, fixture_peers(3)).unwrap();
        let groups = Groups::new(offer.entries);
        assert!(groups.rows.iter().any(|a| a.key == "lan-share"));
        assert_eq!(groups.submenus["more-actions"].len(), 1);
        assert!(!offer.choices.contains_key("send-to-device"));
        let resolve = |s| selected_action(&offer.choices, offer.peers.len(), s);
        assert_eq!(resolve(MenuSelection::LanDevice("1".into())), Some((SendToDevice, Some(1))));
        assert_eq!(resolve(MenuSelection::Action("lan-share")), Some((SendToDevice, Some(3))));
        assert_eq!(resolve(MenuSelection::Action("copy-only")), Some((Copy, None)));
        for id in ["", "-1", "01", "3", "dm:0"] {
            assert_eq!(resolve(MenuSelection::LanDevice(id.into())), None);
        }
        let fallback = Offer::new(&actions, &[], None, None, summary).unwrap();
        assert_eq!(selected_action(&fallback.choices, 0, MenuSelection::Action("send-to-device")),
            Some((SendToDevice, None)));
        assert_eq!(selected_action(&fallback.choices, 0, MenuSelection::LanDevice("0".into())), None);
        assert!(Offer::with_devices(&[Copy], &[], None, None, summary, fixture_peers(1)).is_none());
    }

    #[test]
    fn macos_history_device_menu_keyboard_and_pointer_share_the_same_group_limit() {
        let summary = HistoryMenuSummary { count: 1, texts: 1, ..Default::default() };
        for count in [1, 2, 8, 9, 32] {
            let offer = Offer::with_devices(&[Copy, SendToDevice], &[], None, None, summary, fixture_peers(count)).unwrap();
            let groups = Groups::new(offer.entries);
            let targets = child_targets("lan-share", &groups, &offer.peers);
            let all = (2..=8).contains(&count);
            assert_eq!(targets.contains(&Target::AllDevices), all);
            assert_eq!(targets.len(), count + usize::from(all));
            assert_eq!(targets[usize::from(all)], Target::Peer("0".into()));
            assert_eq!(selected_action(&offer.choices, count, MenuSelection::Action("lan-share")).is_some(), all);
        }
    }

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
    fn macos_history_popup_offers_editable_text_without_image_tools() {
        let summary = HistoryMenuSummary { count: 1, texts: 1, ..Default::default() };
        let offer = Offer::new(&[Copy, EditableText], &[], None, None, summary).unwrap();
        assert_eq!(
            selected_action(&offer.choices, 0, MenuSelection::Action("text-pin")),
            Some((EditableText, None))
        );
        assert!(!offer.choices.contains_key("raishot-pin"));
        for count in [0, 2] {
            let summary = HistoryMenuSummary { count, texts: count, ..Default::default() };
            assert!(command(EditableText, None, None, summary).is_none());
        }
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
