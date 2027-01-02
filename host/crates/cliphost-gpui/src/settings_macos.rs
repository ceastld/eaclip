//! GPUI shares the Windows schema and its single-key save queue. Only project
//! controls backed by the Mac host, including in search and language refreshes.
use super::*;

#[cfg(feature = "fusion")]
pub(super) const CLIPBOARD_PAGES: [ClipboardPage; 6] = ClipboardPage::ALL;
#[cfg(not(feature = "fusion"))]
pub(super) const CLIPBOARD_PAGES: [ClipboardPage; 5] = [
    ClipboardPage::ALL[0],
    ClipboardPage::ALL[1],
    ClipboardPage::ALL[2],
    ClipboardPage::ALL[3],
    ClipboardPage::ALL[5],
];

pub(super) fn available_page(id: &str) -> bool {
    (cfg!(feature = "fusion") && (id == HOME_PAGE || capture_page(id))) || matches!(
        id,
        "clip" | "global" | "quickPaste" | TEXT_ACTIONS_PAGE | DEVICES_PAGE | DATA_PAGE | HELP_PAGE
    )
}

pub(super) fn route_target(id: &str) -> &str {
    if matches!(id, "textAction" | TEXT_ACTIONS_PAGE) {
        return TEXT_ACTIONS_PAGE;
    }
    let page = settings_page_id(id);
    if available_page(page) {
        page
    } else {
        "clip"
    }
}

pub(super) fn excluded_apps_hint() -> &'static str {
    tr(
        "忽略来自这些应用的复制。选择运行中的应用或历史来源，也可输入应用名或 Bundle ID 后点「添加」。多个用逗号或分号分隔。",
        "Skip copies from these apps. Pick a running app or recent source, or enter app names or bundle IDs separated by commas or semicolons and click Add.",
    )
}

pub(super) fn clear_hint() -> &'static str {
    tr(
        "只对历史列表底部的「清空非置顶」生效。约 5 秒内可撤销。清空全部记录仍需确认。",
        "Applies only to Clear unpinned in the history footer. You have about 5 seconds to undo. Clearing all items still requires confirmation.",
    )
}

pub(super) fn split_hint() -> &'static str {
    tr(
        "右键选择「按行拆分」时，只计算非空行。超过此行数会先询问，确认后保留原记录并添加所有非空行。",
        "Split by Line counts nonblank lines only. Above this limit, you’ll be asked before adding each line as a new item. The original is kept.",
    )
}

/// Keep the switch itself searchable while the tools are hidden. Ordinary
/// image preview, clipboard text recognition and GIF copy remain available.
#[cfg(feature = "fusion")]
pub(super) fn capture_field(page: &str, key: &str) -> bool {
    match page {
        id if capture_page(id) => true,
        HOME_PAGE => matches!(key, "capture" | "tools"),
        "clip" => key.starts_with("ImageMenu")
            && !matches!(key, "ImageMenuView" | "ImageMenuOcr" | "ImageMenuCopyGif"),
        _ => false,
    }
}

pub(super) fn project_schema(id: &str, mut form: Value) -> Value {
    #[cfg(feature = "fusion")]
    if id == HOME_PAGE {
        form["fields"] = json!([
            {"key":"quickOpen","label":tr("剪贴板与收藏", "Clipboard and favorites"),"description":"便捷复制 搜索历史与收藏 超级面板 打开收藏面板 clipboard quick copy history favorites panel"},
            {"key":"captureEnabled","label":tr("截图与录屏", "Screen capture"),"description":"功能选择 纯剪贴板 开启截图 关闭截图 录屏 剪贴板模式 enable capture disable capture screenshot recording clipboard only"},
            {"key":"capture","label":tr("截图与录屏", "Screen capture"),"description":"区域截图 截图标注 主屏 跨屏 快速保存 截图设置 保存与输出 录屏 贴图 识别并复制 OCR capture screenshot screen recording pin"},
            {"key":"tools","label":tr("素材与工具", "Media & tools"),"description":"图库 贴图管理 图片工具 拼图 GIF 调整图片 图片转 PDF library pins image tools"},
            {"key":"windowBehavior","label":tr("本次快捷键与回贴", "Session shortcuts and paste back"),"description":"自定义全局快捷键 列表回贴 便捷粘贴 数字键 单击回贴 双击回贴 回车回贴 global shortcuts paste back quick paste click enter return"}
        ]);
    }
    if id == "quickPaste" {
        form["configLabel"] = json!(tr("便捷粘贴", "Quick paste"));
    }
    if let Some(fields) = form["fields"].as_array_mut() {
        project_fields(id, fields);
    }
    form
}

