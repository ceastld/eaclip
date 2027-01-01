//! Project an exact gallery selection onto the shared GPUI menu. Accessibility
//! and unavailable anchor paths keep the localized AppKit fallback.
use super::*;

pub(super) struct Menu {
    pub(super) lease: u64,
    generation: u64,
    selection: Selection,
    keys: Vec<String>,
    pub(super) commands: Vec<Option<Action>>,
    masked: bool,
    #[cfg(target_os = "macos")]
    owner: Arc<()>,
}

impl Menu {
    pub(super) fn new(
        entries: &[Row],
        visible: &[usize],
        selection: Selection,
        masked: bool,
        generation: u64,
    ) -> Option<Self> {
        let count = selection.order.len();
        if !(1..=128).contains(&count) {
            return None;
        }
        let mut keys = Vec::with_capacity(count);
        for &i in &selection.order {
            if !visible.contains(&i) {
                return None;
            }
            keys.push(entries.get(i)?.key.clone());
        }
        let mut commands = Vec::new();
        if let Some(index) = selection.sole() {
            commands.extend(entries[index].actions(masked).iter().copied().map(Some));
        }
        let choices = selection::available(entries, visible, &selection, masked);
        for tools in [false, true] {
            let mut group = choices
                .iter()
                .copied()
                .filter(|op| op.is_tool() == tools)
                .peekable();
            if group.peek().is_some() && !commands.is_empty() {
                commands.push(None);
            }
            commands.extend(group.map(|op| Some(Action::Batch(op))));
        }
        let picks = selection::pick_options(entries, visible, &selection, masked);
        if !picks.is_empty() {
            if !commands.is_empty() {
                commands.push(None);
            }
            commands.extend(picks.into_iter().map(|op| Some(Action::Pick(op))));
        }
        (!commands.is_empty()).then(|| Self {
            lease: crate::menu::next_lease(),
            generation,
            selection,
            keys,
            commands,
            masked,
            #[cfg(target_os = "macos")]
            owner: Arc::new(()),
        })
    }

    pub(super) fn matches(&self, entries: &[Row], selected: &Selection, generation: u64) -> bool {
        generation == self.generation
            && selected == &self.selection
            && selected
                .order
                .iter()
                .zip(&self.keys)
                .all(|(&i, key)| entries.get(i).is_some_and(|row| row.key == *key))
    }

    pub(super) fn labels(&self, entries: &[Row]) -> Vec<String> {
        let single = self.selection.sole().map(|i| &entries[i]);
        let count = self.keys.len();
        self.commands
            .iter()
            .map(|cmd| {
                let Some(action) = cmd else {
                    return String::new();
                };
                let label = match *action {
                    Action::Batch(op) => op.button(single.is_some()).1,
                    Action::Pick(_) => action.button(false).1,
                    Action::Copy if single.is_some_and(|row| row.kind == Kind::Image) => {
                        tr("复制图片", "Copy Image")
                    }
                    _ => action.button(single.is_some_and(|row| row.starred)).1,
                };
                if count > 1 {
                    format!("{label} ({count})")
                } else {
                    label.into()
                }
            })
            .collect()
    }

    #[cfg(any(target_os = "macos", test))]
    fn cards(
        &self,
        entries: &[Row],
        labels: &[String],
    ) -> Option<Vec<Option<crate::menu::MenuAction>>> {
        if labels.len() != self.commands.len() {
            return None;
        }
        let single = self.selection.sole().and_then(|index| entries.get(index));
        self.commands
            .iter()
            .zip(labels)
            .map(|(&action, label)| {
                let Some(action) = action else {
                    return Some(None);
                };
                let key = match action {
                    Action::Preview if single?.kind == Kind::Movie => "preview-video",
                    Action::Preview => "image-view",
                    Action::Convert => "gallery-convert",
                    Action::SaveMovie => "gallery-save-video",
                    Action::Copy => "copy-only",
                    Action::Pin => "raishot-pin",
                    Action::Edit => "raishot-edit",
                    Action::Star | Action::Batch(Batch::Star | Batch::Unstar) => "favorite",
                    Action::Locate => "gallery-locate",
                    Action::Duplicate => "gallery-duplicate",
                    Action::Restore => "gallery-restore",
                    Action::Batch(Batch::Reveal) => "reveal-folder",
                    Action::Batch(Batch::Pin) => "raishot-pin",
                    Action::Batch(Batch::Adjust) => "image-adjust",
                    Action::Batch(Batch::Inspect) if single.is_some() => "image-measure",
                    Action::Batch(Batch::Inspect) => "image-compare",
                    Action::Batch(Batch::Stitch) => "image-collage",
                    Action::Batch(Batch::Gif) => "gallery-gif",
                    Action::Batch(Batch::Pdf) => "image-pdf",
                    Action::Batch(Batch::Export) if single.is_some() => "image-split",
                    Action::Batch(Batch::Export) => "image-batch",
                    Action::Pick(Batch::Inspect) => "gallery-pick-compare",
                    Action::Pick(Batch::Stitch) => "gallery-pick-stitch",
                    Action::Pick(Batch::Gif) => "gallery-pick-gif",
                    Action::Pick(_) => return None,
                };
                Some(Some(crate::menu::MenuAction::new(key, label.clone())))
            })
            .collect()
    }
}

