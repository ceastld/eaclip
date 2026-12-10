//! Read-only adapter for the shared OmniTrigger Browser broker.

use crate::bookmarks::{BookmarkConnection, BookmarkError, BookmarkNode, BookmarkProvider};

const CONNECTOR_OFFLINE: BookmarkError =
    BookmarkError::Setup("无法连接 OmniTrigger Browser。请安装扩展并启动本机连接器。");

pub(crate) struct OmniTriggerBookmarks {
    #[cfg(windows)]
    pipe: Result<String, BookmarkError>,
}

impl OmniTriggerBookmarks {
    pub(crate) fn discover() -> Self {
        Self {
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
        Self { pipe: Ok(pipe) }
    }

    #[cfg(windows)]
    fn request(
        &self,
        call: Option<(&str, &str, serde_json::Value, u64)>,
    ) -> Result<serde_json::Value, BookmarkError> {
        use omnitrigger_browser::client::BrowserClient;
        use std::time::Duration;

        let pipe = self.pipe.as_deref().map_err(|error| *error)?;
        let profile = call
            .as_ref()
            .map(|(profile, _, _, _)| (*profile).to_owned());
        // Host menu APIs are synchronous and may be called from a Tokio runtime.
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .name("cliphost-bookmarks".into())
                .spawn_scoped(scope, move || {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(|_| CONNECTOR_OFFLINE)?;
                    runtime.block_on(async {
                        let mut client = tokio::time::timeout(
                            Duration::from_secs(4),
                            BrowserClient::connect(pipe, profile),
                        )
                        .await
                        .map_err(|_| CONNECTOR_OFFLINE)?
                        .map_err(|_| CONNECTOR_OFFLINE)?;
                        let result = if let Some((_, method, args, timeout)) = call {
                            client.call(method, args, timeout).await
                        } else {
                            client.profiles().await
                        };
                        result.map_err(|error| match error.code.as_str() {
                            "not_connected" => crate::bookmarks::PROFILE_OFFLINE,
                            "permission_required" | "api_unavailable" => BookmarkError::Setup(
                                "无法读取书签，请检查 OmniTrigger Browser 扩展与书签权限。",
                            ),
                            _ => BookmarkError::Status(
                                "OmniTrigger Browser 请求失败，请检查连接后重新打开书签菜单。",
                            ),
                        })
                    })
                })
                .map_err(|_| CONNECTOR_OFFLINE)?
                .join()
                .map_err(|_| CONNECTOR_OFFLINE)?
        })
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

impl BookmarkProvider for OmniTriggerBookmarks {
    fn connections(&self) -> Result<Vec<BookmarkConnection>, BookmarkError> {
        #[cfg(windows)]
        {
            let mut profiles: Vec<BookmarkConnection> = serde_json::from_value(self.request(None)?)
                .map_err(|_| {
                    BookmarkError::Status("无法识别 OmniTrigger Browser 返回的浏览器配置。")
                })?;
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
            crate::bookmarks::parse_extension_tree(&result, Some(_profile_id)).ok_or(
                BookmarkError::Status("OmniTrigger Browser 未返回有效的书签树。"),
            )
        }
        #[cfg(not(windows))]
        Err(CONNECTOR_OFFLINE)
    }
}

#[cfg(windows)]
fn resolve_pipe() -> Result<String, BookmarkError> {
    use std::{fs::File, io::Read};

    const INVALID_CONFIG: BookmarkError =
        BookmarkError::Setup("OmniTrigger Browser 连接配置无效，请检查连接器安装。");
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
