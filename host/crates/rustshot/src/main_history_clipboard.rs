//! 剪贴板里的图库使用等高虚拟行。操作、选择、解码和详情沿用工作台图库。
use super::*;
use gpui::{uniform_list, Div, ScrollStrategy, UniformListScrollHandle};
use std::ops::Range;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct CreatedRange(Option<SystemTime>, Option<SystemTime>);

impl CreatedRange {
    pub(super) fn is_active(self) -> bool {
        self.0.is_some() || self.1.is_some()
    }

    pub(super) fn contains(self, created: SystemTime) -> bool {
        self.0.is_none_or(|start| created >= start) && self.1.is_none_or(|end| created < end)
    }
}

pub(super) fn visible_items(
    items: &[Item],
    pending: &[Item],
    category: Filter,
    range: CreatedRange,
    query: &str,
) -> Vec<usize> {
    let query = query.trim();
    let today = library::local_time(SystemTime::now());
    items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            (category.accepts(item)
                && range.contains(item.created)
                && !pending.iter().any(|p| p.key == item.key)
                && (query.is_empty() || library::matches(item, query, today.as_ref())))
            .then_some(index)
        })
        .collect()
}

#[derive(Default)]
pub(super) struct ClipboardGallery {
    range: CreatedRange,
    #[cfg(feature = "embedded-host")]
    hover: Option<crate::embedded_view::GalleryHover>,
    list: bool,
    pub(super) scroll: UniformListScrollHandle,
    first_visible: usize,
    restore_position: bool,
    requested: Option<Vec<usize>>,
    loaded: Option<Vec<usize>>,
}

impl ClipboardGallery {
    pub(super) fn invalidate(&mut self) {
        self.requested = None;
        self.loaded = None;
    }
}

impl HistoryPage {
    pub(super) fn created_range(&self) -> CreatedRange {
        self.clipboard
            .as_ref()
            .map(|gallery| gallery.range)
            .unwrap_or_default()
    }

    pub(super) fn is_clipboard_list(&self) -> bool {
        self.clipboard.as_ref().is_some_and(|gallery| gallery.list)
    }

    pub(super) fn reset_clipboard_scroll(&self) {
        if let Some(gallery) = &self.clipboard {
            gallery.scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
        }
    }
}

impl SettingsView {
    #[cfg(all(debug_assertions, feature = "embedded-host"))]
    pub(crate) fn gallery_diagnostics(&self, cx: &gpui::App) -> (usize, bool, usize) {
        (
            self.history_visible(cx).len(),
            self.history.is_clipboard_list(),
            self.history.thumbs.len(),
        )
    }

    #[cfg(feature = "embedded-host")]
    pub(crate) fn configure_clipboard_gallery(
        &mut self,
        range: (Option<SystemTime>, Option<SystemTime>),
        cx: &mut Context<Self>,
    ) {
        let range = CreatedRange(range.0, range.1);
        if let Some(gallery) = &mut self.history.clipboard {
            // The workbench or a capture can change the library while another
            // clipboard tab is showing, even within the normal refresh interval.
            if self.embedded.as_ref().is_some_and(|panel| !panel.active) {
                self.history.scanned_at = None;
                self.preferences.history = Preferences::load().history;
            }
            if gallery.range == range {
                return;
            }
            gallery.range = range;
        } else {
            self.history.clipboard = Some(ClipboardGallery {
                range,
                ..Default::default()
            });
            self.history.filter = Filter::Shots;
            self.history.search.update(cx, |field, _| field.set_bare());
        }
        self.history_filter_changed(cx);
    }

    #[cfg(feature = "embedded-host")]
    pub(crate) fn clipboard_gallery_search(&self, cx: &mut Context<Self>) -> AnyElement {
        // Search lives in a sibling of the grid in the clipboard title bar.
        // Keep its bubbling keys (such as Escape) on the same gallery handler.
        div()
            .w_full()
            .on_key_down(cx.listener(Self::history_key))
            .child(self.history.search.clone())
            .into_any_element()
    }

    #[cfg(feature = "embedded-host")]
    pub(crate) fn focus_gallery_search(&self, window: &mut Window, cx: &mut gpui::App) {
        window.focus(&self.history.search.read(cx).focus_handle);
    }

