//! Open pages use the bookmark source but do not need permission to read bookmarks.
//! Read only normal, non-private windows. Never retry against a different source.
mod current;

use super::{BookmarkError, OmniTriggerBookmarks};
use crate::browser::BrowserTab;

#[cfg(any(windows, test))]
use crate::bookmarks::{selected_profile, valid_profile_id, BookmarkConnection};
#[cfg(any(windows, test))]
use serde_json::Value;
#[cfg(any(windows, test))]
use std::collections::HashSet;

#[cfg(test)]
mod tests;
#[cfg(windows)]
mod transport;

#[cfg(any(windows, test))]
const PERMISSION: BookmarkError =
    BookmarkError::Setup("请更新 Reflex Browser，并允许扩展读取标签页。");
#[cfg(any(windows, test))]
const CHANGED: BookmarkError = BookmarkError::Status("浏览器连接或页面列表已变化，请重新打开。");
#[cfg(any(windows, test))]
const TOO_MANY: BookmarkError =
    BookmarkError::Status("打开的窗口或标签页太多，请关闭一部分后重试。");

#[cfg(any(windows, test))]
#[derive(Debug, PartialEq, Eq)]
struct Source {
    profile: String,
    session: String,
}

#[cfg(any(windows, test))]
fn source(configured: &str, response: Value) -> Result<Source, BookmarkError> {
    source_with_methods(configured, response, &["windows.getAll", "tabs.query"])
}

#[cfg(any(windows, test))]
fn source_with_methods(
    configured: &str,
    response: Value,
    required: &[&str],
) -> Result<Source, BookmarkError> {
    let rows = response.as_array().ok_or(CHANGED)?;
    let mut seen = HashSet::new();
    let profiles: Vec<BookmarkConnection> = rows
        .iter()
        .map(|row| {
            let id = row["browser_instance_id"]
                .as_str()
                .filter(|s| valid_profile_id(s))
                .ok_or(CHANGED)?;
            if !seen.insert(id) {
                return Err(CHANGED);
            }
            Ok(BookmarkConnection {
                browser_instance_id: id.into(),
                name: String::new(),
            })
        })
        .collect::<Result<_, _>>()?;
    let index = selected_profile(configured, &profiles)?;
    let row = &rows[index];
    let methods = row["capabilities"]["methods"]
        .as_array()
        .ok_or(PERMISSION)?;
    if !required.iter().all(|m| methods.iter().any(|v| v == *m)) {
        return Err(PERMISSION);
    }
    let session = row["session_id"]
        .as_str()
        .filter(|s| valid_profile_id(s))
        .ok_or(CHANGED)?;
    Ok(Source {
        profile: profiles[index].browser_instance_id.clone(),
        session: session.into(),
    })
}

#[cfg(any(windows, test))]
fn normal_windows(response: &Value) -> Result<Vec<i64>, BookmarkError> {
    let mut ids = Vec::new();
    for row in response.as_array().ok_or(CHANGED)? {
        if row["type"] != "normal" || row["incognito"] != false {
            continue;
        }
        let id = row["id"].as_i64().filter(|id| *id > 0).ok_or(CHANGED)?;
        if ids.contains(&id) {
            return Err(CHANGED);
        }
        if ids.len() == 128 {
            return Err(TOO_MANY);
        }
        ids.push(id);
    }
    Ok(ids)
}

#[cfg(any(windows, test))]
fn unsafe_text(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

#[cfg(any(windows, test))]
fn web_address(raw: &str) -> bool {
    if raw.encode_utf16().count() > 8192
        || raw.contains('\\')
        || raw.chars().any(|c| c.is_whitespace() || unsafe_text(c))
    {
        return false;
    }
    let Some((scheme, rest)) = raw.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        && !authority.is_empty()
        && !authority.contains('@')
        && url::Url::parse(raw)
            .is_ok_and(|u| u.has_host() && u.username().is_empty() && u.password().is_none())
}

#[cfg(any(windows, test))]
#[derive(Default)]
struct Pages {
    tabs: Vec<BrowserTab>,
    seen: HashSet<i64>,
    missing_urls: bool,
}

#[cfg(any(windows, test))]
impl Pages {
    fn append(&mut self, window: i64, response: &Value) -> Result<(), BookmarkError> {
        for row in response.as_array().ok_or(CHANGED)? {
            if row["incognito"] != false || !row["pendingUrl"].is_null() {
                continue;
            }
            if row["windowId"].as_i64() != Some(window) {
                return Err(CHANGED);
            }
            let id = row["id"].as_i64().filter(|id| *id > 0).ok_or(CHANGED)?;
            if !self.seen.insert(id) {
                return Err(CHANGED);
            }
            if self.seen.len() > 4096 {
                return Err(TOO_MANY);
            }
            let Some(address) = row["url"].as_str() else {
                self.missing_urls = true;
                continue;
            };
            if !web_address(address) {
                continue;
            }
            let title = row["title"]
                .as_str()
                .map(str::trim)
                .filter(|s| {
                    !s.is_empty() && s.encode_utf16().count() <= 512 && !s.chars().any(unsafe_text)
                })
                .unwrap_or(address);
            // Do not load or save arbitrary remote favicon URLs from a tab.
            self.tabs.push(BrowserTab {
                title: title.to_owned(),
                url: address.to_owned(),
                icon: String::new(),
            });
        }
        Ok(())
    }

    fn finish(self) -> Result<Vec<BrowserTab>, BookmarkError> {
        if self.tabs.is_empty() && self.missing_urls {
            Err(PERMISSION)
        } else {
            Ok(self.tabs)
        }
    }
}

impl OmniTriggerBookmarks {
    #[cfg(windows)]
    pub(crate) fn open_tabs(&self, configured: &str) -> Result<Vec<BrowserTab>, BookmarkError> {
        use std::time::Duration;
        let pipe = self.pipe.as_deref().map_err(|err| *err)?;
        self.with_client(None, async move |mut client| {
            tokio::time::timeout(Duration::from_secs(8), async {
                let selected = source(configured, client.profiles().await.map_err(|_| CHANGED)?)?;
                let mut pages = transport::TabReader::connect(pipe, &selected).await?;
                let mut result = Pages::default();
                let windows = pages.windows().await?;
                for window in normal_windows(&windows)? {
                    result.append(window, &pages.tabs(window).await?)?;
                }
                if source(configured, client.profiles().await.map_err(|_| CHANGED)?)? != selected {
                    return Err(CHANGED);
                }
                result.finish()
            })
            .await
            .unwrap_or(Err(BookmarkError::Status("读取浏览器标签页超时，请重试。")))
        })?
    }

    #[cfg(not(windows))]
    pub(crate) fn open_tabs(&self, _: &str) -> Result<Vec<BrowserTab>, BookmarkError> {
        Err(BookmarkError::Status(
            "从打开的页面添加目前仅支持 Windows。",
        ))
    }
}
