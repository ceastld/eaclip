//! Single-line labels for windows and paths that look alike in one column.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use gpui::{canvas, prelude::*, px, Pixels, SharedString};
use serde_json::Value;
use unicode_segmentation::UnicodeSegmentation;

use super::window_visual;

pub(super) type Titles = HashMap<usize, Rc<Title>>;

#[derive(Debug)]
pub(super) struct Title {
    text: SharedString,
    /// First different grapheme within this group and within its parent group.
    difference: usize,
    parent: usize,
    fitted: RefCell<Option<(Pixels, f32, SharedString)>>,
}

pub(super) fn prepare(items: &[Value]) -> Titles {
    let mut rows: Vec<_> = items
        .iter()
        .enumerate()
        .filter_map(|(row, node)| {
            let title = window_visual(node)?["title"].as_str()?;
            Some((row, title.replace(['\r', '\n'], " ")))
        })
        .collect();
    rows.sort_by(|a, b| a.1.cmp(&b.1));
    for group in rows.chunk_by_mut(|a, b| a.1 == b.1) {
        if group.len() > 1 {
            qualify(group, items);
        }
    }

    fitted_titles(&mut rows)
}

pub(super) fn file_path(node: &Value) -> Option<&str> {
    if !matches!(node["role"].as_str(), Some("file" | "opened-folder" | "file-add-opened" | "reopen")) {
        return None;
    }
    let path = node["payload"]["path"].as_str()?;
    path.contains(['\\', '/']).then_some(path)
}

/// Compute once per column, after pagination. Never probe a path or change
/// the underlying command, its full-path hint or the user's directory list.
pub(super) fn prepare_files(items: &[Value]) -> Titles {
    let mut groups = HashMap::<String, Vec<(usize, &str)>>::new();
    for (row, node) in items.iter().enumerate() {
        if let (Some(path), Some(title)) = (file_path(node), node["title"].as_str()) {
            groups.entry(title.to_lowercase()).or_default().push((row, path));
        }
    }
    let mut rows = Vec::new();
    for group in groups.values() {
        if group.len() == 1 {
            let row = group[0].0;
            rows.push((row, super::text(&items[row], "title")));
            continue;
        }
        let mut paths = Vec::new();
        for &(row, path) in group {
            let mut parts: Vec<_> = path.split(['\\', '/']).filter(|s| !s.is_empty()).collect();
            let leaf = parts.pop().unwrap_or_default();
            paths.push((row, leaf, parts));
        }
        let parents: Vec<_> = paths.iter().map(|(_, _, parts)| parts.as_slice()).collect();
        let levels = differing_levels(&parents);
        for (row, leaf, parts) in paths {
            let mut title = super::text(&items[row], "title");
            // Files whose extensions were hidden can even share the same parent.
            if items[row]["payload"]["isDirectory"] == false
                && leaf.rsplit_once('.').is_some_and(|(stem, _)| stem == title)
            {
                title = leaf.to_owned();
            }
            let context: Vec<_> = levels.iter().rev()
                .filter_map(|&depth| parts.iter().rev().nth(depth).copied())
                .collect();
            if !context.is_empty() {
                title.push_str(" · ");
                title.push_str(&context.join(" › "));
            }
            rows.push((row, title));
        }
    }
    let mut titles = fitted_titles(&mut rows);
    // A difference in casing can sort two otherwise identical names apart.
    // Both still need their qualifiers even when their first letter differs.
    for (row, text) in rows {
        if items[row]["title"] != text {
            let difference = items[row]["title"].as_str().unwrap_or_default().len();
            titles.entry(row).or_insert_with(|| Title::new(&text, difference, 0));
        }
    }
    titles
}

