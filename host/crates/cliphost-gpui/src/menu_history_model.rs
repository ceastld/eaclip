//! Pure layout for the history-only menu. All coordinates are client DIPs.
use super::super::{MenuAction, MenuEntry};
use std::collections::BTreeMap;

pub(super) type Rect = (f32, f32, f32, f32);
pub(super) const SHADOW: f32 = 8.0;
pub(super) const ROOT_WIDTH: f32 = 280.0;
pub(super) const PRIMARY_HEIGHT: f32 = 32.0;
const CHILD_WIDTH: f32 = 224.0;

#[derive(Clone, Default, Debug)]
pub(super) struct Groups {
    pub primary: Vec<MenuAction>,
    pub paste: Vec<MenuAction>,
    pub location: Vec<MenuAction>,
    pub rows: Vec<MenuAction>,
    pub global: Vec<MenuAction>,
    pub submenus: BTreeMap<&'static str, Vec<MenuAction>>,
}

impl Groups {
    pub fn new(entries: Vec<MenuEntry>) -> Self {
        let mut submenus = BTreeMap::new();
        let mut actions: Vec<_> = entries
            .into_iter()
            .filter_map(|entry| match entry {
                MenuEntry::Action(action) => Some(action),
                MenuEntry::Submenu(trigger, children) if !children.is_empty() => {
                    submenus.insert(trigger.key, children);
                    Some(trigger)
                }
                _ => None,
            })
            .collect();
        // Native normalized paste is the same capability as plain text.
        if actions
            .iter()
            .any(|action| action.key == "paste-plain-text")
        {
            actions.retain(|action| action.key != "paste-standard-text");
        }
        let take = |actions: &mut Vec<MenuAction>, keys: &[&str]| -> Vec<MenuAction> {
            keys.iter()
                .filter_map(|key| {
                    actions
                        .iter()
                        .position(|action| action.key == *key)
                        .map(|index| actions.remove(index))
                })
                .collect()
        };
        let primary = take(
            &mut actions,
            &[
                "paste",
                "copy-only",
                "raishot-pin",
                "text-pin",
                "favorite",
                "pin-toggle",
                "delete",
            ],
        );
        let paste = take(
            &mut actions,
            &[
                "paste-plain-text",
                "paste-standard-text",
                "reverse-paste",
                "fifo-paste",
                "copy-plain",
                "copy-reverse",
            ],
        );
        let location = take(&mut actions, &["reveal-file", "reveal-folder"]);
        let global = take(&mut actions, &["distinct"]);
        Self {
            primary,
            paste,
            location,
            rows: actions,
            global,
            submenus,
        }
    }

    pub fn child_height(&self, key: &str, peer_count: usize) -> f32 {
        if key == "lan-share" {
            10.0 + 23.0 + 30.0 + 7.0 + peer_count.max(1) as f32 * 30.0
        } else {
            self.submenus
                .get(key)
                .map_or(0.0, |items| 10.0 + 30.0 * items.len() as f32)
        }
    }

    pub fn max_child_height(&self, peer_count: usize) -> f32 {
        self.rows
            .iter()
            .map(|row| self.child_height(row.key, peer_count))
            .fold(0.0, f32::max)
    }

    pub fn actions(&self) -> impl Iterator<Item = &MenuAction> {
        self.primary
            .iter()
            .chain(&self.paste)
            .chain(&self.location)
            .chain(&self.rows)
            .chain(&self.global)
    }

    pub fn fits_count(&self, width: f32) -> bool {
        // Card insets, up to four digits with the type icon, then one gap
        // and at least a square hit area per primary action.
        width >= 10.0 + 64.0 + self.primary.len() as f32 * (PRIMARY_HEIGHT + 2.0)
    }

    pub fn height(&self, width: f32, multiple: bool) -> f32 {
        let mut height = 10.0;
        if !self.primary.is_empty() {
            height += PRIMARY_HEIGHT;
        }
        for (index, items) in [&self.paste, &self.location].into_iter().enumerate() {
            if items.is_empty() {
                continue;
            }
            height += 6.0 + if index == 1 { 1.0 } else { 0.0 };
            for pair in items.chunks(2) {
                height += secondary_height(pair, width - 10.0, index == 1 && multiple);
            }
            height += items.len().div_ceil(2).saturating_sub(1) as f32 * 2.0;
        }
        if !self.rows.is_empty() {
            height += 7.0 + 30.0 * self.rows.len() as f32;
        }
        if !self.global.is_empty() {
            height += 4.0 + 30.0 * self.global.len() as f32;
        }
        height
    }
}