pub(super) fn project_fields(id: &str, fields: &mut Vec<Value>) {
    fields.retain(|field| {
        let key = field["key"].as_str().unwrap_or_default();
        match id {
            "clip" => {
                matches!(
                    key,
                    "ClipListTabMode"
                        | "MacClipboardWindowLocation"
                        | "DismissBehavior"
                        | "FilterItems"
                        | "MaxItemSize"
                        | "ClipListSeparatePinnedUi"
                        | "ClearFilterWhileHide"
                        | "AllowDuplicateCopy"
                        | "ShowCopyMessage"
                        | "CopyToastPlacement"
                        | "IgnoreWhiteSpace"
                        | "DoNotRemindOnClear"
                        | "TextProcessExpresstion"
                        | "ClipListExecuteMode"
                        | "UsingNumberKeyToPaste"
                        | "PlainTextPasteByDefault"
                        | "StandardPaste"
                        | "PasteWithNewLine"
                        | "ClipListFontSizePx"
                        | "ClipListLayoutDensity"
                        | "ClipListImageHoverPreviewEnabled"
                        | "ClipListImagePreviewMaxHeightPx"
                        | "AutoScrollToTop"
                        | "AutoScrollToTopIdleSeconds"
                        | "BlackList"
                        | "MaskSensitiveText"
                ) || (cfg!(feature = "fusion")
                    && matches!(
                        key,
                        "RememberClipboardTab"
                            | "DefaultPasteDelay"
                            | "SplitLinesMaxCount"
                            | "ImageMenuPin"
                            | "ImageMenuEdit"
                            | "ImageMenuAdjust"
                            | "ImageMenuCompare"
                            | "ImageMenuCollage"
                            | "ImageMenuOcr"
                            | "ImageMenuView"
                            | "ImageMenuSplit"
                            | "ImageMenuMeasure"
                            | "ImageMenuBarcode"
                            | "ImageMenuTable"
                            | "ImageMenuPdf"
                            | "ImageMenuBatch"
                            | "ImageMenuCopyGif"
                    ))
            }
            "quickPaste" => matches!(
                key,
                "ListLimit"
                    | "EnableDeleteShortcut"
                    | "QuickPastePrimaryKey"
                    | "QuickPasteSecondaryKey"
                    | "QuickPasteDeleteKey"
                    | "QuickPasteFifoKey"
                    | "QuickPastePreviousKey"
                    | "QuickPasteNextKey"
                    | "RememberSelection"
                    | "SelectionMemorySeconds"
                    | "BurstGapSeconds"
                    | "MaxQueueLength"
                    | "SessionIdleSeconds"
            ),
            "global" => matches!(
                key,
                "UiThemeMode" | "UiColorScheme" | "UiLanguage" | "WindowBackgroundColor" | "FontForegroundColor"
                    | "WindowBackgroundImagePath" | "WindowBackgroundBlend"
                    | "WindowBackgroundFrostedGlass"
            ),
            // The standalone Mac panel navigates folders and copies items.
            // Keep Windows file actions in storage, outside this form.
            "panel" => matches!(key, "ShowWindowLocation1" | "PanelStyle"),
            _ => true,
        }
    });
    for field in fields {
        match field["key"].as_str().unwrap_or_default() {
            "ShowWindowLocation1" if id == "panel" => {
                field["group"] = json!(tr("窗口", "Window"));
                field["label"] = json!(tr("收藏面板打开位置", "Favorites panel position"));
                field["description"] = json!(tr(
                    "选择下次打开面板的位置。选择「自动」可恢复上次的位置。",
                    "Choose where the panel opens next time. Auto restores its last position.",
                ));
            }
            "PanelStyle" if id == "panel" => {
                // The common enum builder lowercases option keys. Store the
                // names consumed by the panel renderer when a style is chosen.
                let normalize = |key: &mut Value| {
                    let Some(raw) = key.as_str() else { return };
                    let name = match raw.to_ascii_lowercase().as_str() {
                        "1" | "panelstyle1" => "PanelStyle1",
                        "2" | "panelstyle2" => "PanelStyle2",
                        "3" | "panelstyle3" => "PanelStyle3",
                        "4" | "panelstyle4" => "PanelStyle4",
                        _ => return,
                    };
                    *key = json!(name);
                };
                normalize(&mut field["value"]);
                for item in field["selectionItems"].as_array_mut().into_iter().flatten() {
                    normalize(&mut item["key"]);
                }
                field["description"] = json!(tr(
                    "点按收藏夹进入，点按条目复制。按住 ⌘ 点按可多选，按住 ⇧ 点按可选取范围。",
                    "Click a folder to enter it or an item to copy it. ⌘-click to select multiple items or ⇧-click to select a range.",
                ));
            }
            "WindowBackgroundImagePath" => field["description"] = json!(tr(
                "选择本机 PNG、JPEG、BMP 或静态 WebP（最多 32 MiB），也可选择小型 GIF 动画（最多 4 MiB）。EaClip 使用本地副本，移动原图不影响显示。",
                "Choose a local PNG, JPEG, BMP or still WebP up to 32 MiB, or a small animated GIF up to 4 MiB. EaClip keeps a copy so you can move the original.",
            )),
            "WindowBackgroundFrostedGlass" => field["description"] = json!(tr(
                "模糊静态背景图。GIF 动画仅应用混合比例。",
                "Blur still background images. Animated GIFs use the blend setting only.",
            )),
            "DismissBehavior" => {
                // Edge docking depends on the Windows monitor edge hit test.
                // Keep the settings page and footer on the same wire values.
                field["options"] = json!(["hide", "fold"]);
                field["selectionItems"] = json!([
                    {"key":"hide", "name":tr("常规", "Normal"), "des":tr(
                        "切换到其他应用时隐藏未置顶的窗口。",
                        "Hide an unpinned window when switching to another app.")},
                    {"key":"fold", "name":tr("自动折叠", "Auto-fold"), "des":tr(
                        "鼠标离开后收起，只保留标题栏。悬停在标题栏上展开。",
                        "Fold when the pointer leaves. Hover over the title bar to expand.")}
                ]);
                field["description"] = json!(tr(
                    "未置顶时，鼠标移出列表可自动折叠为标题栏。移回标题栏展开，输入和拖动时保持展开。",
                    "Automatically fold an unpinned list when the pointer leaves. Hover over the title bar to expand. Typing and dragging keep the list open.",
                ));
                if field["value"] != "fold" {
                    field["value"] = json!("hide");
                }
            }
            "UiLanguage" => {
                field["description"] = json!(tr(
                    "默认跟随 macOS 的首选语言。也可以为 EaClip 单独选择中文或英文。",
                    "Use the preferred macOS language, or choose Chinese or English for EaClip.",
                ));
            }
            "ListLimit" => {
                field["description"] = json!(tr(
                    "显示最近的非置顶记录，置顶记录排在后面，共最多 256 条。可从菜单栏选择便捷复制，或单独启用本次便捷粘贴快捷键。开启隐私遮挡后，两种面板都会隐藏敏感或截断的文字和图片缩略图。",
                    "Recent unpinned items appear first, then pinned items, up to 256 in total. Use Quick Copy from the menu bar or enable the Quick Paste shortcut for this session. With masking on, both panels hide sensitive or truncated text and image thumbnails.",
                ));
            }
            "RememberSelection" => {
                field["description"] = json!(tr(
                    "在有效期内再次打开时，成功后移到下一项，取消后停在原项。关闭此设置则每次从第一项开始。",
                    "Within the memory period, resume at the next item after success or the same item after cancellation. Turn off to start at the first item.",
                ));
            }
            // The legacy DTO uses i32. A larger i64 would wrap on save, even
            // turning a request for unlimited retention into a limit of one.
            "MaxItemSize" => field["max"] = json!(i32::MAX),
            "ImageMenuCollage" => {
                field["label"] = json!(tr("拼图与 GIF", "Combine images or create GIF"));
            }
            "ShowCopyMessage" => {
                field["label"] = json!(tr("复制时显示提示", "Show copy notifications"));
                field["description"] = json!(tr(
                    "新记录保存后显示短暂提示。开启「遮挡疑似密码和密钥」时，提示会隐藏全部文字和图片预览。",
                    "Show a brief notification after saving a new entry. Masking sensitive text hides text and image previews in notifications.",
                ));
            }
            "CopyToastPlacement" => {
                field["description"] = json!(tr(
                    "在鼠标指针所在的屏幕显示复制和系统操作提示。",
                    "Show copy and app notifications on the display with the pointer.",
                ));
            }
            "BlackList" => field["description"] = json!(excluded_apps_hint()),
            "SplitLinesMaxCount" => field["description"] = json!(split_hint()),
            "DefaultPasteDelay" => {
                field["description"] = json!(tr(
                    "回到原应用后等待指定毫秒数，再写入剪贴板并粘贴。仅影响列表和搜索回贴。复制、便捷粘贴与连续粘贴不等待。",
                    "Wait after returning to the original app before writing and pasting. Applies only to list and search paste back. Copy, Quick Paste and sequential paste remain immediate.",
                ));
            }
            "DoNotRemindOnClear" => {
                field["label"] = json!(tr(
                    "清空非置顶记录时不再询问",
                    "Skip confirmation for Clear unpinned"
                ));
                field["description"] = json!(clear_hint());
            }
            "ClearFilterWhileHide" => {
                field["label"] = json!(tr(
                    "隐藏时清空搜索和筛选",
                    "Clear search and filters on hide"
                ));
            }
            "AutoScrollToTop" => {
                field["description"] = json!(tr(
                    "隐藏后重新打开历史列表时回到顶部，也可设置列表闲置多久后回顶。",
                    "Return to the top when reopening history. You can also set an idle timeout.",
                ));
            }
            "AutoScrollToTopIdleSeconds" => {
                field["description"] = json!(tr(
                    "切到收藏或列表闲置时等待的秒数。隐藏后重新打开不受此限制。",
                    "Wait this long when the history list is idle or favorites are visible. Reopening after hiding is immediate.",
                ));
            }
            "UsingNumberKeyToPaste" => {
                field["label"] = json!(tr("使用数字键复制", "Number-key copy"));
                field["description"] = json!(tr(
                    "历史列表获得焦点且搜索为空时，按 1–9 或 0 复制前十条中对应的一条。到目标应用按 ⌘V 粘贴。",
                    "With history focused and search empty, press 1–9 or 0 to copy one of the first ten items. Press ⌘V in the destination app.",
                ));
            }
            "ClipListExecuteMode" => {
                field["label"] = json!(tr("列表复制方式", "Copy on"));
                field["description"] = json!(tr(
                    "在历史或收藏列表中复制到剪贴板，再到目标应用按 ⌘V 粘贴。",
                    "Copy from history or favorites, then press ⌘V in the destination app.",
                ));
                if let Some(choices) = field["selectionItems"].as_array_mut() {
                    for choice in choices {
                        let (name, hint) = match choice["key"].as_str() {
                            Some("singleclickpaste") => {
                                (tr("单击", "Click"), tr("单击复制。", "Click to copy."))
                            }
                            Some("copythendoubleclickpaste") => (
                                tr("两者", "Both"),
                                tr(
                                    "单击和双击均复制。",
                                    "Copy on either click or double-click.",
                                ),
                            ),
                            Some("doubleclickonly") => (
                                tr("双击", "2× click"),
                                tr(
                                    "单击选择，双击复制。",
                                    "Click to select and double-click to copy.",
                                ),
                            ),
                            _ => continue,
                        };
                        choice["name"] = json!(name);
                        choice["des"] = json!(hint);
                    }
                }
            }
            "PlainTextPasteByDefault" => {
                field["description"] = json!(tr(
                    "复制富文本时只写入纯文本，不修改保存的原文。独立图片和文件保留原格式。",
                    "Copy rich text as plain text without changing the saved original. Standalone images and files keep their formats.",
                ));
            }
            "StandardPaste" => {
                field["label"] = json!(tr("复制单条时规范文本", "Normalize single-item text"))
            }
            "PasteWithNewLine" => {
                field["label"] = json!(tr(
                    "复制单条文本时追加换行",
                    "Append newline to single-item text"
                ))
            }
            "ClipListImageHoverPreviewEnabled" => {
                field["label"] = json!(tr("图片悬停预览", "Image hover preview"));
                field["description"] = json!(tr(
                    "预览本机图片。开启隐私遮挡时，图片只在窗口内预览。关闭图片预览后仍可预览长文本。",
                    "Preview local images. With masking on, previews stay inside the window. Long text previews remain available when image previews are off.",
                ));
            }
            "pairing" if id == DEVICES_PAGE => {
                field["description"] = json!("局域网互传 设备互传 配对码 连接 附近设备 直连 LAN transfer pair devices connections");
            }
            "sync" if id == DEVICES_PAGE => {
                field["description"] =
                    json!("设备同步 已配对设备 文本 图片 自动同步 sync text images automatic");
            }
            _ => {}
        }
    }
}