    pub(super) fn clipboard_gallery_modes(&self, cx: &mut Context<Self>) -> Div {
        let palette = crate::theme::palette(cx);
        let mut modes = div().flex().flex_shrink_0().items_center();
        for (list, id, icon, title) in [
            (
                false,
                "history-thumbnails",
                Icon::Grid,
                crate::tr!("缩略图", "Thumbnails"),
            ),
            (
                true,
                "history-list",
                Icon::AlignLeft,
                crate::tr!("列表", "List"),
            ),
        ] {
            let active = self.history.is_clipboard_list() == list;
            let tint = if active {
                palette.accent
            } else {
                palette.muted
            };
            modes = modes.child(
                div()
                    .id(id)
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .cursor_pointer()
                    .when(active, |button| button.bg(rgb(palette.hover)))
                    .hover(move |style| style.bg(rgb(palette.hover)))
                    .tooltip(widgets::hint(title))
                    .child(crate::toolbar_icons::action(icon, tint).size(px(17.)))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if let Some(gallery) = &mut view.history.clipboard {
                            if gallery.list != list {
                                gallery.list = list;
                                gallery.restore_position = true;
                                window.focus(&view.history.focus);
                                cx.notify();
                            }
                        }
                    })),
            );
        }
        modes
    }

    #[cfg(feature = "embedded-host")]
    pub(crate) fn set_gallery_hover(&mut self, hover: crate::embedded_view::GalleryHover) {
        if let Some(gallery) = &mut self.history.clipboard {
            gallery.hover = Some(hover);
        }
    }

    #[cfg(feature = "embedded-host")]
    fn gallery_hover_card(
        &self,
        card: AnyElement,
        index: usize,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        use crate::tool_registry::ToolId;
        use std::rc::Rc;
        let Some(wrap) = self
            .history
            .clipboard
            .as_ref()
            .and_then(|g| g.hover.as_ref())
        else {
            return card;
        };
        if self.history.tools.menu.is_some() || self.history.tools.pick.is_some() {
            return card;
        }
        let item = &self.history.items[index];
        use crate::embedded_view::GalleryPreview;
        if let Some(text) = library::pin_preview_text(&item.source) {
            return wrap(card, &item.key, index, GalleryPreview::Text(text));
        }
        if let Source::Recording(entry) = &item.source {
            return wrap(
                card,
                &item.key,
                index,
                GalleryPreview::Video(entry.path.clone()),
            );
        }
        let Some(path) = tools::image_location(item) else {
            return card;
        };
        let view = cx.weak_entity();
        let key = item.key.clone();
        let original = path.clone();
        let owner = crate::gpui_capture::hwnd(window).0 as isize;
        let invoke = Rc::new(move |action: &str, cx: &mut gpui::App| {
            let _ = view.update(cx, |view, cx| {
                if view.history.tools.menu.is_some() || view.history.tools.pick.is_some() {
                    return;
                }
                let Some(item) = view
                    .history
                    .items
                    .get(index)
                    .filter(|item| {
                        item.key == key && tools::image_location(item).as_ref() == Some(&original)
                    })
                    .cloned()
                else {
                    return;
                };
                match action {
                    "copy-only" => view.history_copy_item(
                        item,
                        windows::Win32::Foundation::HWND(owner as *mut _),
                        cx,
                    ),
                    "raishot-pin" => view.history_run_items(ToolId::Pin, vec![item], cx),
                    "raishot-edit" => view.history_run_items(ToolId::Edit, vec![item], cx),
                    _ => return,
                }
                cx.notify();
            });
        });
        wrap(
            card,
            &item.key,
            index,
            GalleryPreview::Image {
                path,
                invoke,
                can_pin: item.pin_state() != Some(crate::library::PinState::Live),
            },
        )
    }

    pub(super) fn clipboard_gallery_rows(
        &mut self,
        visible: Vec<usize>,
        width: f32,
        inset: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let list = self.history.is_clipboard_list();
        let columns = if list {
            1
        } else {
            ((width + GAP) / 128.).floor().max(1.) as usize
        };
        let card_width = ((width + GAP) / columns as f32).floor() - GAP;
        let card_height = if list {
            62.
        } else {
            (card_width * 0.7).round().clamp(88., 144.)
        };
        let row_height = card_height + if list { 5. } else { 26. };
        self.history.row_hint = columns;
        let gallery = self.history.clipboard.as_mut().expect("clipboard gallery");
        if std::mem::take(&mut gallery.restore_position) {
            gallery
                .scroll
                .scroll_to_item_strict(gallery.first_visible / columns, ScrollStrategy::Top);
        }
        let scroll = gallery.scroll.clone();
        let palette = crate::theme::palette(cx);
        uniform_list(
            "clipboard-gallery",
            visible.len().div_ceil(columns),
            cx.processor(move |view, rows: Range<usize>, window, cx| {
                if let Some(gallery) = &mut view.history.clipboard {
                    gallery.first_visible = rows.start * columns;
                }
                let jobs = thumbnail_window(&visible, rows.clone(), columns);
                view.queue_clipboard_thumbs(jobs, window, cx);
                rows.map(|row| {
                    let start = row * columns;
                    let end = (start + columns).min(visible.len());
                    let mut line = div().h(px(row_height)).flex().gap(px(GAP));
                    for &index in &visible[start..end] {
                        let card = view.history_card(index, card_width, card_height, cx);
                        #[cfg(feature = "embedded-host")]
                        let card = view.gallery_hover_card(card, index, window, cx);
                        if list {
                            line = line.child(card);
                        } else {
                            let item = &view.history.items[index];
                            line = line.child(
                                div()
                                    .w(px(card_width))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .child(card)
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .line_height(px(20.))
                                            .text_color(rgb(palette.muted))
                                            .child(created_label(item)),
                                    ),
                            );
                        }
                    }
                    line
                })
                .collect::<Vec<_>>()
            }),
        )
        .track_scroll(scroll)
        .flex_1()
        .min_h(px(0.))
        .px(px(inset))
        .mb(px(4.))
        .into_any_element()
    }

    // uniform_list 会先测量第 0 行再布局可见行。等布局完成后只处理最后一次请求，
    // 否则滚到几百项之外时仍会反复取消当前解码、重载首屏。
    pub(super) fn queue_clipboard_thumbs(
        &mut self,
        jobs: Vec<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(gallery) = &mut self.history.clipboard else {
            return;
        };
        if gallery.requested.replace(jobs).is_none() {
            cx.defer_in(window, |view, window, cx| {
                let page = &mut view.history;
                let Some(gallery) = &mut page.clipboard else {
                    return;
                };
                let Some(indices) = gallery.requested.take() else {
                    return;
                };
                if gallery.loaded.as_ref() == Some(&indices) {
                    return;
                }
                let mut jobs: Vec<_> = indices
                    .iter()
                    .filter_map(|&index| page.items.get(index))
                    .map(|item| (item.key.clone(), item.source.clone()))
                    .collect();
                gallery.loaded = Some(indices);
                // 滚走后仍要为当前项的详情抽屉保留缩略图。
                if let Some(key) = &page.selected {
                    if !jobs.iter().any(|(k, _)| k == key) {
                        if let Some(item) = page.items.iter().find(|item| &item.key == key) {
                            jobs.push((key.clone(), item.source.clone()));
                        }
                    }
                }
                let keep: HashSet<_> = jobs.iter().map(|(key, _)| key.as_str()).collect();
                page.thumbs.retain(|key, image| {
                    if keep.contains(key.as_str()) {
                        return true;
                    }
                    let _ = window.drop_image(image.clone());
                    false
                });
                view.ensure_thumbs(jobs, cx);
            });
        }
    }

    pub(super) fn clipboard_list_item(
        &self,
        item: &Item,
        preview: Option<&Arc<RenderImage>>,
        cx: &gpui::App,
    ) -> AnyElement {
        let palette = crate::theme::palette(cx);
        let icon = match item.source {
            Source::Shot(_) => Icon::Capture,
            Source::Pin { text: true, .. } => Icon::Text,
            Source::Pin { .. } => Icon::Pin,
            Source::Recording(_) => Icon::Video,
            Source::File(_) => Icon::Image,
        };
        let mut title = library::pin_preview_text(&item.source)
            .and_then(|text| text.lines().next().map(str::to_owned))
            .unwrap_or_else(|| item.display_title());
        if let Some(state) = item.pin_state() {
            title = format!("{} · {title}", pin_state_label(state).0);
        }
        let mut meta = created_label(item);
        if let Some((w, h)) = item.size {
            meta.push_str(&format!(" · {w}×{h}"));
        }
        if let Some(duration) = item.duration() {
            meta.push_str(&format!(" · {}", library::duration_text(duration)));
        }
        let line = || div().overflow_hidden().whitespace_nowrap().text_ellipsis();
        div()
            .size_full()
            .flex()
            .items_center()
            .gap_2()
            .px_1()
            .child(
                div()
                    .w(px(68.))
                    .h(px(48.))
                    .flex_shrink_0()
                    .rounded_sm()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(widgets::surface(cx).track))
                    .child(match preview {
                        Some(image) => img(image.clone())
                            .size_full()
                            .object_fit(ObjectFit::Contain)
                            .into_any_element(),
                        None => {
                            crate::toolbar_icons::action(icon, palette.muted).into_any_element()
                        }
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .child(
                        line()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        line()
                            .text_size(px(11.))
                            .text_color(rgb(palette.muted))
                            .child(meta),
                    ),
            )
            .into_any_element()
    }
}