pub(super) fn secondary_height(items: &[MenuAction], width: f32, scope: bool) -> f32 {
    let cell = if items.len() == 1 {
        width
    } else {
        (width - 2.0) * 0.5
    };
    items
        .iter()
        .map(|action| {
            let label_width: f32 = action
                .label
                .chars()
                .map(|ch| if ch.is_ascii() { 6.0 } else { 12.0 })
                .sum();
            let lines = (label_width / (cell - 38.0 - if scope { 34.0 } else { 0.0 }).max(20.0))
                .ceil()
                .max(1.0);
            28.0 + (lines - 1.0) * 18.0
        })
        .fold(28.0, f32::max)
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Layout {
    pub window: (i32, i32, i32, i32),
    pub scale: f64,
    pub root: Rect,
    child_x: f32,
    child_width: f32,
    max_child_height: f32,
    pub work_top: f32,
    pub work_bottom: f32,
    pub opens_left: bool,
}

impl Layout {
    pub fn place(
        point: (i32, i32),
        work: (i32, i32, i32, i32),
        scale: f64,
        root_height: f32,
        max_child_height: f32,
    ) -> Self {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let (ww, wh) = (
            (f64::from(work.2.max(1)) / scale) as f32,
            (f64::from(work.3.max(1)) / scale) as f32,
        );
        let margin = SHADOW.min(ww * 0.25).min(wh * 0.25);
        let width = ROOT_WIDTH.min((ww - margin * 2.0).max(1.0));
        let height = root_height.min((wh - margin * 2.0).max(1.0));
        let child_width = CHILD_WIDTH.min((ww - margin * 2.0).max(1.0));
        let max_child_height = max_child_height.min((wh - margin * 2.0).max(1.0));
        let x = ((f64::from(point.0 - work.0) / scale) as f32)
            .clamp(margin, (ww - width - margin).max(margin));
        let y = ((f64::from(point.1 - work.1) / scale) as f32)
            .clamp(margin, (wh - height - margin).max(margin));
        let (right, left) = (ww - x - width - margin, x - margin);
        let opens_left = right < child_width + 4.0 && left > right;
        let child_x = if max_child_height == 0.0 {
            x
        } else if opens_left {
            x - child_width - 4.0
        } else {
            x + width + 4.0
        }
        .clamp(margin, (ww - child_width - margin).max(margin));
        // Reserve the possible union up front, so showing a child never moves
        // the root or changes its monitor. Hidden reserved pixels are shaped out.
        let child_top = y.min((wh - max_child_height - margin).max(margin));
        let child_bottom =
            (y + height).min((wh - max_child_height - margin).max(margin)) + max_child_height;
        let ox = (x.min(child_x) - margin).max(0.0);
        let oy = (y.min(child_top) - margin).max(0.0);
        let right = (x + width).max(child_x + child_width) + margin;
        let bottom = (y + height).max(child_bottom) + margin;
        let physical = |v: f32| (f64::from(v) * scale).floor() as i32;
        let px = work.0 + physical(ox);
        let py = work.1 + physical(oy);
        let end_x = work.0 + (f64::from(right.min(ww)) * scale).ceil() as i32;
        let end_y = work.1 + (f64::from(bottom.min(wh)) * scale).ceil() as i32;
        let actual_ox = (f64::from(px - work.0) / scale) as f32;
        let actual_oy = (f64::from(py - work.1) / scale) as f32;
        Self {
            window: (px, py, end_x - px, end_y - py),
            scale,
            root: (x - actual_ox, y - actual_oy, width, height),
            child_x: child_x - actual_ox,
            child_width,
            max_child_height,
            work_top: margin - actual_oy,
            work_bottom: wh - margin - actual_oy,
            opens_left,
        }
    }

    pub fn child(&self, row_top: f32, height: f32) -> Rect {
        let height = height.min(self.max_child_height);
        (
            self.child_x,
            row_top.clamp(
                self.work_top,
                (self.work_bottom - height).max(self.work_top),
            ),
            self.child_width,
            height,
        )
    }
}

pub(super) fn contains(rect: Rect, x: f32, y: f32) -> bool {
    x >= rect.0 && y >= rect.1 && x < rect.0 + rect.2 && y < rect.1 + rect.3
}
pub(super) fn shadow(rect: Rect) -> Rect {
    (
        rect.0 - SHADOW,
        rect.1 - SHADOW,
        rect.2 + 2.0 * SHADOW,
        rect.3 + 2.0 * SHADOW,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_menu_groups_merge_native_alias_and_preserve_scope_order() {
        let groups = Groups::new(vec![
            MenuAction::tile("delete", "删除"),
            MenuAction::tile("paste", "粘贴"),
            MenuEntry::Label("旧分组标题".into()),
            MenuAction::tile("paste-standard-text", "规范粘贴"),
            MenuAction::tile("paste-plain-text", "纯文本粘贴"),
            MenuAction::row("lan-share", "局域网"),
            MenuAction::row("distinct", "去重"),
        ]);
        assert_eq!(
            groups.primary.iter().map(|a| a.key).collect::<Vec<_>>(),
            ["paste", "delete"]
        );
        assert_eq!(
            groups.paste.iter().map(|a| a.key).collect::<Vec<_>>(),
            ["paste-plain-text"]
        );
        assert_eq!(groups.rows[0].key, "lan-share");
        assert_eq!(groups.global[0].key, "distinct");
    }
    #[test]
    fn history_menu_selection_summary_shares_the_primary_row() {
        let groups = Groups::new(vec![
            MenuAction::tile("paste", "粘贴"),
            MenuAction::tile("copy-only", "复制"),
            MenuAction::tile("favorite", "收藏"),
            MenuAction::tile("pin-toggle", "置顶"),
            MenuAction::danger_tile("delete", "删除"),
            MenuAction::row("image-tools", "图片工具"),
        ]);
        for multiple in [false, true] {
            // Card insets + one toolbar + the divider and one action row.
            assert_eq!(
                groups.height(ROOT_WIDTH, multiple),
                10.0 + 32.0 + 7.0 + 30.0
            );
        }
    }

    #[test]
    fn history_menu_screen_pin_uses_the_toolbar_only_when_promoted() {
        let mut entries = vec![
            MenuAction::tile("paste", "粘贴"),
            MenuAction::tile("copy-only", "复制"),
            MenuAction::tile("favorite", "收藏"),
            MenuAction::tile("pin-toggle", "置顶"),
            MenuAction::danger_tile("delete", "删除"),
        ];
        let before = Groups::new(entries.clone()).height(ROOT_WIDTH, true);
        entries.push(MenuAction::row("raishot-pin", "贴到屏幕"));
        let promoted = Groups::new(entries.clone());
        assert_eq!(
            promoted
                .primary
                .iter()
                .map(|action| action.key)
                .collect::<Vec<_>>(),
            [
                "paste",
                "copy-only",
                "raishot-pin",
                "favorite",
                "pin-toggle",
                "delete"
            ]
        );
        assert!(promoted.fits_count(ROOT_WIDTH));
        assert!(!promoted.fits_count(240.0));
        assert!(promoted.rows.is_empty());
        assert_eq!(promoted.height(ROOT_WIDTH, true), before);
        entries.pop();
        entries.push(MenuAction::row("text-pin", "贴为文本悬浮窗"));
        let text = Groups::new(entries.clone());
        assert_eq!(text.primary[2].key, "text-pin");
        assert_eq!(text.primary[2].icon(), Some("pin"));
        assert_eq!(text.primary[4].icon(), Some("pin-top"));
        assert!(text.rows.is_empty());
        entries.pop();
        entries.push(MenuAction::submenu(
            "image-tools",
            "图片工具",
            vec![MenuAction::new("raishot-pin", "贴到屏幕")],
        ));
        let folded = Groups::new(entries);
        assert!(folded
            .primary
            .iter()
            .all(|action| action.key != "raishot-pin"));
        assert_eq!(folded.submenus["image-tools"][0].key, "raishot-pin");
    }

    #[test]
    fn history_menu_only_promotes_nonempty_submenu_triggers() {
        let groups = Groups::new(vec![
            MenuAction::row("image-collage", "拼接图片"),
            MenuAction::submenu(
                "image-tools",
                "图片工具",
                vec![
                    MenuAction::new("image-pdf", "转为 PDF"),
                    MenuAction::new("image-batch", "批量导出"),
                ],
            ),
            MenuAction::submenu("empty", "空", Vec::new()),
            MenuAction::row("lan-share", "局域网"),
            MenuAction::submenu(
                "more-actions",
                "更多操作",
                vec![
                    MenuAction::new("reveal-file", "定位文件"),
                    MenuAction::new("distinct", "去除重复"),
                ],
            ),
        ]);
        assert_eq!(
            groups.actions().map(|a| a.key).collect::<Vec<_>>(),
            ["image-collage", "image-tools", "lan-share", "more-actions"]
        );
        assert_eq!(groups.submenus.len(), 2);
        assert_eq!(groups.submenus["more-actions"][1].key, "distinct");
        assert!(groups.global.is_empty() && groups.location.is_empty());
        assert_eq!(groups.height(ROOT_WIDTH, true), 10.0 + 7.0 + 4.0 * 30.0);
        assert_eq!(groups.child_height("image-tools", 4), 70.0);
        assert_eq!(groups.max_child_height(4), 190.0);
    }

    #[test]
    fn history_menu_child_size_tracks_its_contents_in_a_shared_window() {
        let groups = Groups::new(vec![
            MenuAction::submenu("long", "多项", vec![MenuAction::new("item", "选项"); 20]),
            MenuAction::submenu("short", "单项", vec![MenuAction::new("item", "选项")]),
        ]);
        assert_eq!(groups.max_child_height(99), 610.0);
        let layout = Layout::place(
            (500, 235),
            (0, 0, 800, 240),
            1.0,
            groups.height(ROOT_WIDTH, false),
            groups.max_child_height(0),
        );
        let long = layout.child(layout.root.1, groups.child_height("long", 0));
        let short = layout.child(layout.root.1, groups.child_height("short", 0));
        assert_eq!(long.3, 240.0 - SHADOW * 2.0);
        assert_eq!(short.3, 40.0);
        assert_eq!(short.1, layout.root.1);
        assert_eq!(long.0, short.0);
    }

    #[test]
    fn history_menu_geometry_flips_and_keeps_the_root_stable_inside_work_area() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let work = (-1600, 0, 1600, 900);
            let layout = Layout::place((-20, 780), work, scale, 300.0, 640.0);
            assert!(layout.opens_left);
            for rect in [
                layout.root,
                layout.child(layout.root.1, 640.0),
                layout.child(layout.root.1 + layout.root.3, 640.0),
                layout.child(layout.root.1 + layout.root.3, 70.0),
            ] {
                let outer = shadow(rect);
                assert!(outer.0 >= -0.1 && outer.1 >= -0.1);
                assert!(outer.0 + outer.2 <= layout.window.2 as f32 / scale as f32 + 1.0);
                assert!(outer.1 + outer.3 <= layout.window.3 as f32 / scale as f32 + 1.0);
            }
        }
    }
    #[test]
    fn history_menu_narrow_overlap_respects_work_area_and_distinct_card_hits() {
        let layout = Layout::place((300, 260), (0, 0, 320, 400), 1.0, 290.0, 130.0);
        let child = layout.child(layout.root.1 + 190.0, 130.0);
        let overlap = (
            layout.root.0.max(child.0) + 10.0,
            layout.root.1.max(child.1) + 10.0,
        );
        assert!(contains(layout.root, overlap.0, overlap.1));
        assert!(contains(child, overlap.0, overlap.1));
        assert!(child.0 >= 0.0 && child.0 + child.2 <= 320.0);
        assert!(!contains(layout.root, -1.0, -1.0));
        assert!(!contains(child, child.0 + child.2, child.1));
    }
}
