//! Right-click URL actions share the history/favorite lease. Only an ASCII
//! site label goes to AppKit while a menu is open. The original row is
//! checked on a worker before the final handoff to the system browser.
use cliphost_core::i18n::tr;
use std::time::{Duration, Instant};

pub(crate) fn eligible(kind: &str, folder: bool, count: usize, length: Option<i32>) -> bool {
    !folder
        && count == 1
        && matches!(kind, "Text" | "Link" | "TextClipItem" | "LinkClipItem")
        && length.is_none_or(|n| (0..=2048).contains(&n))
}

fn expired() -> String {
    tr(
        "网址或窗口已变化，请重新选择。",
        "The link or window changed. Select it again.",
    )
    .into()
}

pub(crate) struct Ready<T> {
    link: T,
    clicked: Instant,
    masked: bool,
}

impl<T> Ready<T> {
    // Consume the validated target even if the system declines the handoff.
    fn dispatch(
        self,
        masked: bool,
        now: Instant,
        open: impl FnOnce(T) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.masked != masked
            || !now
                .checked_duration_since(self.clicked)
                .is_some_and(|elapsed| elapsed < Duration::from_secs(5))
        {
            return Err(expired());
        }
        open(self.link)
    }
}

#[cfg(all(target_os = "macos", feature = "fusion"))]
pub(crate) use native::{claim, masked, open, prepare};

#[cfg(all(target_os = "macos", feature = "fusion"))]
mod native {
    use super::*;
    use cliphost_core::{
        host::{MacHoverLink, MacMenuUrl, NativeClipboardActionRequest},
        HostState,
    };
    use gpui::{App, AsyncApp};
    use std::sync::Arc;

    pub(crate) fn masked(cx: &App) -> bool {
        cx.try_global::<gpui::TextPaintMask>().is_some()
    }

    pub(crate) async fn prepare(
        host: &Arc<HostState>,
        id: &str,
        favorite: bool,
        mask: bool,
        request: &NativeClipboardActionRequest,
        cx: &AsyncApp,
    ) -> Option<MacMenuUrl> {
        let (worker, id, request) = (host.clone(), id.to_owned(), request.clone());
        let link = cx
            .background_executor()
            .spawn(async move {
                worker.macos_prepare_menu_url(
                    &id,
                    favorite,
                    mask,
                    &request,
                    crate::sensitive_text::contains_sensitive_text,
                )
            })
            .await?;
        (link.current(host) && cx.update(|cx| masked(cx) == mask).unwrap_or(false)).then_some(link)
    }

    pub(crate) async fn claim(
        host: &Arc<HostState>,
        offer: Option<MacMenuUrl>,
        mask: bool,
        clicked: Instant,
        cx: &AsyncApp,
    ) -> Result<Ready<MacHoverLink>, String> {
        let link = offer.ok_or_else(expired)?;
        if !link.current(host) || !cx.update(|cx| masked(cx) == mask).unwrap_or(false) {
            return Err(expired());
        }
        let worker = host.clone();
        let link = cx
            .background_executor()
            .spawn(async move { worker.macos_claim_menu_url(link, clicked) })
            .await?;
        Ok(Ready {
            link,
            clicked,
            masked: mask,
        })
    }

    /// Only called after the caller released its own lease and rechecked the
    /// selection, window ticket and generation. No clipboard access is needed.
    pub(crate) fn open(
        host: &HostState,
        ready: Option<Result<Ready<MacHoverLink>, String>>,
        cx: &App,
    ) -> Result<(), String> {
        ready
            .ok_or_else(expired)??
            .dispatch(masked(cx), Instant::now(), |link| link.open(host))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_url_menu_requires_a_single_plain_text_or_link_row() {
        for kind in ["Text", "Link", "TextClipItem", "LinkClipItem"] {
            assert!(eligible(kind, false, 1, Some(2048)));
            assert!(eligible(kind, false, 1, None));
            assert!(!eligible(kind, false, 1, Some(2049)));
            assert!(!eligible(kind, true, 1, None));
            assert!(!eligible(kind, false, 2, None));
        }
        for kind in [
            "Html",
            "HtmlClipItem",
            "QQRichText",
            "File",
            "Image",
            "ActionClipItem",
            "Directory",
        ] {
            assert!(!eligible(kind, false, 1, None));
        }
    }

    #[test]
    fn macos_url_menu_stale_clicks_and_mask_changes_never_call_the_opener() {
        let clicked = Instant::now();
        let address = "https://example.invalid:8443/path?a=2";
        let ready = || Ready {
            link: address,
            clicked,
            masked: true,
        };
        let mut seen = Vec::new();
        let mut mock = |arg: &str| {
            seen.push(arg.to_owned());
            Ok(())
        };
        assert!(ready().dispatch(false, clicked, &mut mock).is_err());
        assert!(ready()
            .dispatch(true, clicked + Duration::from_secs(5), &mut mock)
            .is_err());
        assert!(ready()
            .dispatch(true, clicked - Duration::from_millis(1), &mut mock)
            .is_err());
        ready()
            .dispatch(true, clicked + Duration::from_millis(42), &mut mock)
            .unwrap();
        assert_eq!(seen, [address]);
    }
}
