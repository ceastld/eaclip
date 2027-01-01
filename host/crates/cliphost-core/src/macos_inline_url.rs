//! Bind a list click to the original history or favorite row, including
//! search results. Never use a title, snippet or HTML href as a destination.
use super::*;
use crate::dto::{ClipboardItemDto, FavorItemDto};
use crate::macos_link::MacListAddress;
use std::sync::Weak;

pub enum MacListItem {
    History(ClipboardItemDto),
    Favorite(FavorItemDto),
}

struct Checked {
    source: Source,
    store: Weak<Mutex<AppStore>>,
    stamp: (u64, i64),
    payload: String,
    clicked: Instant,
}

fn eligible(inner: &HostInner, clicked: Instant) -> bool {
    inner.native_context_menu.is_none()
        && !inner.ole_drag_active
        && inner.native_incoming_drag.is_none()
        && Instant::now()
            .checked_duration_since(clicked)
            .is_some_and(|age| age < Duration::from_secs(5))
}

fn text(kind: ClipKind, body: &Option<String>) -> bool {
    matches!(
        kind,
        ClipKind::TextClipItem
            | ClipKind::LinkClipItem
            | ClipKind::HtmlClipItem
            | ClipKind::QQRichTextItem
    ) && body.as_ref().is_none_or(|s| s.len() <= 1024 * 1024)
}

impl MacListItem {
    fn body(&self, db: &AppStore) -> Option<String> {
        if db.is_core_store() {
            return None;
        }
        match self {
            Self::History(item) => {
                let row = db.get_clip(&item.id).ok()?;
                if row.id != item.id || !text(row.kind, &row.body_text) {
                    return None;
                }
                // Ignore highlighting and query-specific snippets.
                let now = clip_to_dto(&row, None);
                if now.create_time != item.create_time
                    || now.title != item.title
                    || now.kind != item.kind
                    || now.summary != item.summary
                    || now.source_process_name != item.source_process_name
                    || now.text_length != item.text_length
                {
                    return None;
                }
                Some(row.body_text.unwrap_or_default())
            }
            Self::Favorite(item) => {
                let row = db.get_favor(&item.id).ok()?;
                if row.id != item.id
                    || row.is_folder
                    || item.is_folder
                    || !text(row.kind, &row.body_text)
                    || row.create_time != item.create_time
                    || row.update_time != item.update_time
                    || row.name != item.title
                    || row.summary() != item.summary
                    || row.source_process_name != item.source_process_name
                    || crate::dto::favor_list_kind(&row) != item.kind
                {
                    return None;
                }
                row.body_text
            }
        }
    }

    fn check(
        &self,
        host: &HostState,
        address: MacListAddress,
        mask_epoch: u64,
        request: &NativeClipboardActionRequest,
        clicked: Instant,
    ) -> Result<Checked, String> {
        let mut checked = self.read(host, mask_epoch, request, clicked)?;
        if !address.matches_body(&checked.payload) {
            return Err(stale());
        }
        checked.payload = address.address().to_owned();
        Ok(checked)
    }

    fn read(
        &self,
        host: &HostState,
        mask_epoch: u64,
        request: &NativeClipboardActionRequest,
        clicked: Instant,
    ) -> Result<Checked, String> {
        let (id, favorite) = match self {
            Self::History(item) => (&item.id, false),
            Self::Favorite(item) => (&item.id, true),
        };
        let (source, store) = {
            let inner = host.inner.lock();
            if !eligible(&inner, clicked) || mask_epoch != inner.macos_mask_epoch {
                return Err(stale());
            }
            let source =
                Source::capture(host, &inner, id, favorite, false, request).ok_or_else(stale)?;
            (source, inner.store.clone())
        };
        let (body, stamp) = {
            let db = store
                .try_lock_for(Duration::from_millis(250))
                .ok_or_else(stale)?;
            let stamp = db.change_stamp().map_err(|_| stale())?;
            let body = self.body(&db).ok_or_else(stale)?;
            if db.change_stamp().ok() != Some(stamp) {
                return Err(stale());
            }
            (body, stamp)
        };
        Ok(Checked {
            source,
            store: Arc::downgrade(&store),
            stamp,
            payload: body,
            clicked,
        })
    }

    fn text_pin(
        &self,
        host: &HostState,
        mask_epoch: u64,
        request: &NativeClipboardActionRequest,
        clicked: Instant,
        fallback: impl FnOnce(&HostState, &str) -> Result<String, String>,
    ) -> Result<Checked, String> {
        let Self::History(row) = self else {
            return Err(stale());
        };
        if !matches!(
            row.kind.as_str(),
            "TextClipItem" | "HtmlClipItem" | "QQRichTextItem"
        ) {
            return Err(stale());
        }
        let mut checked = self.read(host, mask_epoch, request, clicked)?;
        // Use the same rich-text extraction as the Windows pin. The database
        // stamp spans both reads when no plain body was stored.
        if checked.payload.is_empty() && row.kind != "TextClipItem" {
            checked.payload = fallback(host, &row.id)?;
        }
        if checked.payload.trim().is_empty() || checked.payload.len() > 1024 * 1024 {
            return Err(tr(
                "文字为空或超过 1 MiB。",
                "The text is empty or exceeds 1 MiB.",
            )
            .into());
        }
        Ok(checked)
    }

    #[cfg(target_os = "macos")]
    pub fn prepare_text_pin(
        self,
        host: Arc<HostState>,
        mask_epoch: u64,
        request: NativeClipboardActionRequest,
        clicked: Instant,
        fallback: fn(&HostState, &str) -> Result<String, String>,
    ) -> Result<impl FnOnce() -> Result<String, String> + Send, String> {
        host.require_external_effects("open editable text pin")?;
        if !host.macos_link_interactive() {
            return Err(stale());
        }
        let checked = self.text_pin(&host, mask_epoch, &request, clicked, fallback)?;
        Ok(move || {
            checked.verify(&host)?;
            Ok(checked.payload)
        })
    }