/// Compare from the leaf outwards. Keep a level only if it separates
/// previously indistinguishable parents, e.g. A\build\out and B\build\out
/// need A and B, never build. Group IDs avoid repeatedly joining long paths.
fn differing_levels(parents: &[&[&str]]) -> Vec<usize> {
    let mut groups = vec![0; parents.len()];
    let mut count = 1;
    let mut levels = Vec::new();
    for depth in 0..parents.iter().map(|p| p.len()).max().unwrap_or(0) {
        let mut partitions = HashMap::new();
        for (parts, id) in parents.iter().zip(&mut groups) {
            let part = parts.iter().rev().nth(depth).map(|s| s.to_lowercase());
            let next = partitions.len();
            *id = *partitions.entry((*id, part)).or_insert(next);
        }
        if partitions.len() > count {
            levels.push(depth);
            count = partitions.len();
        }
        if count == parents.len() {
            break;
        }
    }
    levels
}

// Compare labels in sorted order without changing the underlying menu.
fn fitted_titles(rows: &mut [(usize, String)]) -> Titles {
    rows.sort_by(|a, b| a.1.cmp(&b.1));
    let mut titles = Titles::new();
    if rows.len() > 1 {
        distinguish(rows, 0, &mut titles);
    }
    titles
}

// Split at each shared prefix. For "East / 001", "East / 002", "West / 001",
// "West / 002" both the region and the number matter, even in a narrow row.
fn distinguish(rows: &[(usize, String)], parent: usize, titles: &mut Titles) {
    let first = &rows[0].1;
    let last = &rows[rows.len() - 1].1;
    let difference: usize =
        first.graphemes(true).zip(last.graphemes(true)).take_while(|(a, b)| a == b).map(|(s, _)| s.len()).sum();
    for group in
        rows.chunk_by(|a, b| a.1[difference..].graphemes(true).next() == b.1[difference..].graphemes(true).next())
    {
        if group.len() > 1 && group.len() < rows.len() {
            distinguish(group, difference, titles);
        } else if difference > 0 {
            for (row, text) in group {
                titles.insert(*row, Title::new(text, difference, parent));
            }
        }
    }
}

fn qualify(group: &mut [(usize, String)], items: &[Value]) {
    // Explorer's short title is the leaf name. Its original title is already
    // in the snapshot, so no filesystem or window queries are needed.
    let parents: Vec<_> = group
        .iter()
        .map(|(row, title)| {
            items[*row]["description"]
                .as_str()
                .unwrap_or_default()
                .trim_end_matches(['/', '\\'])
                .strip_suffix(title.as_str())
                .and_then(|path| path.strip_suffix(['/', '\\']))
                .unwrap_or_default()
        })
        .collect();
    let distinct = parents.iter().collect::<HashSet<_>>().len();
    if distinct > 1 {
        // Keep just enough trailing components to distinguish all the paths.
        let components = parents.iter().map(|path| path.split(['/', '\\']).count()).max().unwrap_or(1);
        let depth = (1..=components)
            .find(|&depth| parents.iter().map(|p| path_suffix(p, depth)).collect::<HashSet<_>>().len() == distinct)
            .unwrap_or(components);
        for ((_, title), path) in group.iter_mut().zip(parents) {
            if !path.is_empty() {
                title.push_str(&format!(" · {}", path_suffix(path, depth)));
            }
        }
    } else {
        for key in ["app", "exe"] {
            let name = |row: usize| items[row]["visual"]["window"][key].as_str().unwrap_or_default();
            if group.iter().any(|(row, _)| name(*row) != name(group[0].0)) {
                for (row, title) in group.iter_mut() {
                    if !name(*row).is_empty() {
                        title.push_str(&format!(" · {}", name(*row)));
                    }
                }
                break;
            }
        }
    }
    // Stable sort keeps the original order for otherwise identical windows.
    group.sort_by(|a, b| a.1.cmp(&b.1));
    for identical in group.chunk_by_mut(|a, b| a.1 == b.1) {
        if identical.len() > 1 {
            for (i, (_, title)) in identical.iter_mut().enumerate() {
                title.push_str(&format!(" #{}", i + 1));
            }
        }
    }
}

