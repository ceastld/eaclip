//! The clipboard list opens a local, copy-only projection of Super Menu.
//! Its initial generation owns the popup across category switches. Individual
//! presentations keep their own registry, generation and database stamp.
use super::macos_list_paste::MacHistoryShortcut;
use super::*;
use crate::extra_settings::{menu_categories, MenuGlobalSettings};
use crate::menu_api::{style_from_config, MenuBuildContext};

pub(super) struct ListOwner {
    pub(super) opening: i32,
    pub(super) settings: MenuGlobalSettings,
    hwnd: isize,
    window_epoch: u64,
}

pub(super) struct Load {
    opening: i32,
    generation: i32,
    action: &'static str,
}

fn stale() -> String {
    tr(
        "窗口或内容已更新，请重新打开超级菜单。",
        "The window or contents changed. Reopen Super Menu.",
    )
    .into()
}

// Fusion's Windows default omits the clipboard. An explicit supported
// selection (including a single tab) survives the projection. Never write
// this display-only subset back to a profile shared with another platform.
fn project(settings: &MenuGlobalSettings) -> MenuGlobalSettings {
    let selected = menu_categories(&settings.visible_categories);
    let visible: Vec<_> = selected
        .iter()
        .copied()
        .filter(|id| matches!(*id, "favor" | "clipboard"))
        .collect();
    let mut local = settings.clone();
    local.visible_categories = if selected == menu_categories("") || visible.is_empty() {
        "favor,clipboard".into()
    } else {
        visible.join(",")
    };
    local.show_window_thumbnail = false;
    local
}

impl HostInner {
    fn accepts_list_menu(&self) -> bool {
        self.window_visible
            && !self.is_collapsed
            && !self.edge_tucked
            && is_clipboard_chrome_route(&self.ui.clipboard_route)
            && !self.config.mask_sensitive_text
            && !self.spa_modal_open
            && !self.spa_overlay_open
            && !native_context_menu_for(self, "clipboard")
    }

    pub(super) fn macos_list_super_menu_owner_current(&self) -> bool {
        self.super_menu.macos_owner.as_ref().is_some_and(|owner| {
            owner.hwnd == self.host_hwnd
                && owner.window_epoch == self.chrome_input_epochs[0].window
                && self.super_menu.macos_mask_epoch == self.macos_mask_epoch
                && self.accepts_list_menu()
        })
    }

    fn loading_list_menu(&self, load: &Load) -> bool {
        self.super_menu.loading
            && self.super_menu.generation == load.generation
            && self
                .super_menu
                .macos_owner
                .as_ref()
                .is_some_and(|owner| owner.opening == load.opening)
            && self.macos_list_super_menu_owner_current()
    }

    fn list_menu_page(&self, session: &str, generation: i32) -> Option<MacHistoryShortcut> {
        let menu = &self.super_menu;
        if menu.visible
            && !menu.loading
            && menu.generation == generation
            && menu.session_id.as_deref() == Some(session)
            && self.macos_list_super_menu_owner_current()
        {
            menu.macos_page.clone()
        } else {
            None
        }
    }
}

impl HostState {
    /// The app attaches the resulting window to the exact button press.
    /// Only read the database on the worker, including for isolated previews.
    pub fn request_macos_list_super_menu(&self) -> Result<i32, String> {
        let load = self.reserve_macos_list_menu()?;
        let opening = load.opening;
        let host = self.clone();
        thread::Builder::new()
            .name("cliphost-list-menu".into())
            .spawn(move || {
                let _ = host.load_macos_list_menu(load);
            })
            .map_err(|error| {
                self.cancel_macos_list_super_menu(opening);
                format!(
                    "{}: {error}",
                    tr("无法打开超级菜单", "Could not open Super Menu")
                )
            })?;
        Ok(opening)
    }

