//! The first review shows counts only. Source paths appear exclusively when
//! the user asks to restore references, before any file checks or writes.
use super::{display_path, size_label, tr};
use std::path::Path;

pub(super) fn archive(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("eaclip-history"))
        && display_path(path).is_some()
}

#[derive(Default)]
pub(super) struct Summary {
    import: bool,
    texts: usize,
    images: usize,
    files: usize,
    pinned: usize,
    skipped: usize,
    excluded: usize,
    platform: &'static str,
    copied: Option<(String, String)>,
    plain_fallbacks: usize,
    bytes: usize,
    duplicates: usize,
    required_limit: Option<usize>,
    references: Option<References>,
}

struct References {
    paths: usize,
    duplicates: usize,
    required_limit: Option<usize>,
}

#[cfg(any(windows, target_os = "macos"))]
impl From<&cliphost_core::host::LocalHistoryTransfer> for Summary {
    fn from(plan: &cliphost_core::host::LocalHistoryTransfer) -> Self {
        let import = plan.is_import();
        let references =
            (import && plan.files != 0 && plan.can_restore_file_references()).then(|| References {
                paths: plan.reference_count(),
                duplicates: plan.reference_duplicates(),
                required_limit: plan.required_limit(true),
            });
        Self {
            import,
            texts: plan.texts,
            images: plan.images,
            files: plan.files,
            pinned: plan.pinned,
            skipped: plan.skipped,
            excluded: plan.excluded,
            platform: plan.source_platform,
            copied: plan.copied.map(|(first, last)| {
                let local = |t: chrono::DateTime<chrono::Utc>| {
                    t.with_timezone(&chrono::Local)
                        .format("%Y-%m-%d")
                        .to_string()
                };
                (local(first), local(last))
            }),
            plain_fallbacks: plan.plain_fallbacks,
            bytes: plan.bytes,
            duplicates: plan.duplicates,
            required_limit: if import {
                plan.required_limit(false)
            } else {
                None
            },
            references,
        }
    }
}

impl Summary {
    pub(super) fn has_references(&self) -> bool {
        self.import && self.files != 0 && self.references.is_some()
    }

    fn total(&self) -> usize {
        self.texts + self.images + self.files
    }

    fn duplicates(&self, references: bool) -> usize {
        if references {
            self.references
                .as_ref()
                .map_or(self.total(), |r| r.duplicates)
        } else {
            self.duplicates
        }
    }

    pub(super) fn added(&self, references: bool) -> usize {
        self.total().saturating_sub(self.duplicates(references))
    }

    fn limit(&self, references: bool) -> Option<usize> {
        if references {
            self.references.as_ref().and_then(|r| r.required_limit)
        } else {
            self.required_limit
        }
    }

    pub(super) fn eligible(&self, references: bool) -> bool {
        (!references || self.has_references())
            && self.added(references) != 0
            && self.limit(references).is_none()
    }

    pub(super) fn counts(&self, references: bool) -> Vec<String> {
        let mut parts = vec![
            format!("{} {}", tr("合计", "Total"), self.total()),
            format!("{} {}", tr("文本", "Texts"), self.texts),
            format!("{} {}", tr("图片", "Images"), self.images),
            format!("{} {}", tr("文件组", "File groups"), self.files),
            format!("{} {}", tr("其中置顶", "Pinned"), self.pinned),
            size_label(self.bytes),
        ];
        if !self.platform.is_empty() {
            parts.push(format!("{} {}", tr("来源系统", "Source OS"), self.platform));
        }
        if let Some((first, last)) = &self.copied {
            let label = tr("复制日期", "Copied");
            parts.push(if first == last {
                format!("{label} {first}")
            } else {
                format!("{label} {first} – {last}")
            });
        }
        if self.excluded != 0 {
            parts.push(format!("{} {}", tr("未选择", "Excluded"), self.excluded));
        }
        if self.skipped != 0 || !self.import {
            parts.push(format!("{} {}", tr("跳过", "Skipped"), self.skipped));
        }
        if self.plain_fallbacks != 0 {
            parts.push(format!(
                "{} {}",
                tr("其中转纯文本", "Converted to plain text"),
                self.plain_fallbacks
            ));
        }
        if self.import {
            parts.push(format!(
                "{} {}",
                tr("重复", "Duplicates"),
                self.duplicates(references)
            ));
            parts.push(format!(
                "{} {}",
                tr("将新增", "To add"),
                self.added(references)
            ));
        }
        if let Some(r) = self.references.as_ref().filter(|_| references) {
            parts.push(format!(
                "{} {}",
                tr("将检查的路径", "Paths to check"),
                r.paths
            ));
        }
        parts
    }

    pub(super) fn blocked(&self, references: bool) -> Option<String> {
        if self.added(references) == 0 {
            return Some(
                if self.import {
                    tr("没有可新增的记录。", "No new items to import.")
                } else {
                    tr("没有可备份的记录。", "No eligible items to back up.")
                }
                .to_owned(),
            );
        }
        self.limit(references).map(|n| {
            cliphost_core::trf!(
                "为保留已有记录，请先在剪贴板设置将「记录历史条目上限」调至至少 {n}，再重新导入。",
                "To keep existing items, raise the history limit in Clipboard settings to at least {n}, then import again."
            )
        })
    }