fn path_suffix(path: &str, depth: usize) -> &str {
    path.rmatch_indices(['/', '\\']).nth(depth - 1).map_or(path, |(i, _)| &path[i + 1..])
}

impl Title {
    fn new(text: &str, difference: usize, parent: usize) -> Rc<Self> {
        Rc::new(Self {
            text: text.replace(['\r', '\n'], " ").into(),
            difference,
            parent,
            fitted: RefCell::default(),
        })
    }

    pub(super) fn render(self: &Rc<Self>, font: f32) -> impl IntoElement {
        let title = self.clone();
        // Use the actual space left by the icon, state chips and arrow.
        canvas(
            move |bounds, window, _| {
                let style = window.text_style();
                let shape = |text: SharedString| {
                    let run = style.to_run(text.len());
                    window.text_system().shape_line(text, px(font), &[run], None)
                };
                if let Some((width, size, text)) = title.fitted.borrow().as_ref() {
                    if *width == bounds.size.width && *size == font {
                        return shape(text.clone());
                    }
                }
                let line = shape(title.text.clone());
                if line.width <= bounds.size.width {
                    return line;
                }
                let fitted = title.fit(f32::from(bounds.size.width), |s| f32::from(shape(s.to_owned().into()).width));
                let fitted = SharedString::from(fitted);
                *title.fitted.borrow_mut() = Some((bounds.size.width, font, fitted.clone()));
                shape(fitted)
            },
            |bounds, line, window, cx| {
                let _ = line.paint(bounds.origin, bounds.size.height, window, cx);
            },
        )
        .w_full()
        .h(px(font * 1.25))
    }

