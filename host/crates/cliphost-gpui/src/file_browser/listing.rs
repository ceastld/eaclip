//! Presentation state shared by the independent window and each docked panel.
//! Only indices of matching entries are projected into the virtual list.
use super::*;

#[derive(Debug, Default, Copy, Clone, Eq, PartialEq)]
pub(super) enum View {
    #[default]
    Details,
    List,
    Grid,
}

#[derive(Debug, Default, Copy, Clone, Eq, PartialEq)]
pub(super) enum Field {
    #[default]
    Name,
    Modified,
    Kind,
    Size,
}

impl Field {
    pub(super) const ALL: [Self; 4] = [Self::Name, Self::Modified, Self::Kind, Self::Size];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Name => tr("名称", "Name"),
            Self::Modified => tr("修改日期", "Modified"),
            Self::Kind => tr("类型", "Type"),
            Self::Size => tr("大小", "Size"),
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Sort {
    pub field: Field,
    pub descending: bool,
}

impl Sort {
    pub(super) fn change(&mut self, field: Field) {
        self.descending = if self.field == field {
            !self.descending
        } else {
            matches!(field, Field::Size | Field::Modified)
        };
        self.field = field;
    }

    // The worker already returned folders first, then case-insensitive name.
    // Sort only indices. This keeps entry IDs stable and avoids cloning every
    // name or re-sorting on each keystroke in a filtered directory.
    pub(super) fn order(&self, entries: &[BrowserEntry]) -> Vec<usize> {
        let mut order = (0..entries.len()).collect::<Vec<_>>();
        let folders = entries.partition_point(|entry| entry.is_dir);
        let (dirs, files) = order.split_at_mut(folders);
        for group in [dirs, files] {
            if self.field == Field::Name {
                if self.descending {
                    group.reverse();
                }
                continue;
            }
            group.sort_by(|&i, &j| {
                let (a, b) = (&entries[i], &entries[j]);
                let order = match self.field {
                    Field::Modified => a.modified_unix_ms.cmp(&b.modified_unix_ms),
                    Field::Kind => kind_label(a).cmp(kind_label(b)),
                    Field::Size => a.size_bytes.cmp(&b.size_bytes),
                    Field::Name => unreachable!(),
                };
                if self.descending {
                    order.reverse()
                } else {
                    order
                }
            });
        }
        order
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Popup {
    Sort,
    Actions,
}

#[derive(Default)]
pub(super) struct Workspace {
    pub view: View,
    pub sort: Sort,
    pub sidebar: Option<bool>,
    pub info: bool,
    pub popup: Option<Popup>,
}

#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub rail: f32,
    pub main: f32,
    pub list: f32,
    pub side_info: bool,
    pub info_width: f32,
    pub can_show_rail: bool,
}

impl Workspace {
    pub(super) fn layout(
        &self,
        width: f32,
        p: crate::preview::FileBrowserTokens,
        directory: bool,
    ) -> Layout {
        let can_show_rail = width >= 540.;
        let rail = if can_show_rail && self.sidebar.unwrap_or(width >= 600.) {
            if width <= p.narrow_breakpoint {
                p.narrow_sidebar_width
            } else {
                p.sidebar_width
            }
        } else {
            0.
        };
        let main = width - rail;
        let side_info = directory && self.info && main >= 620.;
        let info_width = (main / 3.).clamp(216., 360.);
        let list = main - if side_info { info_width } else { 0. };
        Layout {
            rail,
            main,
            list,
            side_info,
            info_width,
            can_show_rail,
        }
    }

    pub(super) fn columns(&self, width: f32, home: bool) -> usize {
        if home {
            if width >= 510. {
                2
            } else {
                1
            }
        } else if self.view == View::Grid {
            ((width - 18.) / 108.).floor().clamp(1., 16.) as usize
        } else {
            1
        }
    }
}

pub(super) fn next_cursor(
    current: Option<usize>,
    len: usize,
    columns: usize,
    key: &str,
) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let Some(i) = current else {
        return Some(if key == "end" { len - 1 } else { 0 });
    };
    Some(match key {
        "up" if i >= columns => i - columns,
        "down" if i / columns < (len - 1) / columns => (i + columns).min(len - 1),
        "right" => (i + 1).min(len - 1),
        "left" => i.saturating_sub(1),
        "home" => 0,
        "end" => len - 1,
        _ => i,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries() -> Vec<BrowserEntry> {
        [
            ("B", None),
            ("z", None),
            ("a.txt", Some(9)),
            ("c.txt", Some(4)),
            ("d.pdf", Some(4)),
        ]
        .into_iter()
        .map(|(name, size)| BrowserEntry {
            name: name.into(),
            path: name.into(),
            size_bytes: size,
            is_dir: size.is_none(),
            modified_unix_ms: size.map(|n| 10 - n as i64),
            kind: if name.ends_with(".pdf") {
                "pdf"
            } else {
                "file"
            }
            .into(),
        })
        .collect()
    }

    #[test]
    fn folders_stay_first_and_ties_keep_name_order_in_both_directions() {
        let entries = entries();
        let names = |sort: Sort| {
            sort.order(&entries)
                .into_iter()
                .map(|index| entries[index].name.as_str())
                .collect::<Vec<_>>()
                .join(",")
        };
        let mut sort = Sort::default();
        assert_eq!(names(sort), "B,z,a.txt,c.txt,d.pdf");
        sort.change(Field::Name);
        assert_eq!(names(sort), "z,B,d.pdf,c.txt,a.txt");
        sort.change(Field::Size);
        assert_eq!(names(sort), "B,z,a.txt,c.txt,d.pdf");
        sort.change(Field::Size);
        assert_eq!(names(sort), "B,z,c.txt,d.pdf,a.txt");
        sort.change(Field::Modified);
        assert_eq!(names(sort), "B,z,c.txt,d.pdf,a.txt");
    }

    #[test]
    fn sorted_selection_still_identifies_the_original_entry() {
        let entries = entries();
        let mut sort = Sort::default();
        sort.change(Field::Size);
        sort.change(Field::Size);
        let visible: Vec<_> = sort
            .order(&entries)
            .into_iter()
            .filter(|&i| entries[i].name.ends_with(".txt"))
            .collect();
        assert_eq!(visible, [3, 2]);
        assert_eq!(entries[visible[1]].name, "a.txt");
    }

    #[test]
    fn grid_navigation_handles_incomplete_rows() {
        assert_eq!(next_cursor(None, 0, 3, "down"), None);
        assert_eq!(next_cursor(None, 5, 3, "down"), Some(0));
        assert_eq!(next_cursor(Some(2), 5, 3, "down"), Some(4));
        assert_eq!(next_cursor(Some(4), 5, 3, "up"), Some(1));
        assert_eq!(next_cursor(Some(3), 5, 3, "down"), Some(3));
        assert_eq!(next_cursor(Some(0), 5, 3, "left"), Some(0));
        assert_eq!(next_cursor(Some(3), 5, 3, "end"), Some(4));
    }

    #[test]
    fn narrow_panes_reclaim_sidebars_and_grid_keeps_whole_cells() {
        let ws = Workspace {
            view: View::Grid,
            info: true,
            ..Default::default()
        };
        let layout = ws.layout(360., Default::default(), true);
        assert!(!layout.side_info);
        assert_eq!(layout.rail, 0.);
        assert_eq!(ws.columns(layout.list, false), 3);
        let wide = ws.layout(940., Default::default(), true);
        assert!(wide.side_info && wide.rail > 0. && wide.list > 500.);
        assert_eq!(ws.columns(wide.list, true), 2);
    }
}