    #[cfg(target_os = "macos")]
    pub fn prepare_open(
        self,
        host: Arc<HostState>,
        address: MacListAddress,
        mask_epoch: u64,
        request: NativeClipboardActionRequest,
        clicked: Instant,
    ) -> Result<impl FnOnce() -> Result<(), String> + Send, String> {
        host.require_external_effects("open web address")?;
        if !host.macos_link_interactive() {
            return Err(stale());
        }
        let checked = self.check(&host, address, mask_epoch, &request, clicked)?;
        Ok(move || {
            host.require_link_access()?;
            checked.dispatch(&host, launch)
        })
    }
}

impl Checked {
    fn verify(&self, host: &HostState) -> Result<(), String> {
        self.source
            .verify_read(host, &self.store, self.stamp, |inner| {
                eligible(inner, self.clicked)
            })
    }

    fn dispatch(
        self,
        host: &HostState,
        open: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        self.verify(host)?;
        open(&self.payload)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{fixture, URL};
    use super::*;
    use crate::content_links::collect_inline_links;

    fn selected(text: &str, index: usize) -> MacListAddress {
        MacListAddress::from_display(text, &collect_inline_links(text)[index], |_| false).unwrap()
    }

    #[test]
    fn macos_inline_url_opens_only_the_chosen_body_address() {
        let (_dir, host, _, favorite) = fixture();
        let text = format!("第一条 {URL}，第二条 https://two.invalid/文章");
        let row = ClipRecord::new_text(&text, "test");
        host.store().lock().insert_clip(&row, true).unwrap();
        let row = host.store().lock().get_clip(&row.id).unwrap();
        let favorite = host.store().lock().get_favor(&favorite.id).unwrap();
        let history = MacListItem::History(clip_to_dto(&row, Some("第二条")));
        let fav = MacListItem::Favorite(crate::dto::favor_to_dto(&favorite));
        let ticket = host.capture_native_clipboard_action(None).unwrap();
        let epoch = host.inner.lock().macos_mask_epoch;
        let check =
            |item: &MacListItem, link| item.check(&host, link, epoch, &ticket, Instant::now());
        assert!(check(&fav, selected(&favorite.name, 0)).is_err());
        assert!(check(&history, selected("https://two.invalid/", 0)).is_err());
        for (item, index) in [(&history, 1), (&fav, 0)] {
            let address = selected(&text, index);
            let mut called = false;
            check(item, address.clone())
                .unwrap()
                .dispatch(&host, |url| {
                    assert_eq!(url, address.address());
                    assert!(host.store().try_lock().is_some());
                    assert!(host.inner.try_lock().is_some());
                    called = true;
                    Ok(())
                })
                .unwrap();
            assert!(called);
        }
    }

    #[test]
    fn macos_inline_text_pin_reads_original_body_and_rejects_retired_sources() {
        let (_dir, host, _, favorite) = fixture();
        let text = format!("首行\n{}末尾", "片段".repeat(720));
        let mut row = ClipRecord::new_text(&text, "test");
        row.title = Some("different title".into());
        host.store().lock().insert_clip(&row, true).unwrap();
        let row = host.store().lock().get_clip(&row.id).unwrap();
        let item = MacListItem::History(clip_to_dto(&row, Some("片段")));
        let ticket = host.capture_native_clipboard_action(None).unwrap();
        let epoch = host.inner.lock().macos_mask_epoch;
        let pin = |i: &MacListItem| {
            i.text_pin(&host, epoch, &ticket, Instant::now(), |_, _| {
                panic!("unexpected fallback")
            })
        };
        let ready = pin(&item).unwrap();
        assert_eq!(ready.payload, text);
        assert!(ready.verify(&host).is_ok());
        let fav = MacListItem::Favorite(crate::dto::favor_to_dto(&favorite));
        assert!(pin(&fav).is_err());
        host.retire_native_clipboard_list_input();
        assert!(ready.verify(&host).is_err());
        assert!(pin(&item).is_err());
    }

    #[test]
    fn macos_inline_url_rejects_stale_rows_mask_changes_and_expired_clicks() {
        let (_dir, host, _, favorite) = fixture();
        let mut favorite = host.store().lock().get_favor(&favorite.id).unwrap();
        let item = MacListItem::Favorite(crate::dto::favor_to_dto(&favorite));
        let ticket = host.capture_native_clipboard_action(None).unwrap();
        let epoch = host.inner.lock().macos_mask_epoch;
        let check = |at| item.check(&host, selected(URL, 0), epoch, &ticket, at);
        assert!(check(Instant::now() - Duration::from_secs(6)).is_err());
        let ready = check(Instant::now()).unwrap();
        favorite.name = "edited".into();
        host.store().lock().save_favor(&favorite).unwrap();
        assert!(ready.dispatch(&host, |_| panic!("changed")).is_err());
        assert!(check(Instant::now()).is_err());
        let favorite = host.store().lock().get_favor(&favorite.id).unwrap();
        let current = MacListItem::Favorite(crate::dto::favor_to_dto(&favorite));
        let check = || current.check(&host, selected(URL, 0), epoch, &ticket, Instant::now());
        let ready = check().unwrap();
        host.inner.lock().macos_mask_epoch += 2;
        assert!(ready.dispatch(&host, |_| panic!("mask")).is_err());
        assert!(check().is_err());
    }
}
