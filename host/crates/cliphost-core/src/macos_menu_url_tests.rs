use super::super::tests::{fixture, URL};
use super::*;

fn sensitive(text: &str) -> bool {
    text.contains("private-field")
}

fn menu(host: &HostState) -> NativeClipboardActionRequest {
    // No foreground application or clipboard inquiry in the fixture.
    host.inner.lock().native_context_menu = Some(NativeContextMenuLease {
        id: 17,
        owner: "clipboard",
        popup_hwnd: 0,
        text_input: false,
        trigger: None,
    });
    host.capture_native_clipboard_action(None).unwrap()
}

fn set_mask(host: &HostState, mask: bool) {
    let mut inner = host.inner.lock();
    let mut next = inner.config.clone();
    next.mask_sensitive_text = mask;
    inner.macos_config_changing(&next);
    inner.config = next;
}

#[test]
fn macos_url_exposes_only_the_canonical_site_then_claims_the_complete_body() {
    let (_dir, host, mut row, mut favorite) = fixture();
    row.kind = ClipKind::LinkClipItem;
    row.title = Some("https://title.invalid/".into());
    row.body_text = Some("HTTPS://BÜCHER.example:443/中文?q=one#two".into());
    favorite.kind = ClipKind::TextClipItem;
    favorite.body_text = Some("http://[::1]:9010/secret?note=hello".into());
    host.store().lock().save_clip(&row).unwrap();
    host.store().lock().save_favor(&favorite).unwrap();
    for (route, id, saved, site, expected) in [
        (
            "/clipboard",
            &row.id,
            false,
            "xn--bcher-kva.example",
            "https://xn--bcher-kva.example/%E4%B8%AD%E6%96%87?q=one#two",
        ),
        (
            "/clipboard",
            &favorite.id,
            true,
            "[::1]:9010",
            "http://[::1]:9010/secret?note=hello",
        ),
        (
            "/favorites",
            &favorite.id,
            true,
            "[::1]:9010",
            "http://[::1]:9010/secret?note=hello",
        ),
    ] {
        host.inner.lock().ui.clipboard_route = route.into();
        let ticket = menu(&host);
        let offer = MacMenuUrl::prepare(&host, id, saved, false, &ticket, sensitive).unwrap();
        assert_eq!(offer.site(), site);
        let store = host.store();
        let db = store.lock();
        assert!(offer.current(&host)); // checking the menu never needs a DB lock
        drop(db);
        let ready = offer.claim(&host, Instant::now()).unwrap();
        host.inner.lock().native_context_menu = None;
        ready
            .dispatch(&host, |address| {
                assert_eq!(address, expected);
                Ok(())
            })
            .unwrap();
    }
}

#[test]
fn macos_url_ignores_titles_rich_content_and_partial_or_sensitive_text() {
    let (_dir, host, mut row, mut favorite) = fixture();
    let ticket = menu(&host);
    row.title = Some(URL.into());
    let oversized = format!("{URL}{}", "a".repeat(2049));
    let long_site = format!("https://{}.example/", "a.".repeat(132));
    for body in [
        None,
        Some(""),
        Some("https://example.invalid/ and more"),
        Some("https://example.invalid/\nhttps://second.invalid/"),
        Some(oversized.as_str()),
        Some(long_site.as_str()),
        Some("https://a!b.example/"),
        Some("https://user:pw@example.invalid/"),
        Some("https://example.invalid/?token=secret"),
        Some("https://example.invalid/private-field"),
        Some("file:///tmp/document"),
    ] {
        row.body_text = body.map(str::to_owned);
        host.store().lock().save_clip(&row).unwrap();
        assert!(MacMenuUrl::prepare(&host, &row.id, false, false, &ticket, sensitive).is_none());
    }
    row.body_text = Some(URL.into());
    row.kind = ClipKind::HtmlClipItem;
    row.html_data = Some(format!("<a href='{URL}'>Link</a>"));
    host.store().lock().save_clip(&row).unwrap();
    assert!(MacMenuUrl::prepare(&host, &row.id, false, false, &ticket, sensitive).is_none());
    favorite.is_folder = true;
    host.store().lock().save_favor(&favorite).unwrap();
    assert!(MacMenuUrl::prepare(&host, &favorite.id, true, false, &ticket, sensitive).is_none());
}

