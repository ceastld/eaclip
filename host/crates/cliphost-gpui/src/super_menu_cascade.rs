//! Keep one visible card per depth. Hover intent, pending loads and painted
//! positions have different lifetimes and must not share an input identity.
use super::{
    enabled, expandable, motion, Column, Context, Duration, Instant, Rect, SuperMenuWindow, Task,
    Value,
};

const OPEN: Duration = Duration::from_millis(85);
const SWITCH: Duration = Duration::from_millis(65);
const CLOSE: Duration = Duration::from_millis(115);
const CROSSING: Duration = Duration::from_millis(190);
const SLIDE: Duration = Duration::from_millis(110);
// Window actions are local and adjacent rows share the same panel. A short
// dwell filters a sweep without making every deliberate move wait for a fade.
const WINDOW_OPEN: Duration = Duration::from_millis(40);
const WINDOW_SWITCH: Duration = Duration::from_millis(22);
const WINDOW_CROSSING: Duration = Duration::from_millis(140);
const WINDOW_SLIDE: Duration = Duration::from_millis(92);
pub(super) const WINDOW_ENTER: Duration = Duration::from_millis(76);
pub(super) const SHOW_LOADING: Duration = Duration::from_millis(140);

fn expand_on_hover(node: &Value, file_dialog: bool, click_actions: bool) -> bool {
    // A folder is a destination in Open / Save As. Leave its children on
    // the disclosure arrow, but still expand groups such as Open folders.
    expandable(node) && !(file_dialog && super::browser_workspace::browse_path(node).is_some())
        && !(click_actions && super::window_visual(node).is_some())
}

#[derive(Clone, Debug)]
pub(super) struct Branch {
    parent: String,
    collection: &'static str,
    anchor_y: f32,
    first: bool,
    pub(super) keep_digits: bool,
}

impl Column {
    pub(super) fn requested(&self) -> (&str, &'static str) {
        match &self.pending {
            Some(branch) => (&branch.parent, branch.collection),
            None => (&self.parent, self.collection),
        }
    }

    pub(super) fn waiting_to_appear(&self) -> bool {
        self.pending.as_ref().is_some_and(|branch| branch.first)
    }

    // Keep the last painted rows until the reply or a genuinely slow load.
    // While pending they are inert, including their scroll and shortcut scope.
    pub(super) fn stage(
        columns: &mut Vec<Self>,
        index: usize,
        parent: String,
        collection: &'static str,
        anchor_y: f32,
        nonce: u64,
    ) {
        columns.truncate(index + 1);
        let first = columns.len() == index || columns[index].waiting_to_appear();
        if first {
            columns.truncate(index);
            columns.push(Self::from_page(
                parent.clone(),
                collection,
                anchor_y,
                &Value::Null,
            ));
        }
        let col = &mut columns[index];
        col.loading = true;
        col.nonce = nonce;
        col.pending = Some(Branch {
            parent,
            collection,
            anchor_y,
            first,
            keep_digits: false,
        });
    }

    pub(super) fn reveal(&mut self) {
        let Some(branch) = self.pending.take() else {
            return;
        };
        if !branch.first {
            let mut next = Self::from_page(
                branch.parent,
                branch.collection,
                branch.anchor_y,
                &Value::Null,
            );
            next.popup = self.popup;
            next.nonce = self.nonce;
            next.loading = true;
            *self = next;
        }
    }
}

type Position = (f32, f32);

// Recheck the whole movement after the short dwell. A single 1px diagonal
// mouse event while travelling vertically isn't a trip into the open card.
fn window_crossing(from: Position, to: Position, child: Rect) -> bool {
    (to.0 - from.0).abs() >= 4. && approaching(from, to, child)
}

