//! One-shot return to the source app. Plain Return requires explicit opt-in
//! for this session. The host validates the records and target again.
use super::ListEditTarget;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Original,
    WithPlainText,
    // Large file groups still allow text extraction because no path is read.
    Mixed { original: bool },
}

impl Mode {
    pub(crate) fn for_items<'a>(
        favorite: bool,
        rows: impl IntoIterator<Item = (&'a str, bool, i32, usize)>,
    ) -> Option<Self> {
        let mut count = 0;
        let mut files = 0usize;
        let mut text = false;
        let mut media = false;
        for (kind, folder, file_count, paths) in rows {
            count += 1;
            if folder || count > 50 || (favorite && count > 1) {
                return None;
            }
            match kind {
                "TextClipItem" | "HtmlClipItem" | "LinkClipItem" | "QQRichTextItem" | "Text"
                | "Html" | "Link" | "QQRichText" => text = true,
                "ImageClipItem" | "Image" => media = true,
                "FileClipItem" | "File" | "Directory" => {
                    files = files.saturating_add(paths.max(file_count.max(1) as usize));
                    media = true;
                }
                _ => return None,
            }
        }
        match (text, media) {
            (true, true) => Some(Self::Mixed {
                original: files <= 50,
            }),
            (true, false) => Some(Self::WithPlainText),
            (false, true) if files <= 50 => Some(Self::Original),
            _ => None,
        }
    }

    pub(super) fn permits(self, plain: bool) -> bool {
        match self {
            Self::Original => !plain,
            Self::WithPlainText => true,
            Self::Mixed { original } => plain || original,
        }
    }
}

fn shortcut(key: &str, modifiers: &gpui::Modifiers, held: bool) -> Option<bool> {
    (key == "enter"
        && !held
        && modifiers.platform
        && !modifiers.alt
        && !modifiers.control
        && !modifiers.function)
        .then_some(modifiers.shift)
}

fn bare_return(key: &str, modifiers: &gpui::Modifiers, held: bool) -> bool {
    key == "enter" && !held && !modifiers.modified() && !modifiers.function
}

