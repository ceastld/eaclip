use super::*;

pub(super) fn sample_rows() -> Vec<Row> {
    (0..96)
        .map(|i| Row {
            key: format!("sample-{i}"),
            label: match i {
                0 => "蓝色窗口.png".into(),
                1 => "Capture-1 窗口.gif".into(),
                2 => "Capture-2 窗口.mp4".into(),
                93 => "文字贴图 · 18 字".into(),
                94 => "图片贴图 · 120×90".into(),
                95 => "最近关闭的图片".into(),
                _ => format!("Capture-{i} 窗口.png"),
            },
            kind: match i {
                1 => Kind::Gif,
                2 => Kind::Movie,
                93 => Kind::TextPin,
                94.. => Kind::ImagePin,
                _ => Kind::Image,
            },
            size: 65536,
            added: 1_750_000_000 - i as i64 * 3600,
            starred: i % 7 == 0,
            closed: i == 95,
            origin: Origin::Sample(i),
        })
        .collect()
}

pub(super) fn sample_image(i: usize) -> Option<Arc<RenderImage>> {
    let mut data = std::io::Cursor::new(Vec::new());
    // Distinct synthetic thumbnails make selection order and recycled
    // cards visible even on a narrow list. No real media is opened.
    let (width, height) = match i {
        0 => (144, 90),
        2 => (160, 90),
        _ => (120, 90),
    };
    let source = image::RgbaImage::from_fn(width, height, |x, y| {
        let tint = (i * 47 % 120) as u8;
        let rgb = if y < 12 {
            [32 + tint, 70, 158]
        } else if x < width / 4 {
            [180 + tint / 2, 204, 248]
        } else if y > 21 && y < 48 && x > width / 3 && x < width - 10 {
            [26 + tint, 133 + tint / 2, 201]
        } else if y > 54 && y % 8 < 3 && x > width / 3 && x < width - 22 {
            [91, 113, 150]
        } else {
            [234, 240, 250]
        };
        image::Rgba([rgb[0], rgb[1], rgb[2], 255])
    });
    source.write_to(&mut data, image::ImageFormat::Png).ok()?;
    thumbnail(data.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_embedded_gallery_matches_local_dates_categories_and_each_query_term() {
        let samples = sample_rows();
        let all = (None, None);
        let dt = UNIX_EPOCH + Duration::from_secs(1_750_000_000);
        let row = &samples[0];
        assert!(row.matches(
            Category::Library,
            (Some(dt), None),
            &["窗口".into(), "蓝色".into()]
        ));
        assert!(!row.matches(Category::Library, (None, Some(dt)), &[]));
        assert!(!row.matches(Category::Library, all, &["蓝色".into(), "无匹配".into()]));
        assert!(samples[1].matches(Category::Library, all, &["gif".into(), "capture".into()]));
        assert!(samples[0].matches(Category::Library, all, &["星标".into()]));
        assert!(!samples[1].matches(Category::Library, all, &["starred".into()]));
        assert!(samples[2].matches(Category::Videos, all, &[".mp4".into()]));
        assert!(samples[0].matches(Category::Starred, all, &[]));
        assert!(!samples[1].matches(Category::Starred, all, &[]));
        assert!(samples[93].matches(Category::Pins, all, &[]));
        assert!(!samples[93].matches(Category::Library, all, &[]));
        assert!(samples[95].matches(Category::Closed, all, &[]));
        assert!(!samples[95].matches(Category::Pins, all, &[]));
        assert!(!samples[95].matches(Category::Starred, all, &[]));
    }

    #[test]
    fn macos_embedded_gallery_guards_outputs_for_movies_pins_and_closed_items() {
        use Action::*;
        let mut rows = sample_rows();
        assert_eq!(rows[0].actions(false), &[Preview, Copy, Pin, Edit, Star]);
        assert_eq!(rows[1].actions(false), &[Preview, Copy, Star]);
        rows[2].size = 512 * 1024 * 1024;
        assert_eq!(
            rows[2].actions(false),
            &[Preview, Copy, Convert, SaveMovie, Star]
        );
        assert_eq!(rows[2].actions(true), &[Preview, Copy, Star]);
        rows[2].size += 1;
        assert_eq!(rows[2].actions(false), &[Preview, Copy, SaveMovie, Star]);
        for i in [93, 94] {
            assert_eq!(rows[i].actions(false), &[Locate, Copy, Duplicate]);
        }
        assert_eq!(rows[95].actions(false), &[Restore]);
    }

    #[test]
    fn macos_embedded_gallery_video_dates_and_compact_tabs() {
        let rows = sample_rows();
        let video = &rows[2];
        let start = UNIX_EPOCH + Duration::from_secs(video.added as u64);
        let range = (Some(start), Some(start + Duration::from_secs(1)));
        let day = video.date()[..10].to_owned();
        for name in ["recording", "录屏", "video", "视频"] {
            assert!(video.matches(Category::Videos, range, &[name.into(), day.clone()]));
        }
        let local_day = video.local_time().unwrap().date_naive();
        let tomorrow = local_day.succ_opt().unwrap();
        assert!(video.matches_on(Category::Videos, range, &["今天".into()], local_day));
        for yesterday in ["昨天", "yesterday"] {
            let terms = [yesterday.into(), "录屏".into()];
            assert!(video.matches_on(Category::Videos, range, &terms, tomorrow));
            assert!(!video.matches_on(Category::Videos, range, &terms, local_day));
        }
        assert!(!video.matches(Category::Videos, (None, Some(start)), &[]));
        assert!(!video.matches(Category::Images, range, &[]));
        for i in [0, 1, 93, 95] {
            assert!(!rows[i].matches(Category::Videos, (None, None), &[]));
            assert_eq!(rows[i].matches(Category::Images, (None, None), &[]), i <= 1);
        }
        for width in 248..=540 {
            let w = width as f32;
            let tabs: f32 = Category::TABS.iter().map(|t| t.tab_width(w)).sum();
            let buttons = if w >= 350. { 3. } else { 2. };
            // Six sources, one spacer and the trailing toolbar, with 2pt gaps.
            assert!(
                tabs + buttons * 26. + (6. + buttons) * 2. + 14. <= w,
                "{width}"
            );
        }
    }

    #[test]
    fn macos_embedded_gallery_menu_follows_exact_selection_and_rejects_replacements() {
        use menu::Menu;
        let mut rows = sample_rows();
        let visible = [0, 2, 3, 4];
        let selected = Selection::all(&[4, 3]);
        let clicked = selected.context(&visible, 3).unwrap();
        assert_eq!(clicked, selected);
        assert!(selected.context(&visible, 5).is_none());
        let menu = Menu::new(&rows, &visible, clicked, false, 6).unwrap();
        assert!(menu.commands.contains(&Some(Action::Batch(Batch::Gif))));
        assert!(!menu.commands.contains(&Some(Action::Copy)));
        assert!(menu
            .labels(&rows)
            .iter()
            .all(|s| s.is_empty() || s.ends_with("(2)")));
        assert!(menu.matches(&rows, &selected, 6));
        assert!(!menu.matches(&rows, &Selection::all(&[3, 4]), 6));
        assert!(!menu.matches(&rows, &selected, 7));
        rows[4].key.push_str("-changed");
        assert!(!menu.matches(&rows, &selected, 6));
        assert!(Menu::new(&rows, &[4], selected.clone(), false, 6).is_none());
        let single = selected.context(&visible, 2).unwrap();
        assert_eq!(single.sole(), Some(2));
        let movie = Menu::new(&rows, &visible, single, false, 7).unwrap();
        assert!(movie.commands.contains(&Some(Action::Convert)));
        assert!(!movie.commands.contains(&Some(Action::Batch(Batch::Gif))));
        let masked = Menu::new(&rows, &visible, selected, true, 8).unwrap();
        assert_eq!(masked.commands, [Some(Action::Batch(Batch::Star))]);
        let masked_movie = Menu::new(&rows, &visible, Selection::single(Some(2)), true, 8).unwrap();
        assert_eq!(
            masked_movie.commands,
            [
                Some(Action::Preview),
                Some(Action::Copy),
                Some(Action::Star)
            ]
        );
        let photo = Menu::new(&rows, &visible, Selection::single(Some(0)), false, 9).unwrap();
        for cmd in [Batch::Adjust, Batch::Inspect, Batch::Export] {
            assert!(photo.commands.contains(&Some(Action::Batch(cmd))));
        }
        let labels = photo.labels(&rows);
        assert!(labels.iter().all(|s| !s.contains("蓝色")));
        assert_eq!(labels.len(), photo.commands.len());
        let closed = Menu::new(&rows, &[95], Selection::single(Some(95)), false, 10).unwrap();
        assert_eq!(closed.commands, [Some(Action::Restore)]);
        let active = Menu::new(&rows, &[93], Selection::single(Some(93)), false, 11).unwrap();
        assert_eq!(
            active.commands,
            [
                Some(Action::Locate),
                Some(Action::Copy),
                Some(Action::Duplicate)
            ]
        );
    }

    #[test]
    fn macos_embedded_gallery_bounds_visible_rows_and_thumbnail_decoding() {
        assert_eq!(visible_window(0..6, 3, 2000), 0..21);
        assert_eq!(visible_window(9..11, 4, 2000), 32..48);
        assert_eq!(visible_window(30..32, 3, 95), 87..95);
        assert_eq!(visible_window(11..12, 1, 0), 0..0);
        assert_eq!(visible_window(0..800, 8, 2000).len(), MAX_THUMBS);
        assert!(sample_image(2).is_some());
        assert!(thumbnail(b"garbage".to_vec()).is_none());
        let mut data = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(241, 1)
            .write_to(&mut data, image::ImageFormat::Png)
            .unwrap();
        assert!(thumbnail(data.into_inner()).is_none());
    }

    #[test]
    fn macos_embedded_gallery_pick_keeps_single_image_tools_distinct_and_refuses_ineligible_rows() {
        let mut rows = sample_rows();
        let visible = [0, 1, 2, 3, 6, 7, 9, 93];
        let single = Selection::single(Some(3));
        let choices = selection::pick_options(&rows, &visible, &single, false);
        assert_eq!(choices, [Batch::Inspect, Batch::Stitch, Batch::Gif]);
        let menu = menu::Menu::new(&rows, &visible, single.clone(), false, 1).unwrap();
        assert!(menu.commands.contains(&Some(Action::Batch(Batch::Inspect))));
        for op in choices {
            assert!(menu.commands.contains(&Some(Action::Pick(op))));
        }
        for i in [1, 2, 8, 93] {
            let other = Selection::single(Some(i));
            assert!(selection::pick_options(&rows, &visible, &other, false).is_empty());
        }
        assert!(selection::pick_options(&rows, &visible, &single, true).is_empty());
        let pair = single.clone().choose(&visible, 6, true, false);
        assert!(selection::pick_options(&rows, &visible, &pair, false).is_empty());
        rows[3].size = 64 * 1024 * 1024 + 1;
        assert!(selection::pick_options(&rows, &visible, &single, false).is_empty());
    }

    #[test]
    fn macos_embedded_gallery_selection_tracks_anchor_order_and_exact_keys() {
        let visible = [0, 3, 6, 7, 9];
        let start = Selection::single(Some(6));
        let added = start.clone().choose(&visible, 0, true, false);
        assert_eq!(added.order, [6, 0]);
        assert_eq!(added.sole(), None);
        assert_eq!(added.clone().choose(&visible, 0, true, false), start);
        assert_eq!(
            added.clone().choose(&visible, 3, true, true).order,
            [6, 0, 3]
        );
        assert_eq!(added.clone().choose(&visible, 1, true, false), added);
        let range = start.choose(&visible, 0, false, true);
        assert_eq!(range.order, [0, 3, 6]);
        assert_eq!(range.active, Some(0));
        assert_eq!(range.choose(&visible, 7, false, true).order, [6, 7]);
        assert_eq!(Selection::all(&visible).order, visible);
        let mut rows = sample_rows();
        let keys = vec![rows[6].key.clone(), rows[0].key.clone()];
        rows.swap(0, 6);
        assert_eq!(
            Selection::restore(Some(&keys), &rows, &visible).order,
            [0, 6]
        );
        rows[6].key.push_str("-replaced");
        assert_eq!(
            Selection::restore(Some(&keys), &rows, &visible),
            Selection::default()
        );
        assert_eq!(Selection::restore(None, &rows, &visible).sole(), Some(0));
        assert_eq!(
            Selection::restore(Some(&[]), &rows, &visible),
            Selection::default()
        );
        assert_eq!(
            Selection::restore(Some(&keys[1..]), &rows, &visible),
            Selection::default()
        );
    }

    #[test]
    fn macos_embedded_gallery_batch_rejects_hidden_private_mixed_and_oversize_media() {
        use Batch::*;
        let mut rows = sample_rows();
        let visible: Vec<_> = (0..93).collect();
        let tools = |rows: &[Row], indices: &[usize], mask| {
            selection::available(rows, &visible, &Selection::all(indices), mask)
        };
        assert_eq!(
            tools(&rows, &[3], false),
            [Reveal, Adjust, Inspect, Pdf, Export]
        );
        assert_eq!(
            tools(&rows, &[3, 0], false),
            [Star, Reveal, Inspect, Stitch, Gif, Pin, Pdf, Export]
        );
        assert_eq!(tools(&rows, &[0, 7], false)[0], Unstar);
        assert_eq!(tools(&rows, &[0, 1, 2], false), [Star, Reveal]);
        assert_eq!(tools(&rows, &[0, 3], true), [Star]);
        assert!(tools(&rows, &[0], true).is_empty());
        assert!(tools(&rows, &[0, 0], false).is_empty());
        assert!(tools(&rows, &[0, 94], false).is_empty());
        assert!(tools(&rows, &[2000], false).is_empty());
        assert!(
            selection::available(&rows, &[93, 95], &Selection::all(&[93, 95]), false).is_empty()
        );
        assert!(selection::available(&rows, &[0, 95], &Selection::all(&[0, 95]), false).is_empty());
        let indices: Vec<_> = (3..28).collect();
        assert!(!tools(&rows, &indices, false).contains(&Pin));
        assert!(tools(&rows, &indices[..24], false).contains(&Pin));
        rows[3].size = 33 * 1024 * 1024;
        assert!(!tools(&rows, &[3, 0], false).contains(&Export));
        rows[0].size = u64::MAX;
        assert_eq!(tools(&rows, &[3, 0], false), [Star, Reveal]);
        let many: Vec<_> = (0..129)
            .map(|i| Row {
                key: format!("many-{i}"),
                ..rows[4].clone()
            })
            .collect();
        let ids: Vec<_> = (0..129).collect();
        assert!(selection::available(&many, &ids, &Selection::all(&ids), false).is_empty());
        assert!(
            selection::available(&many, &ids, &Selection::all(&ids[..128]), false)
                .contains(&Stitch)
        );
    }
}

// The Mac visual probe has a real GPUI window but no live profile or
// media access. It must never fall through to either native provider.
#[cfg(all(target_os = "macos", debug_assertions))]
#[doc(hidden)]
impl ClipboardPreview {
    pub fn show_gallery_visual(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use super::super::{ClipboardTab, UiModel};
        assert!(matches!(&self.model, UiModel::Fixture(_)) && cliphost_core::is_headless());
        self.primary_tab = ClipboardTab::Gallery;
        self.gallery.enabled = true;
        self.gallery.resume(window, cx);
        let workspace = self.gallery.workspace.as_ref().unwrap();
        workspace.0.update(cx, |p, cx| {
            p.fixture = true;
            p.page = Some(Page::Clipboard);
            p.reload(cx);
            assert_eq!(p.visible.len(), 93);
            assert!(p.host.is_none());
        });
        workspace.focus_gallery(window, cx);
        cx.notify();
    }

    // The probe sends actual mouse events. Only AppKit's menu reply is
    // simulated; the test process must never open a system menu or a file.
    pub fn check_gallery_menu_visual(
        &mut self,
        order: &[usize],
        command: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = self.gallery.workspace.as_ref().unwrap().0.clone();
        panel.update(cx, |p, cx| {
            assert!(cliphost_core::is_headless() && p.fixture && p.host.is_none());
            assert_eq!(p.selection.order, order);
            assert!(p.message.is_none() && p.pending.is_none());
            let menu = p
                .menu
                .as_ref()
                .expect("secondary click opened gallery menu");
            let lease = menu.lease;
            assert!(menu.matches(&p.entries, &p.selection, p.view_generation));
            let Some(command) = command else {
                assert!(p.search.read(cx).focus_handle().is_focused(window));
                p.finish_menu(lease, None, window, cx);
                assert!(p.message.is_none() && p.menu.is_none());
                assert!(p.search.read(cx).focus_handle().is_focused(window));
                return;
            };
            let (index, action) = menu
                .commands
                .iter()
                .enumerate()
                .filter_map(|(i, a)| a.map(|op| (i, op)))
                .find(|(_, op)| format!("{op:?}") == command)
                .expect("command available for the exact selection");
            let expected = match action {
                Action::Batch(op) => format!("{op:?} {order:?}"),
                _ => format!("{action:?}"),
            };
            p.finish_menu(lease, Some(index), window, cx);
            assert!(p.menu.is_none());
            if let Action::Pick(tool) = action {
                assert_eq!(p.pick.as_ref().map(|mode| mode.tool), Some(tool));
                assert!(p.message.is_none());
            } else {
                assert_eq!(p.message.take(), Some(expected));
            }
            p.finish_menu(lease, Some(index), window, cx);
            assert!(p.message.is_none(), "a menu can dispatch only once");
            assert_eq!(p.selection.order, order);
        });
    }

    pub fn check_gallery_visual(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use super::super::{ClipboardTab, UiModel};
        assert!(matches!(&self.model, UiModel::Fixture(_)) && cliphost_core::is_headless());
        let panel = self.gallery.workspace.as_ref().unwrap().0.clone();
        panel.update(cx, |p, cx| {
            assert!(p.fixture && p.list && p.host.is_none());
            assert_eq!(p.query, "蓝色");
            assert_eq!(p.visible, [0]);
            p.escape_search(window, cx);
            p.navigate("down", false, window, cx);
            assert_eq!(p.selection.sole(), Some(1));
            p.choose(4, false, false, cx);
            let first = p.selection.clone();
            let initial = p.view_generation;
            p.start_pick(Batch::Inspect, initial, window, cx);
            assert!(p.pick.is_some());
            p.navigate("enter", false, window, cx);
            assert!(p.pick.is_some(), "one image must not open the measuring tool");
            p.choose(2, false, false, cx);
            assert_eq!(p.selection, first);
            p.choose(6, false, false, cx);
            p.choose(3, false, false, cx);
            assert_eq!(p.selection.order, [4, 6]);
            p.navigate("escape", false, window, cx);
            assert!(p.pick.is_none() && p.selection == first);
            p.start_pick(Batch::Gif, initial, window, cx);
            assert!(p.pick.is_none());
            p.start_pick(Batch::Gif, p.view_generation, window, cx);
            let stale_apply = p.view_generation;
            p.navigate("right", false, window, cx);
            p.navigate("space", false, window, cx);
            p.choose(3, false, false, cx);
            p.finish_pick(true, stale_apply, window, cx);
            assert!(p.pick.is_some() && p.message.is_none());
            p.navigate("enter", false, window, cx);
            assert_eq!(p.message.as_deref(), Some("Gif [4, 5, 3]"));
            p.choose(4, false, false, cx);
            p.start_pick(Batch::Stitch, p.view_generation, window, cx);
            p.filter(None, cx);
            assert!(p.pick.is_none() && p.message.is_none());
            println!("GPUI gallery picking added images in order, rejected extra comparison targets and restored selection on Escape.");
            p.choose(4, false, false, cx);
            p.choose(3, true, false, cx);
            let current = p.view_generation;
            p.perform(Action::Copy, current, 3, window, cx);
            assert!(p.message.is_none());
            p.batch(Batch::Inspect, current, window, cx);
            assert_eq!(p.message.as_deref(), Some("Inspect [4, 3]"));
            p.choose(6, true, false, cx);
            p.batch(Batch::Stitch, current, window, cx);
            assert!(p.message.is_none());
            let batch_epoch = p.view_generation;
            p.open_menu(3, batch_epoch, window, cx);
            let menu = p.menu.as_ref().unwrap();
            let retired = menu.lease;
            let item = menu
                .commands
                .iter()
                .position(|cmd| *cmd == Some(Action::Batch(Batch::Gif)));
            assert!(item.is_some());
            p.filter(None, cx);
            p.finish_menu(retired, item, window, cx);
            p.batch(Batch::Reveal, batch_epoch, window, cx);
            assert!(p.message.is_none());
            assert_eq!(p.selection.sole(), Some(0));
            let stale = p.view_generation;
            p.category = Category::Pins;
            p.reload(cx);
            assert_eq!(p.visible, [93, 94]);
            p.choose(94, true, true, cx);
            assert_eq!(p.selection.sole(), Some(94));
            assert!(p.choices().is_empty());
            p.perform(Action::Locate, stale, 93, window, cx);
            assert!(p.message.is_none());
            p.category = Category::Closed;
            p.reload(cx);
            assert_eq!(p.visible, [95]);
            p.category = Category::Library;
            p.reload(cx);
        });
        let mut draft = self.gallery.filter.draft();
        let sample_day = |i: usize| sample_rows()[i].date()[..10].to_owned();
        draft.edit(0, sample_day(0));
        draft.edit(2, sample_day(0));
        self.gallery.apply_dates(&draft, cx).unwrap();
        let filtered = panel.read(cx).visible.clone();
        assert!(!filtered.is_empty() && filtered.len() <= 25 && filtered[0] == 0);
        draft.edit(0, "2026-02-30".into());
        assert!(self.gallery.apply_dates(&draft, cx).is_err());
        assert_eq!(panel.read(cx).visible, filtered);
        assert_eq!(self.advanced.create_time_filter, 0);
        panel.update(cx, |p, cx| {
            p.category = Category::Videos;
            p.filter(None, cx);
            assert_eq!(p.visible.contains(&2), filtered.contains(&2));
        });
        draft.edit(0, sample_day(2));
        draft.edit(2, sample_day(2));
        self.gallery.apply_dates(&draft, cx).unwrap();
        assert_eq!(panel.read(cx).visible, [2]);
        self.gallery.suspend(window, cx);
        assert!(panel.read(cx).stamp.is_none());
        assert!(panel.read(cx).entries.is_empty());
        assert!(panel.read(cx).selection.order.is_empty());
        assert!(panel.read(cx).reading.is_empty() && panel.read(cx).cache.is_empty());
        self.primary_tab = ClipboardTab::History;
        self.gallery.enabled = false;
        self.focus.focus(window);
        cx.notify();
    }

    pub fn start_gallery_dimensions_visual(&mut self, cx: &mut Context<Self>) {
        assert!(cliphost_core::is_headless());
        let panel = self.gallery.workspace.as_ref().unwrap().0.clone();
        let old = panel.update(cx, |panel, cx| {
            assert!(panel.fixture && panel.host.is_none());
            panel.query = "1280×800".into();
            panel.filter(None, cx);
            panel.measurement.unwrap()
        });

        // Change the range while the old image scan is pending. Include the
        // video's last minute and exclude the other 92 media entries.
        let minute = sample_rows()[2].date();
        let mut draft = self.gallery.filter.draft();
        for index in [0, 2] {
            draft.edit(index, minute[..10].to_owned());
            draft.edit(index + 1, minute[11..].to_owned());
        }
        self.gallery.apply_dates(&draft, cx).unwrap();
        panel.update(cx, |panel, cx| {
            panel.query = "录屏 1920X1080".into();
            panel.filter(None, cx);
            assert!(panel.measurement.is_some() && panel.measurement != Some(old));
            assert!(panel.visible.is_empty() && panel.selection.order.is_empty());
        });
    }

    pub fn finish_gallery_dimensions_visual(&mut self, cx: &mut Context<Self>) {
        assert!(cliphost_core::is_headless());
        let panel = self.gallery.workspace.as_ref().unwrap().0.clone();
        panel.update(cx, |panel, cx| {
            assert!(panel.fixture && panel.host.is_none());
            assert!(panel.measurement.is_none());
            assert_eq!(panel.visible, [2]);
            assert_eq!(panel.selection.sole(), Some(2));
            assert_eq!(panel.dimensions.get(&2), Some(&(1920, 1080)));
            panel.query.clear();
            panel.filter(None, cx);
            assert!(panel.dimensions.is_empty());
            assert_eq!(panel.visible, [2]);
        });
        let mut draft = self.gallery.filter.draft();
        draft.select_preset(super::super::gallery_dates::Preset::All);
        self.gallery.apply_dates(&draft, cx).unwrap();
        assert_eq!(panel.read(cx).visible.len(), 93);
    }

    pub fn gallery_selection_visual(&self, cx: &gpui::App) -> Vec<usize> {
        let p = self.gallery.workspace.as_ref().unwrap().0.read(cx);
        assert!(p.fixture && p.host.is_none());
        assert_ne!(p.message.as_deref(), Some("Copy"));
        p.selection.order.clone()
    }
}