#[test]
fn macos_url_rejects_replacements_including_same_site_and_equivalent_addresses() {
    let (_dir, host, mut row, mut favorite) = fixture();
    let ticket = menu(&host);
    let offer = || MacMenuUrl::prepare(&host, &row.id, false, false, &ticket, sensitive).unwrap();
    for replacement in [
        "HTTPS://EXAMPLE.invalid:443/path?a=1",
        "https://example.invalid/changed",
        "https://other.invalid/",
    ] {
        let old = offer();
        row.body_text = Some(replacement.into());
        host.store().lock().save_clip(&row).unwrap();
        assert!(old.claim(&host, Instant::now()).is_err());
    }
    let old = offer();
    row.source_process_name = "another".into();
    host.store().lock().save_clip(&row).unwrap();
    assert!(old.claim(&host, Instant::now()).is_err());
    let old = MacMenuUrl::prepare(&host, &favorite.id, true, false, &ticket, sensitive).unwrap();
    favorite.name = "renamed".into();
    host.store().lock().save_favor(&favorite).unwrap();
    assert!(old.claim(&host, Instant::now()).is_err());
    let old = offer();
    host.store().lock().delete_clip(&row.id).unwrap();
    assert!(old.claim(&host, Instant::now()).is_err());
}

#[test]
fn macos_url_binds_the_original_menu_route_list_and_mask_generation() {
    let (_dir, host, row, mut favorite) = fixture();
    let ticket = menu(&host);
    let offer = || MacMenuUrl::prepare(&host, &row.id, false, false, &ticket, sensitive);
    let old = offer().unwrap();
    host.inner.lock().native_context_menu.as_mut().unwrap().id += 1;
    assert!(!old.current(&host));
    assert!(old.claim(&host, Instant::now()).is_err());
    let old = offer().unwrap();
    host.inner.lock().ui.clipboard_route = "/favorites".into();
    assert!(offer().is_none());
    assert!(old.claim(&host, Instant::now()).is_err());
    host.inner.lock().ui.clipboard_route = "/clipboard".into();
    let old = offer().unwrap();
    host.inner
        .lock()
        .deferred_hidden
        .lock()
        .insert(row.id.clone());
    assert!(offer().is_none());
    assert!(old.claim(&host, Instant::now()).is_err());
    host.inner.lock().deferred_hidden.lock().remove(&row.id);
    let ready = offer().unwrap().claim(&host, Instant::now()).unwrap();
    let old = offer().unwrap();
    set_mask(&host, true);
    assert!(offer().is_none());
    assert!(MacMenuUrl::prepare(&host, &row.id, false, true, &ticket, sensitive).is_some());
    favorite.name = "private-field".into();
    host.store().lock().save_favor(&favorite).unwrap();
    assert!(MacMenuUrl::prepare(&host, &favorite.id, true, true, &ticket, sensitive).is_none());
    set_mask(&host, false);
    assert!(ready
        .dispatch(&host, |_| panic!("privacy epoch changed before dispatch"))
        .is_err());
    assert!(old.claim(&host, Instant::now()).is_err());
    let old = offer().unwrap();
    host.inner.lock().chrome_input_epochs[0].list += 1;
    assert!(offer().is_none());
    assert!(old.claim(&host, Instant::now()).is_err());
}

#[test]
fn macos_url_requires_an_explicit_recent_click_and_interactive_runtime() {
    let (_dir, host, row, _) = fixture();
    let ticket = menu(&host);
    let offer = || MacMenuUrl::prepare(&host, &row.id, false, false, &ticket, sensitive).unwrap();
    let mut expired = offer();
    expired.issued -= OFFER_LIFETIME;
    assert!(!expired.current(&host));
    assert!(expired.claim(&host, Instant::now()).is_err());
    let mut late = offer();
    late.issued -= CLICK_LIFETIME + Duration::from_secs(1);
    assert!(late.claim(&host, Instant::now() - CLICK_LIFETIME).is_err());
    let before = offer();
    let earlier = before.issued - Duration::from_millis(1);
    assert!(before.claim(&host, earlier).is_err());
    assert!(offer()
        .claim(&host, Instant::now() + Duration::from_secs(1))
        .is_err());
    assert!(host
        .macos_prepare_menu_url(&row.id, false, false, &ticket, sensitive)
        .is_none());
    assert!(host.macos_claim_menu_url(offer(), Instant::now()).is_err());
}
