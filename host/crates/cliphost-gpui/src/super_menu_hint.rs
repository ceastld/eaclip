//! Non-interactive hints for the Super menu. One dwell timer follows the
//! pointer independently of the much faster submenu and file preview timers.
use super::*;
use gpui::{point, size, AvailableSpace, Point};

const DWELL: Duration = Duration::from_millis(900);
const SLOP: f32 = 5.;
const WIDTH: f32 = 340.;
const MIN_SIDE: f32 = 144.;
const CLEARANCE: f32 = 10.;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Row {
    pub index: usize,
    pub row: usize,
    pub entry: u64,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Target {
    Label(Row, Pixels),
    Button(Option<Row>, &'static str),
}

#[derive(Default)]
pub(super) struct Hints {
    label: Option<Target>,
    button: Option<Target>,
    anchor: Point<Pixels>,
    deadline: Option<Instant>,
    task: Option<Task<()>>,
    visible: bool,
}

impl Hints {
    fn active(&self) -> Option<Target> {
        self.button.or(self.label)
    }

    pub(super) fn cancel(&mut self, cx: &mut Context<SuperMenuWindow>) {
        if self.visible {
            cx.notify();
        }
        *self = Self::default();
    }

    pub(super) fn hover(
        &mut self,
        target: Target,
        enter: bool,
        window: &Window,
        cx: &mut Context<SuperMenuWindow>,
    ) {
        let previous = self.active();
        let slot = match target {
            Target::Button(..) => &mut self.button,
            Target::Label(..) => &mut self.label,
        };
        if enter {
            *slot = Some(target);
        } else if *slot == Some(target)
            || matches!((*slot, target),
            (Some(Target::Label(a, _)), Target::Label(b, _)) if a == b)
        {
            *slot = None;
        }
        if self.active() == previous {
            return;
        }
        if self.active().is_none() {
            self.cancel(cx);
        } else {
            self.arm(window.mouse_position(), cx);
        }
    }

    pub(super) fn moved(&mut self, at: Point<Pixels>, cx: &mut Context<SuperMenuWindow>) {
        if self.active().is_some() && moved(self.anchor, at) {
            self.arm(at, cx);
        }
    }

    fn arm(&mut self, at: Point<Pixels>, cx: &mut Context<SuperMenuWindow>) {
        self.anchor = at;
        self.deadline = Some(Instant::now() + DWELL);
        if std::mem::take(&mut self.visible) {
            cx.notify();
        }
        if self.task.is_some() {
            return;
        }
        // Movement only pushes the deadline back. Don't create a task per pixel.
        self.task = Some(cx.spawn(async move |this, cx| {
            let mut wait = DWELL;
            loop {
                gpui::Timer::after(wait).await;
                let next = this.update(cx, |menu, cx| {
                    let remaining = menu
                        .hints
                        .deadline?
                        .saturating_duration_since(Instant::now());
                    if !remaining.is_zero() {
                        return Some(remaining);
                    }
                    menu.hints.task = None;
                    menu.hints.visible = true;
                    cx.notify();
                    None
                });
                let Ok(Some(remaining)) = next else { break };
                wait = remaining;
            }
        }));
    }
}

fn moved(a: Point<Pixels>, b: Point<Pixels>) -> bool {
    f32::from(a.x - b.x).abs() > SLOP || f32::from(a.y - b.y).abs() > SLOP
}

pub(super) fn eligible(node: &Value) -> bool {
    !window_branch(node)
        && window_action_digit(node).is_none()
        && !matches!(
            node["role"].as_str(),
            Some("window-opacity-menu" | "window-opacity-preset")
        )
}

// The dwell timer can expire after the child opened. Check the live branch
// at paint time, including when a nested menu opens back towards the left.
fn expanded_path(node: &Value, next: Option<&Column>) -> bool {
    next.is_some_and(|col| node["id"] == col.parent && window_titles::file_path(node).is_some())
}

fn hint_text(node: &Value, clipped: bool) -> Option<String> {
    if !eligible(node) {
        return None;
    }
    if node["role"] == "window-copy" {
        return Some(tr("点击复制", "Click to copy").into());
    }
    let label = node_label(node);
    let detail = node["description"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| window_titles::file_path(node))
        .unwrap_or("")
        .trim();
    match (clipped, !detail.is_empty() && detail != label.trim()) {
        (true, true) => Some(format!("{label}\n{detail}")),
        (true, false) => Some(label),
        (false, true) => Some(detail.to_owned()),
        _ => None,
    }
}

fn occupied(rects: impl Iterator<Item = Rect>) -> Option<Rect> {
    rects
        .filter(|r| r.width > 0. && r.height > 0.)
        .reduce(|a, b| {
            let x = a.x.min(b.x);
            let y = a.y.min(b.y);
            Rect {
                x,
                y,
                width: (a.x + a.width).max(b.x + b.width) - x,
                height: (a.y + a.height).max(b.y + b.height) - y,
            }
        })
}

fn width_limit(group: Rect, viewport: (f32, f32)) -> f32 {
    let left = group.x - EDGE - CLEARANCE;
    let right = viewport.0 - EDGE - CLEARANCE - group.x - group.width;
    let limit = if left >= MIN_SIDE {
        left
    } else if right >= MIN_SIDE {
        right
    } else {
        WIDTH
    };
    limit.min(WIDTH).min(viewport.0 - 2. * EDGE)
}

fn place(
    group: Rect,
    viewport: (f32, f32),
    anchor: (f32, f32),
    tip: (f32, f32),
    top: f32,
    above_inset: f32,
) -> Option<Rect> {
    let (width, height) = tip;
    let max_x = viewport.0 - EDGE - width;
    let max_y = viewport.1 - EDGE - height;
    if max_x < EDGE || max_y < EDGE || width <= 0. || height <= 0. {
        return None;
    }
    // Don't use the gap between two columns, even when they reverse direction.
    if max_y >= top {
        let y = (anchor.1 - height / 2.).clamp(top, max_y);
        for x in [
            group.x - CLEARANCE - width,
            group.x + group.width + CLEARANCE,
        ] {
            if x >= EDGE && x <= max_x {
                return Some(Rect {
                    x,
                    y,
                    width,
                    height,
                });
            }
        }
    }
    let x = (anchor.0 - width / 2.).clamp(EDGE, max_x);
    [
        group.y + group.height + CLEARANCE,
        group.y - above_inset - CLEARANCE - height,
    ]
    .into_iter()
    .find(|&y| y >= EDGE && y <= max_y)
    .map(|y| Rect {
        x,
        y,
        width,
        height,
    })
}

impl SuperMenuWindow {
    pub(super) fn hint_button(
        &self,
        row: Option<Row>,
        label: &'static str,
        cx: &Context<Self>,
    ) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        let presentation = self.value_presentation;
        let view = cx.entity().downgrade();
        move |hovered, window, cx| {
            let _ = view.update(cx, |menu, cx| {
                if menu.value_presentation == presentation {
                    menu.hints
                        .hover(Target::Button(row, label), *hovered, window, cx);
                }
            });
        }
    }

    fn hint_content(&self, window: &Window) -> Option<String> {
        let target = self.hints.active()?;
        let row = match target {
            Target::Button(None, label) => return Some(label.into()),
            Target::Button(Some(row), _) | Target::Label(row, _) => row,
        };
        let col = self.columns.get(row.index)?;
        let node = col.items.get(row.row)?;
        let bounds = *self.row_bounds.borrow().get(&(row.index, row.row))?;
        if col.entry != row.entry
            || col.pending.is_some()
            || !bounds.contains(&window.mouse_position())
        {
            return None;
        }
        let width = match target {
            Target::Button(_, label) => return Some(label.into()),
            Target::Label(_, width) => width,
        };
        if expanded_path(node, self.columns.get(row.index + 1)) {
            return None;
        }
        if self.file_preview_enabled
            && self.file_preview_owner.is_some()
            && file_preview::content_for_node(node).is_some()
        {
            return None;
        }
        let clipped = width > px(0.) && {
            let label = node_label(node);
            let mut run = window.text_style().to_run(label.len());
            run.font.family = self.tokens.typography.font_family.clone().into();
            let (_, font) = column_metrics(&self.state["style"]);
            window
                .text_system()
                .shape_line(label.into(), px(font), &[run], None)
                .width
                > width
        };
        hint_text(node, clipped)
    }

    pub(super) fn menu_hint(
        &self,
        viewport: (f32, f32),
        strip: Rect,
        window: &Window,
    ) -> Option<AnyElement> {
        if !self.hints.visible
            || self.busy
            || self.settings_open
            || self.dirs_open
            || self.browsing()
            || self.kill_confirm.is_some()
            || self.bookmark_delete.is_some()
            || self.value_drag.is_some()
            || self.file_preview_ticket.is_some()
            || self.cascade.switching()
            || !self.status.is_empty()
            || self.columns.iter().any(|col| col.pending.is_some())
            || !self.session.as_ref().is_some_and(|key| self.current(key))
        {
            return None;
        }
        let content = self.hint_content(window)?;
        let group = occupied(self.column_rects.borrow().values().copied().chain([strip]))?;
        let limit = width_limit(group, viewport);
        if limit < 48. {
            return None;
        }
        let pointer = self.hints.anchor;
        let anchor = (f32::from(pointer.x), f32::from(pointer.y));
        let (top, inset) = if self.category == Category::File {
            (content_top(strip), browser_workspace::FILE_HINT_INSET)
        } else {
            (EDGE, 0.)
        };
        let t = self.tokens.theme(self.dark);
        let mut card = div()
            .max_w(px(limit))
            .px(px(10.))
            .py(px(7.))
            .rounded(px(7.))
            .border_1()
            .border_color(color(&t.border))
            .bg(color(&t.surface))
            .shadow_md()
            .text_size(px(12.))
            .line_height(px(17.))
            .text_color(color(&t.text))
            .child(div().line_clamp(7).overflow_hidden().child(content))
            .into_any_element();
        let painted = self.hint_rect.clone();
        // Measure once with the current DPI and font. The card has no input
        // listeners or occlusion, so it cannot steal a hover from a submenu.
        Some(
            canvas(
                move |_, window, cx| {
                    let measured = card.layout_as_root(
                        size(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
                        window,
                        cx,
                    );
                    let rect = place(
                        group,
                        viewport,
                        anchor,
                        (measured.width.into(), measured.height.into()),
                        top,
                        inset,
                    )?;
                    card.prepaint_at(point(px(rect.x), px(rect.y)), window, cx);
                    painted.set(Some(rect));
                    Some(card)
                },
                |_, card, window, cx| {
                    if let Some(mut card) = card {
                        card.paint(window, cx);
                    }
                },
            )
            .absolute()
            .size_full()
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_ignores_small_hand_jitter_but_not_travel_within_the_row() {
        let at = point(px(100.), px(200.));
        assert!(!moved(at, point(px(104.), px(198.))));
        assert!(moved(at, point(px(108.), px(200.))));
        assert!(moved(at, point(px(100.), px(190.))));
        assert!(DWELL >= Duration::from_millis(850));
    }

    #[test]
    fn hide_only_the_path_owning_the_open_branch() {
        let folder = |id: &str| json!({"id":id,"role":"file","title":"输出",
            "payload":{"path":format!("D:/项目/{id}/输出"),"isDirectory":true}});
        let parent = folder("a");
        let sibling = folder("b");
        let child = Column::from_page("a".into(), "children", 0., &Value::Null);
        assert!(!expanded_path(&parent, None));
        assert!(expanded_path(&parent, Some(&child)));
        assert!(!expanded_path(&sibling, Some(&child)));
        assert!(!expanded_path(&json!({"id":"a","role":"window-copy"}), Some(&child)));
        assert_eq!(hint_text(&parent, false).as_deref(), Some("D:/项目/a/输出"));
    }

    #[test]
    fn suppress_repeated_titles_but_keep_hidden_text_and_details() {
        let mut item = json!({"title":"项目", "description":"  项目 "});
        assert_eq!(hint_text(&item, false), None);
        assert_eq!(hint_text(&item, true).as_deref(), Some("项目"));
        item["description"] = json!("D:/source/项目");
        assert_eq!(hint_text(&item, false).as_deref(), Some("D:/source/项目"));
        assert_eq!(
            hint_text(&item, true).as_deref(),
            Some("项目\nD:/source/项目")
        );
        item["role"] = json!("window-opacity-menu");
        assert_eq!(hint_text(&item, true), None);
    }

    #[test]
    fn stay_to_the_left_of_the_whole_cascade_even_when_it_folds_back() {
        let group = occupied(
            [
                Rect {
                    x: 610.,
                    y: 80.,
                    width: 220.,
                    height: 180.,
                },
                Rect {
                    x: 384.,
                    y: 96.,
                    width: 220.,
                    height: 240.,
                },
                Rect {
                    x: 158.,
                    y: 125.,
                    width: 220.,
                    height: 180.,
                },
            ]
            .into_iter(),
        )
        .unwrap();
        let viewport = (1040., 640.);
        let hint = place(group, viewport, (700., 125.), (110., 40.), EDGE, 0.).unwrap();
        assert_eq!(hint.x + hint.width + CLEARANCE, group.x);
        assert_eq!(hint.y, 105.);
        let group = Rect { x: 202., ..group };
        assert_eq!(width_limit(group, viewport), 180.);
    }

    #[test]
    fn near_edges_use_free_space_or_omit_the_hint() {
        let viewport = (800., 500.);
        let hint = |group| place(group, viewport, (20., 480.), (255., 54.), EDGE, 32.);
        let mut group = Rect {
            x: EDGE,
            y: 200.,
            width: 300.,
            height: 220.,
        };
        let right = hint(group).unwrap();
        assert!(right.x >= group.x + group.width + CLEARANCE);
        assert_eq!(right.y + right.height, viewport.1 - EDGE);
        group.width = 690.;
        let below = hint(group).unwrap();
        assert!(below.y >= group.y + group.height + CLEARANCE);
        assert!(below.x >= EDGE);
        group.height = 270.;
        let above = hint(group).unwrap();
        assert!(above.y + above.height + CLEARANCE + 32. <= group.y);
        group.y = EDGE;
        group.height = 470.;
        assert_eq!(hint(group), None);
    }
}