/// Like the pin menu, extend the dwell only inside the triangle between
/// the pointer and the near corners of the actual, possibly flipped card.
fn approaching(from: Position, to: Position, child: Rect) -> bool {
    let edge = if from.0 < child.x {
        child.x
    } else if from.0 > child.x + child.width {
        child.x + child.width
    } else {
        return false;
    };
    let dx = to.0 - from.0;
    let fraction = dx / (edge - from.0);
    if fraction <= 0. || fraction >= 1. || dx.abs() < (to.1 - from.1).abs() * 0.25 {
        return false;
    }
    let top = motion::lerp(from.1, child.y - 8., fraction);
    let bottom = motion::lerp(from.1, child.y + child.height + 8., fraction);
    (top..=bottom).contains(&to.1)
}

#[derive(Default)]
pub(super) struct Cascade {
    hover: Option<((u64, usize), Task<()>)>,
    previous: Option<Position>,
    pointer: Option<Position>,
    positions: motion::Tweens<u64>,
}

impl Cascade {
    pub(super) fn track(&mut self, point: Position) {
        if self.pointer != Some(point) {
            self.previous = self.pointer.replace(point);
        }
    }

    pub(super) fn cancel(&mut self) {
        self.hover = None;
    }

    pub(super) fn switching(&self) -> bool {
        self.hover.is_some()
    }

    pub(super) fn leave(&mut self, entry: u64, row: usize) {
        if self
            .hover
            .as_ref()
            .is_some_and(|(owner, _)| *owner == (entry, row))
        {
            self.cancel();
        }
    }

    fn delay(&self, child: Option<Rect>, expand: bool) -> Duration {
        if let (Some(from), Some(to), Some(child)) = (self.previous, self.pointer, child) {
            if approaching(from, to, child) {
                return CROSSING;
            }
        }
        if !expand {
            CLOSE
        } else if child.is_some() {
            SWITCH
        } else {
            OPEN
        }
    }

    pub(super) fn position(&mut self, popup: u64, y: f32, now: Instant, window_menu: bool) -> f32 {
        let (duration, curve) = if window_menu {
            (WINDOW_SLIDE, motion::EASE_OUT)
        } else {
            (SLIDE, motion::EMPHASIZED_ENTER)
        };
        self.positions.value(popup, y, duration, curve, now)
    }

    pub(super) fn needs_frame(&mut self, columns: &[Column], now: Instant) -> bool {
        self.positions
            .retain(|popup| columns.iter().any(|col| col.popup == *popup));
        self.positions.any_active(now)
    }
}

impl SuperMenuWindow {
    pub(super) fn row_current(&self, index: usize, row: usize, entry: u64, node: &Value) -> bool {
        self.columns.get(index).is_some_and(|col| {
            col.pending.is_none()
                && col.entry == entry
                && col
                    .items
                    .get(row)
                    .is_some_and(|current| current["id"] == node["id"])
        })
    }

    fn hover_blocked(&self) -> bool {
        self.busy
            || self.settings_open
            || self.dirs_open
            || self.browsing()
            || self.kill_confirm.is_some()
            || self.bookmark_delete.is_some()
            || self.value_drag.is_some()
    }

