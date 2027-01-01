//! Bind page reads and explicit clicks to one hovered history or favorite row.
//! Only the worker returns a full body. The card keeps the current page.
use super::*;
use crate::macos_link::MacInlineAddress;
use std::sync::Weak;

pub struct MacHoverDocument {
    source: Source,
    store: Weak<Mutex<AppStore>>,
    revision: blake3::Hash,
    rich: bool,
}

fn text_record(db: &AppStore, source: &Source, rich: bool) -> Option<(String, blake3::Hash)> {
    if db.is_core_store() || !source.ticket.matches_store(db) {
        return None;
    }
    let eligible = |kind: ClipKind, body: Option<&str>| {
        let allowed = if rich {
            matches!(kind, ClipKind::HtmlClipItem | ClipKind::QQRichTextItem)
        } else {
            matches!(kind, ClipKind::TextClipItem | ClipKind::LinkClipItem)
        };
        allowed && body.is_some_and(|s| s.len() <= 1024 * 1024 && !s.trim().is_empty())
    };
    let mut hash = blake3::Hasher::new();
    let body = if source.favorite {
        let row = db.get_favor(&source.id).ok()?;
        if row.id != source.id || row.is_folder || !eligible(row.kind, row.body_text.as_deref()) {
            return None;
        }
        serde_json::to_writer(&mut hash, &(&row, &row.storage_revision)).ok()?;
        row.body_text?
    } else {
        let row = db.get_clip(&source.id).ok()?;
        if row.id != source.id || !eligible(row.kind, row.body_text.as_deref()) {
            return None;
        }
        serde_json::to_writer(&mut hash, &(&row, &row.storage_revision)).ok()?;
        row.body_text?
    };
    Some((body, hash.finalize()))
}

impl MacHoverDocument {
    fn capture(
        host: &HostState,
        id: &str,
        favorite: bool,
        rich: bool,
        masked: bool,
        ticket: impl Into<MacHoverRequest>,
    ) -> Option<(Self, String)> {
        let (source, store) = {
            let inner = host.inner.lock();
            (
                Source::capture(host, &inner, id, favorite, masked, ticket)?,
                inner.store.clone(),
            )
        };
        if !source.ticket.authorize(host, id, favorite) {
            return None;
        }
        let (body, revision) = text_record(&store.lock(), &source, rich)?;
        let doc = Self {
            source,
            store: Arc::downgrade(&store),
            revision,
            rich,
        };
        doc.current(host).then_some((doc, body))
    }

    pub fn current(&self, host: &HostState) -> bool {
        let inner = host.inner.lock();
        self.store.as_ptr() == Arc::as_ptr(&inner.store) && self.source.current(host, &inner)
    }

    /// Background page loads check all fields, including content outside
    /// the requested page and changes to the mask between successive reads.
    pub fn read(&self, host: &HostState) -> Option<String> {
        if !self.current(host) {
            return None;
        }
        let store = self.store.upgrade()?;
        let (body, revision) = text_record(&store.lock(), &self.source, self.rich)?;
        (revision == self.revision && self.current(host)).then_some(body)
    }

    // Worker only. Bracket the potentially large read with both local and
    // external writer versions so dispatch never has to decode a whole row.
    fn verify_address(
        &self,
        host: &HostState,
        link: &MacInlineAddress,
    ) -> Result<(u64, i64), String> {
        if self.rich || self.source.mask || !self.current(host) {
            return Err(stale());
        }
        let store = self.store.upgrade().ok_or_else(stale)?;
        let db = store
            .try_lock_for(Duration::from_millis(250))
            .ok_or_else(stale)?;
        let stamp = db.change_stamp().map_err(|_| stale())?;
        let (body, revision) = text_record(&db, &self.source, false).ok_or_else(stale)?;
        if revision != self.revision
            || !link.matches(&body)
            || db.change_stamp().ok() != Some(stamp)
        {
            return Err(stale());
        }
        Ok(stamp)
    }

    fn dispatch_checked(
        &self,
        host: &HostState,
        link: &MacInlineAddress,
        stamp: (u64, i64),
        open: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        {
            let store = self.store.upgrade().ok_or_else(stale)?;
            let db = store.try_lock().ok_or_else(stale)?;
            if db.change_stamp().ok() != Some(stamp) {
                return Err(stale());
            }
            let inner = host.inner.try_lock().ok_or_else(stale)?;
            if !Arc::ptr_eq(&store, &inner.store) || !self.source.current(host, &inner) {
                return Err(stale());
            }
        }
        open(link.address())
    }