    /// The full line overflows. Keep the usual leading text if the difference
    /// is already visible. Otherwise trade some shared text for local context.
    fn fit(&self, width: f32, measure: impl Fn(&str) -> f32) -> String {
        let text = self.text.as_ref();
        let ends: Vec<_> = text.grapheme_indices(true).map(|(i, _)| i).chain([text.len()]).collect();
        let focus = ends.partition_point(|&i| i < self.difference).min(ends.len().saturating_sub(2));
        let prefix = |limit, max| ends[..=limit].partition_point(|&i| measure(&text[..i]) <= max).saturating_sub(1);
        let ellipsis = measure("…");
        let space = width - ellipsis;
        let ordinary = prefix(ends.len() - 1, space);
        if ordinary > focus || self.difference == text.len() {
            return format!("{}…", text[..ends[ordinary]].trim_end());
        }

        // A whole short field ("华东区" in "… · 华东区 · 在线文档") is easier to
        // scan than two ellipses and a fragment of the common application name.
        let separator = |i: usize| matches!(&text[ends[i]..ends[i + 1]], " " | "·" | "|" | "—" | "/" | "\\");
        if let Some(split) = (0..focus).rfind(|&i| separator(i)) {
            let end = (focus + 1..ends.len() - 1).find(|&i| separator(i)).unwrap_or(ends.len() - 1);
            let part = &text[ends[split + 1]..ends[end]];
            let budget = space - measure(&format!(" {part}"));
            if budget >= space * 0.4 && !separator(focus) {
                let head = prefix(split, budget);
                if ends[head] > self.parent || self.parent >= ends[split + 1] {
                    return format!("{}… {part}", text[..ends[head]].trim_end());
                }
            }
        }

        let mut start = focus.saturating_sub(2);
        while start < focus && measure(&text[ends[start]..ends[focus + 1]]) > space * 0.6 {
            start += 1;
        }
        let context = measure(&text[ends[start]..ends[focus + 1]]);
        let budget = (space * 0.45).min(space - context - ellipsis);
        let head = prefix(start, budget);
        let mut result = format!("{}…", text[..ends[head]].trim_end());
        if self.parent > 0 && self.parent >= ends[head] && self.parent < ends[start] {
            let pivot = ends.partition_point(|&i| i < self.parent);
            let from = pivot.saturating_sub(1);
            let to = (pivot + 2).min(start);
            let part = text[ends[from]..ends[to]].trim();
            if measure(part) <= budget {
                result = format!("{part}…");
            }
        }
        let tail = &text[ends[start]..];
        if measure(&format!("{result}{tail}")) <= width {
            result.push_str(tail);
        } else {
            let count = ends[start..]
                .partition_point(|&end| measure(&format!("{result}{}…", &text[ends[start]..end])) <= width);
            if start + count <= focus + 1 {
                return text[ends[focus]..ends[focus + 1]].to_string();
            }
            result.push_str(text[ends[start]..ends[start + count - 1]].trim_end());
            result.push('…');
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn window(title: &str) -> Value {
        json!({"visual":{"window":{"title":title,"app":"Browser","exe":"browser.exe","pid":42}}})
    }

    fn width(s: &str) -> f32 {
        s.graphemes(true).count() as f32
    }

    fn folder(path: &str) -> Value {
        let name = path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap();
        json!({"role":"file", "title":name, "payload":{"path":path, "isDirectory":true}})
    }

    #[test]
    fn file_titles_skip_repeated_ancestors_across_sections_and_leave_commands_untouched() {
        let mut opened = folder(r"D:\项目\网站\新版\设计稿");
        opened["role"] = json!("opened-folder");
        let items = [
            opened,
            json!({"kind":"Separator"}),
            folder("D:/项目/桌面端/新版/设计稿/"),
            folder(r"D:\项目\素材"),
            json!({"role":"file-add-clipboard","title":"设计稿","payload":{"path":"D:\\其他\\设计稿"}}),
        ];
        let before = items.clone();
        let titles = prepare_files(&items);
        assert_eq!(items, before);
        assert_eq!(titles.len(), 2);
        assert_eq!(titles[&0].text.as_ref(), "设计稿 · 网站");
        assert_eq!(titles[&2].text.as_ref(), "设计稿 · 桌面端");
    }

    #[test]
    fn file_titles_show_only_levels_needed_to_resolve_all_collisions() {
        let items = [
            folder(r"D:\甲\公共\春季\build\out"),
            folder(r"D:\乙\公共\春季\build\out"),
            folder(r"D:\乙\公共\秋季\build\out"),
            folder(r"C:\Archive\Backup"),
            folder(r"D:\Archive\backup"),
        ];
        let titles = prepare_files(&items);
        for (row, label) in ["out · 甲 › 春季", "out · 乙 › 春季", "out · 乙 › 秋季",
                              "Backup · C:", "backup · D:"].iter().enumerate() {
            assert_eq!(titles[&row].text.as_ref(), *label);
        }
    }

    #[test]
    fn file_titles_compare_network_paths_as_text_and_ignore_duplicate_paths() {
        let items = [folder(r"\\server1\Shared\文件"), folder(r"\\server2\shared\文件"),
                     folder(r"\\SERVER2\SHARED\文件\")];
        let titles = prepare_files(&items);
        assert_eq!(titles[&0].text.as_ref(), "文件 · server1");
        assert_eq!(titles[&1].text.as_ref(), "文件 · server2");
        assert_eq!(titles[&2].text.as_ref(), "文件 · SERVER2");
    }

    #[test]
    fn file_titles_keep_hidden_extensions_and_late_differences_visible_when_needed() {
        let file = |ext: &str| json!({"role":"file", "title":"复盘",
            "payload":{"path":format!(r"C:\样例\复盘.{ext}"),"isDirectory":false}});
        let titles = prepare_files(&[
            file("txt"), file("pdf"),
            folder(r"D:\项目\年度项目交付与验收资料汇总表（华东区）"),
            folder(r"D:\项目\年度项目交付与验收资料汇总表（华北区）"),
        ]);
        assert_eq!(titles[&0].text.as_ref(), "复盘.txt");
        assert_eq!(titles[&1].text.as_ref(), "复盘.pdf");
        assert_ne!(titles[&2].fit(10., width), titles[&3].fit(10., width));
    }

    #[test]
    fn ignores_other_rows_and_keeps_normal_titles() {
        let items = [
            window("ChatGPT"),
            window("Moonlight"),
            json!({"title":"ChatGPT"}),
            json!({"visual":{"windowGroup":{"app":"ChatGPT"}}}),
        ];
        assert!(prepare(&items).is_empty());
        let titles = prepare(&[window("Readme - project one"), window("Report - project two")]);
        assert_eq!(titles[&0].fit(10., width), "Readme -…");
        assert_eq!(titles[&1].fit(10., width), "Report -…");
    }

    #[test]
    fn exposes_a_hidden_difference_even_with_a_common_app_suffix() {
        let title =
            |name: &str| window(&format!("年度项目交付进度与验收计划汇总表 · {name} · 在线文档 - Google Chrome"));
        let items = [title("华东区"), window("Other"), title("华北区"), title("华南区")];
        let before = items.clone();
        let titles = prepare(&items);
        assert_eq!(items, before);
        assert!(!titles.contains_key(&1));
        for (row, region) in [(0, "华东区"), (2, "华北区"), (3, "华南区")] {
            let shown = titles[&row].fit(13., width);
            assert!(shown.starts_with("年度") && shown.ends_with(region), "{shown}");
            assert!(width(&shown) <= 13.);
        }
    }

    #[test]
    fn repeated_names_use_the_shortest_distinct_parent_paths_then_apps_or_numbers() {
        let folder = |path: &str| {
            let mut node = window("设计稿");
            node["description"] = json!(path);
            node
        };
        let mut mail = window("首页");
        mail["visual"]["window"]["app"] = json!("Mail");
        let titles = prepare(&[
            folder(r"D:\项目\网站\新版\设计稿"),
            window("首页"),
            window("无标题"),
            folder(r"D:\项目\桌面端\新版\设计稿"),
            mail,
            window("无标题"),
        ]);
        assert_eq!(titles[&0].text.as_ref(), r"设计稿 · 网站\新版");
        assert_eq!(titles[&3].text.as_ref(), r"设计稿 · 桌面端\新版");
        assert_eq!(titles[&1].text.as_ref(), "首页 · Browser");
        assert_eq!(titles[&4].text.as_ref(), "首页 · Mail");
        assert_eq!(titles[&2].text.as_ref(), "无标题 #1");
        assert_eq!(titles[&5].text.as_ref(), "无标题 #2");
    }

    #[test]
    fn keeps_graphemes_and_ordinals_visible_in_narrow_rows() {
        let prefix = "A long shared document name ";
        let titles = prepare(&[window(&format!("{prefix}👩‍💻")), window(&format!("{prefix}👩‍🎨"))]);
        assert!(titles[&0].fit(7., width).ends_with("👩‍💻"));
        assert!(titles[&1].fit(7., width).ends_with("👩‍🎨"));
        let titles = prepare(&[window(prefix), window(prefix)]);
        assert!(titles[&0].fit(7., width).ends_with("#1"));
        assert!(titles[&1].fit(7., width).ends_with("#2"));
    }

    #[test]
    fn preserves_both_levels_of_a_nested_difference() {
        let mut items = Vec::new();
        for region in ["华东区", "华北区"] {
            for number in ["001", "002"] {
                items.push(window(&format!("年度最新情况更新-{region}-测试项目结算明细-{number}.xlsx")));
            }
        }
        let titles = prepare(&items);
        let labels: HashSet<_> = titles.values().map(|title| title.fit(13., width)).collect();
        assert_eq!(labels.len(), 4, "{labels:?}");
    }

    #[test]
    fn distinguishes_a_title_that_is_a_prefix_even_with_repeated_end_characters() {
        let name = "北京市丰台区2025年度学生统计单元测试111";
        let titles = prepare(&[window(name), window(&format!("{name}1"))]);
        assert_ne!(titles[&0].fit(13., width), titles[&1].fit(13., width));
    }
}
