//! The preview owns the address it showed, never a later target inferred
//! from a row with the same ID. Only a user click consumes the snapshot.
use super::*;
use crate::macos_link::validated_url;

#[path = "macos_hover_document.rs"]
mod document;
#[cfg(target_os = "macos")]
pub use document::MacHoverDocument;

#[path = "macos_inline_url.rs"]
mod list;
#[cfg(target_os = "macos")]
pub use list::MacListItem;

#[path = "macos_menu_url.rs"]
mod menu;
#[cfg(target_os = "macos")]
pub use menu::MacMenuUrl;

fn stale() -> String {
    tr(
        "链接或窗口已变化，请重新预览。",
        "The address or window changed. Preview it again.",
    )
    .into()
}

struct Source {
    ticket: MacHoverRequest,
    id: String,
    favorite: bool,
    mask: bool,
    mask_epoch: u64,
}

pub struct MacHoverLink {
    source: Source,
    revision: blake3::Hash,
    address: String,
}

struct Snapshot {
    body: String,
    address: String,
    title: String,
    process: String,
    revision: blake3::Hash,
}

fn snapshot(db: &AppStore, id: &str, favorite: bool) -> Option<Snapshot> {
    let mut hash = blake3::Hasher::new();
    let (body, address, title, process) = if favorite {
        let row = db.get_favor(id).ok()?;
        if row.id != id
            || row.is_folder
            || !matches!(row.kind, ClipKind::TextClipItem | ClipKind::LinkClipItem)
        {
            return None;
        }
        // Reject oversized text before hashing the entire record.
        let address = validated_url(row.body_text.as_deref()?)?;
        serde_json::to_writer(&mut hash, &(&row, &row.storage_revision)).ok()?;
        (row.body_text?, address, row.name, row.source_process_name)
    } else {
        let row = db.get_clip(id).ok()?;
        if row.id != id || !matches!(row.kind, ClipKind::TextClipItem | ClipKind::LinkClipItem) {
            return None;
        }
        let address = validated_url(row.body_text.as_deref()?)?;
        serde_json::to_writer(&mut hash, &(&row, &row.storage_revision)).ok()?;
        (
            row.body_text?,
            address,
            row.title.unwrap_or_default(),
            row.source_process_name,
        )
    };
    Some(Snapshot {
        body,
        address,
        title,
        process,
        revision: hash.finalize(),
    })
}

impl Source {
    fn capture(
        host: &HostState,
        inner: &HostInner,
        id: &str,
        favorite: bool,
        mask: bool,
        ticket: impl Into<MacHoverRequest>,
    ) -> Option<Self> {
        let source = Self {
            id: id.into(),
            favorite,
            mask,
            mask_epoch: inner.macos_mask_epoch,
            ticket: ticket.into(),
        };
        source.current(host, inner).then_some(source)
    }

    fn current(&self, host: &HostState, inner: &HostInner) -> bool {
        if self.id.is_empty()
            || self.mask != inner.config.mask_sensitive_text
            || self.mask_epoch != inner.macos_mask_epoch
            || !self.ticket.permits_locked(host, inner, &self.id, self.favorite)
        {
            return false;
        }
        if self.ticket.list().is_none() {
            // The panel has no clipboard route. Its own folder and epoch
            // were checked by permits_locked.
            return true;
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

    /// The worker has already verified the body. Only check the writer
    /// versions and the owner on the UI thread, then let AppKit take focus.
    fn dispatch_address(
        &self,
        host: &HostState,
        store: &std::sync::Weak<Mutex<AppStore>>,
        stamp: (u64, i64),
        address: &str,
        eligible: impl FnOnce(&HostInner) -> bool,
        open: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        {
            let store = store.upgrade().ok_or_else(stale)?;
            let db = store.try_lock().ok_or_else(stale)?;
            if db.change_stamp().ok() != Some(stamp) {
                return Err(stale());
            }
            let inner = host.inner.try_lock().ok_or_else(stale)?;
            if !Arc::ptr_eq(&store, &inner.store)
                || !self.current(host, &inner)
                || !eligible(&inner)
            {
                return Err(stale());
            }
        }
        open(address)
    }
}

impl MacHoverLink {
    pub fn address(&self) -> &str {
        &self.address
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
            if !self.source.ticket.matches_store(&db) {
                return Err(stale());
            }
            let row = snapshot(&db, &self.source.id, self.source.favorite).ok_or_else(stale)?;
            if row.revision != self.revision || row.address != self.address {
                return Err(stale());
            }
            let inner = host.inner.try_lock().ok_or_else(stale)?;
            if !self.source.current(host, &inner) || !Arc::ptr_eq(&store, &inner.store) {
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
        ticket: impl Into<MacHoverRequest>,
    ) -> Option<MacHoverLink> {
        let address = validated_url(shown)?;
        let source = Source::capture(self, &self.inner.lock(), id, favorite, mask, ticket)?;
        if !source.ticket.authorize(self, id, favorite) {
            return None;
        }
        let row = {
            let store = self.store();
            let db = store.lock();
            if !source.ticket.matches_store(&db) { return None; }
            snapshot(&db, id, favorite)?
        };
        if row.body != shown || !source.current(self, &self.inner.lock()) {
            return None;
        }
        Some(MacHoverLink {
            source,
            revision: row.revision,
            address,
        })
    }

    fn macos_link_interactive(&self) -> bool {
        !cfg!(test)
            && !self.keyboard_input_qa
            && !crate::clipboard::is_headless()
            && !crate::NATIVE_ACCEPTANCE_BUILD
            && std::env::var("CLIPHOST_GPUI_ISOLATED").as_deref() != Ok("1")
    }

    #[cfg(target_os = "macos")]
    fn require_link_access(&self) -> Result<(), String> {
        if !self.macos_link_interactive() {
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

    pub(super) const URL: &str = "https://example.invalid/path?a=1";
    pub(super) fn fixture() -> (tempfile::TempDir, HostState, ClipRecord, FavorRecord) {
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
