//! The favorites page and detached panel collect explicit links in the same
//! local editor. This path never asks the browser for the current page.
use cliphost_core::{i18n::tr, HostState};
use serde_json::{json, Value};

#[cfg(target_os = "macos")]
pub(crate) fn configure(
    title: &gpui::Entity<crate::input::SearchInput>,
    body: &gpui::Entity<crate::multiline::MultilineInput>,
    link: bool,
    font_size: f32,
    cx: &mut gpui::App,
) {
    title.update(cx, |input, cx| {
        input.set_placeholder(
            if link {
                tr("标题（选填）", "Title (optional)")
            } else {
                tr("名称", "Name")
            },
            cx,
        );
    });
    // Wrap long addresses, but submit a complete link with Return. These
    // entities are reused for ordinary text and rename dialogs.
    body.update(cx, |input, cx| {
        input.set_placeholder(if link { "https://…" } else { "" }, cx);
        input.set_metrics(if link { 68. } else { 160. }, font_size, 8., cx);
        input.set_submit_on_enter(link, cx);
    });
}

// These two fields reuse the multiline text editor. Only a URL dialog
// treats Tab and Shift-Tab as focus traversal rather than literal text.
fn field_tab(key: &str, modifiers: &gpui::Modifiers) -> bool {
    key == "tab" && modifiers.number_of_modifiers() == u8::from(modifiers.shift)
}

#[cfg(target_os = "macos")]
pub(crate) fn fields(
    card: gpui::Div,
    title: &gpui::Entity<crate::input::SearchInput>,
    body: &gpui::Entity<crate::multiline::MultilineInput>,
    busy: bool,
) -> gpui::Div {
    use gpui::{InteractiveElement, ParentElement};
    let title = title.clone();
    let body = body.clone();
    card.child(body.clone())
        .child(title.clone())
        .capture_key_down(move |event, window, cx| {
            if !field_tab(&event.keystroke.key, &event.keystroke.modifiers) {
                return;
            }
            let address = body.read(cx).focus_handle();
            let name = title.read(cx).focus_handle();
            let next = if address.is_focused(window) {
                name
            } else if name.is_focused(window) {
                address
            } else {
                return;
            };
            window.prevent_default();
            cx.stop_propagation();
            if !busy
                && !event.is_held
                && window.is_window_active()
                && !body.read(cx).is_composing()
                && !title.read(cx).is_composing()
            {
                next.focus(window);
            }
        })
}

pub(crate) fn save(
    host: &HostState,
    parent: Option<&str>,
    title: &str,
    address: &str,
) -> Result<Value, String> {
    // None is the unfiled collection. A missing ID for a named destination
    // must never turn into an unfiled save.
    if parent.is_some_and(|id| id.trim().is_empty()) {
        return Err(tr("请重新选择收藏夹。", "Select the favorites folder again.").into());
    }
    let url = address.trim();
    // An empty URL in favor_add_link would trigger browser discovery.
    // Validate with the same policy as Open URL, but keep the spelling the
    // user entered so later copies preserve Unicode paths and query strings.
    if cliphost_core::macos_link::validated_url(url).is_none() {
        return Err(tr(
            "请输入完整的 HTTP 或 HTTPS 网址，不要包含账号密码或令牌。",
            "Enter a complete HTTP or HTTPS URL without credentials or tokens.",
        )
        .into());
    }
    let title = title.trim();
    if title.chars().any(|ch| {
        ch.is_control() || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    }) {
        return Err(tr(
            "标题不能包含控制字符。",
            "Remove control characters from the title.",
        )
        .into());
    }
    host.favor_add_link(&json!({"parentId":parent, "url":url, "title":title}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_favorite_link_tab_only_cycles_fields_without_command_modifiers() {
        use gpui::Modifiers;
        assert!(field_tab("tab", &Modifiers::default()));
        assert!(field_tab(
            "tab",
            &Modifiers {
                shift: true,
                ..Modifiers::default()
            }
        ));
        assert!(!field_tab("tab", &Modifiers::command()));
        assert!(!field_tab(
            "tab",
            &Modifiers {
                alt: true,
                shift: true,
                ..Modifiers::default()
            }
        ));
        assert!(!field_tab("enter", &Modifiers::default()));
    }

    fn fixture() -> (tempfile::TempDir, HostState, cliphost_core::AppStore) {
        cliphost_core::force_headless(true);
        let dir = tempfile::tempdir().unwrap();
        let paths = cliphost_core::AppPaths::from_data_root(dir.path().join("link-favorites"));
        let host = HostState::open(paths.clone(), 28965).unwrap();
        let store = cliphost_core::AppStore::open(&paths.db).unwrap();
        (dir, host, store)
    }

    #[test]
    fn macos_favorite_link_saves_named_and_unfiled_urls_without_history_or_icons() {
        let (_dir, host, store) = fixture();
        let folder = host.favor_folder_create(&json!({"title":"资料"})).unwrap();
        let parent = folder["id"].as_str().unwrap();
        let url = "https://example.invalid/中文?a=1&b=2#书签";
        let saved = save(&host, Some(parent), "  参考 📖  ", url).unwrap();
        assert_eq!(saved["kind"], "LinkClipItem");
        let row = store.get_favor(saved["id"].as_str().unwrap()).unwrap();
        assert_eq!(row.parent_id.as_deref(), Some(parent));
        assert_eq!(row.name, "参考 📖");
        assert_eq!(row.body_text.as_deref(), Some(url));
        assert!(row.icon.is_empty());
        assert!(store.get_favor(parent).unwrap().children.contains(&row.id));
        let unfiled = save(&host, None, "", " http://example.invalid ").unwrap();
        let row = store.get_favor(unfiled["id"].as_str().unwrap()).unwrap();
        assert!(row.parent_id.is_none());
        assert_eq!(row.name, "http://example.invalid");
        assert!(store.list_clips().unwrap().is_empty());
    }

    #[test]
    fn macos_favorite_link_rejects_external_commands_credentials_and_missing_targets() {
        let (_dir, host, store) = fixture();
        for raw in [
            "",
            " ",
            "not a link",
            "file:///etc/hosts",
            "javascript:alert(1)",
            "quicker://run",
            "https://user:pass@example.invalid/",
            "https://example.invalid/?access_token=secret",
            "https://example.invalid/\nhttps://second.invalid/",
            "https://example.invalid/%0d%0a",
        ] {
            let error = save(&host, None, "", raw).unwrap_err();
            assert!(error.contains("HTTP"), "unexpected error: {error}");
        }
        let url = "https://example.invalid";
        assert!(save(&host, None, "invisible\u{202e}text", url).is_err());
        assert!(save(&host, Some(""), "", url).is_err());
        assert!(save(&host, Some("missing"), "", url).is_err());
        assert!(store.list_favors().unwrap().is_empty());
        assert!(store.list_clips().unwrap().is_empty());
    }
}
