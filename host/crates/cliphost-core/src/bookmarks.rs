//! Browser bookmark snapshots and deletion targets for the Super menu.

use serde_json::Value;
use std::sync::Arc;

/// Official download and setup instructions for the Windows connector and browser extension.
pub const INSTALL_GUIDE_URL: &str =
    "https://github.com/ceastld/omnitrigger-browser#%E4%B8%8B%E8%BD%BD%E4%B8%8E%E6%8F%92%E4%BB%B6%E5%AE%89%E8%A3%85";
pub const EXTENSION_STORE_URL: &str =
    "https://chromewebstore.google.com/detail/reflex-browser/ocebifdpabhodfndkajodapkkacfapcc";

#[derive(Debug, Clone)]
pub(crate) struct BookmarkOrigin {
    pub profile: Arc<str>,
    pub managed: bool,
}

/// Parameters come from the host's menu snapshot, never the invoke request.
/// The URL and title are guards, not alternate ways to look up a bookmark.
#[derive(Debug)]
pub(crate) struct DeleteTarget<'a> {
    pub profile: &'a str,
    pub id: &'a str,
    pub title: &'a str,
    pub url: &'a str,
}

impl<'a> DeleteTarget<'a> {
    pub fn from_payload(payload: &'a Value) -> Result<Self, &'static str> {
        const INVALID: &str = "无法确认书签来源，请重新打开书签。";
        if payload["managed"] == true {
            return Err("此书签由组织管理，无法删除。");
        }
        let profile = payload["browserInstanceId"]
            .as_str()
            .filter(|id| valid_profile_id(id))
            .ok_or(INVALID)?;
        let id = payload["id"]
            .as_str()
            .filter(|id| valid_bookmark_id(id))
            .ok_or(INVALID)?;
        let title = payload["title"].as_str().ok_or(INVALID)?;
        let url = payload["url"]
            .as_str()
            .filter(|url| !url.is_empty())
            .ok_or(INVALID)?;
        Ok(Self {
            profile,
            id,
            title,
            url,
        })
    }

    pub fn matches_current(&self, response: &Value) -> bool {
        let Some([node]) = response.as_array().map(Vec::as_slice) else {
            return false;
        };
        node["id"] == self.id
            && node["url"] == self.url
            && node["title"] == self.title
            && node["children"].is_null()
            && node["unmodifiable"].is_null()
    }
}

fn valid_bookmark_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.trim() == id && !id.chars().any(char::is_control)
}

#[derive(Debug, Clone)]
pub struct BookmarkNode {
    pub id: String,
    pub title: String,
    pub url: String,
    pub children: Vec<BookmarkNode>,
    pub(crate) origin: Option<BookmarkOrigin>,
}

impl BookmarkNode {
    pub fn is_folder(&self) -> bool {
        self.url.is_empty()
    }

    pub fn icon(&self) -> String {
        if self.is_folder() {
            "fa:Light_Folder".into()
        } else {
            "fa:Light_Bookmark".into()
        }
    }
}

/// C# `ChromeBookMarksNodeWrapper.Execute` for folders.
pub fn chrome_bookmarks_manager_url(id: &str) -> String {
    format!("chrome://bookmarks/?id={id}")
}

