//! A native menu may display a site but never receives a row's original text.
//! The worker reads the same source twice, before offering the command and
//! after its click. Only the second read can hand off a URL to the UI.
use super::*;
use std::sync::Weak;
use url::{Position, Url};

const OFFER_LIFETIME: Duration = Duration::from_secs(30);
const CLICK_LIFETIME: Duration = Duration::from_secs(5);

#[cfg(test)]
#[path = "macos_menu_url_tests.rs"]
mod tests;

fn changed() -> String {
    tr(
        "网址或菜单已变化，请重新选择。",
        "The address or menu changed. Choose the item again.",
    )
    .into()
}

/// Single use. A displayed site cannot be used to reconstruct the original
/// path, query or fragment, even if the user gave a favorite a custom title.
pub struct MacMenuUrl {
    source: Source,
    store: Weak<Mutex<AppStore>>,
    lease: u64,
    issued: Instant,
    revision: blake3::Hash,
    site: String,
    is_sensitive: fn(&str) -> bool,
}

fn read_url(
    store: &Mutex<AppStore>,
    source: &Source,
    is_sensitive: fn(&str) -> bool,
) -> Option<(String, blake3::Hash)> {
    // Never wait on SQLite with HostInner held, or invoke a UI-supplied
    // predicate while holding the database lock. A busy menu can omit Open.
    let row = {
        let db = store.try_lock_for(Duration::from_millis(250))?;
        if db.is_core_store() {
            return None;
        }
        snapshot(&db, &source.id, source.favorite)?
    };
    if is_sensitive(&row.body)
        || (row.address != row.body && is_sensitive(&row.address))
        || (source.mask && (is_sensitive(&row.title) || is_sensitive(&row.process)))
    {
        return None;
    }
    Some((row.address, row.revision))
}

impl MacMenuUrl {
    fn prepare(
        host: &HostState,
        id: &str,
        favorite: bool,
        mask: bool,
        request: &NativeClipboardActionRequest,
        is_sensitive: fn(&str) -> bool,
    ) -> Option<Self> {
        let issued = Instant::now();
        let (source, store, lease) = {
            let inner = host.inner.lock();
            let menu = inner.native_context_menu?;
            if host.keyboard_input_qa || menu.owner != "clipboard" || menu.id == 0 {
                return None;
            }
            let source = Source::capture(host, &inner, id, favorite, mask, request)?;
            (source, inner.store.clone(), menu.id)
        };
        let (address, revision) = read_url(&store, &source, is_sensitive)?;
        // validated_url returns canonical ASCII. URL positions preserve IPv6
        // brackets and omit the scheme's default port.
        let parsed = Url::parse(&address).ok()?;
        let site = parsed[Position::BeforeHost..Position::AfterPort].to_owned();
        // Keep both native menus within the same display and character limits.
        if site.is_empty()
            || site.len() > 260
            || !site
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".-_[]:".contains(&c))
        {
            return None;
        }
        let offer = Self {
            source,
            store: Arc::downgrade(&store),
            lease,
            issued,
            revision,
            site,
            is_sensitive,
        };
        offer.current(host).then_some(offer)
    }

    pub fn site(&self) -> &str {
        &self.site
    }

    /// Nonblocking presentation check for the foreground thread. The row
    /// itself is verified by claim on a worker before any external handoff.
    pub fn current(&self, host: &HostState) -> bool {
        !host.keyboard_input_qa
            && self.issued.elapsed() < OFFER_LIFETIME
            && host.inner.try_lock().is_some_and(|inner| {
                self.store.as_ptr() == Arc::as_ptr(&inner.store)
                    && inner
                        .native_context_menu
                        .is_some_and(|menu| menu.owner == "clipboard" && menu.id == self.lease)
                    && self.source.current(host, &inner)
            })
    }

    fn claim(self, host: &HostState, clicked: Instant) -> Result<MacHoverLink, String> {
        let fresh = || {
            clicked >= self.issued
                && Instant::now()
                    .checked_duration_since(clicked)
                    .is_some_and(|age| age < CLICK_LIFETIME)
                && self.current(host)
        };
        if !fresh() {
            return Err(changed());
        }
        let store = self.store.upgrade().ok_or_else(changed)?;
        let (address, revision) =
            read_url(&store, &self.source, self.is_sensitive).ok_or_else(changed)?;
        // The revision includes the raw body, kind, source metadata and
        // storage revision. Even a change to an equivalent URL retires it.
        if self.revision != revision || !fresh() {
            return Err(changed());
        }
        // Keep the source, privacy epoch and revision through the last async
        // hop. A lease can end before the main thread dispatches the click.
        Ok(MacHoverLink {
            address,
            revision,
            source: self.source,
        })
    }
}

impl HostState {
    /// Run on a worker after acquiring the clipboard menu. The caller supplies
    /// the same sensitive-text predicate used by the visible list.
    pub fn macos_prepare_menu_url(
        &self,
        id: &str,
        favorite: bool,
        mask: bool,
        request: &NativeClipboardActionRequest,
        is_sensitive: fn(&str) -> bool,
    ) -> Option<MacMenuUrl> {
        if !self.macos_link_interactive() {
            return None;
        }
        MacMenuUrl::prepare(self, id, favorite, mask, request, is_sensitive)
    }

    /// Consume only after an explicit Open click, on a worker while the menu
    /// lease is still held. Opening the browser remains a separate UI action.
    pub fn macos_claim_menu_url(
        &self,
        offer: MacMenuUrl,
        clicked: Instant,
    ) -> Result<MacHoverLink, String> {
        if !self.macos_link_interactive() {
            return Err(changed());
        }
        offer.claim(self, clicked)
    }
}