    #[cfg(test)]
    fn dispatch(
        &self,
        host: &HostState,
        link: &MacInlineAddress,
        open: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        let stamp = self.verify_address(host, link)?;
        self.dispatch_checked(host, link, stamp, open)
    }

    #[cfg(target_os = "macos")]
    pub fn prepare_open(
        self: Arc<Self>,
        host: Arc<HostState>,
        link: MacInlineAddress,
    ) -> Result<impl FnOnce() -> Result<(), String> + Send, String> {
        let stamp = self.verify_address(&host, &link)?;
        Ok(move || {
            host.require_link_access()?;
            self.dispatch_checked(&host, &link, stamp, launch)
        })
    }
}

#[cfg(target_os = "macos")]
impl HostState {
    pub fn macos_hover_document(
        &self,
        id: &str,
        favorite: bool,
        rich: bool,
        masked: bool,
        ticket: &MacHoverRequest,
    ) -> Option<(MacHoverDocument, String)> {
        self.require_external_effects("preview clipboard text")
            .ok()?;
        if !self.macos_link_interactive() {
            return None;
        }
        MacHoverDocument::capture(self, id, favorite, rich, masked, ticket)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, URL};
    use super::*;
    use crate::macos_link::hover_addresses;

    #[test]
    fn macos_hover_panel_reads_the_exact_visible_favorite_with_the_main_window_hidden() {
        let (_dir, host, row, favorite) = fixture();
        let folder = crate::panel::DETACHED_ORPHANS_FOLDER_ID;
        show_panel(&host, folder);
        let revision = host.favorite_drag_revision().unwrap();
        assert!(host.capture_native_clipboard_action(None).is_err());
        assert!(host
            .capture_macos_panel_hover("other", &favorite.id, &revision)
            .is_none());
        let ticket = host
            .capture_macos_panel_hover(folder, &favorite.id, &revision)
            .unwrap();
        assert!(ticket.list().is_none());
        assert_eq!(ticket.presentation(&host).0, 202);
        let capture =
            |id, saved| MacHoverDocument::capture(&host, id, saved, false, false, &ticket);
        assert!(capture(&row.id, false).is_none());
        assert!(capture(&row.id, true).is_none());
        let (doc, text) = capture(&favorite.id, true).unwrap();
        assert_eq!(text, URL);
        assert_eq!(doc.read(&host).as_deref(), Some(URL));
        let link = host
            .macos_hover_link(&favorite.id, true, URL, false, &ticket)
            .unwrap();
        assert_eq!(link.address(), URL);
        ticket.retire();
        assert!(doc.read(&host).is_none());
        assert!(link
            .dispatch(&host, |_| panic!("retired panel opened a link"))
            .is_err());
    }

    fn show_panel(host: &HostState, folder: &str) {
        let mut inner = host.inner.lock();
        inner.window_visible = false;
        inner.clipboard_web_view_ready = false;
        inner.panel_hwnd = 202;
        inner.panel_web_view_ready = true;
        inner.ui.panel_visible = true;
        inner.ui.panel_folder_id = Some(folder.into());
        inner.ui.panel_spa_overlay_open = false;
        inner.last_non_host_fg = 0;
    }

    #[test]
    fn macos_hover_panel_rejects_wrong_members_replacements_and_mask_round_trips() {
        let (_dir, host, _, mut favorite) = fixture();
        let folder = HostState::new_favor_folder("Project".into(), None);
        host.store().lock().insert_favor(&folder).unwrap();
        show_panel(&host, &folder.id);
        let revision = host.favorite_drag_revision().unwrap();
        let offer = |revision: &str| {
            host.capture_macos_panel_hover(&folder.id, &favorite.id, revision)
                .unwrap()
        };
        let capture = |ticket: &MacHoverRequest| {
            MacHoverDocument::capture(&host, &favorite.id, true, false, false, ticket)
        };
        assert!(capture(&offer(&revision)).is_none()); // valid tree, wrong folder
        favorite.parent_id = Some(folder.id.clone());
        host.store().lock().save_favor(&favorite).unwrap();
        assert!(capture(&offer(&revision)).is_none()); // old tree
        let revision = host.favorite_drag_revision().unwrap();
        let (doc, _) = capture(&offer(&revision)).unwrap();
        host.inner.lock().macos_mask_epoch += 2;
        assert!(!doc.current(&host));
        host.inner.lock().config.mask_sensitive_text = true;
        assert!(host
            .capture_macos_panel_hover(&folder.id, &favorite.id, &revision)
            .is_none());
        host.inner.lock().config.mask_sensitive_text = false;
        let (doc, _) = capture(&offer(&revision)).unwrap();
        host.inner.lock().chrome_presentation_epochs[1] += 1;
        assert!(doc.read(&host).is_none());
        let (doc, _) = capture(&offer(&revision)).unwrap();
        favorite.body_text = Some("replaced".into());
        host.store().lock().save_favor(&favorite).unwrap();
        assert!(doc.read(&host).is_none());
        assert!(capture(&offer(&revision)).is_none());
        let ticket = offer(&host.favorite_drag_revision().unwrap());
        assert_eq!(capture(&ticket).unwrap().1, "replaced");
        host.inner.lock().ui.panel_folder_id = Some("elsewhere".into());
        assert!(!ticket.current(&host));
    }