    fn reserve_macos_list_menu(&self) -> Result<Load, String> {
        let mut inner = self.inner.lock();
        if inner.config.mask_sensitive_text {
            return Err(tr(
                "已开启敏感内容遮挡，无法打开超级菜单。",
                "Super Menu is unavailable while sensitive content is masked.",
            )
            .into());
        }
        if !inner.accepts_list_menu()
            || (inner.super_menu.macos_owner.is_none()
                && (inner.super_menu.visible || inner.super_menu.loading))
        {
            return Err(stale());
        }
        self.retire_macos_list_menu(&mut inner);
        begin_clipboard_popup(&mut inner);
        let settings = project(&inner.extras.menu_global);
        let categories = menu_categories(&settings.visible_categories);
        let action = inner
            .super_menu
            .last_category
            .filter(|id| categories.contains(id))
            .unwrap_or(categories[0]);
        let opening = inner.super_menu.generation.wrapping_add(1);
        inner.super_menu.macos_owner = Some(ListOwner {
            opening,
            settings,
            hwnd: inner.host_hwnd,
            window_epoch: inner.chrome_input_epochs[0].window,
        });
        inner.super_menu.macos_mask_epoch = inner.macos_mask_epoch;
        inner.super_menu.native_keyboard.retire_presentation();
        inner.super_menu.generation = opening;
        inner.super_menu.loading = true;
        inner.super_menu.docked = false;
        Ok(Load {
            opening,
            generation: opening,
            action,
        })
    }

    pub(super) fn reserve_macos_category(
        &self,
        inner: &mut HostInner,
        action: &str,
    ) -> Result<Load, String> {
        if inner.super_menu.loading || !inner.macos_list_super_menu_owner_current() {
            return Err(stale());
        }
        let owner = inner.super_menu.macos_owner.as_ref().ok_or_else(stale)?;
        let action = menu_categories(&owner.settings.visible_categories)
            .into_iter()
            .find(|id| *id == action)
            .ok_or_else(stale)?;
        let opening = owner.opening;
        let menu = &mut inner.super_menu;
        menu.native_keyboard.retire_presentation();
        menu.generation = menu.generation.wrapping_add(1);
        menu.loading = true;
        menu.macos_page = None;
        Ok(Load {
            opening,
            generation: menu.generation,
            action,
        })
    }

    pub(super) fn load_macos_list_menu(&self, load: Load) -> Result<Value, String> {
        let result = self.build_macos_list_menu(&load);
        if result.is_err() {
            self.cancel_macos_list_super_menu(load.opening);
        }
        result
    }

    fn build_macos_list_menu(&self, load: &Load) -> Result<Value, String> {
        let settings = {
            let inner = self.inner.lock();
            if !inner.loading_list_menu(load) {
                return Err(stale());
            }
            inner
                .super_menu
                .macos_owner
                .as_ref()
                .ok_or_else(stale)?
                .settings
                .clone()
        };
        let (favors, page) = self.macos_history_page(|| {
            if load.action == "favor" {
                self.store().lock().list_favors().map_err(|_| stale())
            } else {
                Ok(Vec::new())
            }
        });
        let page = page.ok_or_else(stale)?;
        let ctx = MenuBuildContext {
            macos_list_menu: true,
            menu_cfg: settings,
            favors: favors?,
            ..Default::default()
        };
        let created =
            self.menus
                .create_from_context(load.action, style_from_config(&ctx.menu_cfg), &ctx);
        let current = page.macos_super_menu_page_current(self);
        let mut inner = self.inner.lock();
        if !current || !inner.loading_list_menu(load) {
            drop(inner);
            self.menus.close(created["sessionId"].as_str().unwrap());
            return Err(stale());
        }
        // AppKit places the popup from its live anchor, without external HWNDs
        // or a foreground lookup. Keep the shared registry/presentation flow.
        let placement = (None, empty_menu_overlay());
        let previous = inner.super_menu.session_id.take();
        inner.super_menu.macos_page = Some(page);
        Self::publish_super_menu(&mut inner, &created, load.action, placement);
        drop(inner);
        if let Some(previous) = previous {
            self.menus.close(&previous);
        }
        Ok(created)
    }

