//! Shared list handoff for history, favorites and the phrase sidebar.
//! Keep display parsing free of filesystem probes. A file click can only
//! address a real member, never a path synthesized from text or a summary.
use super::links::InlineLink;
use cliphost_core::macos_link::MacListAddress;

pub(super) fn display_address(text: &str, link: &InlineLink) -> Option<MacListAddress> {
    MacListAddress::from_display(text, link, |value| {
        // Only the shared URL parser reaches this predicate. Supply the
        // implicit scheme for bare domains so the random-text heuristic sees
        // a URL. Labeled credentials and embedded tokens are still checked.
        if value.contains("://") {
            crate::sensitive_text::contains_sensitive_text(value)
        } else {
            crate::sensitive_text::contains_sensitive_text(&format!("https://{value}"))
        }
    })
}

pub(crate) fn valid_path(path: &str) -> bool {
    cliphost_core::macos_file_preview::can_reveal_member(path.trim_end_matches('/'))
}

fn member(paths: &[String], path: &str) -> bool {
    valid_path(path) && paths.iter().filter(|raw| raw.as_str() == path).count() == 1
}

#[cfg(target_os = "macos")]
pub(crate) use native::start;

#[cfg(target_os = "macos")]
mod native {
    use super::super::{ContentOpenRequest, OpenTarget};
    use super::member;
    use cliphost_core::{
        host::{MacListItem, NativeClipboardActionRequest},
        i18n::tr,
        HostState,
    };
    use gpui::Context;
    use std::{sync::Arc, time::Instant};

    type Dispatch = Box<dyn FnOnce() -> Result<(), String> + Send>;

    fn changed() -> String {
        tr(
            "内容或窗口已变化，请重新选择。",
            "The content or window changed. Select it again.",
        )
        .into()
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare(
        host: Arc<HostState>,
        ticket: NativeClipboardActionRequest,
        item: MacListItem,
        revision: Option<String>,
        request: ContentOpenRequest,
        epoch: u64,
        clicked: Instant,
    ) -> Result<Option<Dispatch>, String> {
        let (id, favorite, time, paths) = match &item {
            MacListItem::History(row) => (&row.id, false, row.create_time, &row.file_paths),
            MacListItem::Favorite(row) => (&row.id, true, row.update_time, &row.file_paths),
        };
        if *id != request.item_id {
            return Err(changed());
        }
        match (request.target, request.address) {
            (OpenTarget::Http(url), Some(address)) if address.address() == url => {
                let open = item.prepare_open(host, address, epoch, ticket, clicked)?;
                Ok(Some(Box::new(open)))
            }
            (OpenTarget::ShellPath(path), None) if member(paths, &path) => {
                host.macos_open_inline_file(
                    id,
                    favorite,
                    &path,
                    time,
                    revision.as_deref(),
                    epoch,
                    &ticket,
                    clicked,
                )?;
                Ok(None)
            }
            _ => Err(changed()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start<V: 'static>(
        cx: &mut Context<V>,
        host: Arc<HostState>,
        ticket: NativeClipboardActionRequest,
        item: MacListItem,
        revision: Option<String>,
        request: ContentOpenRequest,
        current: impl Fn(&V, &str) -> bool + 'static,
        report: impl FnOnce(&mut V, String) + 'static,
    ) {
        let clicked = Instant::now();
        let Some(epoch) = host
            .macos_finder_epoch()
            .filter(|_| ContentOpenRequest::unmasked(cx))
        else {
            let owner = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = owner.update(cx, |view, cx| {
                    if current(view, &request.item_id) {
                        report(
                            view,
                            tr(
                                "隐私遮挡开启时不能直接打开文件或网址。",
                                "Direct opening is unavailable while privacy masking is on.",
                            )
                            .into(),
                        );
                        cx.notify();
                    }
                });
            });
            return;
        };
        let id = request.item_id.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(
                    async move { prepare(host, ticket, item, revision, request, epoch, clicked) },
                )
                .await;
            if !this
                .update(cx, |view, cx| {
                    current(view, &id) && ContentOpenRequest::unmasked(cx)
                })
                .unwrap_or(false)
            {
                return;
            }
            // Dispatch the browser on the main thread, outside a GPUI view borrow.
            let result = result.and_then(|open| open.map_or(Ok(()), |open| open()));
            if let Err(error) = result {
                let _ = this.update(cx, |view, cx| {
                    if current(view, &id) {
                        report(view, error);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_content::links::collect_inline_links;

    #[test]
    fn macos_inline_open_preserves_each_address_and_skips_shell_text() {
        let text = r"中文 https://one.invalid/，另见 example.com/docs 和 C:\files\notes.txt";
        let links: Vec<_> = collect_inline_links(text)
            .iter()
            .filter_map(|link| display_address(text, link))
            .map(|addr| addr.address().to_owned())
            .collect();
        assert_eq!(links, ["https://one.invalid/", "https://example.com/docs"]);
        for text in [
            "https://example.invalid/?access_token=hidden",
            "example.com/docs?access_token=hidden",
            "example.com/docs?client_secret=hidden",
            "example.com/docs/secret=hidden",
            "example.com/docs...",
        ] {
            assert!(display_address(text, &collect_inline_links(text)[0]).is_none(), "{text}");
        }
    }

    #[test]
    fn macos_inline_open_requires_a_single_original_file_member() {
        let dir = "/Users/test/工作/";
        let file = "/Users/test/工作/a,b.png";
        let paths = [dir.to_string(), file.to_string()];
        assert!(member(&paths, dir));
        assert!(member(&paths, file));
        assert!(!member(&paths, file.trim_end_matches(",b.png")));
        assert!(!member(&[], file));
        assert!(!member(&[file.into(), file.into()], file));
        assert!(!valid_path("file:///tmp/test.pdf"));
        assert!(!valid_path(r"C:\folder\test.pdf"));
    }
}