    #[test]
    fn macos_hover_document_binds_pages_and_chosen_link_to_history_and_favorites() {
        let (_dir, host, mut row, mut favorite) = fixture();
        let body = format!("{} {URL} 或 https://second.invalid/ 🖼", "段落".repeat(3000));
        row.body_text = Some(body.clone());
        favorite.body_text = Some(body.clone());
        host.store().lock().save_clip(&row).unwrap();
        host.store().lock().save_favor(&favorite).unwrap();
        let begin = body.find(URL).unwrap();
        let links = hover_addresses(&body, begin..body.len(), |_| false);
        assert_eq!(links.len(), 2);
        for (id, is_favorite) in [(&row.id, false), (&favorite.id, true)] {
            let ticket = host.capture_native_clipboard_action(None).unwrap();
            let (doc, text) =
                MacHoverDocument::capture(&host, id, is_favorite, false, false, &ticket).unwrap();
            assert_eq!(text, body);
            assert_eq!(doc.read(&host).unwrap(), body);
            let other = hover_addresses(URL, 0..URL.len(), |_| false);
            assert!(doc
                .dispatch(&host, &other[0], |_| panic!("different text"))
                .is_err());
            let mut called = false;
            doc.dispatch(&host, &links[1], |url| {
                assert_eq!(url, "https://second.invalid/");
                assert!(host.store().try_lock().is_some());
                called = true;
                Ok(())
            })
            .unwrap();
            assert!(called);
            let stamp = doc.verify_address(&host, &links[1]).unwrap();
            if is_favorite {
                favorite.name.push_str(" changed");
                host.store().lock().save_favor(&favorite).unwrap();
            } else {
                row.body_text.as_mut().unwrap().push_str(" changed");
                host.store().lock().save_clip(&row).unwrap();
            }
            assert!(doc.read(&host).is_none());
            assert!(doc
                .dispatch_checked(&host, &links[1], stamp, |_| panic!("changed after click"))
                .is_err());
            assert!(doc
                .dispatch(&host, &links[0], |_| panic!("edited record"))
                .is_err());
        }
    }

    #[test]
    fn macos_hover_document_stops_on_route_mask_hidden_or_rich_substitution() {
        let (_dir, host, row, _) = fixture();
        let link = hover_addresses(URL, 0..URL.len(), |_| false).pop().unwrap();
        let ticket = host.capture_native_clipboard_action(None).unwrap();
        let capture =
            |rich, masked| MacHoverDocument::capture(&host, &row.id, false, rich, masked, &ticket);
        assert!(capture(true, false).is_none());
        let (doc, _) = capture(false, false).unwrap();
        host.inner
            .lock()
            .deferred_hidden
            .lock()
            .insert(row.id.clone());
        assert!(doc.read(&host).is_none());
        assert!(doc.dispatch(&host, &link, |_| panic!("hidden")).is_err());
        host.inner.lock().deferred_hidden.lock().remove(&row.id);
        host.inner.lock().config.mask_sensitive_text = true;
        assert!(doc.read(&host).is_none());
        let (masked, _) = capture(false, true).unwrap();
        assert!(masked.dispatch(&host, &link, |_| panic!("masked")).is_err());
        host.inner.lock().config.mask_sensitive_text = false;
        host.inner.lock().macos_mask_epoch += 1;
        assert!(doc.read(&host).is_none());
        let (doc, _) = capture(false, false).unwrap();
        host.inner.lock().ui.clipboard_route = "/favorites".into();
        assert!(doc.read(&host).is_none());
        assert!(doc.dispatch(&host, &link, |_| panic!("other tab")).is_err());
    }
}
