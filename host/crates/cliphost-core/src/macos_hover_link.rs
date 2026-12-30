//! The preview owns the address it showed, never a later target inferred
//! from a row with the same ID. Only a user click consumes the snapshot.
use super::*;
use crate::macos_link::validated_url;

fn stale() -> String {
    tr(
        "链接或窗口已变化，请重新预览。",
        "The address or window changed. Preview it again.",
    )
    .into()
}

pub struct MacHoverLink {
    ticket: NativeClipboardActionRequest,
    id: String,
    favorite: bool,
    mask: bool,
    revision: blake3::Hash,
    address: String,
}

fn snapshot(db: &AppStore, id: &str, favorite: bool) -> Option<(String, blake3::Hash)> {
    let mut hash = blake3::Hasher::new();
    let (kind, body) = if favorite {
        let row = db.get_favor(id).ok()?;
        if row.id != id || row.is_folder {
            return None;
        }
        serde_json::to_writer(&mut hash, &(&row, &row.storage_revision)).ok()?;
        (row.kind, row.body_text?)
    } else {
        let row = db.get_clip(id).ok()?;
        if row.id != id {
            return None;
        }
        serde_json::to_writer(&mut hash, &(&row, &row.storage_revision)).ok()?;
        (row.kind, row.body_text?)
    };
    matches!(kind, ClipKind::TextClipItem | ClipKind::LinkClipItem).then(|| (body, hash.finalize()))
}

impl MacHoverLink {
    pub fn address(&self) -> &str {
        &self.address
    }

    fn current(&self, host: &HostState, inner: &HostInner) -> bool {
        if self.mask != inner.config.mask_sensitive_text
            || host
                .verify_native_clipboard_action_locked(inner, &self.ticket)
                .is_err()
        {
            return false;
        }
        let route = &inner.ui.clipboard_route;
        if self.favorite {
            // The sidebar shows favorites within the history window.
            is_clipboard_chrome_route(route)
                || route
                    .strip_prefix("/favorites")
                    .is_some_and(|tail| tail.is_empty() || tail.starts_with(['/', '?', '#']))
        } else {
            is_clipboard_chrome_route(route)
                && !inner
                    .pending_clear
                    .as_ref()
                    .is_some_and(|c| c.ids.contains(&self.id))
                && inner
                    .deferred_hidden
                    .try_lock()
                    .is_some_and(|items| !items.contains(&self.id))
        }
    }

    fn dispatch(
        self,
        host: &HostState,
        open: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        // Fail closed on contention rather than waiting in a click handler.
        // Release both locks before AppKit is allowed to change foreground apps.
        {
            let store = host.inner.try_lock().ok_or_else(stale)?.store.clone();
            let db = store.try_lock().ok_or_else(stale)?;
            let (body, revision) = snapshot(&db, &self.id, self.favorite).ok_or_else(stale)?;
            if revision != self.revision || validated_url(&body).as_ref() != Some(&self.address) {
                return Err(stale());
            }
            let inner = host.inner.try_lock().ok_or_else(stale)?;
            if !self.current(host, &inner) || !Arc::ptr_eq(&store, &inner.store) {
                return Err(stale());
            }
        }
        open(&self.address)
    }

    #[cfg(target_os = "macos")]
    pub fn open(self, host: &HostState) -> Result<(), String> {
        host.require_link_access()?;
        self.dispatch(host, launch)
    }
}

impl HostState {
    /// Called only for an entire, unmasked preview body on the preview worker.
    pub fn macos_hover_link(
        &self,
        id: &str,
        favorite: bool,
        shown: &str,
        mask: bool,
        ticket: &NativeClipboardActionRequest,
    ) -> Option<MacHoverLink> {
        let address = validated_url(shown)?;
        self.verify_native_clipboard_action_locked(&self.inner.lock(), ticket)
            .ok()?;
        let (body, revision) = snapshot(&self.store().lock(), id, favorite)?;
        if body != shown {
            return None;
        }
        let link = MacHoverLink {
            ticket: ticket.clone(),
            id: id.into(),
            favorite,
            mask,
            revision,
            address,
        };
        link.current(self, &self.inner.lock()).then_some(link)
    }

    #[cfg(target_os = "macos")]
    fn require_link_access(&self) -> Result<(), String> {
        if cfg!(test)
            || self.keyboard_input_qa
            || crate::clipboard::is_headless()
            || crate::NATIVE_ACCEPTANCE_BUILD
            || std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() == Ok("1")
        {
            return Err(stale());
        }
        // Apply the same isolation gates as require_external_effects, but
        // never wait for a background clipboard operation on the main thread.
        let store = self.inner.try_lock().ok_or_else(stale)?.store.clone();
        if store.try_lock().ok_or_else(stale)?.is_core_store() {
            return Err(stale());
        }
        Ok(())
    }