impl Panel {
    pub(super) fn open_menu(
        &mut self,
        index: usize,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.menu.is_some()
            || self.pick.is_some()
            || self.pending.is_some()
            || !window.is_window_active()
            || !self.current(cx)
            || self.view_generation != generation
            || self.search.read(cx).is_composing()
            || cx.has_active_drag()
        {
            return;
        }
        let Some(selection) = self.selection.context(&self.visible, index) else {
            return;
        };
        // Retire any pending primary click before opening the menu.
        let next = generation.wrapping_add(1);
        let Some(menu) = Menu::new(&self.entries, &self.visible, selection, self.masked(), next)
        else {
            return;
        };
        #[cfg(any(test, debug_assertions))]
        if self.fixture {
            assert!(self.host.is_none());
            self.begin_menu(menu, cx);
            return;
        }
        #[cfg(target_os = "macos")]
        {
            use crate::favorites::macos_favorites::{interactive, popup};
            let Some(host) = self.host.clone() else {
                return;
            };
            let lease = menu.lease;
            if !interactive() {
                return;
            }
            // The clipboard lease also retires queued list input. A settings
            // menu belongs to its own window and must not touch that lease.
            let ticket = if self.page == Some(Page::Clipboard) {
                if !host.try_acquire_history_star(lease) {
                    return;
                }
                let Ok(ticket) = host.capture_native_clipboard_action(None) else {
                    host.release_native_context_menu(lease);
                    return;
                };
                Some(ticket)
            } else {
                None
            };
            let labels = menu.labels(&self.entries);
            let owner = window.window_handle();
            let count = menu.keys.len();
            let window_owner = ticket.is_none().then(|| Arc::downgrade(&menu.owner));
            let presentation = self
                .tokens
                .clone()
                .zip(menu.cards(&self.entries, &labels))
                .and_then(|(tokens, cards)| {
                    let anchor = crate::platform::popup::ContextAnchor::capture(window)?;
                    Some((anchor, tokens, self.dark, cards))
                });
            self.begin_menu(menu, cx);
            // Capture the native fallback at the original point, too. Failure
            // after attachment is cancellation, not a second menu elsewhere.
            let fallback = presentation.is_none().then(|| popup(&labels));
            cx.spawn(async move |this, cx| {
                use crate::menu::ContextMenuPopup;
                let live = |cx: &mut gpui::AsyncApp| {
                    ticket.as_ref().is_none_or(|ticket| {
                        host.native_context_menu_is_current(lease)
                            && host.is_native_clipboard_action_current(ticket)
                    }) && this
                        .update(cx, |panel, app| panel.menu_current(lease, app))
                        .unwrap_or(false)
                };
                let picked = if let Some((anchor, tokens, dark, cards)) = presentation {
                    let (tx, mut rx) = tokio::sync::oneshot::channel();
                    let handle = if live(cx) {
                        cx.update(|app| {
                            ContextMenuPopup::show_mac_gallery(
                                &host,
                                lease,
                                window_owner,
                                anchor,
                                cards,
                                count,
                                tokens,
                                dark,
                                tx,
                                app,
                            )
                        })
                        .ok()
                        .flatten()
                    } else {
                        None
                    };
                    if let Some(handle) = handle {
                        let result = loop {
                            tokio::select! {
                                answer = &mut rx => break answer.ok().flatten(),
                                _ = Timer::after(Duration::from_millis(60)) => {
                                    if !live(cx) { break None; }
                                }
                            }
                        };
                        let _ = cx.update(|app| ContextMenuPopup::hide(handle, app));
                        result
                    } else {
                        None
                    }
                } else if let Some(result) = fallback {
                    result.await
                } else {
                    None
                };
                let valid = ticket.is_none_or(|ticket| {
                    host.release_native_context_menu(lease)
                        && host.is_native_clipboard_action_current(&ticket)
                });
                let _ = owner.update(cx, |_, window, cx| {
                    let _ = this.update(cx, |panel, cx| {
                        panel.finish_menu(lease, picked.filter(|_| valid), window, cx);
                    });
                });
            })
            .detach();
        }
    }

