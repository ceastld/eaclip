//! Hover cards read from either the main list or a detached favorites panel.
//! A panel never obtains a clipboard-window action or a paste destination.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone)]
pub struct MacHoverRequest(Owner);

#[derive(Clone)]
enum Owner {
    List(NativeClipboardActionRequest),
    Panel(Arc<Panel>),
}

struct Panel {
    request: NativePanelPasteRequest,
    folder: String,
    id: String,
    revision: String,
    checked: std::sync::OnceLock<(u64, i64)>,
    retired: AtomicBool,
}

impl From<&NativeClipboardActionRequest> for MacHoverRequest {
    fn from(request: &NativeClipboardActionRequest) -> Self {
        Self(Owner::List(request.clone()))
    }
}

impl From<&MacHoverRequest> for MacHoverRequest {
    fn from(request: &MacHoverRequest) -> Self {
        request.clone()
    }
}

impl HostState {
    /// UI thread. Only capture identity here. Do not touch the database,
    /// system pasteboard, foreground app or files on pointer movement.
    pub fn capture_macos_panel_hover(
        &self,
        folder: &str,
        id: &str,
        revision: &str,
    ) -> Option<MacHoverRequest> {
        if id.is_empty() || folder.is_empty() || revision.is_empty() {
            return None;
        }
        let request = MacHoverRequest(Owner::Panel(Arc::new(Panel {
            request: self.capture_macos_panel_source().ok()?,
            folder: folder.into(),
            id: id.into(),
            revision: revision.into(),
            checked: Default::default(),
            retired: false.into(),
        })));
        request.current(self).then_some(request)
    }
}

impl MacHoverRequest {
    pub(super) fn list(&self) -> Option<&NativeClipboardActionRequest> {
        match &self.0 {
            Owner::List(request) => Some(request),
            Owner::Panel(_) => None,
        }
    }

    pub fn presentation(&self, host: &HostState) -> (isize, u64, u64, bool) {
        if self.list().is_some() {
            return host.native_clipboard_presentation_stamp();
        }
        let inner = host.inner.lock();
        (
            inner.panel_hwnd,
            inner.chrome_presentation_epochs[1],
            inner.chrome_input_epochs[1].window,
            inner.ui.panel_visible,
        )
    }

    pub fn retire(&self) {
        if let Owner::Panel(panel) = &self.0 {
            panel.retired.store(true, Ordering::Release);
        }
    }

    pub fn current(&self, host: &HostState) -> bool {
        let inner = host.inner.lock();
        match &self.0 {
            Owner::List(ticket) => host
                .verify_native_clipboard_action_locked(&inner, ticket)
                .is_ok(),
            Owner::Panel(panel) => panel.current(host, &inner),
        }
    }

    pub(super) fn permits_locked(
        &self,
        host: &HostState,
        inner: &HostInner,
        id: &str,
        favorite: bool,
    ) -> bool {
        match &self.0 {
            Owner::List(ticket) => host
                .verify_native_clipboard_action_locked(inner, ticket)
                .is_ok(),
            Owner::Panel(panel) => favorite && id == panel.id && panel.current(host, inner),
        }
    }

    /// Worker only. Resolve the full tree once per hovered row, after the
    /// delay. Subsequent pages and actions must see the same store version.
    pub fn authorize(&self, host: &HostState, id: &str, favorite: bool) -> bool {
        let Owner::Panel(panel) = &self.0 else {
            return self.current(host);
        };
        if !self.permits_locked(host, &host.inner.lock(), id, favorite) {
            return false;
        }
        if panel.checked.get().is_some() {
            return self.matches_store(&host.store().lock());
        }
        let Ok(source) = macos_list_paste::PanelSource::capture(
            host,
            std::slice::from_ref(&panel.id),
            &panel.revision,
            &panel.request,
            true,
        ) else {
            return false;
        };
        *panel.checked.get_or_init(|| source.changes()) == source.changes() && self.current(host)
    }

    pub(super) fn matches_store(&self, db: &AppStore) -> bool {
        match &self.0 {
            Owner::List(_) => true,
            Owner::Panel(panel) => panel.checked.get().is_some_and(|stamp| {
                !panel.retired.load(Ordering::Acquire)
                    && db.change_stamp().ok().as_ref() == Some(stamp)
            }),
        }
    }
}

impl Panel {
    fn current(&self, host: &HostState, inner: &HostInner) -> bool {
        !self.retired.load(Ordering::Acquire)
            && !inner.ole_drag_active
            && inner.native_incoming_drag.is_none()
            && inner.native_context_menu.is_none()
            && host.macos_panel_source_folder_locked(inner, &self.request)
                == Some(self.folder.as_str())
    }
}
