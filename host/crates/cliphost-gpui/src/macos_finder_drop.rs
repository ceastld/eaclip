//! External Finder paths have their own GPUI payload. They never enter the
//! app's ContentDrag route or the automatic clipboard monitor.
use super::{ClipboardPreview, HostState, UiModel};
use gpui::{prelude::*, App, Context, Div, ExternalPaths, Hsla, Stateful};
use serde_json::Value;

pub(crate) fn interactive(cx: &App) -> bool {
    !cfg!(test)
        && !cliphost_core::NATIVE_ACCEPTANCE_BUILD
        && !cliphost_core::is_headless()
        && std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() != Ok("1")
        && !crate::favorite_drag::active(cx)
}

pub(crate) fn accept(
    host: &HostState,
    input: &ExternalPaths,
    favorite: Option<(Option<String>, String)>,
) -> Result<impl FnOnce() -> Result<Value, String> + Send + 'static, String> {
    let job = host.prepare_macos_finder_drop(input.paths(), favorite)?;
    // Register synchronously so Exit includes even a worker still in the queue.
    let accepted = crate::native_interactions::accept_content_write()?;
    Ok(move || {
        let result = job();
        accepted.finish(&result);
        result
    })
}

impl ClipboardPreview {
    fn finder_history_scope(&self, cx: &App) -> Option<(u64, u64)> {
        if !matches!(&self.model, UiModel::Live(service) if !service.isolated())
            || !interactive(cx)
            || self.favorites_active()
            || self.loading
            || self.page_generation != self.generation
            || self.exit_pending
            || self.native_dragging
            || self.list_overlay_open()
            || self.menu_lease.is_some()
            || self.favorite_lease.is_some()
            || self.scrollbar_drag_active(cx)
            || self.search.read(cx).is_composing()
            || self
                .favorites
                .as_ref()
                .is_some_and(|view| view.read(cx).sidebar_menu_open())
        {
            return None;
        }
        Some((self.native_session, self.page_generation))
    }

    pub(super) fn finder_history_region(
        &self,
        list: Div,
        accent: Hsla,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let list = list.id("finder-history-drop");
        let Some(scope) = self.finder_history_scope(cx) else {
            return list;
        };
        list.drag_over::<ExternalPaths>(move |style, _, _, _| style.border_2().border_color(accent))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                if this.finder_history_scope(cx) != Some(scope) {
                    return;
                }
                let Some(host) = this.model.host() else {
                    return;
                };
                this.cancel_native_hover();
                match accept(&host, paths, None) {
                    Ok(job) => this.run_host(true, None, cx, move |_| job()),
                    Err(error) => {
                        this.error = Some(error);
                        cx.notify();
                    }
                }
            }))
    }
}