    /// Window lifetime only. A category transition or a busy thumbnail reader
    /// must not tear down an attached popup. Never use this to authorize a copy.
    pub fn macos_list_super_menu_attached(&self, opening: i32) -> bool {
        let page = {
            let inner = self.inner.lock();
            let menu = &inner.super_menu;
            if !menu
                .macos_owner
                .as_ref()
                .is_some_and(|owner| owner.opening == opening)
                || !inner.macos_list_super_menu_owner_current()
            {
                return false;
            }
            if menu.loading {
                return true;
            }
            if !menu.visible {
                return false;
            }
            menu.macos_page.clone()
        };
        page.is_some_and(|page| page.macos_super_menu_page_attached(self))
    }

    /// GPUI event checks must not perform SQL or wait on a paging worker.
    pub fn macos_list_super_menu_current(&self, session: &str, generation: i32) -> bool {
        let page = self.inner.lock().list_menu_page(session, generation);
        page.is_some_and(|page| page.current(self))
            && self.super_menu_session_is_current(session, generation)
    }

    /// Worker validation includes commits from other database connections.
    pub fn macos_list_super_menu_page_current(&self, session: &str, generation: i32) -> bool {
        let page = self.inner.lock().list_menu_page(session, generation);
        page.is_some_and(|page| page.macos_super_menu_page_current(self))
            && self
                .inner
                .lock()
                .list_menu_page(session, generation)
                .is_some()
    }

    pub fn cancel_macos_list_super_menu(&self, opening: i32) -> bool {
        let mut inner = self.inner.lock();
        if !inner
            .super_menu
            .macos_owner
            .as_ref()
            .is_some_and(|owner| owner.opening == opening)
        {
            return false;
        }
        self.retire_macos_list_menu(&mut inner);
        true
    }

    pub(super) fn retire_macos_list_menu(&self, inner: &mut HostInner) {
        if inner.super_menu.macos_owner.is_none() {
            return;
        }
        let session = inner.super_menu.session_id.clone();
        super_menu_clear_session(inner);
        if let Some(session) = session {
            self.menus.close(&session);
        }
        inner
            .capture
            .push("superMenuState", super_menu_detail_unlocked(inner));
    }

    #[cfg(test)]
    pub(super) fn macos_list_menu_fixture(&self, action: &str) -> Value {
        {
            let mut inner = self.inner.lock();
            inner.window_visible = true;
            inner.ui.clipboard_route = "/clipboard".into();
            inner.super_menu.last_category = super_menu_category(action);
        }
        let load = self.reserve_macos_list_menu().unwrap();
        assert_eq!(load.action, action);
        self.load_macos_list_menu(load).unwrap();
        self.super_menu_state_detail()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, HostState) {
        crate::clipboard::force_headless(true);
        let root = tempfile::tempdir().unwrap();
        let host = HostState::open_with_store_services(
            AppPaths::from_data_root(root.path().join("BetterClipTauri")),
            29065,
            AppStore::open_unprojected,
            true,
            false,
        )
        .unwrap();
        (root, host)
    }

    #[test]
    fn macos_super_menu_projects_categories_without_changing_saved_settings() {
        let mut settings = MenuGlobalSettings::default();
        assert_eq!(project(&settings).visible_categories, "favor,clipboard");
        for (stored, shown) in [
            ("window,file,bookmarks,text", "favor,clipboard"),
            ("window,clipboard,bookmarks", "clipboard"),
            ("file,favor,text", "favor"),
            ("clipboard,favor,window", "favor,clipboard"),
        ] {
            settings.visible_categories = stored.into();
            let original = json!(settings);
            let local = project(&settings);
            assert_eq!(local.visible_categories, shown);
            assert_eq!(style_from_config(&local)["windowThumbnail"], false);
            assert_eq!(json!(settings), original);
        }
    }

