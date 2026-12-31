//! Type to filter when the history, favorites or gallery list has focus.
//! GPUI dispatches shortcuts before sending text to the platform input handler.
//! Never treat the raw keystroke (including a pinyin key) as committed text.
use super::*;
use gpui::InputHandler;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum List {
    History { digit_shortcuts: bool },
    Favorites,
    Gallery,
}

impl List {
    fn accepts(self, text: &str, empty: bool) -> bool {
        if text.is_empty() || text.chars().any(char::is_control) {
            return false;
        }
        // The original key handler already had first refusal. Held digits,
        // missing rows and temporary loading must not turn into a new query.
        !(empty
            && matches!(
                self,
                Self::History {
                    digit_shortcuts: true
                }
            )
            && matches!(text.as_bytes(), [b'0'..=b'9']))
    }
}

pub(crate) fn host_available(host: &cliphost_core::HostState) -> bool {
    let state = host.hide_snapshot();
    host.native_clipboard_list_presented()
        && !state.spa_modal_open
        && !state.has_open_host_overlay
        && !state.is_layout_busy
        && !state.move_interaction_active
}

#[derive(Clone)]
pub(super) struct Binding {
    focus: FocusHandle,
    current: Rc<dyn Fn(&App) -> Option<List>>,
    pub(super) last_commit: Option<std::time::Instant>,
}

impl SearchInput {
    pub(crate) fn bind_list_search(
        &mut self,
        focus: FocusHandle,
        current: impl Fn(&App) -> Option<List> + 'static,
    ) {
        self.list_search = Some(Binding {
            focus,
            current: Rc::new(current),
            last_commit: None,
        });
    }

    // Typing directly into a list deliberately leaves the row focused.
    // Let a short pause between keystrokes outlast the pointer leave.
    pub(crate) fn blocks_auto_fold(&self, window: &Window) -> bool {
        self.is_composing()
            || (window.is_window_active()
                && (self.focus.is_focused(window)
                    || self.list_search.as_ref().is_some_and(|binding| {
                        binding.focus.is_focused(window)
                            && binding.last_commit.is_some_and(|at| {
                                at.elapsed() < std::time::Duration::from_millis(1200)
                            })
                    })))
    }

    pub(crate) fn list_search_backspace(&mut self, cx: &mut Context<Self>) {
        if !self.read_only && remove_last(&mut self.state) {
            self.last_line = None;
            self.committed_changed(cx);
        }
    }
}

fn remove_last(state: &mut TextState) -> bool {
    if state.marked.is_some() || state.text.is_empty() {
        return false;
    }
    state.move_to(state.text.len());
    state.select_to(state.previous());
    state.replace(None, "");
    true
}

impl Binding {
    pub(super) fn register(
        &self,
        input: &Entity<SearchInput>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &App,
    ) {
        if self.focus.is_focused(window) {
            window.handle_input(
                &self.focus,
                ListHandler {
                    binding: self.clone(),
                    field: input.clone(),
                    handler: ElementInputHandler::new(bounds, input.clone()),
                },
                cx,
            );
        }
    }
}

struct ListHandler {
    binding: Binding,
    field: Entity<SearchInput>,
    handler: ElementInputHandler<SearchInput>,
}

impl ListHandler {
    // The platform may keep the previous frame's handler until the next draw.
    // Always check the live owner, including menus opened between two events.
    fn current(&self, window: &Window, cx: &App) -> Option<List> {
        let field = self.field.read(cx);
        if !window.is_window_active()
            || cx.has_active_drag()
            || field.read_only
            || !(self.binding.focus.is_focused(window) || field.focus.is_focused(window))
        {
            return None;
        }
        (self.binding.current)(cx)
    }