fn created_label(item: &Item) -> String {
    library::local_time(item.created)
        .map(|local| library::date_text(&local))
        .unwrap_or_else(|| crate::tr!("日期未知", "Unknown date").to_owned())
}

fn thumbnail_window(visible: &[usize], rows: Range<usize>, columns: usize) -> Vec<usize> {
    let start = (rows.start.saturating_sub(1) * columns).min(visible.len());
    let end = ((rows.end + 1) * columns).min(visible.len());
    visible[start..end].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    fn item(index: usize, created: SystemTime, pin: bool) -> Item {
        let key = index.to_string();
        let source = if pin {
            Source::Pin {
                id: key.clone(),
                image: None,
                text: true,
                preview_text: None,
                state: PinState::Closed,
                group: String::new(),
            }
        } else {
            Source::Shot(history::Entry {
                path: format!("shot-{index}.png").into(),
                bytes: 1,
                modified: created,
                dimensions: None,
            })
        };
        Item {
            key,
            created,
            title: format!("sample-{index}"),
            size: None,
            bytes: None,
            source,
        }
    }

    #[test]
    fn clipboard_gallery_hover_resolves_image_locations_without_opening_files() {
        let shot = item(88, UNIX_EPOCH, false);
        assert_eq!(tools::image_location(&shot).as_deref(), shot.path());
        let mut pin = item(89, UNIX_EPOCH, true);
        if let Source::Pin { preview_text, .. } = &mut pin.source {
            *preview_text = Some("note".into());
        }
        assert!(tools::image_location(&pin).is_none());
        assert_eq!(
            library::pin_preview_text(&pin.source).as_deref(),
            Some("note")
        );
    }

    #[test]
    fn clipboard_gallery_filters_hundreds_in_timeline_order_and_clears() {
        let day = |n| UNIX_EPOCH + Duration::from_secs(n * 86_400);
        let items: Vec<_> = (0..800)
            .map(|i| item(i, day(400 - i as u64 / 2), i % 2 == 1))
            .collect();
        let range = CreatedRange(Some(day(100)), Some(day(103)));
        assert_eq!(
            visible_items(&items, &[], Filter::Shots, range, ""),
            [596, 598, 600]
        );
        assert_eq!(
            visible_items(&items, &[], Filter::Pins, range, ""),
            [597, 599, 601]
        );
        assert_eq!(
            visible_items(&items, &items[598..599], Filter::All, range, "sample-59"),
            [596, 597, 599]
        );
        assert!(visible_items(
            &items,
            &[],
            Filter::Pins,
            CreatedRange(Some(day(401)), None),
            ""
        )
        .is_empty());
        assert_eq!(
            visible_items(&items, &[], Filter::Pins, CreatedRange::default(), "").len(),
            400
        );
    }

    #[test]
    fn clipboard_gallery_includes_start_and_last_instant_before_end() {
        let start = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let end = start + Duration::from_secs(86_400);
        let tick = Duration::from_micros(1);
        let range = CreatedRange(Some(start), Some(end));
        assert!(!range.contains(start - tick));
        assert!(range.contains(start));
        assert!(range.contains(end - tick));
        assert!(!range.contains(end));
        assert!(CreatedRange(None, Some(end)).contains(start - tick));
        assert!(CreatedRange(Some(start), None).contains(end));
    }

    #[test]
    fn clipboard_gallery_decodes_only_visible_rows_and_their_neighbors() {
        let visible: Vec<_> = (1..1200).step_by(2).collect();
        assert_eq!(thumbnail_window(&visible, 0..8, 1), visible[..9]);
        assert_eq!(thumbnail_window(&visible, 100..104, 3), visible[297..315]);
        assert_eq!(thumbnail_window(&visible, 198..200, 3), visible[591..]);
        assert!(thumbnail_window(&[], 0..0, 2).is_empty());
    }
}
