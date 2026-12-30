//! Bookmark and open-page requests over the shared Reflex Browser broker.

mod tabs;

use crate::bookmarks::{BookmarkConnection, BookmarkError, BookmarkNode, BookmarkProvider};
#[cfg(windows)]
use omnitrigger_browser::client::BrowserClient;

#[cfg(windows)]
const CONNECTOR_OFFLINE: BookmarkError = BookmarkError::ConnectorOffline;
#[cfg(not(windows))]
const CONNECTOR_OFFLINE: BookmarkError =
    BookmarkError::Status("浏览器书签连接器目前仅支持 Windows。");

pub(crate) struct OmniTriggerBookmarks {
    #[cfg(windows)]
    pipe: Result<String, BookmarkError>,
    #[cfg(windows)]
    connector: Option<std::sync::Arc<crate::browser_connector::Connector>>,
}

impl OmniTriggerBookmarks {
    pub(crate) fn discover(
        #[cfg(windows)] connector: Option<std::sync::Arc<crate::browser_connector::Connector>>,
    ) -> Self {
        Self {
            #[cfg(windows)]
            connector,
            #[cfg(windows)]
            pipe: if cfg!(test) {
                Err(CONNECTOR_OFFLINE)
            } else {
                resolve_pipe()
            },
        }
    }

    #[cfg(all(test, windows))]
    pub(crate) fn at_pipe(pipe: String) -> Self {
        Self {
            pipe: Ok(pipe),
            connector: None,
        }
    }

    #[cfg(windows)]
    fn with_client<T: Send>(
        &self,
        profile: Option<String>,
        work: impl AsyncFnOnce(BrowserClient) -> T + Send,
    ) -> Result<T, BookmarkError> {
        self.with_client_deadline(profile, None, work)
    }

    #[cfg(windows)]
    fn with_client_deadline<T: Send>(
        &self,
        profile: Option<String>,
        deadline: Option<std::time::Instant>,
        work: impl AsyncFnOnce(BrowserClient) -> T + Send,
    ) -> Result<T, BookmarkError> {
        use std::time::Duration;

        let pipe = self.pipe.as_deref().map_err(|error| *error)?;
        // Host menu APIs are synchronous and may be called from a Tokio runtime.
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .name("cliphost-bookmarks".into())
                .spawn_scoped(scope, move || {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(|_| CONNECTOR_OFFLINE)?;
                    let request = async {
                        let client = match tokio::time::timeout(
                            Duration::from_secs(4),
                            BrowserClient::connect(pipe, profile.clone()),
                        )
                        .await
                        {
                            Ok(Ok(client)) => client,
                            _ => {
                                let connector = self.connector.as_ref().ok_or(CONNECTOR_OFFLINE)?;
                                connector.connect_registered(pipe, profile).await?
                            }
                        };
                        Ok(work(client).await)
                    };
                    runtime.block_on(async {
                        if let Some(end) = deadline {
                            tokio::time::timeout_at(end.into(), request)
                                .await
                                .map_err(|_| BookmarkError::Status("读取当前网页超时，请重试。"))?
                        } else {
                            request.await
                        }
                    })
                })
                .map_err(|_| CONNECTOR_OFFLINE)?
                .join()
                .map_err(|_| CONNECTOR_OFFLINE)?
        })
    }

    #[cfg(windows)]
    fn request(
        &self,
        call: Option<(&str, &str, serde_json::Value, u64)>,
    ) -> Result<serde_json::Value, BookmarkError> {
        let profile = call
            .as_ref()
            .map(|(profile, _, _, _)| (*profile).to_owned());
        self.with_client(profile, async move |mut client| {
            if let Some((_, method, args, timeout)) = call {
                client.call(method, args, timeout).await
            } else {
                client.profiles().await
            }
        })?
        .map_err(|error| match error.code.as_str() {
            "not_connected" => crate::bookmarks::PROFILE_OFFLINE,
            "permission_required" | "api_unavailable" => {
                BookmarkError::Setup("请在浏览器中检查 Reflex Browser 的书签权限。")
            }
            _ => BookmarkError::Status("Reflex Browser 请求失败，请检查连接后重试。"),
        })
    }

    #[cfg(windows)]
    pub(crate) fn remove_bookmark(
        &self,
        target: crate::bookmarks::DeleteTarget<'_>,
        claim: impl FnOnce() -> Result<(), String> + Send,
    ) -> Result<(), String> {
        use serde_json::json;
        // No default-profile fallback, even when exactly one other browser is online.
        self.with_client(Some(target.profile.to_owned()), async move |mut client| {
            let session = writable_session(&mut client, target.profile).await?;
            let current = client
                .call("bookmarks.get", json!([target.id]), 4000)
                .await
                .map_err(|_| "无法核对书签，未删除。请刷新书签后检查。")?;
            if !target.matches_current(&current) {
                return Err("书签已变化或受管理，未删除。请重新打开书签。".into());
            }
            if writable_session(&mut client, target.profile).await? != session {
                return Err("浏览器已重新连接，未删除。请重新打开书签。".into());
            }
            // Only consume the confirmation after all read-only checks. Never
            // replay a dispatched removal, even on a broken pipe or timeout.
            claim()?;
            match client
                .call_value("bookmarks.remove", json!([target.id]), 5000)
                .await
            {
                Ok(None) => Ok(()), // Chrome resolves Promise<void> to undefined.
                Err(e) if e.fault.effect_state.as_deref() == Some("not_started") => {
                    Err("浏览器未执行删除，请检查连接和书签权限。".into())
                }
                _ => Err("删除结果未知，请先在浏览器中核对，避免重复操作。".into()),
            }
        })
        .map_err(|_| "浏览器连接不可用，请重新打开书签。")?
    }

    #[cfg(windows)]
    pub(crate) fn favicons(
        &self,
        profile: &str,
        ids: &[String],
    ) -> std::collections::HashMap<String, Vec<u8>> {
        use base64::{engine::general_purpose::STANDARD, Engine};

        let Some(result) = self
            .request(Some((
                profile,
                "bookmarks.getFavicons",
                serde_json::json!([ids]),
                2_000,
            )))
            .ok()
        else {
            return Default::default();
        };
        ids.iter()
            .filter_map(|id| {
                let encoded = result[id].as_str()?;
                if encoded.len() > 10_924 {
                    return None;
                }
                let bytes = STANDARD.decode(encoded).ok()?;
                // Only the small PNG format returned by Chromium is accepted.
                (bytes.len() <= 8192
                    && bytes.starts_with(b"\x89PNG\r\n\x1a\n")
                    && bytes.get(12..16) == Some(b"IHDR")
                    && bytes.get(16..24) == Some(&[0, 0, 0, 32, 0, 0, 0, 32]))
                .then(|| (id.clone(), bytes))
            })
            .collect()
    }
}

