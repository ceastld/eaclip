//! The workbench embeds the same GPUI media list as the clipboard. Its
//! routes, focus, search field and mount lifetime belong to the settings
//! window; showing the standalone AppKit managers is always explicit.
use super::*;

impl Page {
    fn category(self, current: Category) -> Category {
        match self {
            Self::Settings { pins } if !self.allows(current) => {
                if pins {
                    Category::Pins
                } else {
                    Category::Library
                }
            }
            _ => current,
        }
    }
}

#[cfg(target_os = "macos")]
impl Panel {
    pub(super) fn settings_header(
        &self,
        pins: bool,
        tokens: &DesignTokens,
        t: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let page = Page::Settings { pins };
        let stamp = self.stamp;
        let hover = color(&t.hover);
        let enabled = self.host.is_some() && self.pending.is_none() && self.menu.is_none();
        let search = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .h(px(tokens.layout.search_height))
            .px(px(9.))
            .gap(px(6.))
            .rounded(px(tokens.layout.search_radius))
            .bg(color(&t.secondary))
            .border_1()
            .border_color(color(&t.border))
            .child(
                svg()
                    .path(tokens.icons["search"].clone())
                    .size(px(15.))
                    .flex_none()
                    .text_color(color(&t.text_muted)),
            )
            .child(self.search.clone())
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |panel, _, window, cx| {
                    if panel.page == Some(page) && panel.current(cx) && panel.menu.is_none() {
                        panel.search.read(cx).focus_handle().focus(window);
                        cx.stop_propagation();
                    }
                }),
            );
        let manage = div()
            .id("settings-media-manage")
            .flex()
            .items_center()
            .flex_none()
            .px(px(10.))
            .h(px(tokens.layout.search_height))
            .rounded(px(6.))
            .text_size(px(12.))
            .text_color(color(&t.text_secondary))
            .bg(color(&t.secondary))
            .child(if pins {
                tr("贴图分组…", "Pin groups…")
            } else {
                tr("导入与管理…", "Import & manage…")
            })
            .when(!enabled, |e| e.opacity(0.55))
            .when(enabled, |e| {
                e.cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(cx.listener(move |panel, _, window, cx| {
                        if panel.page != Some(page)
                            || panel.stamp != stamp
                            || panel.host.is_none()
                            || !panel.current(cx)
                            || panel.pending.is_some()
                            || panel.menu.is_some()
                            || panel.search.read(cx).is_composing()
                            || !window.is_window_active()
                            || cx.has_active_drag()
                        {
                            return;
                        }
                        let action = if pins { "shot-pins" } else { "shot-gallery" };
                        if let Err(error) = crate::macos_workspace::invoke(action, cx) {
                            panel.message = Some(error.into());
                            cx.notify();
                        }
                    }))
            });
        div()
            .flex()
            .w_full()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .py(px(6.))
            .child(search)
            .child(manage)
    }
}

#[cfg(target_os = "macos")]
impl Workspace {
    pub(crate) fn settings_panel(
        &self,
        host: Arc<HostState>,
        pins: bool,
        tokens: DesignTokens,
        dark: bool,
        width: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::AnyElement {
        let page = Page::Settings { pins };
        #[cfg(any(debug_assertions, test))]
        let fixture = self.0.read(cx).fixture && cliphost_core::is_headless();
        #[cfg(not(any(debug_assertions, test)))]
        let fixture = false;
        if !fixture && !super::super::Gallery::available(&host) {
            self.suspend(window, cx);
            return div().into_any_element();
        }
        let current = self.0.read(cx);
        if current.page != Some(page)
            || (!fixture && !current.host.as_ref().is_some_and(|h| Arc::ptr_eq(h, &host)))
        {
            self.0.update(cx, |panel, cx| {
                // A gallery filter must not make the newly selected pins
                // page look empty (or vice versa). Ordinary rerenders and
                // revisits to the same page preserve the user's filter.
                let next = page.category(panel.category);
                if next != panel.category {
                    panel.category = next;
                    panel.query.clear();
                    panel
                        .search
                        .update(cx, |input, cx| input.set_text(String::new(), window, cx));
                }
                panel.mount(page, host, cx);
                cx.defer_in(window, move |panel, window, cx| {
                    if panel.page == Some(page) && panel.current(cx) {
                        panel.focus.focus(window);
                    }
                });
            });
        }
        self.panel(tokens, dark, width, window, cx)
            .into_any_element()
    }

    pub(crate) fn settings_key(
        &self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let panel = self.0.read(cx);
        if !matches!(panel.page, Some(Page::Settings { .. })) || !panel.current(cx) {
            return false;
        }
        if panel.menu.is_some() {
            return true;
        }
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if !self.can_leave(cx) {
            return key == "tab";
        }
        if modifiers.platform && modifiers.number_of_modifiers() == 1 && key == "f" {
            self.focus_gallery_search(window, cx);
            return true;
        }
        if key == "tab"
            && (!modifiers.modified() || (modifiers.shift && modifiers.number_of_modifiers() == 1))
        {
            if !event.is_held {
                if self.search_focused(window, cx) {
                    self.focus_gallery(window, cx);
                } else {
                    self.focus_gallery_search(window, cx);
                }
            }
            return true;
        }
        panel.focus.is_focused(window) && self.grid_key(event, window, cx)
    }

    #[cfg(debug_assertions)]
    pub(crate) fn settings_fixture(&self, cx: &mut App) {
        assert!(cliphost_core::is_headless());
        self.0.update(cx, |panel, _| {
            assert!(panel.host.is_none() && panel.session.is_none());
            panel.fixture = true;
        });
    }

    /// Visible rows, whether this is the pins page, and ready thumbnails.
    #[cfg(debug_assertions)]
    pub(crate) fn settings_diagnostics(&self, cx: &App) -> (usize, bool, usize) {
        let panel = self.0.read(cx);
        if panel.fixture && !panel.cache.is_empty() {
            if let Some((title, metadata)) = panel.sample_labels.borrow().as_ref() {
                let shown = title.text();
                let detail = metadata.text();
                let prefix = if panel.category.pins() { "文字贴图" } else { "蓝色窗口" };
                assert!(shown.starts_with(prefix) && !detail.trim_matches('…').trim().is_empty(),
                    "Missing visible gallery text: {shown:?} / {detail:?}");
            } else {
                return (panel.visible.len(), panel.category.pins(), 0);
            }
        }
        (
            panel.visible.len(),
            panel.page == Some(Page::Settings { pins: true }),
            panel.cache.values().flatten().count(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_embedded_gallery_settings_routes_keep_filters_and_separate_pins() {
        let gallery = Page::Settings { pins: false };
        let pins = Page::Settings { pins: true };
        for category in Category::TABS {
            assert!(Page::Clipboard.allows(category));
            assert_ne!(gallery.allows(category), pins.allows(category));
            assert!(gallery.allows(gallery.category(category)));
            assert!(pins.allows(pins.category(category)));
            let page = if category.pins() { pins } else { gallery };
            assert_eq!(page.category(category), category);
        }
        assert_eq!(gallery.category(Category::Closed), Category::Library);
        assert_eq!(pins.category(Category::Starred), Category::Pins);
        let count = |tab| {
            sample_rows()
                .iter()
                .filter(|row| row.matches(tab, (None, None), &[]))
                .count()
        };
        assert_eq!(count(Category::Library), 93);
        assert_eq!(count(Category::Pins), 2);
        assert_eq!(count(Category::Closed), 1);
    }
}