pub fn url_authority(url: &str) -> Option<String> {
    let rest = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("").trim();
    (!host.is_empty()).then(|| host.to_string())
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BookmarkSources {
    pub profiles: Vec<BookmarkConnection>,
    pub current: Option<usize>,
    pub error: Option<BookmarkError>,
}

/// Stable profile identity and the display name reported by the extension.
#[derive(Debug, Clone, serde::Deserialize, PartialEq, Eq)]
pub struct BookmarkConnection {
    pub browser_instance_id: String,
    pub name: String,
}

pub(crate) fn valid_profile_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.trim() == id && !id.chars().any(char::is_control)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookmarkError {
    ConnectorOffline,
    NoBrowser,
    ProfileOffline,
    ChooseProfile,
    Setup(&'static str),
    Status(&'static str),
}

impl BookmarkError {
    pub fn message(self) -> &'static str {
        match self {
            Self::ConnectorOffline => crate::i18n::tr(
                "先安装本机连接器，再在 Edge 或 Chrome 中添加扩展。已装扩展可跳过第二步。", "Install the desktop connector first, then add the extension in Edge or Chrome if needed."),
            Self::NoBrowser => crate::i18n::tr(
                "本机已就绪。请在 Edge 或 Chrome 中添加扩展。已安装请点扩展中的「重连」。", "Desktop ready. Add Reflex Browser in Edge or Chrome, or reconnect in the extension."),
            Self::ProfileOffline => crate::i18n::tr(
                "所选浏览器配置离线，请打开对应窗口或切换书签来源。", "The selected browser profile is offline. Open it or switch profiles."),
            Self::ChooseProfile => crate::i18n::tr(
                "多个浏览器已连接，请选择书签来源。", "Multiple profiles connected. Choose a bookmark source."),
            Self::Setup(message) | Self::Status(message) => message,
        }
    }

    pub fn needs_connector(self) -> bool {
        matches!(self, Self::ConnectorOffline)
    }

    pub fn waiting_for_browser(self) -> bool {
        matches!(
            self,
            Self::ConnectorOffline | Self::NoBrowser | Self::ProfileOffline
        )
    }
}

pub(crate) const PROFILE_OFFLINE: BookmarkError = BookmarkError::ProfileOffline;

pub(crate) trait BookmarkProvider {
    fn connections(&self) -> Result<Vec<BookmarkConnection>, BookmarkError>;
    fn tree(&self, profile_id: &str) -> Result<BookmarkNode, BookmarkError>;
}

pub(crate) fn selected_profile(
    profile_id: &str,
    profiles: &[BookmarkConnection],
) -> Result<usize, BookmarkError> {
    if profiles.is_empty() {
        return Err(BookmarkError::NoBrowser);
    }
    if !profile_id.is_empty() {
        return profiles
            .iter()
            .position(|profile| profile.browser_instance_id == profile_id)
            .ok_or(PROFILE_OFFLINE);
    }
    if profiles.len() == 1 {
        return Ok(0);
    }
    Err(BookmarkError::ChooseProfile)
}

pub(crate) fn extension_sources(
    provider: &dyn BookmarkProvider,
    profile_id: &str,
) -> BookmarkSources {
    match provider.connections() {
        Ok(profiles) => {
            let (current, error) = match selected_profile(profile_id, &profiles) {
                Ok(index) => (Some(index), None),
                Err(error) => (None, Some(error)),
            };
            BookmarkSources {
                profiles,
                current,
                error,
            }
        }
        Err(error) => BookmarkSources {
            error: Some(error),
            ..Default::default()
        },
    }
}

pub(crate) fn load_extension_tree(
    provider: &dyn BookmarkProvider,
    profile_id: &str,
) -> Result<BookmarkNode, BookmarkError> {
    let profiles;
    let remote_id = if profile_id.is_empty() {
        profiles = provider.connections()?;
        &profiles[selected_profile(profile_id, &profiles)?].browser_instance_id
    } else {
        profile_id
    };
    provider.tree(remote_id)
}

/// Collapse single-folder chains inside a menu folder.
pub fn flatten_single_folders(node: &mut BookmarkNode) {
    while node.children.len() == 1 && node.children[0].is_folder() {
        let only = node.children.pop().unwrap();
        node.children = only.children;
    }
    node.children
        .iter_mut()
        .filter(|child| child.is_folder())
        .for_each(flatten_single_folders);
}

/// Chrome returns an array with one root. Show the bar's contents first,
/// then the remaining roots in browser order. A root with no children is valid.
pub(crate) fn parse_extension_tree(
    value: &Value,
    profile_id: Option<&str>,
) -> Option<BookmarkNode> {
    let profile = profile_id.map(Arc::<str>::from);
    let root = value.as_array()?.first()?;
    let children = root.get("children")?.as_array()?;
    let id = root.get("id")?.as_str()?.to_string();
    let mut items = Vec::new();
    let mut remaining = Vec::new();
    for child in children {
        let Some(node) = parse_chrome_node(child, &profile) else {
            continue;
        };
        let is_bar = match child.get("folderType").and_then(Value::as_str) {
            Some(kind) => kind == "bookmarks-bar",
            // Older Chromium versions omit folderType.
            None => {
                node.id == "1"
                    || matches!(node.title.as_str(), "Bookmarks bar" | "书签栏" | "書籤列")
            }
        };
        if node.is_folder() && is_bar {
            items.extend(node.children);
        } else if !node.is_folder() || !node.children.is_empty() {
            remaining.push(node);
        }
    }
    items.extend(remaining);
    // Keep even a lone bar subfolder or Other/Mobile folder on the first level.
    for folder in items.iter_mut().filter(|node| node.is_folder()) {
        flatten_single_folders(folder);
    }
    Some(BookmarkNode {
        id,
        title: "浏览器书签".into(),
        url: String::new(),
        children: items,
        origin: None,
    })
}

fn parse_chrome_node(value: &Value, profile: &Option<Arc<str>>) -> Option<BookmarkNode> {
    let title = value
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let url = value
        .get("url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let id = value
        .get("id")
        .or_else(|| value.get("guid"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let children: Vec<BookmarkNode> = value
        .get("children")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|node| parse_chrome_node(node, profile))
                .collect()
        })
        .unwrap_or_default();
    if title.is_empty()
        && url.is_empty()
        && children.is_empty()
        && !(value.get("children").is_some_and(Value::is_array) && !id.is_empty())
    {
        return None;
    }
    // The legacy guid fallback is display-only. Only a browser-issued ID
    // within the original profile can identify a link for removal.
    let origin = profile
        .as_ref()
        .filter(|profile| {
            valid_profile_id(profile)
                && !url.is_empty()
                && value["id"].as_str().is_some_and(valid_bookmark_id)
        })
        .map(|profile| BookmarkOrigin {
            profile: profile.clone(),
            managed: !value["unmodifiable"].is_null(),
        });
    Some(BookmarkNode {
        id,
        title,
        url,
        origin,
        children,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obsolete_bookmark_sources_are_ignored_and_extension_profile_round_trips() {
        use crate::extra_settings::{apply_menu_global, MenuGlobalSettings};
        use serde_json::json;

        let mut old = serde_json::to_value(MenuGlobalSettings::default()).unwrap();
        let fields = old.as_object_mut().unwrap();
        fields.remove("BookmarkBrowserInstanceId");
        fields.insert("BookmarkBrowser".into(), json!("msedge"));
        fields.insert("BookmarkEnvironment".into(), json!("work"));
        fields.insert("BookmarkProfile".into(), json!("Profile 1"));
        fields.insert("BookmarkFilePath".into(), json!("D:/Portable/Bookmarks"));
        let mut cfg: MenuGlobalSettings = serde_json::from_value(old).unwrap();
        assert!(cfg.bookmark_browser_instance_id.is_empty());

        let profiles = [BookmarkConnection {
            browser_instance_id: "work".into(),
            name: "Work".into(),
        }];
        assert_eq!(
            selected_profile(&cfg.bookmark_browser_instance_id, &profiles),
            Ok(0)
        );
        apply_menu_global(&mut cfg, &json!({"BookmarkBrowserInstanceId":"work"}));
        let value = serde_json::to_value(cfg).unwrap();
        assert_eq!(value["BookmarkBrowserInstanceId"], "work");
        assert!(value.get("BookmarkFilePath").is_none());
    }

    #[test]
    fn bookmarks_bar_keeps_its_items_and_collapses_nested_single_folder_levels() {
        let tree = parse_extension_tree(&serde_json::json!([{
            "id":"0", "children":[{"id":"1","title":"书签栏","children":[
                {"id":"2","title":"工作","children":[{"id":"3","title":"文档","children":[
                    {"id":"4","title":"A","url":"https://a.test"},{"id":"5","title":"B","url":"https://b.test"}
                ]}]},
                {"id":"6","title":"C","url":"https://c.test"}
            ]}]
        }]), None).unwrap();
        assert_eq!(
            tree.children
                .iter()
                .map(|n| n.title.as_str())
                .collect::<Vec<_>>(),
            ["工作", "C"]
        );
        assert_eq!(
            tree.children[0]
                .children
                .iter()
                .map(|n| n.title.as_str())
                .collect::<Vec<_>>(),
            ["A", "B"]
        );
    }

    #[test]
    fn bookmarks_bar_precedes_other_roots_and_respects_folder_type() {
        let tree = parse_extension_tree(
            &serde_json::json!([{
                "id": "0", "children": [
                    {"id": "1", "folderType": "other", "children": [
                        {"id": "4", "url": "https://other.test"}
                    ]},
                    {"id": "10", "folderType": "bookmarks-bar", "children": [
                        {"id": "5", "url": "https://a.test"},
                        {"id": "6", "title": "Bookmarks bar", "children": []}
                    ]},
                    {"id": "20", "folderType": "bookmarks-bar", "children": [
                        {"id": "7", "url": "https://b.test"}
                    ]}
                ]
            }]),
            None,
        )
        .unwrap();
        let ids: Vec<_> = tree.children.iter().map(|node| node.id.as_str()).collect();
        assert_eq!(ids, ["5", "6", "7", "1"]);
        assert_eq!(tree.children[3].children[0].id, "4");
    }

    #[test]
    fn empty_bookmarks_bar_keeps_the_only_other_folder() {
        let tree = parse_extension_tree(
            &serde_json::json!([{
                "id": "0", "children": [
                    {"id": "1", "children": []},
                    {"id": "2", "title": "Other bookmarks", "children": [
                        {"id": "4", "url": "https://other.test"}
                    ]},
                    {"id": "3", "title": "Mobile bookmarks", "children": []}
                ]
            }]),
            None,
        )
        .unwrap();
        assert_eq!(tree.children.len(), 1);
        assert_eq!(tree.children[0].id, "2");
        assert_eq!(tree.children[0].children[0].id, "4");
    }

    #[test]
    fn extension_bookmark_tree_retains_empty_folders_and_browser_ids() {
        let parse = |text| parse_extension_tree(&serde_json::from_str(text).ok()?, None);
        let tree = parse(
            r#"[{"id":"0","children":[{"id":"1","children":[
            {"id":"2","guid":"not-browser-id","title":"站点","url":"https://example.test"},
            {"id":"3","title":"","children":[]}
        ]}]}]"#,
        )
        .unwrap();
        assert_eq!(tree.children[0].id, "2");
        assert_eq!(tree.children[0].url, "https://example.test");
        assert_eq!(tree.children[1].id, "3");
        assert!(tree.children[1].is_folder());
        assert!(parse(r#"[{"id":"0","children":[]}]"#)
            .unwrap()
            .children
            .is_empty());
        for invalid in [
            "null",
            "[]",
            "{}",
            r#"[{"id":"0","children":null}]"#,
            "broken",
        ] {
            assert!(parse(invalid).is_none());
        }
    }
}