    fn begin_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        self.select(menu.selection.clone(), cx);
        self.view_generation = menu.generation;
        self.menu = Some(menu);
        cx.notify();
    }

    fn menu_current(&self, lease: u64, cx: &App) -> bool {
        self.menu.as_ref().is_some_and(|menu| {
            menu.lease == lease
                && menu.masked == self.masked()
                && menu.matches(&self.entries, &self.selection, self.view_generation)
        }) && self.pending.is_none()
            && self.pick.is_none()
            && self.current(cx)
            && !self.search.read(cx).is_composing()
            && !cx.has_active_drag()
    }

    pub(super) fn finish_menu(
        &mut self,
        lease: u64,
        picked: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let live = self.menu_current(lease, cx);
        let Some(menu) = self.menu.take_if(|m| m.lease == lease) else {
            return;
        };
        cx.notify();
        if !live || !window.is_window_active() {
            return;
        }
        let Some(&Some(action)) = picked.and_then(|i| menu.commands.get(i)) else {
            return;
        };
        match action {
            Action::Batch(op) => self.dispatch_batch(op, menu.generation, window, cx),
            Action::Pick(op) => self.start_pick(op, menu.generation, window, cx),
            _ => {
                if let Some(index) = menu.selection.sole() {
                    self.perform(action, menu.generation, index, window, cx);
                }
            }
        }
    }
}

#[cfg(all(target_os = "macos", debug_assertions))]
impl crate::menu::ContextMenuPopup {
    pub(crate) fn gallery_menu_fixture() -> (Vec<Option<crate::menu::MenuAction>>, usize) {
        assert!(cliphost_core::is_headless());
        let rows = sample_rows();
        let menu = Menu::new(&rows, &[3, 4], Selection::all(&[4, 3]), false, 7).unwrap();
        assert_eq!(menu.selection.order, [4, 3]);
        let picked = menu
            .commands
            .iter()
            .position(|op| *op == Some(Action::Batch(Batch::Gif)))
            .unwrap();
        (menu.cards(&rows, &menu.labels(&rows)).unwrap(), picked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_gallery_popup_maps_tools_picks_and_pin_commands_without_media_names() {
        let rows = sample_rows();
        let visible: Vec<_> = (0..rows.len()).collect();
        for index in [0, 1, 2, 93, 94, 95] {
            let menu =
                Menu::new(&rows, &visible, Selection::single(Some(index)), false, 4).unwrap();
            let projected = menu.cards(&rows, &menu.labels(&rows)).unwrap();
            assert_eq!(menu.commands.len(), projected.len());
            let mut keys = HashSet::new();
            for (action, card) in menu.commands.iter().zip(&projected) {
                assert_eq!(action.is_some(), card.is_some());
                if let Some(card) = card {
                    assert!(keys.insert(card.key));
                    assert!(!card.label.contains(&rows[index].label));
                }
            }
            match index {
                0 => {
                    assert!(keys.contains("image-measure"));
                    assert!(keys.contains("gallery-pick-compare"));
                    assert!(keys.contains("gallery-pick-stitch"));
                    assert!(keys.contains("gallery-pick-gif"));
                }
                1 => assert!(!keys.contains("gallery-gif")),
                2 => {
                    assert!(keys.contains("gallery-convert") && keys.contains("gallery-save-video"))
                }
                93 | 94 => {
                    assert!(keys.contains("gallery-duplicate") && keys.contains("gallery-locate"))
                }
                _ => assert_eq!(keys, HashSet::from(["gallery-restore"])),
            }
        }
    }

    #[test]
    fn macos_gallery_popup_preserves_batch_order_and_masked_actions() {
        let mut rows = sample_rows();
        let selected = Selection::all(&[4, 3]);
        let menu = Menu::new(&rows, &[3, 4], selected.clone(), false, 5).unwrap();
        let cards = menu.cards(&rows, &menu.labels(&rows)).unwrap();
        let command = cards
            .iter()
            .position(|a| a.as_ref().is_some_and(|a| a.key == "gallery-gif"))
            .unwrap();
        assert_eq!(menu.commands[command], Some(Action::Batch(Batch::Gif)));
        assert!(!cards
            .iter()
            .flatten()
            .any(|a| a.key == "copy-only" || a.key.starts_with("gallery-pick")));
        let masked = Menu::new(&rows, &[3, 4], selected.clone(), true, 5).unwrap();
        let projection = masked.cards(&rows, &masked.labels(&rows)).unwrap();
        assert_eq!(
            projection
                .iter()
                .flatten()
                .map(|a| a.key)
                .collect::<Vec<_>>(),
            ["favorite"]
        );
        assert!(!menu.matches(&rows, &Selection::all(&[3, 4]), 5));
        assert!(!menu.matches(&rows, &selected, 6));
        rows[3].key.push_str("-replaced");
        assert!(!menu.matches(&rows, &selected, 5));
    }
}