/// A browser can reconnect with the same persistent profile ID but a new
/// session while the user is confirming or the bookmark is being checked.
#[cfg(windows)]
async fn writable_session(
    client: &mut BrowserClient,
    profile: &str,
) -> Result<String, &'static str> {
    let profiles = client
        .profiles()
        .await
        .map_err(|_| "无法检查浏览器连接，未删除书签。")?;
    let source = profiles
        .as_array()
        .and_then(|items| {
            items
                .iter()
                .find(|entry| entry["browser_instance_id"] == profile)
        })
        .ok_or("原浏览器配置已离线，未删除书签。")?;
    let supported = source["capabilities"]["methods"]
        .as_array()
        .is_some_and(|methods| {
            methods.iter().any(|v| v == "bookmarks.get")
                && methods.iter().any(|v| v == "bookmarks.remove")
        });
    if !supported {
        return Err("浏览器扩展不支持删除，请检查扩展版本和书签权限。");
    }
    source["session_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .ok_or("浏览器连接已变化，未删除书签。")
}

impl BookmarkProvider for OmniTriggerBookmarks {
    fn connections(&self) -> Result<Vec<BookmarkConnection>, BookmarkError> {
        #[cfg(windows)]
        {
            let mut profiles: Vec<BookmarkConnection> = serde_json::from_value(self.request(None)?)
                .map_err(|_| BookmarkError::Status("无法识别 Reflex Browser 返回的浏览器配置。"))?;
            profiles
                .retain(|profile| crate::bookmarks::valid_profile_id(&profile.browser_instance_id));
            profiles.sort_by(|a, b| {
                a.name
                    .cmp(&b.name)
                    .then_with(|| a.browser_instance_id.cmp(&b.browser_instance_id))
            });
            Ok(profiles)
        }
        #[cfg(not(windows))]
        Err(CONNECTOR_OFFLINE)
    }

    fn tree(&self, _profile_id: &str) -> Result<BookmarkNode, BookmarkError> {
        #[cfg(windows)]
        {
            let result = self.request(Some((
                _profile_id,
                "bookmarks.getTree",
                serde_json::json!([]),
                10_000,
            )))?;
            crate::bookmarks::parse_extension_tree(&result, Some(_profile_id))
                .ok_or(BookmarkError::Status("Reflex Browser 未返回有效的书签树。"))
        }
        #[cfg(not(windows))]
        Err(CONNECTOR_OFFLINE)
    }
}

#[cfg(windows)]
fn resolve_pipe() -> Result<String, BookmarkError> {
    use std::{fs::File, io::Read};

    const INVALID_CONFIG: BookmarkError =
        BookmarkError::Setup("Reflex Browser 连接配置无效，请检查连接器安装。");
    let pipe = if let Ok(pipe) = std::env::var("OMNITRIGGER_BROWSER_PIPE") {
        pipe
    } else {
        let path = omnitrigger_browser::config_path();
        match path.symlink_metadata() {
            Ok(_) if local_path(&path) && path.is_file() => {
                let mut bytes = Vec::new();
                File::open(&path)
                    .and_then(|file| file.take(65_537).read_to_end(&mut bytes))
                    .map_err(|_| INVALID_CONFIG)?;
                if bytes.len() > 65_536 {
                    return Err(INVALID_CONFIG);
                }
                let config: serde_json::Value =
                    serde_json::from_slice(&bytes).map_err(|_| INVALID_CONFIG)?;
                config["pipe"].as_str().ok_or(INVALID_CONFIG)?.to_owned()
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                omnitrigger_browser::platform::default_pipe().map_err(|_| INVALID_CONFIG)?
            }
            _ => return Err(INVALID_CONFIG),
        }
    };
    let name = pipe.strip_prefix(r"\\.\pipe\").ok_or(INVALID_CONFIG)?;
    if name.is_empty() || pipe.len() > 256 || name.contains(['\0', '\\', '/']) {
        return Err(INVALID_CONFIG);
    }
    Ok(pipe)
}

#[cfg(windows)]
fn local_path(path: &std::path::Path) -> bool {
    for ancestor in path.ancestors() {
        let Ok(meta) = std::fs::symlink_metadata(ancestor) else {
            return false;
        };
        if meta.file_type().is_symlink() {
            return false;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & (0x400 | 0x1000 | 0x40000 | 0x400000) != 0 {
                return false;
            }
        }
    }
    true
}
