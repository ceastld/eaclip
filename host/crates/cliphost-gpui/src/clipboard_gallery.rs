//! The clipboard owns the caption and date popover. The embedded RustShot
//! workspace owns the media, selection, previews and source-specific actions.
#[cfg(all(target_os = "macos", feature = "fusion"))]
use super::macos_clipboard_gallery::Workspace;
use super::{
    gallery_dates::{DateDraft, DateFilter},
    ClipboardPreview, HostState,
};
#[cfg(all(any(windows, target_os = "macos"), feature = "fusion"))]
use gpui::{prelude::*, Context, Window};
#[cfg(all(windows, feature = "fusion"))]
use rustshot::embedded_view::Workspace;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClipboardTab {
    History,
    Favorites,
    Gallery,
}

impl ClipboardTab {
    pub(super) fn from_route(route: &str, gallery: bool) -> Self {
        match route.split(['?', '#']).next().unwrap_or_default() {
            "/gallery" if gallery => Self::Gallery,
            path if path.starts_with("/favorites") => Self::Favorites,
            _ => Self::History,
        }
    }

    pub(super) fn route(self) -> &'static str {
        match self {
            Self::History => "/clipboard",
            Self::Favorites => "/favorites",
            Self::Gallery => "/gallery",
        }
    }

    pub(super) fn key(self) -> &'static str {
        &self.route()[1..]
    }
}

#[derive(Default)]
pub(super) struct Gallery {
    pub enabled: bool,
    pub filter: DateFilter,
    #[cfg(all(any(windows, target_os = "macos"), feature = "fusion"))]
    pub workspace: Option<Workspace>,
    #[cfg(all(any(windows, target_os = "macos"), feature = "fusion"))]
    suspended: bool,
}

impl Gallery {
    pub(super) fn apply_dates(
        &mut self,
        draft: &DateDraft,
        _cx: &mut gpui::App,
    ) -> Result<(), &'static str> {
        self.filter = draft.confirm()?;
        #[cfg(all(any(windows, target_os = "macos"), feature = "fusion"))]
        if let Some(workspace) = &self.workspace {
            workspace.set_clipboard_gallery_range(self.filter.range(), _cx);
        }
        Ok(())
    }

    pub(super) fn available(host: &HostState) -> bool {
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        {
            !cfg!(test)
                && !cliphost_core::NATIVE_ACCEPTANCE_BUILD
                && !cliphost_core::is_headless()
                && std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() != Ok("1")
                && crate::macos_capture_feature::enabled()
                && host.capture_enabled()
        }
        #[cfg(not(all(target_os = "macos", feature = "fusion")))]
        {
            cfg!(all(windows, feature = "fusion"))
                && host.capture_enabled()
                && (!cliphost_core::is_headless()
                    || std::env::var_os("RUSTSHOT_DATA_DIR").is_some())
        }
    }

    #[cfg(all(any(windows, target_os = "macos"), feature = "fusion"))]
    pub(super) fn resume(&mut self, window: &mut Window, cx: &mut gpui::App) {
        self.suspended = false;
        let workspace = self
            .workspace
            .get_or_insert_with(|| Workspace::new(window, cx));
        // Re-evaluate relative presets when the window is reopened.
        workspace.set_clipboard_gallery_range(self.filter.range(), cx);
    }

    #[cfg(all(any(windows, target_os = "macos"), feature = "fusion"))]
    pub(super) fn suspend(&mut self, window: &mut Window, cx: &mut gpui::App) {
        if !self.suspended {
            self.suspended = true;
            if let Some(workspace) = &self.workspace {
                workspace.suspend(window, cx);
            }
        }
    }
}

impl ClipboardPreview {
    pub(super) fn history_active(&self) -> bool {
        self.primary_tab == ClipboardTab::History
    }

    pub(super) fn favorites_active(&self) -> bool {
        self.primary_tab == ClipboardTab::Favorites
    }

    pub(super) fn gallery_active(&self) -> bool {
        self.primary_tab == ClipboardTab::Gallery
    }

    pub(super) fn gallery_overlay(&self, _cx: &gpui::App) -> bool {
        #[cfg(all(any(windows, target_os = "macos"), feature = "fusion"))]
        if self.gallery_active() {
            return self
                .gallery
                .workspace
                .as_ref()
                .is_some_and(|w| w.is_overlay_open(_cx));
        }
        false
    }

    #[cfg(all(any(windows, target_os = "macos"), feature = "fusion"))]
    pub(super) fn resume_gallery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.gallery.resume(window, cx);
        #[cfg(target_os = "macos")]
        if let (Some(workspace), Some(host)) = (&self.gallery.workspace, self.model.host()) {
            workspace.activate(host, cx);
            workspace.focus_gallery(window, cx);
        }
        // Both tab switches and reopening the floating window can arrive
        // in a new no-activate session. Give the embedded UI native input.
        #[cfg(windows)]
        if !cliphost_core::is_headless() {
            self.engage_keyboard(window, cx);
        }
    }

    #[cfg(all(any(windows, target_os = "macos"), feature = "fusion"))]
    pub(super) fn sync_gallery(
        &mut self,
        host: &HostState,
        shown: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let enabled = Gallery::available(host);
        if self.gallery.enabled != enabled {
            self.gallery.enabled = enabled;
            if !enabled && self.gallery_active() {
                self.set_clipboard_route("/clipboard", window, cx);
            }
            cx.notify();
        }
        #[cfg(target_os = "macos")]
        let shown = shown && !self.exit_pending;
        if self.gallery_active() && self.gallery.suspended == shown {
            if shown {
                self.resume_gallery(window, cx);
            } else {
                // On resume, native keyboard focus returns to the gallery.
                self.filter_panel = None;
                self.gallery.suspend(window, cx);
            }
            cx.notify();
        }
    }

    #[cfg(all(any(windows, target_os = "macos"), feature = "fusion"))]
    pub(super) fn gallery_body(
        &self,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if !self.gallery_active() || self.gallery.suspended {
            return None;
        }
        let workspace = self.gallery.workspace.as_ref()?;
        #[cfg(target_os = "macos")]
        let panel = workspace.panel(self.clipboard_tokens(), self.dark, width, window, cx);
        #[cfg(windows)]
        workspace.set_theme(self.tokens.theme(self.dark), cx);
        #[cfg(windows)]
        let panel = workspace.panel(
            "gallery",
            self.dark,
            cliphost_core::i18n::is_english(),
            width,
            window,
            cx,
        );
        Some(
            gpui::div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(panel)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::ClipboardTab;
    use super::ClipboardTab::*;

    #[test]
    fn gallery_has_its_own_route_and_honors_capture_availability() {
        for tab in [History, Favorites, Gallery] {
            assert_eq!(ClipboardTab::from_route(tab.route(), true), tab);
        }
        assert_eq!(ClipboardTab::from_route("/gallery", false), History);
        assert_eq!(
            ClipboardTab::from_route("/favorites/new?draftId=42", true),
            Favorites
        );
        assert_eq!(
            ClipboardTab::from_route("/clipboard?focusSearch=true", true),
            History
        );
    }
}