pub(super) fn reduces_history_limit(field: &Value, value: &Value) -> bool {
    field["key"] == "MaxItemSize"
        && matches!((field["value"].as_i64(), value.as_i64()), (Some(old), Some(next)) if next < old)
}

#[cfg(target_os = "macos")]
impl SettingsForm {
    pub(super) fn confirm_history_limit(
        &mut self,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        const KEY: &str = "MaxItemSize";
        if cfg!(test) || cliphost_core::NATIVE_ACCEPTANCE_BUILD || cliphost_core::is_headless() {
            self.revert(KEY, window, cx);
            return;
        }
        let generation = self.generation;
        self.confirming_limit = true;
        let detail = tr(
            "超出上限的旧记录将永久删除。置顶记录不受影响。此操作无法撤销。",
            "Older records over the new limit will be permanently deleted. Pinned records are kept. This cannot be undone.",
        );
        let prompt = window.prompt(
            gpui::PromptLevel::Warning,
            &format!(
                "{} {value}?",
                tr("将历史记录上限降至", "Lower the history limit to")
            ),
            Some(detail),
            &[
                gpui::PromptButton::Cancel(tr("取消", "Cancel").into()),
                gpui::PromptButton::new(tr("降低并清理", "Lower and delete")),
            ],
            cx,
        );
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let confirmed = matches!(prompt.await, Ok(1));
            let _ = this.update_in(cx, |this, window, cx| {
                this.confirming_limit = false;
                cx.notify();
                if this.generation != generation || this.leave_locked {
                    return;
                }
                let current = this
                    .field(KEY)
                    .and_then(|f| this.input_value(f, cx).ok().flatten());
                if current.as_ref() != Some(&value) {
                    return;
                }
                if confirmed {
                    this.enqueue_accepted_save(KEY, value, window, cx);
                } else {
                    this.revert(KEY, window, cx);
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cliphost_core::settings_form::{apply_quick_paste, build_form, QuickPasteConfig};

    fn schema(id: &str, quick: &QuickPasteConfig) -> Value {
        build_form(
            id,
            &Default::default(),
            quick,
            &Default::default(),
            "",
            &Default::default(),
            &[],
        )
    }

    fn field<'a>(schema: &'a Value, key: &str) -> &'a Value {
        schema["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["key"] == key)
            .unwrap()
    }

    #[test]
    fn macos_settings_clipboard_placement_is_searchable_without_windows_trigger_slots() {
        let key = "MacClipboardWindowLocation";
        let form = project_schema("clip", json!({"fields":[
            {"key":key,"label":"剪贴板窗口打开位置","inputType":"enum","value":"mousearound"},
            {"key":"ShowWindowLocation","value":"na"},
            {"key":"ShowWindowLocation1","value":"centerscreen"}
        ]}));
        assert_eq!(form["fields"].as_array().unwrap().len(), 1);
        assert_eq!(field(&form, key)["value"], "mousearound");
        assert!(ordinary_settings_choice("clip", key));
        let mut index = SettingsSearchIndex::default();
        index_settings_schema(&mut index, "clip", "", &form);
        assert!(index.matches(key, &["clip".to_owned()]).iter().any(|hit| hit.field_keys.contains(key)));
        #[cfg(target_os = "macos")]
        {
            assert_eq!(ClipboardPage::for_key(key).id, "history");
            let live = project_schema("clip", schema("clip", &Default::default()));
            assert_eq!(field(&live, key)["value"], "na");
            assert_eq!(field(&live, key)["options"], json!(["na","centerscreen","mousearound","mouserightbottom"]));
        }
    }

    #[test]
    fn macos_settings_panel_keeps_placement_and_styles_without_changing_windows_actions() {
        use cliphost_core::extra_settings::{apply_panel, ExtraSettings};

        let mut extras = ExtraSettings::default();
        extras.panel.file_default_click_action = "Paste".into();
        extras.panel.folder_default_click_action = "Copy".into();
        let load = |extras: &ExtraSettings| {
            build_form(
                "panel", &Default::default(), &Default::default(), &Default::default(),
                "", extras, &[],
            )
        };
        let source = load(&extras);
        assert_eq!(field(&source, "FileDefaultClickAction")["value"], "paste");
        let mut form = project_schema("panel", source);
        // Embedded settings project fields again when refreshing metadata.
        project_fields("panel", form["fields"].as_array_mut().unwrap());
        let keys: Vec<_> = form["fields"].as_array().unwrap().iter()
            .map(|item| item["key"].as_str().unwrap()).collect();
        assert_eq!(keys, ["ShowWindowLocation1", "PanelStyle"]);
        for (key, options) in [
            ("ShowWindowLocation1", ["na", "centerscreen", "mousearound", "mouserightbottom"]),
            ("PanelStyle", ["PanelStyle1", "PanelStyle2", "PanelStyle3", "PanelStyle4"]),
        ] {
            let choices: Vec<_> = field(&form, key)["selectionItems"].as_array().unwrap()
                .iter().map(|item| item["key"].as_str().unwrap()).collect();
            assert_eq!(choices, options);
            for value in options {
                apply_panel(&mut extras.panel, &json!({(key): value}));
                if key == "PanelStyle" {
                    assert_eq!(extras.panel.panel_style, value);
                }
                let reopened = project_schema("panel", load(&extras));
                assert_eq!(field(&reopened, key)["value"], value);
            }
        }
        assert_eq!(extras.panel.file_default_click_action, "Paste");
        assert_eq!(extras.panel.folder_default_click_action, "Copy");
    }

    #[test]
    fn macos_settings_language_keeps_system_choice_and_native_names() {
        let form = project_schema("global", schema("global", &Default::default()));
        let language = field(&form, "UiLanguage");
        assert_eq!(language["value"], "system");
        assert!(language["description"].as_str().unwrap().contains("macOS"));
        let options = language["selectionItems"].as_array().unwrap();
        assert_eq!(options.len(), 3);
        assert_eq!(options[0]["key"], "system");
        assert_eq!(options[1]["key"], "zh-CN");
        assert_eq!(options[1]["name"], "中文");
        assert_eq!(options[2]["key"], "en");
        assert_eq!(options[2]["name"], "English");
    }

    #[test]
    fn macos_settings_text_actions_use_one_search_result_and_keep_editor_routes() {
        assert!(available_page(TEXT_ACTIONS_PAGE));
        assert!(!available_page("menu_global"));
        for path in [
            "/main/settings/textActions",
            "/main/settings/textAction?actionId=7",
            "/main/settings/textActions?create=1",
        ] {
            let parsed = settings_page_from_route(path).unwrap();
            assert_eq!(parsed, "textAction");
            assert_eq!(route_target(&parsed), TEXT_ACTIONS_PAGE);
        }
        let mut index = SettingsSearchIndex::default();
        let schema = main_page_search_schema(TEXT_ACTIONS_PAGE).unwrap();
        index_settings_schema(&mut index, TEXT_ACTIONS_PAGE, "", &schema);
        for query in ["正则", "前后缀", "replace", "JSON"] {
            let hits = index.matches(query, &[TEXT_ACTIONS_PAGE.to_owned()]);
            assert_eq!(hits.len(), 1, "{query}");
            assert_eq!(hits[0].config_id, TEXT_ACTIONS_PAGE);
        }
        #[cfg(target_os = "macos")]
        {
            assert!(sidebar_settings_page(TEXT_ACTIONS_PAGE));
            assert_eq!(settings_page_id("textAction"), TEXT_ACTIONS_PAGE);
            assert!(settings_scope_includes(Some(TEXT_ACTIONS_PAGE), "textAction"));
        }
    }

    #[test]
    #[cfg(feature = "fusion")]
    fn macos_workspace_indexes_only_supported_entry_points() {
        for route in ["/main", "/main/home", "/main/settings/home"] {
            let page = settings_page_from_route(route).unwrap();
            assert_eq!(route_target(&page), HOME_PAGE, "{route}");
        }
        let schema = project_schema(HOME_PAGE, main_page_search_schema(HOME_PAGE).unwrap());
        let order = [HOME_PAGE.to_owned()];
        let mut index = SettingsSearchIndex::default();
        index_settings_schema(&mut index, HOME_PAGE, home_page_label(), &schema);
        for term in ["OCR", "录屏", "贴图管理", "便捷复制", "收藏面板", "favorites panel", "拼图", "GIF", "图片转 PDF",
            "全局快捷键", "列表回贴", "paste back", "保存与输出"] {
            let hits = index.matches(term, &order);
            assert_eq!(hits.len(), 1, "{term}");
            assert_eq!(hits[0].config_id, HOME_PAGE);
        }
        for term in ["Quicker", "托盘", "Alinko", "窗口菜单", "重启", "文件菜单"] {
            assert!(index.matches(term, &order).is_empty(), "{term}");
        }
        let shortcuts = index.matches("列表回贴", &order);
        assert_eq!(search_result_section(&shortcuts[0]), Some(SettingsSection::WindowBehavior));
    }

    #[test]
    #[cfg(feature = "fusion")]
    fn macos_capture_feature_filters_tools_but_keeps_the_switch_and_clipboard_actions() {
        for key in ["capture", "tools"] {
            assert!(super::capture_field(HOME_PAGE, key));
        }
        for key in ["captureEnabled", "runtime", "quickOpen", "windowBehavior"] {
            assert!(!super::capture_field(HOME_PAGE, key));
        }
        for key in ["ImageMenuPin", "ImageMenuEdit", "ImageMenuCompare", "ImageMenuBatch",
            "ImageMenuCollage", "ImageMenuPdf", "ImageMenuMeasure", "ImageMenuTable"] {
            assert!(super::capture_field("clip", key), "{key}");
        }
        for key in ["ImageMenuView", "ImageMenuOcr", "ImageMenuCopyGif", "AllowDuplicateCopy"] {
            assert!(!super::capture_field("clip", key));
        }
        #[cfg(target_os = "macos")]
        {
            let schema = project_schema(HOME_PAGE, main_page_search_schema(HOME_PAGE).unwrap());
            let mut index = SettingsSearchIndex::default();
            index_settings_schema(&mut index, HOME_PAGE, home_page_label(), &schema);
            let order = [HOME_PAGE.to_owned()];
            for term in ["贴图管理", "拼图", "保存与输出", "图片转 PDF"] {
                assert!(index.visible_matches(term, &order, false).is_empty(), "{term}");
                assert!(!index.visible_matches(term, &order, true).is_empty(), "{term}");
            }
            for term in ["开启截图", "纯剪贴板", "便捷复制", "列表回贴"] {
                assert!(!index.visible_matches(term, &order, false).is_empty(), "{term}");
            }
        }
    }

    #[test]
    fn macos_settings_search_only_indexes_visible_controls() {
        assert_eq!(available_page(HOME_PAGE), cfg!(feature = "fusion"));
        for id in [
            "clip",
            "global",
            "quickPaste",
            DEVICES_PAGE,
            DATA_PAGE,
            HELP_PAGE,
        ] {
            assert!(available_page(id));
        }
        for id in [
            "trigger",
            SYSTEM_PAGE,
            "user",
            UPDATE_PAGE,
            "menu_global",
        ] {
            assert!(!available_page(id));
        }
        assert_eq!(route_target(SYSTEM_PAGE), "global");
        assert_eq!(route_target("trigger"), "clip");
        assert_eq!(route_target("textAction"), TEXT_ACTIONS_PAGE);
        assert_eq!(route_target("deviceSync"), DEVICES_PAGE);
        let mut index = SettingsSearchIndex::default();
        let order = ["clip", "global", "quickPaste"].map(str::to_owned);
        for id in &order {
            let form = project_schema(id, schema(id, &Default::default()));
            index_settings_schema(&mut index, id, "", &form);
        }
        for key in [
            "ClipMonitorOn",
            "UseShiftInsertToPasteProc",
            "EnableNoFocusMode",
            "CollectQuickerSteps",
            "HotkeyQuickPaste",
            "MouseWheelTrigger",
        ] {
            assert!(index.matches(key, &order).is_empty(), "{key}");
        }
        for key in [
            "FilterItems",
            "DismissBehavior",
            "UsingNumberKeyToPaste",
            #[cfg(all(target_os = "macos", feature = "fusion"))]
            "RememberClipboardTab",
            "ClearFilterWhileHide",
            "ClipListTabMode",
            "ClipListLayoutDensity",
            "ClipListImageHoverPreviewEnabled",
            "IgnoreWhiteSpace",
            "AllowDuplicateCopy",
            "ShowCopyMessage",
            "CopyToastPlacement",
            #[cfg(feature = "fusion")]
            "SplitLinesMaxCount",
            #[cfg(feature = "fusion")]
            "DefaultPasteDelay",
            "DoNotRemindOnClear",
            "TextProcessExpresstion",
            "StandardPaste",
            "PasteWithNewLine",
            "PlainTextPasteByDefault",
            "MaskSensitiveText",
            "BlackList",
            "UiLanguage",
            "WindowBackgroundColor",
            "WindowBackgroundImagePath",
            "WindowBackgroundBlend",
            "WindowBackgroundFrostedGlass",
            "ListLimit",
            #[cfg(target_os = "macos")]
            "EnableDeleteShortcut",
            "RememberSelection",
            "SelectionMemorySeconds",
            "BurstGapSeconds",
        ] {
            assert!(
                index
                    .matches(key, &order)
                    .iter()
                    .any(|hit| hit.field_keys.contains(key)),
                "{key}"
            );
        }
        let clip = project_schema("clip", schema("clip", &Default::default()));
        let pages = &CLIPBOARD_PAGES;
        assert_eq!(
            pages.iter().any(|page| page.id == "image-menu"),
            cfg!(feature = "fusion")
        );
        let menu = clip["fields"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|field| field["key"].as_str())
            .filter(|key| key.starts_with("ImageMenu"))
            .collect::<Vec<_>>();
        if cfg!(feature = "fusion") {
            assert_eq!(menu.len(), cliphost_core::image_menu::TOOLS.len());
            for tool in cliphost_core::image_menu::TOOLS {
                assert!(menu.contains(&tool.field), "{}", tool.field);
            }
        } else {
            assert!(menu.is_empty());
        }
        for field in clip["fields"].as_array().unwrap() {
            assert!(pages.contains(&ClipboardPage::for_key(field["key"].as_str().unwrap())));
        }
    }

    #[test]
    fn macos_fold_settings_and_footer_share_the_available_modes() {
        for (original, expected) in [("hide", "hide"), ("fold", "fold"), ("edgehide", "hide")] {
            let mut source = schema("clip", &Default::default());
            let fields = source["fields"].as_array_mut().unwrap();
            fields.iter_mut().find(|f| f["key"] == "DismissBehavior").unwrap()["value"] = json!(original);
            let mut footer = fields.clone();
            project_fields("clip", &mut footer);
            let form = project_schema("clip", source);
            let mode = field(&form, "DismissBehavior");
            assert_eq!(mode["options"], json!(["hide", "fold"]));
            assert_eq!(mode["selectionItems"].as_array().unwrap().len(), 2);
            assert_eq!(mode["selectionItems"][1]["key"], "fold");
            assert_eq!(mode["value"], expected);
            assert_eq!(footer.iter().find(|f| f["key"] == "DismissBehavior"), Some(mode));
            assert_eq!(project_schema("clip", form.clone()), form);
        }
    }

    #[test]
    fn macos_settings_keep_original_values_and_copy_mode_wire_keys() {
        let mut original = schema("clip", &Default::default());
        let fields = original["fields"].as_array_mut().unwrap();
        for field in fields {
            if field["key"] == "ClipListExecuteMode" {
                field["value"] = json!("doubleclickonly");
            } else if field["key"] == "BlackList" {
                field["value"] = json!("TextEdit.app;com.example.Excluded");
            }
        }
        let form = project_schema("clip", original.clone());
        for projected in form["fields"].as_array().unwrap() {
            let key = projected["key"].as_str().unwrap();
            assert_eq!(field(&original, key)["value"], projected["value"], "{key}");
        }
        let modes = field(&form, "ClipListExecuteMode");
        assert_eq!(modes["value"], "doubleclickonly");
        assert_eq!(
            modes["options"],
            field(&original, "ClipListExecuteMode")["options"]
        );
        assert_eq!(modes["selectionItems"][2]["key"], "doubleclickonly");
        assert!(modes["description"].as_str().unwrap().contains("⌘V"));
        assert_eq!(
            field(&form, "BlackList")["description"],
            excluded_apps_hint()
        );
        assert_eq!(project_schema("clip", form.clone()), form);
    }

    #[test]
    fn macos_settings_excluded_apps_use_the_privacy_picker() {
        let form = project_schema("clip", schema("clip", &Default::default()));
        let apps = field(&form, "BlackList");
        assert_eq!(apps["formEditor"], "processnames");
        #[cfg(any(target_os = "macos", windows))]
        assert_eq!(kind(apps), Kind::Processes);
        let page = ClipboardPage::for_key("BlackList");
        assert_eq!(page.id, "privacy");
        assert!(CLIPBOARD_PAGES.contains(&page));
        assert!(!excluded_apps_hint().contains(".exe"));
        assert!(excluded_apps_hint().to_lowercase().contains("bundle id"));
        #[cfg(target_os = "macos")]
        assert_ne!(
            kind(&json!({
                "key":"UseShiftInsertToPasteProc", "inputType":"text", "formEditor":"processnames"
            })),
            Kind::Processes
        );
    }

    #[test]
    fn macos_settings_reopen_preserves_history_text_and_list_preferences() {
        use cliphost_core::dto::ClipConfigDto;
        let prefs = ClipConfigDto {
            max_item_size: 314,
            mask_sensitive_text: true,
            black_list: "My App;com.example.Editor;Test Config.exe".into(),
            show_copy_message: true,
            copy_toast_placement: "topright".into(),
            using_number_key_to_paste: false,
            remember_clipboard_tab: true,
            clear_filter_while_hide: true,
            split_lines_max_count: 30,
            default_paste_delay: 250,
            do_not_remind_on_clear: true,
            auto_scroll_to_top: true,
            auto_scroll_to_top_idle_seconds: 197,
            clip_list_font_size_px: 17,
            clip_list_layout_density: "relaxed".into(),
            clip_list_image_hover_preview_enabled: false,
            plain_text_paste_by_default: true,
            standard_paste: true,
            paste_with_new_line: true,
            text_process_expression: "$={text}".into(),
            ..Default::default()
        };
        let mut saved = serde_json::to_value(prefs).unwrap();
        saved.as_object_mut().unwrap().remove("clipMonitorOn");
        let restored: ClipConfigDto = serde_json::from_value(saved).unwrap();
        let form = project_schema(
            "clip",
            build_form(
                "clip",
                &restored,
                &Default::default(),
                &Default::default(),
                "",
                &Default::default(),
                &[],
            ),
        );
        for (key, expected) in [
            ("MaxItemSize", json!(314)),
            ("MaskSensitiveText", json!(true)),
            (
                "BlackList",
                json!("My App;com.example.Editor;Test Config.exe"),
            ),
            ("ShowCopyMessage", json!(true)),
            ("CopyToastPlacement", json!("topright")),
            ("UsingNumberKeyToPaste", json!(false)),
            #[cfg(all(target_os = "macos", feature = "fusion"))]
            ("RememberClipboardTab", json!(true)),
            ("ClearFilterWhileHide", json!(true)),
            #[cfg(feature = "fusion")]
            ("SplitLinesMaxCount", json!(30)),
            #[cfg(feature = "fusion")]
            ("DefaultPasteDelay", json!(250)),
            ("DoNotRemindOnClear", json!(true)),
            ("AutoScrollToTop", json!(true)),
            ("AutoScrollToTopIdleSeconds", json!(197)),
            ("ClipListFontSizePx", json!(17)),
            ("ClipListLayoutDensity", json!("relaxed")),
            ("ClipListImageHoverPreviewEnabled", json!(false)),
            ("PlainTextPasteByDefault", json!(true)),
            ("StandardPaste", json!(true)),
            ("PasteWithNewLine", json!(true)),
            ("TextProcessExpresstion", json!("$={text}")),
        ] {
            assert_eq!(field(&form, key)["value"], expected, "{key}");
        }
    }

    #[test]
    fn macos_settings_paste_delay_is_bounded_and_scoped_to_list_return() {
        let clip = project_schema("clip", schema("clip", &Default::default()));
        let key = "DefaultPasteDelay";
        if cfg!(feature = "fusion") {
            let delay = field(&clip, key);
            assert_eq!(ClipboardPage::for_key(key).id, "paste");
            assert_eq!(delay["value"], 0);
            assert_eq!(delay["step"], 50);
            assert_eq!(number_json(delay, -10.), json!(0));
            assert_eq!(number_json(delay, 2_001.), json!(2_000));
        } else {
            assert!(clip["fields"]
                .as_array()
                .unwrap()
                .iter()
                .all(|f| f["key"] != key));
        }
        let quick = project_schema("quickPaste", schema("quickPaste", &Default::default()));
        assert!(quick["fields"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["key"] != key));
    }

    #[test]
    fn macos_settings_masking_explains_scope_and_keeps_privacy_searchable() {
        let key = "MaskSensitiveText";
        let mut clip = project_schema("clip", schema("clip", &Default::default()));
        // Embedded settings reapply the presentation metadata on language changes.
        project_fields("clip", clip["fields"].as_array_mut().unwrap());
        let mask = field(&clip, key);
        assert_eq!(mask["value"], false);
        assert_eq!(ClipboardPage::for_key(key).id, "privacy");
        let description = mask["description"].as_str().unwrap();
        let caption = settings_clipboard::caption(key).unwrap();
        let term = settings_layout::term(key).unwrap();

        let mut index = SettingsSearchIndex::default();
        index_settings_schema(&mut index, "clip", "", &clip);
        let finds_mask = |query| index.matches(query, &["clip".to_owned()]).iter()
            .any(|hit| hit.field_keys.contains(key));
        assert!(finds_mask("收藏遮挡"));
        if cfg!(target_os = "macos") {
            assert!(term.label().is_none());
            for text in [description, caption] {
                assert!(text.contains("仍可能显示原文") || text.contains("may still show the original"));
                assert!(text.contains("搜索结果") || text.contains("search results"));
            }
            assert!(description.contains("手动重新开启同步") || description.contains("manually"));
            for query in ["隐私遮挡", "自动同步", "search results", "automatic sync"] {
                assert!(finds_mask(query), "{query}");
            }
        } else {
            assert!(term.label().is_some());
            assert!(caption.contains("只在收藏") || caption.contains("Only favorites"));
            assert!(!description.contains("自动同步") && !description.contains("sync"));
        }
    }

    #[test]
    fn macos_settings_masking_hints_cover_previews_and_quick_panels() {
        let clip = project_schema("clip", schema("clip", &Default::default()));
        let quick = project_schema("quickPaste", schema("quickPaste", &Default::default()));
        for (form, key, zh, en) in [
            (&clip, "ShowCopyMessage", "隐藏全部文字和图片预览", "hides text and image previews"),
            (&clip, "ClipListImageHoverPreviewEnabled", "只在窗口内", "inside the window"),
            (&quick, "ListLimit", "敏感或截断", "sensitive or truncated"),
        ] {
            let description = field(form, key)["description"].as_str().unwrap();
            assert!(description.contains(zh) || description.contains(en), "{key}");
        }
    }

    #[test]
    fn macos_settings_history_split_and_clear_keep_safe_defaults_and_destinations() {
        let clip = project_schema("clip", schema("clip", &Default::default()));
        if cfg!(feature = "fusion") {
            let split = field(&clip, "SplitLinesMaxCount");
            assert_eq!(ClipboardPage::for_key("SplitLinesMaxCount").id, "copy");
            assert_eq!(split["value"], 500);
            assert_eq!(number_json(split, 1.), json!(10));
            assert_eq!(number_json(split, 5_001.), json!(5_000));
            assert_eq!(split["description"], split_hint());
        } else {
            assert!(clip["fields"].as_array().unwrap().iter().all(|f| f["key"] != "SplitLinesMaxCount"));
        }
        let clear = field(&clip, "DoNotRemindOnClear");
        assert_eq!(ClipboardPage::for_key("DoNotRemindOnClear").id, "privacy");
        assert_eq!(clear["value"], false);
        assert_eq!(clear["description"], clear_hint());
    }

    #[test]
    fn macos_settings_limit_guards_preset_and_typed_reductions_without_i32_wrap() {
        let form = project_schema("clip", schema("clip", &Default::default()));
        let limit = field(&form, "MaxItemSize");
        let old = limit["value"].as_f64().unwrap();
        assert!(reduces_history_limit(limit, &number_json(limit, 1.)));
        assert!(reduces_history_limit(limit, &number_json(limit, old - 1.)));
        assert!(!reduces_history_limit(limit, &number_json(limit, old)));
        assert!(!reduces_history_limit(limit, &number_json(limit, old + 1.)));
        assert_eq!(number_json(limit, 4_294_967_297.), json!(i32::MAX));
        assert!(!reduces_history_limit(
            field(&form, "ClipListFontSizePx"),
            &json!(10)
        ));
    }

    #[test]
    fn macos_settings_sequential_paste_round_trip_preserves_other_preferences() {
        let mut quick = QuickPasteConfig {
            list_limit: 8,
            mouse_wheel_trigger: "x2".into(),
            ..Default::default()
        };
        for (key, number) in [
            ("BurstGapSeconds", 12),
            ("MaxQueueLength", 23),
            ("SessionIdleSeconds", 90),
        ] {
            let form = project_schema("quickPaste", schema("quickPaste", &quick));
            let keys: Vec<_> = form["fields"].as_array().unwrap().iter()
                .map(|field| field["key"].as_str().unwrap())
                .collect();
            assert_eq!(keys, [
                "ListLimit", "RememberSelection", "SelectionMemorySeconds",
                "BurstGapSeconds", "MaxQueueLength", "SessionIdleSeconds",
                #[cfg(target_os = "macos")]
                "EnableDeleteShortcut",
                "QuickPastePrimaryKey", "QuickPasteSecondaryKey", "QuickPasteDeleteKey",
                "QuickPasteFifoKey", "QuickPastePreviousKey", "QuickPasteNextKey",
            ]);
            let value = number_json(field(&form, key), number as f64);
            apply_quick_paste(&mut quick, &json!({(key): value}));
        }
        let serialized = serde_json::to_vec(&quick).unwrap();
        let saved: QuickPasteConfig = serde_json::from_slice(&serialized).unwrap();
        let form = project_schema("quickPaste", schema("quickPaste", &saved));
        assert_eq!(field(&form, "BurstGapSeconds")["value"], 12);
        assert_eq!(field(&form, "MaxQueueLength")["value"], 23);
        assert_eq!(field(&form, "SessionIdleSeconds")["value"], 90);
        assert_eq!(saved.mouse_wheel_trigger, "x2");
        assert_eq!(saved.list_limit, 8);
    }

    #[test]
    fn macos_settings_quick_keys_expose_only_supported_recorders() {
        let form = project_schema("quickPaste", schema("quickPaste", &Default::default()));
        let fields = form["fields"].as_array().unwrap();
        let recorders: Vec<_> = fields.iter()
            .filter(|field| field["formEditor"] == "hotkey")
            .map(|field| (field["key"].as_str().unwrap(), field["value"].as_str().unwrap()))
            .collect();
        assert_eq!(recorders, [
            ("QuickPastePrimaryKey", if cfg!(target_os = "macos") { "" } else { "D1" }),
            ("QuickPasteSecondaryKey", if cfg!(target_os = "macos") { "" } else { "D2" }),
            ("QuickPasteDeleteKey", "D"), ("QuickPasteFifoKey", "F"),
            ("QuickPastePreviousKey", "Q"), ("QuickPasteNextKey", "Down"),
        ]);
    }

    #[test]
    fn macos_settings_quick_paste_limits_and_memory_survive_reopening() {
        let mut quick = QuickPasteConfig::default();
        let initial_gap = quick.burst_gap_seconds;
        let initial_trigger = quick.mouse_wheel_trigger.clone();
        for (key, value) in [
            ("ListLimit", json!(12)),
            ("RememberSelection", json!(true)),
            ("SelectionMemorySeconds", json!(27)),
            #[cfg(target_os = "macos")]
            ("EnableDeleteShortcut", json!(false)),
        ] {
            let form = project_schema("quickPaste", schema("quickPaste", &quick));
            assert_eq!(field(&form, key)["key"], key);
            apply_quick_paste(&mut quick, &json!({(key): value}));
        }
        let saved: QuickPasteConfig =
            serde_json::from_value(serde_json::to_value(&quick).unwrap()).unwrap();
        let form = project_schema("quickPaste", schema("quickPaste", &saved));
        assert_eq!(field(&form, "ListLimit")["value"], 12);
        assert_eq!(field(&form, "RememberSelection")["value"], true);
        assert_eq!(field(&form, "SelectionMemorySeconds")["value"], 27);
        #[cfg(target_os = "macos")]
        assert_eq!(field(&form, "EnableDeleteShortcut")["value"], false);
        assert_eq!(saved.burst_gap_seconds, initial_gap);
        assert_eq!(saved.mouse_wheel_trigger, initial_trigger);
    }
}
