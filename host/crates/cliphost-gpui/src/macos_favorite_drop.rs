//! Finder drops go into the displayed directory, never the sidebar, a
//! hovered child folder, or a different page reached while the worker waits.
use super::NativeFavoritesView;
use crate::view::macos_finder_drop;
use gpui::{prelude::*, App, Context, Div, ExternalPaths, Hsla, Stateful};

#[derive(PartialEq)]
struct Scope {
    session: u64,
    generation: u64,
    dialog: u64,
    folder: Option<String>,
    revision: String,
}

impl NativeFavoritesView {
    fn finder_favorite_scope(&self, cx: &App) -> Option<Scope> {
        if !self.active
            || !macos_finder_drop::interactive(cx)
            || self.loading
            || self.blocks_external_navigation()
            || self.display_panel
            || self.menu_lease.is_some()
            || self.native_dragging
            || self.scrollbar_drag_active()
            || self.is_composing(cx)
            || self.action_tree().drag_revision.is_empty()
        {
            return None;
        }
        Some(Scope {
            session: self.native_session,
            generation: self.generation,
            dialog: self.dialog_generation,
            folder: self.folder.clone(),
            revision: self.action_tree().drag_revision.clone(),
        })
    }

    pub(super) fn finder_favorite_region(
        &self,
        list: Div,
        accent: Hsla,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let list = list.id("finder-favorites-drop");
        let Some(scope) = self.finder_favorite_scope(cx) else {
            return list;
        };
        list.drag_over::<ExternalPaths>(move |style, _, _, _| style.border_2().border_color(accent))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                if this.finder_favorite_scope(cx).as_ref() != Some(&scope) {
                    return;
                }
                this.cancel_native_hover();
                let destination = (scope.folder.clone(), scope.revision.clone());
                match macos_finder_drop::accept(&this.host, paths, Some(destination)) {
                    Ok(job) => this.run(true, cx, move |_| job()),
                    Err(error) => {
                        this.error = Some(error);
                        cx.notify();
                    }
                }
            }))
    }
}
