//! Only read the active page in the selected browser session. Never use the
//! last-focused window or another profile as a substitute for a lost target.
#[cfg(any(windows, test))]
use super::{source_with_methods, unsafe_text, web_address, Source, PERMISSION};
use super::{BookmarkError, BrowserTab, OmniTriggerBookmarks};
#[cfg(any(windows, test))]
use serde_json::Value;

#[cfg(test)]
mod tests;

#[cfg(any(windows, test))]
const WINDOW: BookmarkError =
    BookmarkError::Status("请保持原浏览器普通窗口在前台，不支持隐私窗口。");
#[cfg(any(windows, test))]
const PAGE: BookmarkError = BookmarkError::Status("无法确认当前网页，请等待网页加载完成后重试。");
#[cfg(any(windows, test))]
const CHANGED: BookmarkError = BookmarkError::Status("浏览器连接或当前网页已变化，请重试。");

#[cfg(any(windows, test))]
fn current_source(configured: &str, profiles: Value) -> Result<Source, BookmarkError> {
    source_with_methods(
        configured,
        profiles,
        &["windows.getAll", "tabs.query", "tabs.get", "windows.get"],
    )
}

#[cfg(any(windows, test))]
fn window_id(row: &Value) -> Result<i32, BookmarkError> {
    if row["type"] != "normal"
        || row["focused"] != true
        || row["incognito"] != false
        || row["state"] == "minimized"
    {
        return Err(WINDOW);
    }
    row["id"]
        .as_i64()
        .and_then(|v| i32::try_from(v).ok())
        .filter(|&id| id > 0)
        .ok_or(WINDOW)
}

#[cfg(any(windows, test))]
fn focused_window(response: &Value) -> Result<i32, BookmarkError> {
    let rows = response.as_array().ok_or(WINDOW)?;
    let mut focused = rows.iter().filter(|row| row["focused"] == true);
    let id = window_id(focused.next().ok_or(WINDOW)?)?;
    if focused.next().is_some() || rows.iter().filter(|row| row["id"] == id).count() != 1 {
        return Err(WINDOW);
    }
    Ok(id)
}

#[cfg(any(windows, test))]
#[derive(serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct ActiveTab {
    id: i32,
    window_id: i32,
    active: bool,
    incognito: bool,
    status: String,
    pending_url: Option<String>,
    title: Option<String>,
    url: Option<String>,
}

#[cfg(any(windows, test))]
impl ActiveTab {
    fn read(window: i32, response: Value) -> Result<Self, BookmarkError> {
        let [tab]: [Self; 1] = serde_json::from_value(response).map_err(|_| PAGE)?;
        if tab.id <= 0
            || tab.window_id != window
            || !tab.active
            || tab.incognito
            || tab.status != "complete"
            || tab.pending_url.is_some()
        {
            return Err(PAGE);
        }
        if !web_address(tab.url.as_deref().ok_or(PERMISSION)?) {
            return Err(BookmarkError::Status(
                "请选择不含登录凭据的 HTTP 或 HTTPS 网页。",
            ));
        }
        Ok(tab)
    }

    fn verify(&self, response: Value) -> Result<(), BookmarkError> {
        // Compare the original strings before trimming or replacing a title.
        // Unrelated properties such as the tab index or favicon may change.
        let current: Self = serde_json::from_value(response).map_err(|_| CHANGED)?;
        if self != &current {
            return Err(CHANGED);
        }
        Ok(())
    }

    fn page(self) -> Result<BrowserTab, BookmarkError> {
        let url = self.url.ok_or(PERMISSION)?;
        let title = self
            .title
            .as_deref()
            .filter(|s| !s.chars().any(unsafe_text))
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.encode_utf16().count() <= 512)
            .unwrap_or(&url)
            .to_owned();
        Ok(BrowserTab {
            title,
            url,
            icon: String::new(),
        })
    }
}

impl OmniTriggerBookmarks {
    #[cfg(windows)]
    pub(crate) fn current_tab(&self, configured: &str) -> Result<BrowserTab, BookmarkError> {
        use std::time::{Duration, Instant};
        let pipe = self.pipe.as_deref().map_err(|err| *err)?;
        let deadline = Instant::now() + Duration::from_secs(3);
        self.with_client_deadline(None, Some(deadline), async move |mut client| {
            let selected =
                current_source(configured, client.profiles().await.map_err(|_| CHANGED)?)?;
            let mut reader = super::transport::TabReader::connect(pipe, &selected).await?;
            let window = focused_window(&reader.windows().await?)?;
            let tab = ActiveTab::read(window, reader.active_tab(window).await?)?;
            tab.verify(reader.tab(tab.id).await?)?;
            if window_id(&reader.window(window).await?)? != window {
                return Err(WINDOW);
            }
            if current_source(configured, client.profiles().await.map_err(|_| CHANGED)?)?
                != selected
            {
                return Err(CHANGED);
            }
            tab.page()
        })?
    }

    #[cfg(not(windows))]
    pub(crate) fn current_tab(&self, _: &str) -> Result<BrowserTab, BookmarkError> {
        Err(BookmarkError::Status("读取当前网页目前仅支持 Windows。"))
    }
}