    pub(super) fn hover_branch(
        &mut self,
        index: usize,
        row: usize,
        node: &Value,
        fallback_y: f32,
        cx: &mut Context<Self>,
    ) {
        self.cascade.cancel();
        if self.hover_blocked() || !enabled(node) {
            return;
        }
        let expand = expand_on_hover(node, self.folder_target().0 == "dialog",
            self.state["style"]["windowActionsOnClick"] == true);
        let child = self.columns.get(index + 1);
        // Re-entering the trigger must also preserve an explicit right-click menu.
        if child.is_some_and(|col| col.requested().0 == node["id"]) || (!expand && child.is_none())
        {
            return;
        }
        let rect = self.column_rects.borrow().get(&(index + 1)).copied();
        let window_menu = expand && super::window_branch(node);
        let delay = if window_menu {
            if rect.is_some() {
                WINDOW_SWITCH
            } else {
                WINDOW_OPEN
            }
        } else {
            self.cascade.delay(rect, expand)
        };
        let crossing = self.cascade.previous.zip(rect).filter(|_| window_menu);
        let entry = self.columns[index].entry;
        let node = node.clone();
        let session = self.session.clone();
        let presentation = self.value_presentation;
        // Count time spent painting the hover frame toward the dwell too.
        let entered = Instant::now();
        let task = cx.spawn(async move |this, cx| {
            if let Some(remaining) = delay.checked_sub(entered.elapsed()) {
                gpui::Timer::after(remaining).await;
            }
            if let Some((from, child)) = crossing {
                let towards_child = this.read_with(cx, |menu, _| {
                    menu.cascade
                        .pointer
                        .is_some_and(|to| window_crossing(from, to, child))
                });
                if matches!(towards_child, Ok(true)) {
                    if let Some(remaining) = WINDOW_CROSSING.checked_sub(entered.elapsed()) {
                        gpui::Timer::after(remaining).await;
                    }
                }
            }
            let _ = this.update(cx, |menu, cx| {
                if !menu
                    .cascade
                    .hover
                    .as_ref()
                    .is_some_and(|(owner, _)| *owner == (entry, row))
                {
                    return;
                }
                menu.cascade.cancel();
                if !menu.render_current(&session, presentation)
                    || menu.hover_blocked()
                    || !menu.row_current(index, row, entry, &node)
                {
                    return;
                }
                // Scrolling or a slide can carry a row past a stationary
                // pointer without GPUI delivering another MouseMove.
                if let Some((_, y)) = menu.cascade.pointer {
                    if menu
                        .row_bounds
                        .borrow()
                        .get(&(index, row))
                        .is_none_or(|bounds| {
                            y < f32::from(bounds.top()) || y >= f32::from(bounds.bottom())
                        })
                    {
                        return;
                    }
                }
                if expand {
                    let y = menu.row_anchor(index, row, fallback_y);
                    menu.open_column(index, node, false, y, cx);
                } else if menu.columns.len() > index + 1 {
                    menu.columns.truncate(index + 1);
                    menu.column_tasks.retain(|depth, _| *depth <= index);
                    cx.notify();
                }
            });
        });
        self.cascade.hover = Some(((entry, row), task));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn file_dialog_folder_hover_keeps_groups_and_explicit_expansion_available() {
        for role in ["opened-folder", "file", "reopen"] {
            let node = json!({
                "role": role, "hasChildren": true, "invokeMode": "InvokeAndExpand",
                "payload": { "path": "D:/工作", "isDirectory": true }
            });
            assert!(!expand_on_hover(&node, true, false));
            assert!(expand_on_hover(&node, false, true));
            assert!(expandable(&node));
            assert!(super::super::primary_invokes(&node));
        }
        let group = json!({"role": "opened-folder", "kind": "Folder", "payload": {}});
        assert!(expand_on_hover(&group, true, true));
    }

    #[test]
    fn click_mode_leaves_group_navigation_and_explicit_arrows_alone() {
        let row = json!({"role":"window","hasChildren":true,"invokeMode":"InvokeAndExpand","visual":{"window":{}}});
        assert!(expand_on_hover(&row, false, false));
        assert!(!expand_on_hover(&row, false, true));
        assert!(expandable(&row) && super::super::primary_invokes(&row));
        let group = json!({"role":"window-group","kind":"Folder","visual":{"windowGroup":{}}});
        assert!(expand_on_hover(&group, false, true));
    }

    fn sample(parent: &str) -> Column {
        Column::from_page(
            parent.into(),
            "children",
            80.,
            &json!({
                "items": [{"id":"old"}], "hasMore":true, "nextCursor":"more"
            }),
        )
    }

    #[test]
    fn a_switch_preserves_the_painted_popup_but_invalidates_input_and_descendants() {
        let mut columns = vec![sample(""), sample("a"), sample("old")];
        let popup = columns[1].popup;
        let entry = columns[1].entry;
        Column::stage(&mut columns, 1, "b".into(), "children", 120., 2);
        assert_eq!(columns.len(), 2);
        assert_eq!(columns[1].requested(), ("b", "children"));
        assert_eq!(columns[1].items[0]["id"], "old");
        assert!(columns[1].loading && !columns[1].waiting_to_appear());
        // The context click supersedes the hover without flashing the pending page.
        Column::stage(&mut columns, 1, "b".into(), "context-menu", 124., 3);
        let col = &mut columns[1];
        assert_eq!(col.requested(), ("b", "context-menu"));
        assert_eq!(col.nonce, 3);
        col.reveal();
        assert_eq!(col.popup, popup);
        assert_ne!(col.entry, entry);
        assert_eq!(col.anchor_y, 124.);
        assert_eq!(col.collection, "context-menu");
        assert!(col.items.is_empty() && col.cursor.is_none());
        let ready = sample("b").refresh_of(col);
        assert_eq!((ready.popup, ready.entry), (popup, col.entry));
        assert!(!ready.loading);
    }

    #[test]
    fn initial_loading_card_waits_and_reopening_after_a_close_gets_a_new_popup() {
        let mut columns = vec![sample("")];
        Column::stage(&mut columns, 1, "a".into(), "children", 100., 2);
        assert!(columns[1].waiting_to_appear());
        Column::stage(&mut columns, 1, "b".into(), "children", 140., 3);
        assert!(columns[1].waiting_to_appear());
        columns[1].reveal();
        let popup = columns[1].popup;
        assert_eq!(columns[1].parent, "b");
        assert!(!columns[1].waiting_to_appear());
        columns.truncate(1);
        Column::stage(&mut columns, 1, "b".into(), "children", 140., 4);
        assert_ne!(columns[1].popup, popup);
    }

    #[test]
    fn vertical_jitter_and_motion_away_do_not_get_diagonal_grace() {
        let mut cascade = Cascade::default();
        let child = Rect {
            x: 320.,
            y: 100.,
            width: 220.,
            height: 240.,
        };
        cascade.track((180., 200.));
        cascade.track((181., 230.));
        assert_eq!(cascade.delay(Some(child), true), SWITCH);
        assert_eq!(cascade.delay(Some(child), false), CLOSE);
        cascade.track((130., 210.));
        assert_eq!(cascade.delay(Some(child), true), SWITCH);
        cascade.track((240., 265.));
        assert_eq!(cascade.delay(Some(child), true), CROSSING);
        assert_eq!(cascade.delay(Some(child), false), CROSSING);
        assert_eq!(cascade.delay(None, true), OPEN);
        assert!(approaching((700., 180.), (610., 230.), child));
        assert!(!approaching((700., 180.), (610., 310.), child));
        assert!(!approaching((180., 180.), (325., 200.), child));
    }

    #[test]
    fn window_crossing_uses_the_path_during_dwell_not_one_noisy_event() {
        let child = Rect {
            x: 320.,
            y: 100.,
            width: 220.,
            height: 240.,
        };
        let from = (180., 200.);
        assert!(!window_crossing(from, (181., 201.), child));
        assert!(!window_crossing(from, (184., 228.), child));
        assert!(window_crossing(from, (229., 227.), child));
        assert!(window_crossing((640., 180.), (600., 215.), child));
        assert!(!window_crossing((640., 180.), (655., 200.), child));
        assert!(WINDOW_SWITCH < WINDOW_OPEN && WINDOW_OPEN < SWITCH);
    }

    #[test]
    fn reaim_mid_slide_and_reduced_motion() {
        let mut cascade = Cascade::default();
        let start = Instant::now();
        let mid = start + SLIDE / 3;
        let mut sample = |y, time, reduced| {
            cascade
                .positions
                .value_with(7, y, SLIDE, motion::EMPHASIZED_ENTER, time, reduced)
        };
        assert_eq!(sample(40., start, false), 40.);
        assert_eq!(sample(140., start, false), 40.);
        let halfway = sample(140., mid, false);
        assert!(halfway > 40. && halfway < 140.);
        assert_eq!(sample(70., mid, false), halfway);
        assert_eq!(sample(70., mid + SLIDE, false), 70.);
        assert_eq!(sample(170., mid + SLIDE, true), 170.);
        assert!(!cascade.needs_frame(&[], mid + SLIDE));
    }
}
