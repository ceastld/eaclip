// Part of macos_hover::ui. Each callback belongs to one presentation of
// one page, even if a click spans a page turn or a reader is re-used.
impl Card {
    fn reader_epoch(&self) -> Option<usize> {
        self.source.reader.as_ref().map(|r| r.epoch)
    }

    fn show_address(
        &mut self,
        epoch: usize,
        index: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.reader_epoch() != Some(epoch) || !self.source.bound(window, cx) {
            return;
        }
        let Some(reader) = self.source.reader.as_mut() else {
            return;
        };
        if reader.selected.is_some() || reader.page.links.get(index).is_none() {
            return;
        }
        reader.selected = Some(index);
        reader.epoch = reader.epoch.wrapping_add(1);
        self.status = None;
        if self.address_preview(window, cx).is_none() {
            self.source.reader.as_mut().unwrap().selected = None;
            self.status = Some(tr("网址过长，无法完整显示", "URL does not fit"));
        }
        cx.notify();
    }

    fn open_selected_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reader) = self.source.reader.as_ref() else {
            return;
        };
        let Some(index) = reader.selected else { return };
        let Some(link) = reader.page.links.get(index).cloned() else {
            return;
        };
        let host = self.source.host.clone();
        let document = reader.document.clone();
        let epoch = reader.epoch;
        let clicked = std::time::Instant::now();
        self.busy = true;
        self.status = Some(tr("正在核对…", "Checking…"));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let prepared = cx
                .background_executor()
                .spawn(async move { document.prepare_open(host, link) })
                .await;
            let _ = this.update_in(cx, |card, window, cx| {
                card.busy = false;
                card.status = None;
                cx.notify();
                if card.reader_epoch() != Some(epoch)
                    || !card.source.bound(window, cx)
                    || card.address_preview(window, cx).is_none()
                {
                    return;
                }
                let ok = clicked.elapsed() < std::time::Duration::from_secs(5)
                    && prepared.is_ok_and(|open| open().is_ok());
                card.status = Some(if ok {
                    tr("已打开网址", "URL opened")
                } else {
                    tr("请重新预览网址", "Preview the URL again")
                });
                if ok {
                    if let Some(reader) = card.source.reader.as_mut() {
                        reader.selected = None;
                        reader.epoch = reader.epoch.wrapping_add(1);
                    }
                }
            });
        })
        .detach();
    }

    fn turn_page(
        &mut self,
        epoch: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.reader_epoch() != Some(epoch) || !self.source.bound(window, cx) {
            return;
        }
        let Some(reader) = self.source.reader.as_mut() else {
            return;
        };
        if index >= reader.pages.len() || reader.selected.is_some() || reader.page.index == index {
            return;
        }
        self.busy = true;
        self.status = Some(tr("正在加载…", "Loading…"));
        reader.epoch = reader.epoch.wrapping_add(1);
        let serial = reader.epoch;
        let document = reader.document.clone();
        let pages = reader.pages.clone();
        let rich = self.source.row.rich;
        let masked = self.source.masked;
        let host = self.source.host.clone();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let content = cx
                .background_executor()
                .spawn(async move {
                    let fresh = document.read(&host)?;
                    pages.page(&fresh, index, rich, masked)
                })
                .await;
            let _ = this.update_in(cx, |card, window, cx| {
                if card.reader_epoch() != Some(serial) {
                    return;
                }
                card.busy = false;
                card.status = None;
                if !card.source.bound(window, cx) {
                    cx.notify();
                    return;
                }
                let Some(reader) = card.source.reader.as_mut() else {
                    return;
                };
                reader.epoch = reader.epoch.wrapping_add(1);
                if let Some((text, page)) = content {
                    reader.page = page;
                    card.text = text;
                    card.scroll = ScrollHandle::new();
                } else {
                    // Retire the old excerpt as well as the requested one.
                    card.text.clear();
                    reader.page.links.clear();
                    reader.page.hidden = true;
                    card.status =
                        Some(tr("记录已变化，请重新预览", "Item changed. Preview again."));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn page_controls(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let reader = self.source.reader.as_ref()?;
        let selected = reader.selected.is_some();
        let total = reader.pages.len();
        if total == 1 && reader.page.links.is_empty() {
            return None;
        }
        let epoch = reader.epoch;
        let page = reader.page.index;
        let t = &self.theme;
        let hover = color(&t.hover);
        let muted = color(&t.text_muted);
        let accent = color(&t.accent);
        let row = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(3.))
            .h(px(23.))
            .flex_none()
            .text_size(px(12.))
            .text_color(muted);
        if selected {
            return Some(
                row.child(
                    div()
                        .id("hover-return-text")
                        .cursor_pointer()
                        .rounded_md()
                        .px(px(6.))
                        .py(px(3.))
                        .text_color(accent)
                        .hover(move |style| style.bg(hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            if this.reader_epoch() == Some(epoch) && this.source.bound(window, cx) {
                                if let Some(reader) = &mut this.source.reader {
                                    reader.selected = None;
                                    reader.epoch = reader.epoch.wrapping_add(1);
                                    this.status = None;
                                    cx.notify();
                                }
                            }
                        }))
                        .child(tr("‹ 返回原文", "‹ Back to text")),
                )
                .child(tr("请核对完整地址", "Check the full address")),
            );
        }
        let tip = if reader.page.links.is_empty() {
            ""
        } else {
            tr("点网址查看", "Click a URL to review")
        };
        let row = row.child(div().flex_1().min_w_0().text_ellipsis().child(tip));
        if total == 1 {
            return Some(row);
        }
        let button = |id: &'static str, label: &'static str, to: Option<usize>| {
            let target = to.filter(|&n| n < total && !self.busy);
            div()
                .id(id)
                .rounded_md()
                .px(px(6.))
                .py(px(3.))
                .flex_none()
                .text_color(accent)
                .when(target.is_none(), |b| b.opacity(0.4))
                .when_some(target, |b, index| {
                    b.cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.turn_page(epoch, index, window, cx);
                        }))
                })
                .child(label)
        };
        Some(
            row.child(button(
                "hover-prev",
                tr("上一页", "Previous"),
                page.checked_sub(1),
            ))
            .child(div().flex_none().child(format!("{} / {total}", page + 1)))
            .child(button(
                "hover-next",
                tr("下一页", "Next"),
                page.checked_add(1),
            )),
        )
    }

    fn plain_body(&self, body: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        let Some(reader) = self.source.reader.as_ref() else {
            return body.child(self.text.clone());
        };
        if reader.page.hidden {
            return body.child(tr(
                "本页无法安全预览",
                "This page cannot be previewed safely.",
            ));
        }
        if reader.page.links.is_empty() {
            return body.child(self.text.clone());
        }
        let ranges = reader
            .page
            .links
            .iter()
            .map(|l| l.range())
            .collect::<Vec<_>>();
        let epoch = reader.epoch;
        let ink = color(&self.theme.accent);
        let owner = cx.weak_entity();
        let (text, _) = paragraph(
            self.text.clone(),
            ranges,
            ink,
            epoch,
            move |index, window, cx| {
                cx.stop_propagation();
                let _ = owner.update(cx, |this, cx| this.show_address(epoch, index, window, cx));
            },
        );
        body.child(text)
    }
}

fn paragraph(
    text: String,
    ranges: Vec<std::ops::Range<usize>>,
    ink: gpui::Hsla,
    epoch: usize,
    clicked: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> (gpui::InteractiveText, gpui::TextLayout) {
    let text = gpui::StyledText::new(text).with_highlights(ranges.iter().cloned().map(|range| {
        (
            range,
            gpui::HighlightStyle {
                color: Some(ink),
                underline: Some(gpui::UnderlineStyle {
                    thickness: px(1.),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
    }));
    let layout = text.layout().clone();
    let interactive =
        gpui::InteractiveText::new(("hover-web-address", epoch), text).on_click(ranges, clicked);
    (interactive, layout)
}

#[cfg(all(debug_assertions, feature = "fusion"))]
include!("macos_hover_smoke.rs");