    pub(super) fn scope(&self, references: bool) -> &'static str {
        if !self.import {
            tr(
                "新建文件，不覆盖。文件组只保存路径，不含原文件。跳过失效、不支持或无法读取的记录。部分富文本转为纯文本。",
                "Creates a new file. File groups contain paths only. Invalid, unsupported or unreadable items are skipped. Some rich text becomes plain text.",
            )
        } else if references {
            tr(
                "将检查全部路径并恢复文件引用。若有文件缺失或不是普通本机文件，整次导入取消。仅追加新记录，不覆盖或自动发送。",
                "Checks all paths and restores file references. Each must point to an existing regular local file or the whole import is cancelled. No overwrites or automatic sends.",
            )
        } else if self.files > 0 {
            tr(
                "仅追加新记录，不覆盖或自动发送。文件组按每行一个路径导入纯文本，不读取原文件。",
                "Adds new items only, without overwriting or sending. Imports paths as text, one per line, without reading the original files.",
            )
        } else {
            tr(
                "仅追加新记录，跳过重复项。不覆盖已有记录，不自动发送到其他设备。",
                "Appends new items and skips duplicates. Existing items are unchanged. Nothing is automatically sent to other devices.",
            )
        }
    }

    pub(super) fn warning(&self, references: bool) -> &'static str {
        if references {
            tr(
                "仅用于可信的本机备份。请逐项核对下方路径，使用恢复的记录可能会访问本机私密文件。",
                "Only use a trusted backup from this computer. Check each path below. Using restored references can access private files.",
            )
        } else if self.import {
            tr(
                "备份未加密，可能含敏感信息、来源和本机路径。请只导入可信文件。",
                "Unencrypted backups can include secrets, source details and local paths. Only import files you trust.",
            )
        } else {
            tr(
                "备份未加密。任何拿到文件的人都能读取原始内容，包括可能的密码、来源、时间、图片元数据和本机路径。",
                "Anyone with this unencrypted file can read its contents, including possible passwords, sources, timestamps, image metadata and local paths.",
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_history_transfer_counts_skip_overlapping_categories_and_duplicates() {
        let mut summary = Summary {
            texts: 5,
            images: 2,
            files: 1,
            skipped: 6,
            pinned: 3,
            plain_fallbacks: 4,
            bytes: 512 << 20,
            ..Default::default()
        };
        assert_eq!(summary.total(), 8);
        assert!(summary.counts(false).contains(&"512.0 MiB".to_owned()));
        assert!(summary.eligible(false));
        assert!(!summary.eligible(true));
        summary.import = true;
        summary.duplicates = 8;
        assert!(!summary.eligible(false));
        assert!(summary.blocked(false).is_some());
        assert!(!summary.has_references());
        summary.references = Some(References {
            paths: 7,
            duplicates: 7,
            required_limit: None,
        });
        assert!(summary.eligible(true));
        assert_eq!(summary.added(true), 1);
        assert_eq!(summary.added(false), 0);
        assert!(!Summary::default().eligible(false));
    }

    #[test]
    fn macos_history_transfer_reports_origin_dates_and_exclusions_outside_additions() {
        let mut summary = Summary {
            import: true,
            texts: 3,
            images: 1,
            duplicates: 2,
            excluded: 19,
            platform: "Windows",
            copied: Some(("2025-02-28".to_owned(), "2025-03-01".to_owned())),
            ..Default::default()
        };
        let parts = summary.counts(false);
        assert!(parts.iter().any(|s| s.ends_with(" Windows")));
        assert!(parts
            .iter()
            .any(|s| s.ends_with(" 2025-02-28 – 2025-03-01")));
        assert!(parts.iter().any(|s| s.ends_with(" 19")));
        assert_eq!(summary.added(false), 2);
        summary.copied = Some(("2025-05-01".to_owned(), "2025-05-01".to_owned()));
        assert_eq!(
            summary
                .counts(false)
                .join(" ")
                .matches("2025-05-01")
                .count(),
            1
        );
    }

    #[test]
    fn macos_history_transfer_limit_is_checked_for_each_restore_mode() {
        let mut summary = Summary {
            import: true,
            files: 2,
            required_limit: Some(3001),
            references: Some(References {
                paths: 10,
                duplicates: 1,
                required_limit: None,
            }),
            ..Default::default()
        };
        assert!(!summary.eligible(false));
        assert!(summary.blocked(false).unwrap().contains("3001"));
        assert!(summary.eligible(true));
        assert!(summary.blocked(true).is_none());
        summary.required_limit = None;
        summary.references.as_mut().unwrap().required_limit = Some(4002);
        assert!(summary.eligible(false));
        assert!(!summary.eligible(true));
        assert!(summary.blocked(true).unwrap().contains("4002"));
    }
}