    fn prepare(
        &self,
        text: &str,
        range: &mut Option<Range<usize>>,
        window: &Window,
        cx: &App,
    ) -> bool {
        let Some(list) = self.current(window, cx) else {
            return false;
        };
        let input = self.field.read(cx);
        if input.focus.is_focused(window) || input.is_composing() {
            return true;
        }
        if !list.accepts(text, input.state.text.is_empty()) {
            return false;
        }
        // Ignore a selection left by the last click in the field. List input
        // always appends, even after a mouse edit in the middle of the query.
        *range = Some(tail(&input.state.text));
        true
    }
}

fn tail(text: &str) -> Range<usize> {
    let end = text.encode_utf16().count();
    end..end
}

impl InputHandler for ListHandler {
    fn selected_text_range(
        &mut self,
        ignore: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<UTF16Selection> {
        self.current(window, cx)?;
        let input = self.field.read(cx);
        if self.binding.focus.is_focused(window) && !input.is_composing() {
            return Some(UTF16Selection {
                range: tail(input.text()),
                reversed: false,
            });
        }
        self.handler.selected_text_range(ignore, window, cx)
    }

    fn marked_text_range(&mut self, window: &mut Window, cx: &mut App) -> Option<Range<usize>> {
        self.current(window, cx)?;
        self.handler.marked_text_range(window, cx)
    }

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<String> {
        self.current(window, cx)?;
        self.handler.text_for_range(range, adjusted, window, cx)
    }

    fn replace_text_in_range(
        &mut self,
        mut range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.prepare(text, &mut range, window, cx) {
            self.handler.replace_text_in_range(range, text, window, cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        mut range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.prepare(text, &mut range, window, cx) {
            // Hand composition to the real search field. Its selection,
            // candidate position and Enter/Escape handling remain authoritative.
            self.field.read(cx).focus.focus(window);
            self.handler
                .replace_and_mark_text_in_range(range, text, selection, window, cx);
        }
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut App) {
        if self.current(window, cx).is_some() {
            self.handler.unmark_text(window, cx);
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Bounds<Pixels>> {
        self.current(window, cx)?;
        self.handler.bounds_for_range(range, window, cx)
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<usize> {
        self.current(window, cx)?;
        self.handler.character_index_for_point(point, window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_list_search_keeps_digits_for_history_shortcuts_until_searching() {
        let history = List::History {
            digit_shortcuts: true,
        };
        for digit in 0..=9 {
            let key = digit.to_string();
            assert!(!history.accepts(&key, true));
            assert!(history.accepts(&key, false));
            assert!(List::Favorites.accepts(&key, true));
            assert!(List::Gallery.accepts(&key, true));
            assert!(List::History {
                digit_shortcuts: false
            }
            .accepts(&key, true));
        }
        for value in ["", "\t", "\r", "a\nb", "\u{1b}"] {
            assert!(!history.accepts(value, false));
        }
        for value in ["照片", "A", "é", "１２", "2026", "🧑🏿‍💻"] {
            assert!(history.accepts(value, true));
        }
    }

    #[test]
    fn macos_list_search_appends_after_selection_and_backspaces_whole_graphemes() {
        let mut state = TextState::default();
        state.replace(None, "a👨‍👩‍👧‍👦");
        state.select_to(0);
        state.replace(Some(tail(&state.text)), "e\u{301}");
        assert_eq!(state.text, "a👨‍👩‍👧‍👦e\u{301}");
        state.move_to(0);
        assert!(remove_last(&mut state));
        assert_eq!(state.text, "a👨‍👩‍👧‍👦");
        assert!(remove_last(&mut state));
        assert_eq!(state.text, "a");
        assert!(remove_last(&mut state));
        assert!(!remove_last(&mut state));
    }

    #[test]
    fn macos_list_search_marked_text_replaces_only_the_composition() {
        let mut state = TextState::default();
        state.replace(None, "📎项目");
        let end = tail(&state.text);
        assert_eq!(end, 4..4);
        state.replace_marked(Some(end), "tu", Some(2..2));
        assert!(!remove_last(&mut state));
        state.replace_marked(None, "tu pian", Some(7..7));
        state.replace(None, "图片");
        assert_eq!(state.text, "📎项目图片");
        assert!(state.marked.is_none());
    }
}