    /// Quick Paste has its own one-shot chooser claim, independent of the
    /// history window. Dispatch only its already checked full address.
    #[cfg(target_os = "macos")]
    pub fn open_macos_link(&self, body: &str) -> Result<(), String> {
        self.require_link_access()?;
        launch(&validated_url(body).ok_or_else(stale)?)
    }
}

#[cfg(target_os = "macos")]
fn launch(address: &str) -> Result<(), String> {
    unsafe extern "C" {
        fn eaclip_open_web_address(data: *const u8, length: usize) -> bool;
    }
    // The Objective-C bridge consumes these bytes during the call.
    if unsafe { eaclip_open_web_address(address.as_ptr(), address.len()) } {
        Ok(())
    } else {
        Err(tr("无法打开网址。", "Could not open the web address.").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://example.invalid/path?a=1";
    fn fixture() -> (tempfile::TempDir, HostState, ClipRecord, FavorRecord) {
        crate::clipboard::force_headless(true);
        let root = tempfile::tempdir().unwrap();
        let host = HostState::open(
            AppPaths::from_data_root(root.path().canonicalize().unwrap().join("profile")),
            28965,
        )
        .unwrap();
        let row = ClipRecord::new_text(URL, "test");
        let mut favorite = FavorRecord::from_clip(&row, None);
        favorite.kind = ClipKind::LinkClipItem;
        favorite.name = "https://not-the-body.invalid/".into();
        host.store().lock().insert_clip(&row, true).unwrap();
        host.store().lock().insert_favor(&favorite).unwrap();
        host.set_window_runtime_ready(true);
        host.set_clipboard_web_view_ready(true);
        {
            let mut inner = host.inner.lock();
            inner.host_hwnd = 100;
            inner.window_visible = true;
            inner.config.mask_sensitive_text = false;
            inner.ui.clipboard_route = "/clipboard".into();
        }
        (root, host, row, favorite)
    }

    #[test]
    fn macos_hover_link_dispatches_the_shown_address_only_for_original_rows() {
        let (_dir, host, row, mut favorite) = fixture();
        for (route, id, is_favorite) in [
            ("/clipboard", &row.id, false),
            ("/clipboard", &favorite.id, true),
            ("/favorites", &favorite.id, true),
        ] {
            host.inner.lock().ui.clipboard_route = route.into();
            let ticket = host.capture_native_clipboard_action(None).unwrap();
            let capture = |shown| host.macos_hover_link(id, is_favorite, shown, false, &ticket);
            assert!(capture(&favorite.name).is_none());
            assert!(capture("https://example.invalid/path").is_none());
            let source = capture(URL).unwrap();
            assert_eq!(source.address(), URL);
            let mut called = false;
            source
                .dispatch(&host, |target| {
                    assert_eq!(target, URL);
                    assert!(host.store().try_lock().is_some());
                    called = true;
                    Ok(())
                })
                .unwrap();
            assert!(called);
        }
        let ticket = host.capture_native_clipboard_action(None).unwrap();
        assert!(host
            .macos_hover_link(&row.id, false, URL, false, &ticket)
            .is_none());
        let source = host
            .macos_hover_link(&favorite.id, true, URL, false, &ticket)
            .unwrap();
        favorite.name = "edited".into();
        host.store().lock().save_favor(&favorite).unwrap();
        assert!(source
            .dispatch(&host, |_| panic!("replaced favorite"))
            .is_err());
    }

    #[test]
    fn macos_hover_link_rejects_stale_page_privacy_changes_hidden_and_rich_content() {
        let (_dir, host, mut row, _) = fixture();
        let ticket = host.capture_native_clipboard_action(None).unwrap();
        let capture = || host.macos_hover_link(&row.id, false, URL, false, &ticket);
        let stale_page = capture().unwrap();
        host.inner.lock().ui.clipboard_route = "/favorites".into();
        assert!(stale_page
            .dispatch(&host, |_| panic!("changed page"))
            .is_err());
        host.inner.lock().ui.clipboard_route = "/clipboard".into();
        let hidden = capture().unwrap();
        host.inner
            .lock()
            .deferred_hidden
            .lock()
            .insert(row.id.clone());
        assert!(capture().is_none());
        assert!(hidden.dispatch(&host, |_| panic!("hidden item")).is_err());
        host.inner.lock().deferred_hidden.lock().remove(&row.id);
        let masked = capture().unwrap();
        host.inner.lock().config.mask_sensitive_text = true;
        assert!(masked
            .dispatch(&host, |_| panic!("changed policy"))
            .is_err());
        host.inner.lock().config.mask_sensitive_text = false;
        let stale = capture().unwrap();
        row.body_text = Some("https://replacement.invalid".into());
        host.store().lock().save_clip(&row).unwrap();
        assert!(stale
            .dispatch(&host, |_| panic!("changed address"))
            .is_err());
        row.body_text = Some(URL.to_owned());
        row.kind = ClipKind::HtmlClipItem;
        row.html_data = Some("<a href='https://different.invalid/'>test</a>".into());
        host.store().lock().save_clip(&row).unwrap();
        assert!(capture().is_none());
    }
}
