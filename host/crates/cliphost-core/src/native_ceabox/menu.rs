//! Route known, parameterless menu favorites through the native menu session.
use super::*;
use crate::quicker_action::{payload_menu_action_template, MenuActionTemplate};

pub(in crate::host) fn category(item: &FavorRecord) -> Option<&'static str> {
    if item.is_folder || item.kind != ClipKind::ActionClipItem {
        return None;
    }
    match payload_menu_action_template(item.body_text.as_deref()?, &item.execute_param)? {
        MenuActionTemplate::File => Some("file"),
        MenuActionTemplate::Window => Some("window"),
        MenuActionTemplate::Bookmarks => Some("bookmarks"),
        MenuActionTemplate::Reopen => Some("reopen"),
        MenuActionTemplate::Text => Some("text"),
        MenuActionTemplate::Adder => None,
    }
}

// A later selection or presentation may retire this search while the worker
// builds a menu. Never invalidate a newer menu or one already published.
pub(super) fn cancel_pending(inner: &mut HostInner) {
    let menu = &mut inner.super_menu;
    if inner.ceabox.pending_menu.take() == Some(menu.generation) && menu.loading {
        menu.generation = menu.generation.wrapping_add(1);
        menu.loading = false;
    }
}

pub(in crate::host) const STALE: &str = "菜单项已变化，请重新打开菜单。";

impl HostState {
    // The panel API's Open command has no search ticket. Take the receiver
    // from the host, never from an HWND supplied with the API request.
    pub(in crate::host) fn open_panel_favorite_menu(
        &self,
        item: &FavorRecord,
        action: &str,
        original: (isize, i32),
        load: impl FnOnce() -> crate::menu_api::MenuBuildContext,
    ) -> Result<(), String> {
        self.require_external_effects("open a native menu from a panel")?;
        let (hwnd, expected) = original;
        if hwnd == 0 {
            return Err("无法确认原窗口，请重新打开面板。".into());
        }
        let target = InputTarget::capture(hwnd)?;
        let changed = || {
            let fg = native_paste_foreground();
            let inner = self.inner.lock();
            inner.last_non_host_fg != hwnd
                || foreground_is_own_window(&inner, hwnd)
                || (fg != 0 && fg != hwnd && !foreground_is_own_window(&inner, fg))
                || inner.super_menu.generation != expected
        };
        if changed() {
            return Err(STALE.into());
        }
        let context = load();
        let current = self.store().lock().get_favor(&item.id).map_err(|_| STALE)?;
        if category(&current) != Some(action) || changed() {
            return Err(STALE.into());
        }
        target.verify_identity()?;
        let (generation, previous, source) = {
            let mut inner = self.inner.lock();
            if inner.super_menu.generation != expected || inner.last_non_host_fg != hwnd {
                return Err(STALE.into());
            }
            let menu = &mut inner.super_menu;
            menu.native_keyboard.retire_presentation();
            menu.generation = menu.generation.wrapping_add(1);
            menu.loading = true;
            menu.docked = false;
            (menu.generation, menu.session_id.clone(), inner.panel_hwnd)
        };
        let created = self.menu_create_session_for_target_at_generation(
            action,
            "",
            source as i64,
            hwnd as i64,
            generation,
            None,
            |_, _| context,
        );
        self.finish_favorite_menu(&created, generation, previous, target)?;
        self.touch_favor_usage(&item.id);
        Ok(())
    }

    pub(super) fn open_ceabox_menu(
        &self,
        request: &NativeCeaBoxExecuteRequest,
        action: &str,
    ) -> Result<(), String> {
        self.load_ceabox_menu(request, action, || self.menu_build_context(action, ""))
    }

    pub(super) fn load_ceabox_menu(
        &self,
        request: &NativeCeaBoxExecuteRequest,
        action: &str,
        load: impl FnOnce() -> crate::menu_api::MenuBuildContext,
    ) -> Result<(), String> {
        self.require_external_effects("open a native menu from search")?;
        let target = request
            .target
            .filter(|target| target.hwnd() != 0)
            .ok_or("无法确认原窗口，请重新打开搜索。")?;
        target.verify_identity()?;
        let (generation, previous) = {
            let mut inner = self.inner.lock();
            if request.owner != Arc::as_ptr(&self.inner) as usize
                || !request_matches(&inner.ceabox, request)
                || !inner.ceabox.executing
                || foreground_is_own_window(&inner, target.hwnd())
            {
                return Err(RETIRED.into());
            }
            let menu = &mut inner.super_menu;
            menu.native_keyboard.retire_presentation();
            menu.generation = menu.generation.wrapping_add(1);
            menu.loading = true;
            menu.docked = false;
            let generation = menu.generation;
            let previous = menu.session_id.clone();
            inner.ceabox.pending_menu = Some(generation);
            (generation, previous)
        };

        // Resolve files and browser data off the UI thread without holding
        // the host lock. A lost receiver must not be replaced with another.
        let context = load();
        let changed = self.menu_receiver_changed(target);
        {
            let mut inner = self.inner.lock();
            if inner.ceabox.pending_menu != Some(generation)
                || inner.super_menu.generation != generation
            {
                return Err(RETIRED.into());
            }
            if changed {
                cancel_pending(&mut inner);
                return Err("原窗口已变化，请重新打开搜索。".into());
            }
        }
        let created = self.menu_create_session_for_target_at_generation(
            action,
            "",
            request.source_hwnd as i64,
            target.hwnd() as i64,
            generation,
            None,
            |_, _| context,
        );
        self.finish_favorite_menu(&created, generation, previous, target)
    }

    fn menu_receiver_changed(&self, target: InputTarget) -> bool {
        let foreground = native_paste_foreground();
        target.verify_identity().is_err()
            || (foreground != 0
                && foreground != target.hwnd()
                && !foreground_is_own_window(&self.inner.lock(), foreground))
    }

    fn finish_favorite_menu(
        &self,
        created: &Value,
        generation: i32,
        previous: Option<String>,
        target: InputTarget,
    ) -> Result<(), String> {
        let session_id = created["sessionId"].as_str().ok_or(STALE)?;
        let changed = self.menu_receiver_changed(target);
        let inner = self.inner.lock();
        if inner.super_menu.generation != generation
            || !inner.super_menu.visible
            || inner.super_menu.session_id.as_deref() != Some(session_id)
        {
            return Err(STALE.into());
        }
        drop(inner);
        if let Some(id) = previous {
            self.menus.close(&id);
        }
        if changed {
            self.menu_close_session(session_id);
            return Err(STALE.into());
        }
        Ok(())
    }
}
