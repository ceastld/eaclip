//! 融合版数据位置。仅在数据页首次可见、活动目录变化或手动刷新时采样。
use super::*;
use cliphost_core::fusion::storage::{clipboard_usage, media_usage, Usage};
use std::path::Path;

#[derive(Default)]
pub(crate) struct StorageState {
    loading: bool,
    root: String,
    include_media: bool,
    clipboard: Option<Usage>,
    media: Vec<MediaFolder>,
}

struct MediaFolder {
    key: &'static str,
    icon: &'static str,
    zh: &'static str,
    en: &'static str,
    path: String,
    usage: Usage,
}

fn snapshot(root: String, include_media: bool) -> StorageState {
    let clipboard = Path::new(&root);
    let mut media = Vec::new();
    // 无截图隔离根的无界面测试不能回退到日常图库。
    if include_media && (!cliphost_core::is_headless() || std::env::var_os("RUSTSHOT_DATA_DIR").is_some()) {
        let dirs = rustshot::embedded_storage::directories();
        for (key, icon, zh, en, path) in [
            ("history", "capture", "截图历史", "Captures", dirs.history),
            ("pins", "pin", "贴图工作区", "Pin workspace", dirs.pins),
            (
                "recordings",
                "record",
                "录屏",
                "Recordings",
                dirs.recordings,
            ),
            (
                "closed-pins",
                "history",
                "已关闭贴图备份",
                "Closed pin backups",
                dirs.closed_pins,
            ),
        ] {
            let usage = media_usage(&path, clipboard);
            if key == "closed-pins" && usage == Usage::Missing {
                continue;
            }
            media.push(MediaFolder {
                key,
                icon,
                zh,
                en,
                path: path.to_string_lossy().into_owned(),
                usage,
            });
        }
    }
    StorageState {
        clipboard: Some(clipboard_usage(clipboard)),
        root,
        include_media,
        media,
        loading: false,
    }
}

impl ManagementPage {
    pub(crate) fn pending_storage_rows(&self) -> bool {
        self.loading || self.storage.loading
            || self.paths["dataRoot"].as_str().unwrap_or_default() != self.storage.root
    }

