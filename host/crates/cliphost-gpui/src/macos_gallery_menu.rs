//! Secondary clicks use the same AppKit menu as clipboard history. Only
//! localized command names cross the native menu boundary, never media data.
use super::*;

pub(super) struct Menu {
    pub(super) lease: u64,
    generation: u64,
    selection: Selection,
    keys: Vec<String>,
    pub(super) commands: Vec<Option<Action>>,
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
        (!commands.is_empty()).then(|| Self {
            lease: crate::menu::next_lease(),
            generation,
            selection,
            keys,
            commands,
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
        // Retire any pending primary click before AppKit starts tracking.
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
            self.begin_menu(menu, cx);
            let result = popup(&labels);
            cx.spawn_in(window, async move |this, cx| {
                let picked = result.await;
                let valid = ticket.is_none_or(|ticket| {
                    host.release_native_context_menu(lease)
                        && host.is_native_clipboard_action_current(&ticket)
                });
                let _ = this.update_in(cx, |panel, window, cx| {
                    panel.finish_menu(lease, picked.filter(|_| valid), window, cx);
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

    pub(super) fn finish_menu(
        &mut self,
        lease: u64,
        picked: Option<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.menu.take_if(|m| m.lease == lease) else {
            return;
        };
        cx.notify();
        if !menu.matches(&self.entries, &self.selection, self.view_generation)
            || !self.current(cx)
            || !window.is_window_active()
            || self.pending.is_some()
            || self.search.read(cx).is_composing()
            || cx.has_active_drag()
        {
            return;
        }
        let Some(&Some(action)) = picked.and_then(|i| menu.commands.get(i)) else {
            return;
        };
        match action {
            Action::Batch(op) => self.dispatch_batch(op, menu.generation, window, cx),
            _ => {
                if let Some(index) = menu.selection.sole() {
                    self.perform(action, menu.generation, index, window, cx);
                }
            }
        }
    }
}
