//! The settings window owns the route, tabs, leave checks and global search.
//! Gallery content and command ownership live in the same GPUI implementation
//! as the clipboard media tab. The two windows keep independent selections.
use super::*;
use crate::view::macos_clipboard_gallery::Workspace as Gallery;
use std::cell::Cell;

pub(in crate::settings) struct Workspace {
    gallery: Option<Gallery>,
    preferences: Option<Entity<capture_settings::Page>>,
    active: Cell<Option<&'static str>>,
}

impl Workspace {
    pub(super) fn new(_: &mut Window, _: &mut App) -> Self {
        Self {
            gallery: None,
            preferences: None,
            active: Cell::new(None),
        }
    }

    fn media(&self) -> Option<&Gallery> {
        match self.active.get()? {
            "shot-gallery" | "shot-pins" => self.gallery.as_ref(),
            _ => None,
        }
    }

    pub(super) fn can_leave(&self, cx: &App) -> bool {
        if let Some(media) = self.media() {
            return media.can_leave(cx) && !media.is_overlay_open(cx);
        }
        self.preferences
            .as_ref()
            .is_none_or(|page| page.read(cx).can_leave(cx))
    }

    pub(in crate::settings) fn key(
        &self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        self.media()
            .is_some_and(|media| media.settings_key(event, window, cx))
    }

    pub(in crate::settings) fn suspend(&self, window: &mut Window, cx: &mut App) {
        if let Some(media) = self.media() {
            media.suspend(window, cx);
        } else if let Some(page) = &self.preferences {
            page.update(cx, |page, cx| page.suspend(cx));
        }
        self.active.set(None);
    }

    pub(super) fn panel(
        &mut self,
        page: &'static Page,
        host: Arc<HostState>,
        tokens: DesignTokens,
        dark: bool,
        width: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.active.set(Some(page.id));
        match page.id {
            "shot-gallery" | "shot-pins" => {
                let gallery = self.gallery.get_or_insert_with(|| {
                    let gallery = Gallery::new(window, cx);
                    #[cfg(debug_assertions)]
                    if cliphost_core::is_headless() {
                        gallery.settings_fixture(cx);
                    }
                    gallery
                });
                gallery.settings_panel(
                    host,
                    page.id == "shot-pins",
                    tokens,
                    dark,
                    width,
                    window,
                    cx,
                )
            }
            "shot-capture" | "shot-save" | "shot-record" => {
                let editor = self
                    .preferences
                    .get_or_insert_with(|| cx.new(|cx| capture_settings::Page::new(window, cx)));
                editor.update(cx, |p, cx| p.show(page.id, tokens, dark, window, cx));
                editor.clone().into_any_element()
            }
            _ => unreachable!("unsupported Mac capture page"),
        }
    }
}

#[cfg(debug_assertions)]
impl SettingsWindow {
    /// Exercise the same navigation, search projection and draft barrier as
    /// live settings. Only the Mac CI process has an isolated fixture host.
    #[doc(hidden)]
    pub fn check_media_page(
        &mut self,
        target: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        assert!(cliphost_core::is_headless() && self.host.capture_enabled());
        assert!(target == HOME_PAGE || find(target).is_some());
        if self.closed || self.leave.is_some() || self.schema_loading {
            return false;
        }
        if self.active != target || self.search_query.is_active() {
            self.navigate(target, window, cx);
            return false;
        }
        if target == HOME_PAGE {
            return self.home_page.is_some()
                && self.shot.as_ref().is_none_or(|s| s.active.get().is_none());
        }
        let Some(shot) = self
            .shot
            .as_ref()
            .filter(|s| s.active.get() == Some(target))
        else {
            return false;
        };
        assert!(!self.forms.contains_key(target));
        match target {
            "shot-gallery" | "shot-pins" => {
                let (count, pins, ready) = shot.media().unwrap().settings_diagnostics(cx);
                pins == (target == "shot-pins") && count == (if pins { 2 } else { 93 }) && ready > 0
            }
            "shot-capture" | "shot-save" | "shot-record" => {
                let page = shot.preferences.as_ref().unwrap().clone();
                if target == "shot-save" {
                    page.update(cx, |p, cx| p.verify(window, cx));
                } else if target == "shot-record" {
                    page.update(cx, |p, cx| p.verify_recording(window, cx));
                }
                page.read(cx).can_leave(cx)
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_workspace_capture_pages_share_sidebar_routes_and_search() {
        let mut index = SettingsSearchIndex::default();
        let order: Vec<String> = PAGES.iter().map(|p| p.id.to_owned()).collect();
        for page in PAGES {
            let id = page.id;
            let path = format!("/main/settings/{id}");
            let route = settings_page_from_route(&path).unwrap();
            assert_eq!(macos::route_target(&route), id);
            assert!(native_settings_page(id) && full_bleed_settings_page(id));
            assert_eq!(settings_navigation_id(id), page.parent);
            assert!(sidebar_settings_page(page.parent));
            assert_eq!(available_route(id, false), HOME_PAGE);
            let form = macos::project_schema(id, schema(id).unwrap());
            index_settings_schema(&mut index, id, page.title(), &form);
        }
        for (term, id) in [
            ("截图历史", "shot-gallery"),
            ("分组", "shot-pins"),
            ("完成动作", "shot-capture"),
            ("快速保存目录", "shot-save"),
            ("帧率", "shot-record"),
            ("countdown", "shot-record"),
        ] {
            assert!(
                index
                    .visible_matches(term, &order, true)
                    .iter()
                    .any(|v| v.config_id == id),
                "{term}"
            );
            assert!(
                index.visible_matches(term, &order, false).is_empty(),
                "{term}"
            );
        }
        assert!(!sidebar_settings_page("shot-save"));
        assert!(!sidebar_settings_page("shot-record"));
        assert_eq!(macos::route_target("shot-hotkeys"), "clip");
    }
}
