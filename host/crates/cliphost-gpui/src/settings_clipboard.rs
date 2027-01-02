//! Clipboard destinations share a single retained form, save queue and undo history.
use super::*;

/// Keep explanations next to consequential choices, and leave the longer
/// reference text available on hover.
pub(super) fn caption(key: &str) -> Option<&'static str> {
    Some(match key {
        #[cfg(target_os = "macos")]
        "BlackList" => super::macos::excluded_apps_hint(),
        #[cfg(not(target_os = "macos"))]
        "BlackList" => tr(
            "在这些应用中复制时不记录历史。",
            "Skip copies from these apps.",
        ),
        #[cfg(target_os = "macos")]
        "MaskSensitiveText" => tr(
            "遮挡收藏和搜索结果中的敏感文字，限制预览并停止自动同步。历史列表和编辑框仍可能显示原文。",
            "Masks sensitive text in favorites and search results, limits previews and stops automatic sync. History and editors may still show the original text.",
        ),
        #[cfg(not(target_os = "macos"))]
        "MaskSensitiveText" => tr(
            "只在收藏列表和侧栏遮挡，历史记录和预览仍显示原文。",
            "Only favorites lists and the sidebar are masked. History and previews still show the original.",
        ),
        "UseShiftInsertToPasteProc" => tr(
            "选择需要用 Shift+Insert 代替 Ctrl+V 的应用。",
            "Choose apps that need Shift+Insert instead of Ctrl+V.",
        ),
        "MaxItemSize" => tr(
            "置顶记录不计入上限。确认调低上限后，超出的旧记录将永久删除。",
            "Pinned items don’t count. Lowering the limit asks before permanently deleting older items.",
        ),
        "FetchBrowserOriginalImage" => tr(
            "会直接访问图片网址，不携带浏览器 Cookie。下载失败时保留剪贴板图片。",
            "Contacts the image URL without browser cookies. Keeps the clipboard image if the download fails.",
        ),
        "AllowDuplicateCopy" => tr(
            "多次复制相同内容时，每次都保留一条记录。",
            "Keep a separate history item each time you copy the same content.",
        ),
        #[cfg(target_os = "macos")]
        "TextProcessExpresstion" => tr(
            "保存前在本机处理文本。富文本只处理其文字部分，保留原始格式数据。",
            "Process text locally before saving. Only the text representation of rich content changes. Original formatting data is kept.",
        ),
        #[cfg(not(target_os = "macos"))]
        "TextProcessExpresstion" => tr(
            "保存前在本机处理文本。留空保留原文。",
            "Process text locally before saving. Leave blank to keep the original.",
        ),
        "StandardPaste" => tr(
            "清理多余的空格和换行。粘贴代码时建议关闭。",
            "Remove extra spaces and line breaks. Turn off to preserve code formatting.",
        ),
        "AutoScrollToTop" => tr(
            "重新打开时回到第一条，保留搜索和筛选条件。",
            "Return to the first item on reopen without clearing your search or filters.",
        ),
        #[cfg(target_os = "macos")]
        "SplitLinesMaxCount" => super::macos::split_hint(),
        #[cfg(target_os = "macos")]
        "DoNotRemindOnClear" => super::macos::clear_hint(),
        #[cfg(not(target_os = "macos"))]
        "DoNotRemindOnClear" => tr(
            "开启后，清空历史记录前将跳过确认。",
            "Clear history without asking for confirmation.",
        ),
        _ => return None,
    })
}