    #[test]
    fn macos_super_menu_native_request_uses_the_list_owner_and_excludes_generic_invocation() {
        let (_root, host) = fixture();
        host.save_text_favorite("", "演示", "private-body").unwrap();
        let saved = json!(host.inner.lock().extras.menu_global);
        let opening = host.request_macos_list_super_menu().unwrap();
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while host.inner.lock().super_menu.loading {
            assert!(Instant::now() < deadline, "list menu worker did not finish");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let state = host.super_menu_state_detail();
        assert_eq!(state["macosListMenu"], true);
        assert_eq!(state["macosListGeneration"], opening);
        assert_eq!(state["generation"], opening);
        assert_eq!(state["style"]["visibleCategories"], "favor,clipboard");
        assert_eq!(state["action"], "favor");
        assert!(!state.to_string().contains("private-body"));
        let session = state["sessionId"].as_str().unwrap();
        let leaf = state["root"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["title"] == "演示")
            .unwrap();
        assert!(host
            .menu_invoke(
                session,
                leaf["id"].as_str().unwrap(),
                &json!({"targetWindowHandle": 99})
            )
            .is_err());
        assert_eq!(host.menu_session_target_handle(session), 0);
        for action in [
            "file",
            "text",
            "bookmarks",
            "reopen",
            "window",
            "super",
            "unknown",
        ] {
            assert!(host
                .menu_create_session_for_current(session, opening, action, 99)
                .is_err());
            assert!(host.macos_list_super_menu_page_current(session, opening));
        }
        let next = host
            .menu_create_session_for_current(session, opening, "clipboard", 99)
            .unwrap();
        let active = host.super_menu_state_detail();
        assert_eq!(active["macosListGeneration"], opening);
        assert_eq!(active["sessionId"], next["sessionId"]);
        assert_eq!(active["action"], "clipboard");
        assert_ne!(active["generation"], opening);
        assert!(host.menu_nodes(session, "root").is_err());
        assert_eq!(
            host.menu_session_target_handle(next["sessionId"].as_str().unwrap()),
            0
        );
        assert_eq!(json!(host.inner.lock().extras.menu_global), saved);
        host.set_super_menu_hwnd(301);
        assert!(host.cancel_macos_list_super_menu(opening));
        assert_eq!(host.inner.lock().super_menu_hwnd, 0);
        assert!(host.menu_sessions()["sessions"]
            .as_array()
            .unwrap()
            .is_empty());
        let other = host.menu_create_session("clipboard");
        assert_ne!(host.super_menu_state_detail()["macosListMenu"], true);
        assert!(!host.cancel_macos_list_super_menu(opening));
        assert_eq!(
            host.super_menu_state_detail()["sessionId"],
            other["sessionId"]
        );
    }

    #[test]
    fn macos_super_menu_keeps_owner_visible_and_retires_old_list_input() {
        let (_root, host) = fixture();
        assert!(!host.hide_snapshot().has_open_host_overlay);
        let before = {
            let inner = host.inner.lock();
            (
                inner.chrome_input_epochs[0].list,
                inner.clipboard_escape_session,
            )
        };
        let load = host.reserve_macos_list_menu().unwrap();
        let opening = load.opening;
        let snapshot = host.hide_snapshot();
        assert!(snapshot.spa_modal_open && snapshot.has_open_host_overlay);
        {
            let inner = host.inner.lock();
            assert!(clipboard_deactivation_snapshot(&inner).has_open_host_overlay);
            assert_ne!(inner.chrome_input_epochs[0].list, before.0);
            assert_ne!(inner.clipboard_escape_session, before.1);
        }
        host.load_macos_list_menu(load).unwrap();
        assert!(host.hide_snapshot().has_open_host_overlay);
        let next = host
            .reserve_macos_category(&mut host.inner.lock(), "clipboard")
            .unwrap();
        assert!(host.hide_snapshot().has_open_host_overlay);
        assert!(host.cancel_macos_list_super_menu(opening));
        assert!(!host.hide_snapshot().has_open_host_overlay);
        assert!(host.load_macos_list_menu(next).is_err());
        host.inner.lock().is_collapsed = true;
        assert!(host.reserve_macos_list_menu().is_err());
    }

    #[test]
    fn macos_super_menu_cancels_pending_opens_and_category_loads_without_closing_a_newer_menu() {
        let (_root, host) = fixture();
        let first = host.reserve_macos_list_menu().unwrap();
        assert!(host.cancel_macos_list_super_menu(first.opening));
        assert!(!host.super_menu_active());
        assert!(host.load_macos_list_menu(first).is_err());
        let state = host.macos_list_menu_fixture("favor");
        let id = state["sessionId"].as_str().unwrap();
        let switching = host
            .reserve_macos_category(&mut host.inner.lock(), "clipboard")
            .unwrap();
        let opening = switching.opening;
        assert!(host.menu_close_session(id));
        let new = host.macos_list_menu_fixture("clipboard");
        assert!(host.load_macos_list_menu(switching).is_err());
        assert!(!host.cancel_macos_list_super_menu(opening));
        assert_eq!(
            host.super_menu_state_detail()["sessionId"],
            new["sessionId"]
        );
        assert_eq!(
            host.menu_sessions()["sessions"].as_array().unwrap().len(),
            1
        );
    }

    #[test]
    fn macos_super_menu_busy_database_keeps_window_attached_but_does_not_authorize_input() {
        let (_root, host) = fixture();
        let state = host.macos_list_menu_fixture("clipboard");
        let opening = state["macosListGeneration"].as_i64().unwrap() as i32;
        let session = state["sessionId"].as_str().unwrap().to_owned();
        let store = host.store();
        let reader = store.lock();
        assert!(host.macos_list_super_menu_attached(opening));
        assert!(!host.macos_list_super_menu_current(&session, opening));
        let worker = host.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let check = std::thread::spawn(move || {
            tx.send(()).unwrap();
            worker.macos_list_super_menu_page_current(&session, opening)
        });
        rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert!(host.macos_list_super_menu_attached(opening));
        drop(reader);
        assert!(check.join().unwrap());
        host.favor_add_text_items(&json!({"text":"new revision"}))
            .unwrap();
        assert!(!host.macos_list_super_menu_attached(opening));
    }

    #[test]
    fn macos_super_menu_rejects_mask_and_owner_round_trips_and_changed_database() {
        let (_root, host) = fixture();
        host.inner.lock().config.mask_sensitive_text = true;
        assert!(host.request_macos_list_super_menu().is_err());
        assert!(!host.super_menu_active());
        host.inner.lock().config.mask_sensitive_text = false;
        let load = host.reserve_macos_list_menu().unwrap();
        host.inner.lock().chrome_input_epochs[0].window += 1;
        assert!(host.load_macos_list_menu(load).is_err());
        assert!(!host.super_menu_active());
        let load = host.reserve_macos_list_menu().unwrap();
        for route in ["/favorites", "/clipboard"] {
            host.chrome_web_action(&json!({"kind": "clipboardHostChrome", "route": route}));
        }
        assert!(host.load_macos_list_menu(load).is_err());
        assert!(!host.super_menu_active());
        let state = host.macos_list_menu_fixture("favor");
        let id = state["sessionId"].as_str().unwrap();
        let generation = state["generation"].as_i64().unwrap() as i32;
        assert!(host.macos_list_super_menu_current(id, generation));
        host.inner.lock().macos_mask_epoch += 2;
        assert!(!host.macos_list_super_menu_current(id, generation));
        assert!(!host.super_menu_session_is_current(id, generation));
        assert!(host.super_menu_state_detail()["root"].is_null());
        assert!(host.menu_nodes(id, "root").is_err());
        assert!(host
            .menu_create_session_for_current(id, generation, "clipboard", 0)
            .is_err());
        let state = host.macos_list_menu_fixture("clipboard");
        let id = state["sessionId"].as_str().unwrap();
        let generation = state["generation"].as_i64().unwrap() as i32;
        assert!(host.macos_list_super_menu_page_current(id, generation));
        host.favor_add_text_items(&json!({"text": "changed"}))
            .unwrap();
        assert!(!host.macos_list_super_menu_current(id, generation));
        assert!(!host.macos_list_super_menu_page_current(id, generation));
    }
}
