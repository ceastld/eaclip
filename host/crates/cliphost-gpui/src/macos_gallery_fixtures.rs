use super::*;

pub(super) fn sample_rows() -> Vec<Row> {
    (0..96)
        .map(|i| Row {
            key: format!("sample-{i}"),
            label: if i == 0 {
                "蓝色窗口.png".into()
            } else {
                format!("Capture-{i} 窗口.png")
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
    let source = image::RgbaImage::from_pixel(54, 36, image::Rgba([24, 80 + i as u8, 182, 255]));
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
        let rows = sample_rows();
        assert_eq!(rows[0].actions(), &[Preview, Copy, Pin, Edit, Star]);
        for i in [1, 2] {
            assert_eq!(rows[i].actions(), &[Preview, Copy, Star]);
        }
        for i in [93, 94] {
            assert_eq!(rows[i].actions(), &[Locate, Copy, Duplicate]);
        }
        assert_eq!(rows[95].actions(), &[Restore]);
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
            p.reload(cx);
            assert_eq!(p.visible.len(), 93);
            assert!(p.host.is_none());
        });
        workspace.focus_gallery(window, cx);
        cx.notify();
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
            p.navigate("down", window, cx);
            assert_eq!(p.selected, Some(1));
            let stale = p.view_generation;
            p.category = Category::Pins;
            p.reload(cx);
            assert_eq!(p.visible, [93, 94]);
            p.perform(Action::Locate, stale, 93, window, cx);
            assert!(p.message.is_none());
            p.category = Category::Closed;
            p.reload(cx);
            assert_eq!(p.visible, [95]);
            p.category = Category::Library;
            p.reload(cx);
        });
        self.gallery.set_filter(
            |f| {
                f.create_time_filter = -2;
                f.date = sample_rows()[0].date()[..10].to_owned();
            },
            cx,
        );
        let filtered = panel.read(cx).visible.clone();
        assert!(!filtered.is_empty() && filtered.len() <= 25 && filtered[0] == 0);
        self.gallery
            .set_filter(|f| f.date = "2026-02-30".into(), cx);
        assert!(self.gallery.error.is_some());
        assert_eq!(panel.read(cx).visible, filtered);
        assert_eq!(self.advanced.create_time_filter, 0);
        self.gallery.suspend(window, cx);
        assert!(panel.read(cx).stamp.is_none());
        assert!(panel.read(cx).entries.is_empty());
        assert!(panel.read(cx).reading.is_empty() && panel.read(cx).cache.is_empty());
        self.primary_tab = ClipboardTab::History;
        self.gallery.enabled = false;
        self.focus.focus(window);
        cx.notify();
    }
}