pub(super) fn field_icon(key: &str) -> Option<&'static str> {
    Some(match key {
        "ClipListTabMode" => "all",
        #[cfg(target_os = "macos")]
        "MacClipboardWindowLocation" => "desktop",
        "MaxItemSize" => "history",
        "ClipListSeparatePinnedUi" => "pin",
        "ClearFilterWhileHide" | "IgnoreWhiteSpace" | "BlackList" => "filter",
        "AllowDuplicateCopy" => "copy",
        "FetchBrowserOriginalImage" => "image",
        "CollectQuickerSteps" | "TextProcessExpresstion" => "code",
        "ShowCopyMessage" | "MaskSensitiveText" => "info",
        "CopyToastPlacement" | "DismissBehavior" => "layout-sidebar",
        "SplitLinesMaxCount" | "ClipListLayoutDensity" => "list",
        "ClipListExecuteMode" | "StandardPaste" => "paste",
        "UsingNumberKeyToPaste" | "UseShiftInsertToPasteProc" => "keyboard",
        "PlainTextPasteByDefault" | "ClipListFontSizePx" => "text",
        "PasteWithNewLine" => "arrow-down",
        "DefaultPasteDelay" | "AutoScrollToTopIdleSeconds" => "history",
        "ClipListImageHoverPreviewEnabled" | "ClipListImagePreviewMaxHeightPx" => "image",
        "EnableNoFocusMode" => "desktop",
        "AutoScrollToTop" => "arrow-up",
        "DoNotRemindOnClear" => "broom",
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ClipboardPage {
    pub id: &'static str,
    pub icon: &'static str,
    zh: &'static str,
    en: &'static str,
}

impl ClipboardPage {
    pub const IMAGE_MENU: Self =
        Self::new("image-menu", "image", "图片右键菜单", "Image context menu");
    pub const SECTION_IDS: [&'static str; 5] = ["history", "copy", "paste", "display", "privacy"];
    pub const ALL: [Self; 6] = [
        Self::new("history", "clipboard", "历史与分类", "History & tabs"),
        Self::new("copy", "copy", "复制与处理", "Copy & process"),
        Self::new("paste", "paste", "粘贴与格式", "Paste & formatting"),
        Self::new("display", "list", "列表与窗口", "List & window"),
        Self::IMAGE_MENU,
        Self::new("privacy", "broom", "隐私与清空", "Privacy & clearing"),
    ];

    const fn new(id: &'static str, icon: &'static str, zh: &'static str, en: &'static str) -> Self {
        Self { id, icon, zh, en }
    }

    pub fn label(self) -> &'static str {
        #[cfg(target_os = "macos")]
        match self.id {
            "paste" => return tr("复制与格式", "Copy & formatting"),
            _ => {}
        }
        tr(self.zh, self.en)
    }

    pub fn visible_pages() -> &'static [Self] {
        #[cfg(target_os = "macos")]
        return &super::macos::CLIPBOARD_PAGES;
        #[cfg(not(target_os = "macos"))]
        &Self::ALL
    }

    pub fn from_anchor(anchor: Option<&str>) -> Self {
        // A new schema field without a layout entry must still be reachable.
        Self::ALL
            .into_iter()
            .find(|page| Some(page.id) == anchor)
            .unwrap_or_default()
    }

    pub fn for_key(key: &str) -> Self {
        Self::from_anchor(settings_layout::section("clip", key).and_then(|s| s.anchor.as_deref()))
    }

    pub fn shares_view(self, other: Self) -> bool {
        (self == Self::IMAGE_MENU) == (other == Self::IMAGE_MENU)
    }

    pub fn tab_label(self, compact: bool) -> &'static str {
        if !compact {
            return self.label();
        }
        match self.id {
            "history" => tr("历史", "History"),
            "copy" => tr("复制", "Copy"),
            #[cfg(target_os = "macos")]
            "paste" => tr("格式", "Format"),
            #[cfg(not(target_os = "macos"))]
            "paste" => tr("粘贴", "Paste"),
            "display" => tr("列表", "List"),
            "privacy" => tr("隐私", "Privacy"),
            _ => self.label(),
        }
    }
}

impl Default for ClipboardPage {
    fn default() -> Self {
        Self::ALL[0]
    }
}

impl SettingsForm {
    pub(super) fn show_clipboard_page(&self) -> bool {
        self.standalone_window
            && !self.compact
            && self.config_id == "clip"
            && self.search_keys.is_none()
    }

    pub(super) fn select_clipboard_page(&mut self, page: ClipboardPage, cx: &mut Context<Self>) {
        self.clipboard_page = if ClipboardPage::visible_pages().contains(&page) {
            page
        } else {
            ClipboardPage::default()
        };
        if let Some(sections) = &self.page_sections {
            if self.clipboard_page == ClipboardPage::IMAGE_MENU {
                sections.cancel_jump();
            } else {
                sections.request(self.clipboard_page.id);
            }
        }
        self.sync_slider_visibility(cx);
        cx.notify();
    }
}

impl SettingsWindow {
    pub(super) fn open_clipboard_page(
        &mut self,
        page: ClipboardPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.closed || self.leave.is_some() || self.search_input.read(cx).is_composing() {
            return;
        }
        if self.active != "clip" || self.search_query.is_active() {
            self.navigate_to("clip", Some(SettingsSection::Clipboard(page)), window, cx);
            return;
        }
        let form = self.form.read(cx);
        if form.leave_locked
            || form.projection_busy(cx)
            || form.sliders.values().any(|s| s.read(cx).is_interacting())
        {
            return;
        }
        self.window_focus.focus(window);
        self.form
            .update(cx, |form, cx| form.select_clipboard_page(page, cx));
        smooth_wheel::cancel_glide("settings-content", cx);
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }
}