    pub(super) fn load_usage(&mut self, force: bool, cx: &mut Context<Self>) {
        let root = string(&self.paths, "dataRoot");
        let include_media = self.host.capture_enabled();
        if self.loading
            || self.storage.loading
            || root.is_empty()
            || (!force && self.storage.root == root && self.storage.include_media == include_media)
        {
            return;
        }
        if self.storage.root != root {
            self.storage = StorageState::default();
        }
        self.storage.loading = true;
        cx.spawn(async move |this, cx| {
            let report = cx
                .background_executor()
                .spawn(async move { snapshot(root, include_media) })
                .await;
            let _ = this.update(cx, |page, cx| {
                if string(&page.paths, "dataRoot") == report.root {
                    page.storage = report;
                } else {
                    page.storage = StorageState::default();
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn size(bytes: u64) -> String {
    let mut value = bytes as f64;
    for unit in ["B", "KiB", "MiB", "GiB"] {
        if value < 1024. {
            return if unit == "B" {
                format!("{bytes} B")
            } else {
                format!("{value:.1} {unit}")
            };
        }
        value /= 1024.;
    }
    format!("{value:.1} TiB")
}

fn usage_text(usage: Usage) -> String {
    match usage {
        Usage::Bytes(value) => size(value),
        Usage::Partial(0) | Usage::Unavailable => tr("无法统计", "Unavailable").into(),
        Usage::Partial(value) => format!("≥ {}", size(value)),
        Usage::Missing => tr("未创建", "Not created").into(),
        Usage::Shared => tr("目录重叠", "Shared folder").into(),
    }
}

impl DataView<'_, '_> {
    pub(super) fn clipboard_size(&self) -> Option<Div> {
        self.page.storage.clipboard.map(|value| {
            widgets::description(self.palette)
                .whitespace_nowrap()
                .child(usage_text(value))
        })
    }

    pub(super) fn append_media(&self, locations: &mut Vec<AnyElement>) {
        for folder in &self.page.storage.media {
            let hint = match folder.key {
                "history" => tr(
                    "图库中的截图，不含手动另存的文件。",
                    "Captures in the library, excluding files saved elsewhere.",
                ),
                "pins" => tr(
                    "包含贴图原图、编辑记录及图库共用索引。",
                    "Includes pin images, edit history and the shared library index.",
                ),
                "recordings" => tr(
                    "录屏目录中的本地文件。",
                    "Local files in the recording folder.",
                ),
                _ => tr(
                    "用于恢复最近关闭的贴图，独立于贴图工作区。",
                    "Separate restore copies for recently closed pins.",
                ),
            };
            let title = self
                .heading(folder.icon, tr(folder.zh, folder.en))
                .id(SharedString::from(format!("data-scope-{}", folder.key)))
                .whitespace_nowrap()
                .tooltip(settings_help(hint.into(), self.theme.clone()));
            let usage = widgets::description(self.palette)
                .whitespace_nowrap()
                .child(usage_text(folder.usage));
            let open = tr("打开目录", "Open folder");
            let path = folder.path.clone();
            let available = matches!(
                folder.usage,
                Usage::Bytes(_) | Usage::Partial(_) | Usage::Shared
            );
            let label = self.path_label(
                format!("data-path-{}", folder.key),
                path.clone(),
                "",
                &[open],
            );
            let info = folder_info()
                .child(actions().child(title).child(usage))
                .child(label);
            locations.push(
                widgets::row(false, false, &self.page.tokens.settings)
                    .py(px(12.))
                    .flex_wrap()
                    .gap_y(px(6.))
                    .child(info)
                    .child(self.action(
                        format!("open-data-{}", folder.key),
                        open,
                        Link,
                        available,
                        move |page, window, cx| page.open_target(path.clone(), false, window, cx),
                    ))
                    .into_any_element(),
            );
        }
    }

    pub(super) fn storage_heading(&self) -> Div {
        let state = &self.page.storage;
        let t = self.theme;
        div().w_full().flex().items_center().justify_between()
            .child(div().text_size(px(self.page.tokens.settings.group_title_font_size))
                .font_weight(FontWeight::SEMIBOLD).text_color(color(&t.text))
                .child(tr("数据位置与用量", "Storage")))
            .child(self.action(
                "refresh-storage",
                if state.loading { tr("统计中…", "Calculating…") } else { tr("刷新用量", "Refresh sizes") },
                Link, !state.loading && !self.page.loading,
                |page, _, cx| {
                    page.load_usage(true, cx);
                    cx.notify();
                },
            ).tooltip(settings_help(tr(
                "按文件大小统计，跳过云端文件、链接和不可读内容。≥ 表示仅统计了部分文件。",
                "File sizes exclude cloud files, links and inaccessible items. ≥ marks a partial result.",
            ).into(), t.clone())))
    }

    pub(super) fn scope_row(&self) -> AnyElement {
        let mut links = actions();
        for (target, label) in [
            ("gallery", tr("打开图库", "Library")),
            ("pins", tr("贴图管理", "Manage pins")),
        ] {
            links = links.child(self.action(
                format!("data-manage-{target}"),
                label,
                Link,
                !self.page.editing_folder,
                move |page, _, _| page.host.open_capture_page(target),
            ));
        }
        widgets::row(false, false, &self.page.tokens.settings)
            .flex_wrap()
            .gap_y(px(6.))
            .child(
                widgets::description(self.palette)
                    .flex_1()
                    .flex_basis(px(250.))
                    .child(tr(
                        "清空仅影响剪贴板历史。收藏、截图、贴图和录屏都会保留。",
                        "Clearing history keeps favorites, captures, pins and recordings.",
                    )),
            )
            .child(links)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fusion_storage_labels_do_not_report_missing_or_incomplete_folders_as_empty() {
        assert_eq!(usage_text(Usage::Bytes(0)), "0 B");
        assert_eq!(usage_text(Usage::Bytes(1536)), "1.5 KiB");
        assert_eq!(usage_text(Usage::Partial(1 << 20)), "≥ 1.0 MiB");
        for usage in [
            Usage::Missing,
            Usage::Unavailable,
            Usage::Partial(0),
            Usage::Shared,
        ] {
            assert_ne!(usage_text(usage), "0 B");
        }
    }
}