fn can_return<T: Eq>(shown: &T, current: Option<T>, mode: Mode, plain: bool) -> bool {
    current.as_ref() == Some(shown) && mode.permits(plain)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HistoryHit {
    target: u64,
    session: u64,
    generation: u64,
    index: usize,
    id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HoverRow {
    pub(crate) id: String,
    pub(crate) index: usize,
    pub(crate) generation: u64,
    pub(crate) session: u64,
    pub(crate) favorite: Option<FavoriteStamp>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FavoriteStamp {
    pub(crate) revision: String,
    pub(crate) preview: String,
    pub(crate) occurrence: String,
    pub(crate) dialog: u64,
}

fn hover_press(down: &gpui::MouseDownEvent) -> bool {
    down.button == gpui::MouseButton::Left && down.click_count == 1 && !down.first_mouse
        && !down.modifiers.modified() && !down.modifiers.function
}

fn hover_release(
    pressed: &HoverRow,
    current: &HoverRow,
    ticket: bool,
    delta: gpui::Point<gpui::Pixels>,
) -> bool {
    ticket && !pressed.id.is_empty() && pressed == current
        && f32::from(delta.x).hypot(f32::from(delta.y)) <= 4.
}

#[derive(Debug, PartialEq, Eq)]
enum ClickStep<T> {
    Ordinary,
    Select,
    Paste(T),
}

// A native double-click count by itself does not tell us which row was
// clicked first. Keep the first frame's version until the matching mouse-up.
fn click_step<T>(
    armed: &mut Option<(HistoryHit, T)>,
    shown: Option<(HistoryHit, T)>,
    count: usize,
    unmodified: bool,
) -> ClickStep<T> {
    let before = armed.take();
    let Some((hit, stamp)) = shown else {
        return if count == 2 && before.is_some() {
            ClickStep::Select
        } else {
            ClickStep::Ordinary
        };
    };
    if unmodified {
        if count == 1 {
            *armed = Some((hit, stamp));
        } else if count == 2 {
            if let Some((first, stamp)) = before {
                if first == hit {
                    return ClickStep::Paste(stamp);
                }
            }
        }
    }
    ClickStep::Select
}

// A single click belongs to the row and target under the original press.
// If a new frame replaced either of them, consume the click without copying.
fn single_step<T>(
    pressed: Option<(HistoryHit, T)>,
    released: Option<HistoryHit>,
    count: usize,
    ready: bool,
) -> ClickStep<T> {
    match (pressed, released) {
        (None, None) => ClickStep::Ordinary,
        (Some((before, stamp)), Some(after)) if ready && count == 1 && before == after => {
            ClickStep::Paste(stamp)
        }
        _ => ClickStep::Select,
    }
}

fn digit_matches(shown: &[String], index: usize, current: &str) -> bool {
    index < 10 && !current.is_empty() && shown.get(index).is_some_and(|id| id == current)
}

fn continues_double_click(down: &gpui::MouseDownEvent) -> bool {
    down.button == gpui::MouseButton::Left && !down.modifiers.modified() && down.click_count == 2
}

fn favorite_id<'a>(list: ListEditTarget, sidebar: &'a str, selected: &'a str) -> Option<&'a str> {
    match list {
        ListEditTarget::Favorites => Some(selected),
        ListEditTarget::Sidebar => Some(sidebar),
        ListEditTarget::History => None,
    }
    .filter(|id| !id.is_empty())
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub(crate) use native::{HoverOffer, HoverPress, Selection};
#[cfg(all(target_os = "macos", feature = "fusion"))]
pub(super) use native::{FirstClick, HistoryOffer};

#[cfg(all(target_os = "macos", feature = "fusion"))]
mod native {
    use super::super::{color, tr, ClipboardPreview, HostState};
    use super::*;
    use crate::macos_return::{self, Destination, HistoryGesture};
    use crate::appearance::{HoverGesture, HoverPaste};
    use cliphost_core::host::{MacHistoryShortcut, NativeClipboardActionRequest};
    use gpui::{
        div, prelude::*, px, App, ClickEvent, Context, Div, KeyDownEvent, MouseButton, Window,
    };
    use std::{rc::Rc, sync::Arc};

    // One frame supplies both the visible hint and the event handlers.
    pub(in crate::view) struct HistoryOffer {
        target: Destination,
        generation: u64,
        session: u64,
        numbers: Vec<String>,
        enter: Option<Selection>,
        stamp: Option<MacHistoryShortcut>,
    }

    impl HistoryOffer {
        fn hit(&self, index: usize, id: &str) -> HistoryHit {
            HistoryHit {
                target: self.target.token(),
                session: self.session,
                generation: self.generation,
                index,
                id: id.to_owned(),
            }
        }

        pub(in crate::view) fn single_click(&self) -> bool {
            self.target.shortcuts.single_click
        }
    }

    type Press = (HistoryHit, Option<MacHistoryShortcut>);

    #[derive(Default)]
    pub(in crate::view) struct FirstClick {
        first: Option<Press>,
        pressed: Option<Press>,
        toolbar: Option<HoverPress>,
    }

    impl FirstClick {
        pub(in crate::view) fn mouse_down(&mut self, down: &gpui::MouseDownEvent) {
            // A child control or a drag can swallow the eventual click. Clear
            // the old pair at the start of every new pointer sequence.
            self.pressed = None;
            self.toolbar = None;
            if !continues_double_click(down) {
                self.first = None;
            }
        }
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) struct Selection {
        pub(crate) ids: Vec<String>,
        pub(crate) favorite: bool,
        pub(crate) mode: Mode,
    }

    #[derive(Clone)]
    pub(crate) struct HoverOffer {
        pub(crate) row: HoverRow,
        pub(crate) mode: Mode,
        pub(crate) target: Destination,
        pub(crate) stamp: Option<MacHistoryShortcut>,
    }

    pub(crate) struct HoverPress {
        offer: HoverOffer,
        ticket: NativeClipboardActionRequest,
        origin: gpui::Point<gpui::Pixels>,
    }

    impl HoverOffer {
        pub(crate) fn button(self, invoke: impl Fn(&Self, HoverGesture<'_>, &Window, &mut App) + 'static) -> HoverPaste {
            HoverPaste {
                title: format!("{} {}", tr("粘贴到", "Paste to"), self.target.name),
                gesture: Rc::new(move |event, window, cx| invoke(&self, event, window, cx)),
            }
        }

        // Never replace an expired click with a copy, the current selection,
        // or a fresh destination. The row may have been recycled between frames.
        pub(crate) fn gesture(
            &self,
            armed: &mut Option<HoverPress>,
            current: Option<&HoverRow>,
            event: HoverGesture<'_>,
            host: Arc<HostState>,
            window: &Window,
            cx: &mut App,
        ) -> Result<(), String> {
            let original = armed.take();
            if current != Some(&self.row) || !window.is_window_active() || cx.has_active_drag()
                || crate::macos_menu_url::masked(cx) || crate::editor::has_active_input_windows()
                || !host.macos_list_action_ready(None)
                || !can_return(&self.target, macos_return::destination(&host), self.mode, false)
                || self.stamp.as_ref().is_some_and(|s| !s.current(&host))
            {
                return Ok(());
            }
            match event {
                HoverGesture::Press(down) if hover_press(down) => {
                    *armed = Some(HoverPress {
                        offer: self.clone(),
                        ticket: host.capture_native_clipboard_action(None)?,
                        origin: down.position,
                    });
                }
                HoverGesture::Release(ClickEvent::Mouse(mouse)) => {
                    let Some(before) = original else { return Ok(()); };
                    if !hover_press(&mouse.down) || mouse.up.button != MouseButton::Left
                        || mouse.up.modifiers.modified() || mouse.up.modifiers.function
                        || before.origin != mouse.down.position || before.offer.target != self.target
                        || before.offer.mode != self.mode
                        || !hover_release(&before.offer.row, &self.row,
                            host.is_native_clipboard_action_current(&before.ticket),
                            gpui::point(mouse.up.position.x - mouse.down.position.x,
                                mouse.up.position.y - mouse.down.position.y))
                    {
                        return Ok(());
                    }
                    let gesture = match (&self.row.favorite, before.offer.stamp) {
                        (Some(favorite), None) => HistoryGesture::HoverFavorite(favorite.revision.clone()),
                        (None, Some(stamp)) => HistoryGesture::HoverHistory(stamp),
                        _ => return Ok(()),
                    };
                    Selection {
                        ids: vec![self.row.id.clone()],
                        favorite: self.row.favorite.is_some(),
                        mode: self.mode,
                    }.paste_checked(host, self.target.clone(), false, None, Some(gesture), cx)?;
                }
                _ => {}
            }
            Ok(())
        }
    }

    impl Selection {
        pub(crate) fn paste_result(
            self,
            host: Arc<HostState>,
            target: Destination,
            result: cliphost_core::host::MacListPaste,
            cx: &mut App,
        ) -> Result<(), String> {
            self.paste_with_batch(host, target, true, Some(result), cx)
        }

        pub(crate) fn paste(
            self,
            host: Arc<HostState>,
            target: Destination,
            plain: bool,
            cx: &mut App,
        ) -> Result<(), String> {
            self.paste_with_batch(host, target, plain, None, cx)
        }

        pub(in crate::view) fn paste_with_batch(
            self,
            host: Arc<HostState>,
            target: Destination,
            plain: bool,
            batch: Option<cliphost_core::host::MacListPaste>,
            cx: &mut App,
        ) -> Result<(), String> {
            self.paste_checked(host, target, plain, batch, None, cx)
        }

        fn paste_checked(
            self,
            host: Arc<HostState>,
            target: Destination,
            plain: bool,
            batch: Option<cliphost_core::host::MacListPaste>,
            shortcut: Option<HistoryGesture>,
            cx: &mut App,
        ) -> Result<(), String> {
            if cx.has_active_drag()
                || crate::editor::has_active_input_windows()
                || !host.macos_list_action_ready(batch.as_ref())
                || !can_return(&target, macos_return::destination(&host), self.mode, plain)
            {
                return Err(tr(
                    "粘贴目标或列表已变化，请从目标应用重新唤出。",
                    "The target or list changed. Reopen from the destination app.",
                )
                .into());
            }
            macos_return::paste(
                host,
                target,
                self.ids,
                self.favorite,
                plain,
                batch,
                shortcut,
                cx,
            )
        }
    }

    impl ClipboardPreview {
        pub(in crate::view) fn history_offer(
            &self,
            target: &Destination,
            window: &Window,
            cx: &App,
        ) -> Option<Rc<HistoryOffer>> {
            let keys = target.shortcuts;
            if !self.history_active()
                || self.lan_companion_is_open(cx)
            {
                return None;
            }
            let numbers = if keys.numbers
                && self
                    .macos_digit_copy(window, cx)
                    .inactive_reason()
                    .is_none()
            {
                self.page
                    .rows
                    .iter()
                    .take(10)
                    .map(|row| row.item.id.clone())
                    .collect()
            } else {
                Vec::new()
            };
            Some(Rc::new(HistoryOffer {
                target: target.clone(),
                generation: self.page_generation,
                session: self.native_session,
                numbers,
                enter: if keys.enter {
                    self.return_selection(window, cx)
                        .filter(|s| !s.favorite && s.mode.permits(false))
                } else {
                    None
                },
                stamp: self.history_shortcut_stamp.clone(),
            }))
        }

        fn toolbar_history_row(&self, index: usize, cx: &App) -> Option<HoverRow> {
            if !self.history_active() || self.exit_pending || self.loading
                || self.page_generation != self.generation || self.selected_ids.len() > 1
                || self.phrases.picking_source || self.native_drag_over.is_some()
                || self.history_content_drag.as_ref().is_some_and(|drag| drag.active())
                || self.image_ocr_pending.is_some() || self.main_transition_pending
                || self.lan_companion_is_open(cx) || self.editor_is_open(cx)
                || !self.macos_history_drag_ready(cx) || crate::macos_menu_url::masked(cx)
                || cx.has_active_drag() || crate::editor::has_active_input_windows()
            {
                return None;
            }
            let row = &self.page.rows.get(index)?.item;
            (!row.id.is_empty()).then(|| HoverRow {
                id: row.id.clone(), index, generation: self.page_generation,
                session: self.native_session, favorite: None,
            })
        }

        pub(in crate::view) fn history_toolbar_paste(
            &self, shown: &HistoryOffer, index: usize, id: &str, cx: &Context<Self>,
        ) -> Option<HoverPaste> {
            let row = self.toolbar_history_row(index, cx)?;
            if row.id != id || row.session != shown.session || row.generation != shown.generation {
                return None;
            }
            let item = &self.page.rows[index].item;
            let mode = Mode::for_items(false,
                [(item.kind.as_str(), false, item.file_count, item.file_paths.len())])?;
            let offer = HoverOffer {
                row, mode, target: shown.target.clone(), stamp: Some(shown.stamp.clone()?),
            };
            let weak = cx.weak_entity();
            Some(offer.button(move |offer, event, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    let Some(host) = this.model.host() else { return; };
                    let current = this.toolbar_history_row(index, cx)
                        .filter(|_| !this.native_suppress_click.is_some_and(|until| std::time::Instant::now() < until));
                    if let Err(message) = offer.gesture(&mut this.first_history_click.toolbar,
                        current.as_ref(), event, host, window, cx)
                    {
                        this.error = Some(message);
                        cx.notify();
                    }
                });
            }))
        }

        fn return_history_item(
            &mut self,
            offer: &HistoryOffer,
            stamp: Option<MacHistoryShortcut>,
            index: usize,
            id: &str,
            window: &Window,
            cx: &mut Context<Self>,
        ) {
            let stale = || {
                tr(
                    "列表或目标已变化，请重新打开历史。",
                    "History or the destination changed. Reopen history.",
                )
                .to_owned()
            };
            let result = (|| {
                let host = self.model.host().ok_or_else(stale)?;
                if self.generation != offer.generation
                    || self.native_session != offer.session
                    || self.lan_companion_is_open(cx)
                    || self
                        .page
                        .rows
                        .get(index)
                        .is_none_or(|row| row.item.id != id)
                {
                    return Err(stale());
                }
                let selected = self
                    .return_selection(window, cx)
                    .filter(|s| !s.favorite && s.ids.len() == 1 && s.ids[0] == id)
                    .ok_or_else(stale)?;
                let Some(stamp) = stamp.filter(|stamp| stamp.current(&host)) else {
                    self.refresh_with_delay(std::time::Duration::ZERO, cx);
                    return Err(stale());
                };
                selected.paste_checked(
                    host,
                    offer.target.clone(),
                    false,
                    None,
                    Some(HistoryGesture::Row(stamp)),
                    cx,
                )
            })();
            if let Err(message) = result {
                self.error = Some(message);
            }
        }

        pub(in crate::view) fn press_history_row(
            &mut self,
            offer: &HistoryOffer,
            index: usize,
            id: &str,
            down: &gpui::MouseDownEvent,
            window: &Window,
            cx: &App,
        ) {
            if down.button == MouseButton::Left
                && down.click_count == 1
                && !down.modifiers.modified()
                && window.is_window_active()
                && !self.search.read(cx).is_composing()
                && !self.list_overlay_open()
                && !self.lan_companion_is_open(cx)
                && !self.editor_is_open(cx)
                && !cx.has_active_drag()
                && self.history_active()
                && self.native_session == offer.session
                && self.generation == offer.generation
                && self.page.rows.get(index).is_some_and(|r| r.item.id == id)
                && self.model.host().is_some_and(|host| {
                    macos_return::destination(&host).as_ref() == Some(&offer.target)
                })
            {
                self.first_history_click.pressed =
                    Some((offer.hit(index, id), offer.stamp.clone()));
            }
        }

        pub(in crate::view) fn history_click_return(
            &mut self,
            offer: Option<&HistoryOffer>,
            index: usize,
            id: &str,
            event: &ClickEvent,
            window: &Window,
            cx: &mut Context<Self>,
        ) -> bool {
            let bare = matches!(event, ClickEvent::Mouse(mouse)
                if mouse.down.button == MouseButton::Left && mouse.up.button == MouseButton::Left
                    && !mouse.down.modifiers.modified() && !mouse.up.modifiers.modified());
            let shown = offer.filter(|s| s.target.shortcuts.pointer());
            let hit = shown.map(|s| (s.hit(index, id), s.stamp.clone()));
            let ready = bare
                && shown.is_some()
                && self
                    .return_selection(window, cx)
                    .is_some_and(|s| !s.favorite && s.ids.len() == 1 && s.ids[0] == id);
            let pressed = self.first_history_click.pressed.take();
            let step = if pressed.is_some() || shown.is_some_and(HistoryOffer::single_click) {
                self.first_history_click.first = None;
                single_step(pressed, hit.map(|(hit, _)| hit), event.click_count(), ready)
            } else {
                click_step(
                    &mut self.first_history_click.first,
                    hit,
                    event.click_count(),
                    ready,
                )
            };
            match step {
                ClickStep::Ordinary => return false,
                ClickStep::Select => {}
                ClickStep::Paste(stamp) => {
                    if let Some(offer) = shown {
                        self.return_history_item(offer, stamp, index, id, window, cx);
                    }
                }
            }
            true
        }

        pub(in crate::view) fn history_number_return(
            &mut self,
            offer: Option<&HistoryOffer>,
            index: usize,
            window: &Window,
            cx: &mut Context<Self>,
        ) -> bool {
            let Some(offer) = offer.filter(|s| s.target.shortcuts.numbers) else {
                return false;
            };
            if digit_matches(&offer.numbers, index, &self.selected_id) {
                self.return_history_item(
                    offer,
                    offer.stamp.clone(),
                    index,
                    &offer.numbers[index],
                    window,
                    cx,
                );
            } else {
                self.error = Some(
                    tr(
                        "历史顺序已变化，请重新选择。",
                        "History changed. Select the item again.",
                    )
                    .into(),
                );
            }
            true
        }

        // This path is reached only from the history list's unmodified
        // Return handler. The ordinary copy behavior remains the default.
        pub(in crate::view) fn history_enter_return(
            &mut self,
            offer: Option<&HistoryOffer>,
            event: &KeyDownEvent,
            window: &Window,
            cx: &mut Context<Self>,
        ) -> bool {
            let Some(shown) = offer.filter(|s| s.target.shortcuts.enter) else {
                return false;
            };
            if !bare_return(
                &event.keystroke.key,
                &event.keystroke.modifiers,
                event.is_held,
            ) || self.search.read(cx).is_composing()
                || !self.focus.is_focused(window)
            {
                return true;
            }
            let stale = || {
                tr(
                    "历史选区或目标已变化，请重新选择。",
                    "The selection or destination changed. Select the items again.",
                )
                .to_owned()
            };
            let result = (|| {
                let host = self.model.host().ok_or_else(stale)?;
                let selected = self
                    .return_selection(window, cx)
                    .filter(|s| {
                        !s.favorite && s.mode.permits(false) && Some(s) == shown.enter.as_ref()
                    })
                    .ok_or_else(stale)?;
                if self.generation != shown.generation
                    || self.native_session != shown.session
                    || self.lan_companion_is_open(cx)
                {
                    return Err(stale());
                }
                let Some(stamp) = shown.stamp.clone().filter(|page| page.current(&host)) else {
                    self.refresh_with_delay(std::time::Duration::ZERO, cx);
                    return Err(stale());
                };
                selected.paste_checked(
                    host,
                    shown.target.clone(),
                    false,
                    None,
                    Some(HistoryGesture::Enter(stamp)),
                    cx,
                )
            })();
            if let Err(message) = result {
                self.error = Some(message);
            }
            cx.notify();
            true
        }

        fn return_selection(&self, window: &Window, cx: &App) -> Option<Selection> {
            let list = self.macos_list_edit_target(window, cx)?;
            if !self.macos_history_drag_ready(cx)
                || self.phrases.picking_source
                || self.native_drag_over.is_some()
                || cx.has_active_drag()
                || self.image_ocr_pending.is_some()
                || self.main_transition_pending
                || self.editor_is_open(cx)
                || crate::editor::has_active_input_windows()
            {
                return None;
            }
            if list == ListEditTarget::History {
                return self.macos_return_history(cx);
            }
            let view = self.favorites.as_ref()?.read(cx);
            let id = favorite_id(
                list,
                &self.phrases.selected,
                view.macos_return_selected_id(),
            )?;
            if list == ListEditTarget::Sidebar && !self.phrases.return_row_ready(id) {
                return None;
            }
            view.macos_return_favorite(id)
        }

        pub(in crate::view) fn macos_return_key(
            &mut self,
            event: &KeyDownEvent,
            target: &Destination,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> bool {
            let Some(plain) = shortcut(
                &event.keystroke.key,
                &event.keystroke.modifiers,
                event.is_held,
            ) else {
                return false;
            };
            let Some(selection) = self
                .return_selection(window, cx)
                .filter(|s| s.mode.permits(plain))
            else {
                return false;
            };
            if plain && matches!(selection.mode, Mode::Mixed { .. }) {
                self.mac_history_text_output(Some(target.clone()), window, cx);
                return true;
            }
            let Some(host) = self.model.host() else {
                return false;
            };
            let favorite = selection.favorite;
            if let Err(message) = selection.paste(host, target.clone(), plain, cx) {
                if favorite {
                    if let Some(view) = &self.favorites {
                        view.update(cx, |view, cx| view.macos_return_error(message, cx));
                    }
                } else {
                    self.error = Some(message);
                }
            }
            cx.notify();
            true
        }

        pub(in crate::view) fn macos_return_hint(
            &self,
            target: &Destination,
            window: &Window,
            cx: &App,
        ) -> Div {
            let tokens = self.clipboard_tokens();
            let theme = tokens.theme(self.dark);
            let selection = self.return_selection(window, cx);
            let numbers = target.shortcuts.numbers
                && !self.lan_companion_is_open(cx)
                && self
                    .macos_digit_copy(window, cx)
                    .inactive_reason()
                    .is_none();
            let history = self.history_active() && !self.lan_companion_is_open(cx);
            let pointer = target.shortcuts.pointer() && history;
            let enter = target.shortcuts.enter && history;
            let title = if selection.is_some() || numbers || pointer {
                tr("粘贴到", "Paste to")
            } else {
                tr("选中列表项后粘贴到", "Select an item to paste to")
            };
            div()
                .flex()
                .flex_none()
                .items_center()
                .h(px(22.))
                .px(px(8.))
                .gap(px(8.))
                .text_size(px(11.))
                .bg(color(&theme.secondary))
                .text_color(color(&theme.text_secondary))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(format!("{title} {}", target.name)),
                )
                .when(numbers, |bar| {
                    bar.child(
                        div()
                            .flex_none()
                            .text_color(color(&theme.accent))
                            .child("1–9 / 0"),
                    )
                })
                .when(pointer, |bar| {
                    bar.child(div().flex_none().text_color(color(&theme.accent)).child(
                        if target.shortcuts.single_click {
                            tr("单击", "Click")
                        } else {
                            tr("双击", "Double-click")
                        },
                    ))
                })
                .when_some(selection, |bar, selection| {
                    bar.when(selection.mode.permits(false), |bar| {
                        bar.child(div().flex_none().text_color(color(&theme.accent)).child(
                            if enter && !selection.favorite {
                                "↩"
                            } else {
                                "⌘↩"
                            },
                        ))
                    })
                    .when(
                        selection.mode.permits(true)
                            && (!selection.mode.permits(false) || (!numbers && !pointer)),
                        |bar| {
                            bar.child(div().flex_none().child(tr("纯文本 ⇧⌘↩", "Plain text ⇧⌘↩")))
                        },
                    )
                })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_hover_paste_requires_a_single_unmodified_press_and_a_stationary_release() {
        let mut down = gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            click_count: 1,
            ..Default::default()
        };
        assert!(hover_press(&down));
        down.first_mouse = true;
        assert!(!hover_press(&down));
        down.first_mouse = false;
        down.modifiers.platform = true;
        assert!(!hover_press(&down));
        down.modifiers = Default::default();
        down.modifiers.function = true;
        assert!(!hover_press(&down));
        down.modifiers = Default::default();
        down.click_count = 2;
        assert!(!hover_press(&down));
        down.click_count = 1;
        down.button = gpui::MouseButton::Right;
        assert!(!hover_press(&down));
        let row = HoverRow {
            id: "visible".into(), session: 15, generation: 4, index: 3, favorite: None,
        };
        let motion = |x, y| gpui::point(gpui::px(x), gpui::px(y));
        assert!(hover_release(&row, &row, true, motion(-1., 2.)));
        assert!(!hover_release(&row, &row, true, motion(3., 3.)));
        assert!(!hover_release(&row, &row, false, motion(0., 0.)));
        for stale in [
            HoverRow { session: 16, ..row.clone() },
            HoverRow { generation: 5, ..row.clone() },
            HoverRow { index: 2, ..row.clone() },
            HoverRow { id: "replaced".into(), ..row.clone() },
        ] {
            assert!(!hover_release(&row, &stale, true, motion(0., 0.)));
        }
    }

    #[test]
    fn macos_hover_paste_does_not_follow_changed_favorites_or_another_occurrence() {
        let stamp = FavoriteStamp {
            revision: "a".into(), preview: "v1".into(), occurrence: "left".into(), dialog: 4,
        };
        let row = HoverRow {
            id: "shared".into(), session: 1, generation: 2, index: 3, favorite: Some(stamp.clone()),
        };
        let same = gpui::point(gpui::px(0.), gpui::px(0.));
        assert!(hover_release(&row, &row, true, same));
        for favorite in [
            None,
            Some(FavoriteStamp { revision: "b".into(), ..stamp.clone() }),
            Some(FavoriteStamp { preview: "v2".into(), ..stamp.clone() }),
            Some(FavoriteStamp { occurrence: "right".into(), ..stamp.clone() }),
            Some(FavoriteStamp { dialog: 5, ..stamp.clone() }),
        ] {
            let stale = HoverRow { favorite, ..row.clone() };
            assert!(!hover_release(&row, &stale, true, same));
        }
    }

    #[test]
    fn macos_return_unrelated_mouse_down_retires_the_first_click_before_bubbling() {
        let mut event = gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            click_count: 2,
            ..Default::default()
        };
        assert!(continues_double_click(&event));
        event.click_count = 1;
        assert!(!continues_double_click(&event));
        event.click_count = 2;
        event.modifiers.platform = true;
        assert!(!continues_double_click(&event));
        event.modifiers = Default::default();
        event.button = gpui::MouseButton::Right;
        assert!(!continues_double_click(&event));
    }

    #[test]
    fn macos_return_single_click_keeps_the_pressed_target_row_and_page() {
        let hit = HistoryHit {
            target: 20,
            session: 7,
            generation: 8,
            index: 4,
            id: "row".into(),
        };
        let press = || Some((hit.clone(), 77));
        assert_eq!(
            single_step(press(), Some(hit.clone()), 1, true),
            ClickStep::Paste(77)
        );
        for stale in [
            None,
            Some(HistoryHit {
                target: 19,
                ..hit.clone()
            }),
            Some(HistoryHit {
                session: 6,
                ..hit.clone()
            }),
            Some(HistoryHit {
                generation: 9,
                ..hit.clone()
            }),
            Some(HistoryHit {
                index: 3,
                ..hit.clone()
            }),
            Some(HistoryHit {
                id: "other".into(),
                ..hit.clone()
            }),
        ] {
            assert_eq!(single_step(press(), stale, 1, true), ClickStep::Select);
        }
        for count in [0, 2, 3] {
            assert_eq!(
                single_step(press(), Some(hit.clone()), count, true),
                ClickStep::Select
            );
        }
        assert_eq!(
            single_step(press(), Some(hit.clone()), 1, false),
            ClickStep::Select
        );
        assert_eq!(
            single_step::<u8>(None, Some(hit), 1, true),
            ClickStep::Select
        );
        assert_eq!(single_step::<u8>(None, None, 1, true), ClickStep::Ordinary);
    }

    #[test]
    fn macos_return_enter_is_distinct_from_command_return_and_ignores_repeats() {
        let bare = gpui::Modifiers::default();
        assert!(bare_return("enter", &bare, false));
        assert!(!bare_return("enter", &bare, true));
        assert!(!bare_return("space", &bare, false));
        for modifier in [
            gpui::Modifiers {
                platform: true,
                ..bare
            },
            gpui::Modifiers {
                shift: true,
                ..bare
            },
            gpui::Modifiers {
                control: true,
                ..bare
            },
            gpui::Modifiers {
                function: true,
                ..bare
            },
            gpui::Modifiers { alt: true, ..bare },
        ] {
            assert!(!bare_return("enter", &modifier, false));
        }
    }

    #[test]
    fn macos_return_double_click_needs_the_same_visible_history_row_twice() {
        let item = HistoryHit {
            target: 20,
            session: 7,
            generation: 8,
            index: 4,
            id: "row".into(),
        };
        let mut first = None;
        let current = || Some((item.clone(), 10));
        assert_eq!(click_step(&mut first, None, 1, true), ClickStep::Ordinary);
        assert_eq!(
            click_step(&mut first, current(), 2, true),
            ClickStep::Select
        );
        assert_eq!(
            click_step(&mut first, current(), 1, true),
            ClickStep::Select
        );
        assert_eq!(
            click_step(&mut first, Some((item.clone(), 12)), 2, true),
            ClickStep::Paste(10)
        );
        assert_eq!(
            click_step(&mut first, current(), 2, true),
            ClickStep::Select
        );
        assert_eq!(
            click_step(&mut first, current(), 3, true),
            ClickStep::Select
        );
        for stale in [
            HistoryHit {
                target: 21,
                ..item.clone()
            },
            HistoryHit {
                session: 9,
                ..item.clone()
            },
            HistoryHit {
                generation: 10,
                ..item.clone()
            },
            HistoryHit {
                index: 3,
                ..item.clone()
            },
            HistoryHit {
                id: "other".into(),
                ..item.clone()
            },
        ] {
            click_step(&mut first, current(), 1, true);
            assert_eq!(
                click_step(&mut first, Some((stale, 11)), 2, true),
                ClickStep::Select
            );
        }
        click_step(&mut first, current(), 1, true);
        assert_eq!(click_step(&mut first, None, 2, true), ClickStep::Select);
        for (down, up) in [(false, true), (true, false), (false, false)] {
            click_step(&mut first, current(), 1, down);
            assert_eq!(click_step(&mut first, current(), 2, up), ClickStep::Select);
        }
    }

    #[test]
    fn macos_return_number_shortcuts_require_the_rendered_order() {
        let mut rows = (0..12).map(|i| format!("record-{i}")).collect::<Vec<_>>();
        assert!(digit_matches(&rows, 0, "record-0"));
        assert!(digit_matches(&rows, 9, "record-9"));
        assert!(!digit_matches(&rows, 10, "record-10"));
        assert!(!digit_matches(&[], 0, "record-0"));
        rows.swap(0, 1);
        assert!(!digit_matches(&rows, 0, "record-0"));
        rows[1].clear();
        assert!(!digit_matches(&rows, 1, ""));
    }

    #[test]
    fn macos_return_shortcut_is_explicit_and_ignores_repeats() {
        let cmd = gpui::Modifiers {
            platform: true,
            ..Default::default()
        };
        let plain = gpui::Modifiers { shift: true, ..cmd };
        assert_eq!(shortcut("enter", &cmd, false), Some(false));
        assert_eq!(shortcut("enter", &plain, false), Some(true));
        assert_eq!(shortcut("enter", &plain, true), None);
        assert_eq!(shortcut("c", &cmd, false), None);
        for m in [
            gpui::Modifiers::default(),
            gpui::Modifiers { alt: true, ..cmd },
            gpui::Modifiers {
                function: true,
                ..plain
            },
            gpui::Modifiers {
                control: true,
                ..cmd
            },
        ] {
            assert_eq!(shortcut("enter", &m, false), None);
        }
    }

    #[test]
    fn macos_return_routes_focus_and_rejects_replaced_targets() {
        use ListEditTarget::*;
        assert_eq!(favorite_id(Sidebar, "side", "page"), Some("side"));
        assert_eq!(favorite_id(Favorites, "side", "page"), Some("page"));
        assert_eq!(favorite_id(Sidebar, "", "page"), None);
        assert_eq!(favorite_id(History, "side", "page"), None);
        let target = ("Editor", 1);
        assert!(can_return(&target, Some(target), Mode::WithPlainText, true));
        assert!(!can_return(
            &target,
            Some(("Editor", 2)),
            Mode::Original,
            false
        ));
        assert!(!can_return(&target, None, Mode::Original, false));
        assert!(!can_return(&target, Some(target), Mode::Original, true));
    }

    #[test]
    fn macos_history_text_return_accepts_media_without_granting_extra_file_access() {
        let text = ("LinkClipItem", false, 0, 0);
        let image = ("ImageClipItem", false, 0, 0);
        let file = ("FileClipItem", false, 51, 1);
        let target = ("Notes", 1);
        let mixed = Mode::for_items(false, [image, text]).unwrap();
        assert!(can_return(&target, Some(target), mixed, true));
        assert!(can_return(&target, Some(target), mixed, false));
        assert!(!can_return(&target, Some(("Notes", 2)), mixed, true));
        assert!(!can_return(&target, None, mixed, true));
        for rows in [[file, text], [text, file]] {
            let mode = Mode::for_items(false, rows).unwrap();
            assert!(mode.permits(true));
            assert!(!mode.permits(false));
            assert_eq!(Mode::for_items(true, rows), None);
        }
        assert_eq!(Mode::for_items(false, [file, image]), None);
        assert!(!Mode::for_items(false, [image, image])
            .unwrap()
            .permits(true));
    }

    #[test]
    fn macos_return_menu_limits_files_records_and_plain_text() {
        let text = ("TextClipItem", false, 0, 0);
        let image = ("ImageClipItem", false, 0, 0);
        let file = ("FileClipItem", false, 20, 1);
        assert_eq!(
            Mode::for_items(false, [text; 50]),
            Some(Mode::WithPlainText)
        );
        assert_eq!(
            Mode::for_items(false, [text, file, image]),
            Some(Mode::Mixed { original: true })
        );
        assert_eq!(Mode::for_items(false, [text; 51]), None);
        assert_eq!(Mode::for_items(false, [file; 3]), None);
        assert_eq!(Mode::for_items(false, []), None);
        assert_eq!(Mode::for_items(true, [text; 2]), None);
        assert_eq!(Mode::for_items(true, [("File", false, 0, 51)]), None);
        assert_eq!(
            Mode::for_items(true, [("Directory", false, 1, 1)]),
            Some(Mode::Original)
        );
        assert_eq!(Mode::for_items(true, [("Text", true, 0, 0)]), None);
        for kind in [
            "Action",
            "QuickerAction",
            "Command",
            "FavoriteClipItem",
            "Steps",
            "",
        ] {
            assert_eq!(Mode::for_items(false, [text, (kind, false, 0, 0)]), None);
        }
        for kind in ["Text", "Html", "QQRichText", "Link"] {
            assert_eq!(
                Mode::for_items(true, [(kind, false, 0, 0)]),
                Some(Mode::WithPlainText)
            );
        }
    }
}
