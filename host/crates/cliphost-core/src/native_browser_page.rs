//! A focused page and a user-selected page are different operations. Neither
//! reads a cached URL, selects another browser or invokes an action provider.
use super::*;
use crate::browser::{BrowserTab, UNAVAILABLE};

pub(super) const SOURCE_CHANGED: &str = "书签来源已切换，请重新选择网页。";
const PAGE_CHANGED: &str = "原浏览器窗口已变化，请重新打开页面。";

#[derive(Clone)]
pub struct FavoriteOpenPages {
    owner: std::sync::Weak<host_lock::HostLock<HostInner>>,
    source: String,
    pages: Arc<Vec<(String, String)>>,
}

impl std::fmt::Debug for FavoriteOpenPages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FavoriteOpenPages")
            .field("count", &self.pages.len())
            .finish_non_exhaustive()
    }
}

impl FavoriteOpenPages {
    pub fn pages(&self) -> &[(String, String)] {
        self.pages.as_slice()
    }
}

struct ForegroundPage {
    receiver: InputTarget,
    title: String,
    process: String,
}

impl ForegroundPage {
    fn capture(expected: i64) -> Result<Self, String> {
        let hwnd = native_paste_foreground();
        if hwnd == 0 || (expected != 0 && expected != hwnd as i64) {
            return Err(UNAVAILABLE.into());
        }
        let receiver = InputTarget::capture(hwnd).map_err(|_| UNAVAILABLE)?;
        let window = crate::window_menu::query_target(hwnd as i64);
        if !window.is_browser() || window.title.trim().is_empty() {
            return Err(UNAVAILABLE.into());
        }
        receiver.verify().map_err(|_| PAGE_CHANGED)?;
        Ok(Self {
            receiver,
            title: window.title,
            process: window.process_name,
        })
    }

    fn verify(&self) -> Result<(), String> {
        let live = crate::window_menu::query_target(self.receiver.hwnd() as i64);
        if self.title != live.title || self.process != live.process_name {
            return Err(PAGE_CHANGED.into());
        }
        self.receiver.verify().map_err(|_| PAGE_CHANGED.into())
    }
}

impl HostState {
    pub(super) fn browser_page_source(&self) -> String {
        self.inner
            .lock()
            .extras
            .menu_global
            .bookmark_browser_instance_id
            .clone()
    }

    fn check_page_access(&self) -> Result<(), String> {
        self.require_external_effects("read browser pages")?;
        #[cfg(all(windows, test))]
        if self.bookmark_test_pipe.is_some() {
            return Ok(());
        }
        // The broker may already be running for the daily profile. Isolated
        // instances must not connect to it even when they have a visible UI.
        #[cfg(windows)]
        if self.bookmark_connector.is_none() {
            return Err(UNAVAILABLE.into());
        }
        if crate::clipboard::is_headless() {
            return Err(UNAVAILABLE.into());
        }
        Ok(())
    }

    pub(super) fn current_browser_page(
        &self,
        expected: i64,
        verify: impl FnOnce() -> Result<(), String>,
    ) -> Result<BrowserTab, String> {
        self.check_page_access()?;
        let original = if crate::clipboard::is_headless() {
            // Only injected test brokers are allowed past check_page_access.
            None
        } else {
            Some(ForegroundPage::capture(expected)?)
        };
        let source = self.browser_page_source();
        let page = self
            .bookmark_provider()
            .current_tab(&source)
            .map_err(|err| err.message().to_owned())?;
        // Re-check the source and receiver after any wait for the folder or menu.
        verify()?;
        if self.browser_page_source() != source {
            return Err(SOURCE_CHANGED.into());
        }
        if let Some(original) = original {
            original.verify()?;
        }
        Ok(page)
    }

    pub(super) fn open_browser_pages(&self) -> Result<(String, Vec<BrowserTab>), String> {
        self.check_page_access()?;
        let source = self.browser_page_source();
        let tabs = self
            .bookmark_provider()
            .open_tabs(&source)
            .map_err(|err| err.message().to_owned())?;
        if self.browser_page_source() != source {
            return Err(SOURCE_CHANGED.into());
        }
        Ok((source, tabs))
    }

    /// Explicit selection from a host-owned window, where the browser need
    /// not have focus. Keep only the immutable title and address snapshot.
    pub fn favorite_open_pages(&self) -> Result<FavoriteOpenPages, String> {
        let (source, tabs) = self.open_browser_pages()?;
        let pages = tabs.into_iter().map(|tab| (tab.title, tab.url)).collect();
        Ok(FavoriteOpenPages {
            owner: Arc::downgrade(&self.inner),
            source,
            pages: Arc::new(pages),
        })
    }

    pub fn favor_add_open_page(
        &self,
        snapshot: &FavoriteOpenPages,
        index: usize,
        params: &Value,
    ) -> Result<Value, String> {
        self.check_page_access()?;
        if !snapshot.owner.ptr_eq(&Arc::downgrade(&self.inner)) {
            return Err(SOURCE_CHANGED.into());
        }
        let (title, url) = snapshot
            .pages()
            .get(index)
            .filter(|(_, url)| !url.is_empty())
            .ok_or("请选择要添加的网页。")?;
        let data = json!({"parentId": params.get("parentId"), "title": title, "url": url});
        self.add_link_at_target(&data, 0, || {
            if snapshot.source != self.browser_page_source() {
                return Err(SOURCE_CHANGED.into());
            }
            Ok(())
        })
    }
}
