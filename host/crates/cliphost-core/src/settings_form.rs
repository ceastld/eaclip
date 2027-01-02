//! Settings catalog / form fields aligned with C# `SettingsFormFacade` + `ConfigFormFieldDto`.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use crate::i18n::{tr, Text};

use crate::dto::{ClipConfigDto, ClipListTabMode};
use crate::fifo::{
    DEFAULT_BURST_GAP_SECONDS, DEFAULT_MAX_QUEUE_LENGTH, DEFAULT_SESSION_IDLE_SECONDS,
};
use crate::quick_paste::{DEFAULT_LIST_LIMIT, MAX_LIST_LIMIT, MIN_LIST_LIMIT};

#[cfg(any(target_os = "macos", test))]
#[path = "macos_quick_keys.rs"]
pub mod macos_quick_keys;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct QuickPasteConfig {
    pub list_limit: i32,
    #[serde(default = "default_mouse_wheel_trigger")]
    pub mouse_wheel_trigger: String,
    pub remember_selection: bool,
    pub selection_memory_seconds: i32,
    pub shortcut1_action: String,
    pub shortcut2_action: String,
    pub enable_delete_shortcut: bool,
    pub enable_paste_enter_shortcut: bool,
    pub enable_fifo_shortcut: bool,
    #[serde(default)]
    pub action_keys: crate::quick_paste::QuickPasteKeys,
    pub burst_gap_seconds: i32,
    pub max_queue_length: i32,
    pub session_idle_seconds: i32,
}

impl Default for QuickPasteConfig {
    fn default() -> Self {
        Self {
            list_limit: DEFAULT_LIST_LIMIT,
            mouse_wheel_trigger: default_mouse_wheel_trigger(),
            remember_selection: true,
            selection_memory_seconds: 10,
            shortcut1_action: "Auto".into(),
            shortcut2_action: "Auto".into(),
            enable_delete_shortcut: true,
            enable_paste_enter_shortcut: true,
            enable_fifo_shortcut: true,
            action_keys: Default::default(),
            burst_gap_seconds: DEFAULT_BURST_GAP_SECONDS as i32,
            max_queue_length: DEFAULT_MAX_QUEUE_LENGTH as i32,
            session_idle_seconds: DEFAULT_SESSION_IDLE_SECONDS as i32,
        }
    }
}

impl QuickPasteConfig {
    pub fn effective_action_keys(&self) -> crate::quick_paste::QuickPasteKeys {
        let mut keys = self.action_keys.clone();
        if !self.enable_delete_shortcut { keys.delete.clear(); }
        if !self.enable_paste_enter_shortcut { keys.paste_enter.clear(); }
        if !self.enable_fifo_shortcut { keys.fifo.clear(); }
        keys
    }
}

fn default_mouse_wheel_trigger() -> String {
    "none".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct GlobalHotkeys {
    #[serde(default = "default_clip_hotkey")]
    pub hotkey_show_clipboard: String,
    #[serde(default = "default_favor_hotkey")]
    pub hotkey_favor_toggle: String,
    #[serde(default = "default_quick_paste_hotkey")]
    pub hotkey_quick_paste: String,
    #[serde(default = "default_super_menu_hotkey")]
    pub hotkey_super_menu: String,
    #[cfg(feature = "fusion")]
    #[serde(default)]
    pub capture_shortcuts: std::collections::BTreeMap<String, String>,
}

fn default_favor_hotkey() -> String {
    crate::global_hotkey::DEFAULT_FAVOR_TOGGLE.into()
}

fn default_clip_hotkey() -> String {
    crate::global_hotkey::DEFAULT_CLIP_TOGGLE.into()
}

fn default_quick_paste_hotkey() -> String {
    crate::global_hotkey::DEFAULT_QUICK_PASTE.into()
}

fn default_super_menu_hotkey() -> String {
    crate::global_hotkey::DEFAULT_SUPER_MENU.into()
}

impl Default for GlobalHotkeys {
    fn default() -> Self {
        Self {
            hotkey_show_clipboard: default_clip_hotkey(),
            hotkey_favor_toggle: default_favor_hotkey(),
            hotkey_quick_paste: default_quick_paste_hotkey(),
            hotkey_super_menu: default_super_menu_hotkey(),
            #[cfg(feature = "fusion")]
            capture_shortcuts: Default::default(),
        }
    }
}

fn field(
    key: &str,
    label: &str,
    description: &str,
    group: &str,
    input_type: &str,
    order: i32,
    value: Value,
) -> Value {
    json!({
        "key": key,
        "label": label,
        "description": description,
        "group": group,
        "inputType": if input_type == "checkbox" {
            "boolean"
        } else if input_type == "select" {
            "enum"
        } else {
            input_type
        },
        "order": order,
        "min": Value::Null,
        "max": Value::Null,
        "step": Value::Null,
        "presets": [],
        "options": [],
        "selectionItems": [],
        "stretchControl": false,
        "formEditor": "default",
        "value": value,
    })
}

fn number_field(
    key: &str,
    label: &str,
    description: &str,
    group: &str,
    order: i32,
    value: i32,
    min: i32,
    max: i32,
    step: i32,
) -> Value {
    let mut f = field(key, label, description, group, "number", order, json!(value));
    f["min"] = json!(min);
    f["max"] = json!(max);
    f["step"] = json!(step);
    f
}

fn enum_field(
    key: &str,
    label: &str,
    description: &str,
    group: &str,
    order: i32,
    value: &str,
    items: &[(&str, Text, Text)],
) -> Value {
    // Preserve the declared option spelling (e.g. iconText). Legacy C# enums
    // use lowercase keys even when their configuration value is PascalCase.
    let selected = items
        .iter()
        .find(|(key, _, _)| key.eq_ignore_ascii_case(value))
        .map(|(key, _, _)| json!(key))
        .unwrap_or_else(|| json!(value.to_lowercase()));
    let mut f = field(key, label, description, group, "enum", order, selected);
    f["options"] = json!(items.iter().map(|(k, _, _)| *k).collect::<Vec<_>>());
    f["selectionItems"] = json!(items
        .iter()
        .map(|(k, name, des)| json!({ "key": k, "name": name.get(), "des": des.get() }))
        .collect::<Vec<_>>());
    f
}

fn process_names_field(
    key: &str,
    label: &str,
    description: &str,
    group: &str,
    order: i32,
    value: &str,
) -> Value {
    let mut f = field(key, label, description, group, "text", order, json!(value));
    f["formEditor"] = json!("processnames");
    f["stretchControl"] = json!(true);
    f
}

const DISMISS_ITEMS: &[(&str, Text, Text)] = &[
    ("hide", Text("常规", "Normal"), Text("失去焦点后完全隐藏窗口。", "Hide the window completely when it loses focus.")),
    ("edgehide", Text("贴边", "Edge"), Text("窗口贴屏幕边缘时自动收起，鼠标移入边缘再次展开。", "Collapse at the screen edge; move the pointer to the edge to expand.")),
    ("fold", Text("折叠", "Fold"), Text("失去焦点后收成标题栏，鼠标移入再展开。", "Fold to the title bar when focus is lost; hover to expand.")),
];

const TOAST_PLACEMENT_ITEMS: &[(&str, Text, Text)] = &[
    ("bottomcenter", Text("屏幕底部居中", "Bottom center"), Text("在工作区底部水平居中显示提示。", "Show notifications at the bottom center of the work area.")),
    ("topright", Text("屏幕右上", "Top right"), Text("在工作区右上角显示提示。", "Show notifications at the top right of the work area.")),
    ("bottomright", Text("屏幕右下", "Bottom right"), Text("在工作区右下角显示提示。", "Show notifications at the bottom right of the work area.")),
];

const EXECUTE_MODE_ITEMS: &[(&str, Text, Text)] = &[
    ("singleclickpaste", Text("单击", "Click"), Text("单击列表项即粘贴。", "Click a list item to paste it.")),
    (
        "copythendoubleclickpaste",
        Text("复制＋双击", "Copy + 2×"),
        Text("第一次单击复制到剪贴板，第二次双击粘贴。", "Click to copy to the clipboard; double-click to paste."),
    ),
    ("doubleclickonly", Text("双击", "2× click"), Text("仅双击列表项时粘贴。", "Paste only when a list item is double-clicked.")),
];

const LAYOUT_DENSITY_ITEMS: &[(&str, Text, Text)] = &[
    ("compact", Text("紧凑", "Compact"), Text("默认列表间距。", "Default list spacing.")),
    ("relaxed", Text("宽松", "Relaxed"), Text("增大条目内边距与区块间距，便于阅读与点击。", "Add padding and space between sections for easier reading and clicking.")),
];

const SHOW_WINDOW_LOCATION_ITEMS: &[(&str, Text, Text)] = &[
    ("na", Text("自动，一般是上次位置", "Auto"), Text("", "")),
    ("centerscreen", Text("屏幕中心", "Center"), Text("", "")),
    ("mousearound", Text("鼠标周围", "Near cursor"), Text("", "")),
    ("mouserightbottom", Text("鼠标右下", "Below cursor"), Text("", "")),
];

// The Mac list used to restore the last frame unconditionally. Keep that
// default and the user's choice separate from the Windows trigger slots.
#[cfg(target_os = "macos")]
pub(crate) fn mac_clipboard_location(value: &str) -> Option<crate::window_place::ShowWindowLocation> {
    let (key, _, _) = SHOW_WINDOW_LOCATION_ITEMS.iter().find(|(key, _, _)| key.eq_ignore_ascii_case(value))?;
    crate::window_place::ShowWindowLocation::parse_cli(key)
}

#[cfg(target_os = "macos")]
pub(crate) fn with_mac_clipboard_location(mut form: Value, stored: Option<&str>) -> Value {
    if form["configId"] == "clip" {
        if let Some(location) = stored.and_then(mac_clipboard_location) {
            if let Some(field) = form["fields"].as_array_mut().and_then(|fields|
                fields.iter_mut().find(|field| field["key"] == "MacClipboardWindowLocation"))
            {
                field["value"] = json!(location.as_str().to_ascii_lowercase());
            }
        }
    }
    form
}

const NUMBER_KEY_PASTE_DESCRIPTION: Text = Text("按 1 至 9 粘贴对应条目，按 0 粘贴第 10 项。支持小键盘。", "Press 1–9 to paste an item or 0 for the tenth. Numpad keys also work.");

pub fn catalog() -> Value {
    json!({
        "configs": [
            { "id": "global", "label": tr("全局", "Global") },
            { "id": "trigger", "label": tr("触发", "Triggers") },
            { "id": "quickPaste", "label": tr("便捷粘贴", "Quick paste") },
            { "id": "clip", "label": tr("剪贴板", "Clipboard") },
            { "id": "panel", "label": tr("面板", "Panel") },
            { "id": "user", "label": tr("资源管理器", "Explorer") },
            { "id": "menu_global", "label": tr("超级菜单", "Super menu") },
            { "id": "menu_file", "label": tr("文件菜单", "File menu") },
            { "id": "dataLocation", "label": tr("数据管理", "Data") },
            { "id": "textAction", "label": tr("文本操作", "Text actions") }
        ]
    })
}

/// C# `SettingsFormFacade.ResolveConfigId` then `ConfigMap` / virtual page lookup.
pub fn resolve_form_config_id(raw: &str) -> String {
    let page = raw.trim().replace('.', "_");
    if page.eq_ignore_ascii_case("hotkeys") {
        return "trigger".into();
    }
    // C# `ResolveMenuSettingsConfigId` string patterns are ordinal (case-sensitive).
    match page.as_str() {
        "menu" | "menu_global" | "menu_favor" | "menu_window" => "menu_global".into(),
        "menu_file" => "menu_file".into(),
        _ => page,
    }
}

const KNOWN_FORM_IDS: &[(&str, &str)] = &[
    ("clip", "clip"),
    ("quickPaste", "quickPaste"),
    ("trigger", "trigger"),
    ("global", "global"),
    ("homeGlobal", "homeGlobal"),
    ("dataLocation", "dataLocation"),
    ("panel", "panel"),
    ("user", "user"),
    ("menu_global", "menu_global"),
    ("menu_file", "menu_file"),
    ("textAction", "textAction"),
];

/// C# `BuildForm` / `ApplyForm`: unknown → `Unknown config id: {resolved}`.
pub fn canonical_form_config_id(raw: &str) -> Result<String, String> {
    let resolved = resolve_form_config_id(raw);
    for (known, canonical) in KNOWN_FORM_IDS {
        if resolved.eq_ignore_ascii_case(known) {
            return Ok((*canonical).into());
        }
    }
    Err(format!("Unknown config id: {resolved}"))
}

pub fn build_form(
    config_id: &str,
    clip: &ClipConfigDto,
    quick_paste: &QuickPasteConfig,
    hotkeys: &GlobalHotkeys,
    data_root: &str,
    extras: &crate::extra_settings::ExtraSettings,
    filters: &[crate::dto::ClipFilterItemDto],
) -> Value {
    let (label, fields) = match config_id {
        "clip" => (tr("剪贴板", "Clipboard"), clip_fields(clip, filters)),
        "quickPaste" => (tr("便捷粘贴", "Quick paste"), quick_paste_fields(quick_paste, hotkeys)),
        "trigger" | "hotkeys" => (tr("触发", "Triggers"), trigger_fields(hotkeys, clip, quick_paste, &extras.menu_global)),
        "global" => (tr("全局", "Global"), crate::extra_settings::global_appearance_fields(&extras.global)),
        "homeGlobal" => (tr("系统", "System"), crate::extra_settings::home_global_fields(&extras.global)),
        "dataLocation" => (tr("数据管理", "Data"), data_location_fields(data_root)),
        "panel" => (tr("面板", "Panel"), crate::extra_settings::panel_fields(&extras.panel)),
        "user" => (tr("资源管理器", "Explorer"), crate::extra_settings::user_fields(&extras.user)),
        "menu_global" => (tr("超级菜单", "Super menu"), crate::extra_settings::menu_global_fields(&extras.menu_global)),
        "menu_file" => (tr("文件菜单", "File menu"), crate::extra_settings::file_menu_fields(&extras.file_menu)),
        "textAction" => (tr("文本操作", "Text actions"), Vec::new()),
        _ => (tr("全局", "Global"), crate::extra_settings::global_appearance_fields(&extras.global)),
    };
    json!({
        "configId": config_id,
        "configLabel": label,
        "fields": fields,
        "messages": [],
    })
}

fn clip_fields(cfg: &ClipConfigDto, filters: &[crate::dto::ClipFilterItemDto]) -> Vec<Value> {
    use crate::image_menu::{Placement, TOOLS};
    // C# `SettingsFormFacade.BuildFields(ClipConfig)` declaration order, then
    // `ExcludeFieldGroups(Const_Trigger)` + `InsertClipFilterItemsField` (Order 0 prepend).
    let mut fields = vec![
        {
            let mut filter = field(
                "FilterItems",
                tr("分类标签", "Tabs"),
                tr("剪贴板顶部分类选项（文本、图片、文件等）。可增删、改名、改类型与排序。置顶分栏由「单独显示置顶项」控制。", "Categories above the clipboard list (text, images, files, etc.). Add, remove, rename, change types or reorder them. The pinned tab is controlled by the separate pinned items option."),
                tr("列表筛选", "List filters"),
                "text",
                1,
                json!(crate::clip_filter::serialize_form_value(filters)),
            );
            filter["formEditor"] = json!("filterItems");
            filter["stretchControl"] = json!(true);
            filter
        },
        process_names_field(
            "BlackList",
            tr("黑名单", "Blocked apps"),
            tr("当前台进程为黑名单中的进程时，不收集剪贴板内容。进程名不区分大小写，可带或不带 .exe，多个用逗号或分号分隔。", "Skip clipboard capture while a listed process is in the foreground. Names are case-insensitive, with or without .exe; separate them with commas or semicolons."),
            tr("控制", "Behavior"),
            2,
            &cfg.black_list,
        ),
        {
            let mut max_items = number_field(
                "MaxItemSize",
                tr("记录历史条目上限", "History limit"),
                tr("仅约束非置顶历史；置顶不计入此上限。超出后大约每 10 秒自动清理较早的非置顶项；在设置中调低上限会先确认再永久删除超出部分。", "Limits unpinned history only. Older unpinned items are cleaned up about every 10 seconds. Lowering the limit asks for confirmation before permanently deleting excess items."),
                tr("控制", "Behavior"),
                3,
                cfg.max_item_size,
                1,
                1,
                1,
            );
            // C# `NumEditorProperty(1, double.MaxValue)` → `NormalizeNumericBoundMax` null.
            max_items["max"] = Value::Null;
            max_items["presets"] = json!([25.0, 100.0, 500.0, 9999.0]);
            max_items["formEditor"] = json!("numberPresets");
            max_items["stretchControl"] = json!(true);
            max_items
        },
        field(
            "ClearFilterWhileHide",
            tr("隐藏窗口后清空筛选", "Clear filters on hide"),
            "",
            tr("控制", "Behavior"),
            "checkbox",
            4,
            json!(cfg.clear_filter_while_hide),
        ),
        enum_field(
            "DismissBehavior",
            tr("隐藏方式", "Hide mode"),
            tr("失去焦点时的窗口表现：普通隐藏、贴边隐藏或自动折叠为标题栏。", "Hide, collapse at the screen edge, or fold to the title bar when focus is lost."),
            tr("控制", "Behavior"),
            5,
            &cfg.dismiss_behavior,
            DISMISS_ITEMS,
        ),
        field(
            "EnableNoFocusMode",
            tr("无焦点模式", "Keep app focus"),
            tr("开启时剪贴板窗口不抢焦点即可输入；关闭后打开窗口会激活并聚焦搜索框。", "Allow typing without taking focus. When off, opening the window activates it and focuses search."),
            tr("控制", "Behavior"),
            "checkbox",
            6,
            json!(cfg.enable_no_focus_mode),
        ),
        field(
            "AutoScrollToTop",
            tr("自动回到顶部", "Auto-return to top"),
            tr("隐藏后再次打开时回到顶部并清除上次选中，回车即执行第一项。固定、折叠、贴边或切到收藏时，列表无键盘、点击或滚动操作达到闲置时间后回到顶部；指针停在窗口上、窗口激活、编辑或弹层打开时不回顶。不清除搜索和筛选。", "When reopened after hiding, return to the top and clear the last selection, so Enter runs the first item. While pinned, folded, edge-hidden or showing favorites, return after no list keyboard, click or scroll activity for the idle time; never while the pointer is over the window, it is active, editing or a popup is open. Search and filters are kept."),
            tr("控制", "Behavior"),
            "checkbox",
            7,
            json!(cfg.auto_scroll_to_top),
        ),
        number_field(
            "AutoScrollToTopIdleSeconds",
            tr("闲置时间（秒）", "Idle time (s)"),
            tr("固定、折叠、贴边或切到收藏时的闲置时间；隐藏后再次打开不受此限制。范围为 1–86400 秒。", "Idle time while pinned, folded, edge-hidden or showing favorites; reopening after hiding always returns. Range: 1–86400 seconds."),
            tr("控制", "Behavior"),
            8,
            cfg.auto_scroll_to_top_idle_seconds as i32,
            1,
            86_400,
            1,
        ),
        field(
            "CollectQuickerSteps",
            tr("收集Quicker步骤", "Capture Quicker steps"),
            "",
            tr("复制", "Copy"),
            "checkbox",
            7,
            json!(cfg.collect_quicker_steps),
        ),
        field(
            "AllowDuplicateCopy",
            tr("允许重复复制", "Allow duplicates"),
            "",
            tr("复制", "Copy"),
            "checkbox",
            8,
            json!(cfg.allow_duplicate_copy),
        ),
        field(
            "ShowCopyMessage",
            tr("剪贴板改变时提示", "Copy alerts"),
            tr("EaClip 运行时，剪贴板内容改变会显示提示。可在下方选择提示位置。", "Show a notification when the clipboard changes while EaClip is running. Choose its position below."),
            tr("复制", "Copy"),
            "checkbox",
            9,
            json!(cfg.show_copy_message),
        ),
        enum_field(
            "CopyToastPlacement",
            tr("提示位置", "Alert position"),
            tr("剪贴板改变提示与宿主通知的屏幕位置。默认右下角；也可选右上或底部居中。", "Position of clipboard and host notifications. Defaults to bottom right; top right and bottom center are also available."),
            tr("复制", "Copy"),
            10,
            &cfg.copy_toast_placement,
            TOAST_PLACEMENT_ITEMS,
        ),
        field(
            "IgnoreWhiteSpace",
            tr("忽略空白剪贴板内容", "Skip blank content"),
            tr("当剪贴板内容是换行符, 制表符, 空白符等字符的时候, 忽略, 不收藏", "Skip content containing only whitespace, tabs or line breaks."),
            tr("复制", "Copy"),
            "checkbox",
            12,
            json!(cfg.ignore_white_space),
        ),
        #[cfg(windows)]
        field(
            "FetchBrowserOriginalImage",
            tr("复制网页图片时下载原图", "Download originals when copying web images"),
            tr("复制单张图片时，EaClip 会直接访问图片网址，不携带浏览器 Cookie。下载失败时保留剪贴板图片。",
               "EaClip contacts the image URL directly without browser cookies. If the download fails, it keeps the clipboard image."),
            tr("复制", "Copy"),
            "checkbox",
            11,
            json!(cfg.fetch_browser_original_image),
        ),
        field(
            "TextProcessExpresstion",
            tr("预处理表达式", "Preprocess"),
            tr(
                r#"保存前在本机处理文本。用 $={text}.Trim('"') 去掉首尾英文双引号，$${text}! 加叹号，$={text} 保留原文。固定文字会替换原文。留空、处理失败或结果为空时保留原文。"#,
                r#"Process text locally before saving. $={text}.Trim('"') strips double quotes from both ends, $${text}! adds an exclamation mark and $={text} keeps the original. Plain text replaces the original. Blank settings, failures and empty results keep the original."#,
            ),
            tr("复制", "Copy"),
            "text",
            13,
            json!(cfg.text_process_expression),
        ),
        number_field(
            "DefaultPasteDelay",
            tr("粘贴前延迟", "Paste delay (ms)"),
            tr("执行粘贴前的等待毫秒数，可避免目标窗口未就绪。", "Wait this many milliseconds before pasting so the target window can become ready."),
            tr("粘贴", "Paste"),
            14,
            cfg.default_paste_delay,
            0,
            2000,
            50,
        ),
        process_names_field(
            "UseShiftInsertToPasteProc",
            tr("使用 Shift+Insert 粘贴的进程", "Shift+Insert apps"),
            tr("所选进程会与内置默认项（如 cmd 和部分控制台窗口）合并生效。", "Selected processes are added to the built-in defaults, including cmd and some console windows."),
            tr("粘贴", "Paste"),
            15,
            &cfg.use_shift_insert_to_paste_proc,
        ),
        field(
            "PasteWithNewLine",
            tr("粘贴文本时自动换行", "Append newline"),
            "",
            tr("粘贴", "Paste"),
            "checkbox",
            16,
            json!(cfg.paste_with_new_line),
        ),
        field(
            "PlainTextPasteByDefault",
            tr("富文本默认处理方式", "Rich text mode"),
            tr("用于复制、粘贴和拖放；仅文字去掉格式及内嵌图片，独立图片、文件、动作步骤照常。", "Used for copy, paste and drag. Text only removes formatting and embedded images; standalone images, files and action steps keep their types."),
            tr("粘贴", "Paste"),
            "checkbox",
            17,
            json!(cfg.plain_text_paste_by_default),
        ),
        field(
            "StandardPaste",
            tr("默认规范粘贴", "Normalize paste"),
            "",
            tr("粘贴", "Paste"),
            "checkbox",
            18,
            json!(cfg.standard_paste),
        ),
        number_paste_field(cfg, 19),
        enum_field(
            "ClipListExecuteMode",
            tr("粘贴方式", "Paste on"),
            tr("单击粘贴、单击复制后双击粘贴，或仅双击粘贴。", "Click to paste, click to copy then double-click to paste, or double-click only."),
            tr("粘贴", "Paste"),
            20,
            cfg.clip_list_execute_mode_name(),
            EXECUTE_MODE_ITEMS,
        ),
        number_field(
            "ClipListFontSizePx",
            tr("列表字体大小", "List font size"),
            tr("调整剪贴板历史和收藏列表的正文字号，范围 10–24 px，默认 13 px。", "Text size in clipboard history and favorites, from 10 to 24 px. Default is 13 px."),
            tr("粘贴", "Paste"),
            21,
            cfg.clip_list_font_size_px,
            ClipConfigDto::MIN_LIST_FONT_SIZE_PX,
            ClipConfigDto::MAX_LIST_FONT_SIZE_PX,
            1,
        ),
        field(
            "ClipListSeparatePinnedUi",
            tr("单独分栏显示置顶项", "Pinned tab"),
            tr("开启后使用「置顶」分栏；关闭后置顶项混排于各分类列表。", "Show a Pinned tab when enabled; otherwise include pinned items in each category."),
            tr("粘贴", "Paste"),
            "boolean",
            22,
            json!(cfg.clip_list_separate_pinned_ui),
        ),
        field(
            "ClipListImageHoverPreviewEnabled",
            tr("图片与视频悬停预览", "Hover preview"),
            tr("悬停图片、GIF 或视频文件时显示预览。GIF 自动播放，视频点击后静音播放；关闭后保留文字提示。", "Preview images, GIFs and video files on hover. GIFs animate automatically; click a video to play it muted. Text tooltips remain when disabled."),
            tr("粘贴", "Paste"),
            "boolean",
            23,
            json!(cfg.clip_list_image_hover_preview_enabled),
        ),
        number_field(
            "ClipListImagePreviewMaxHeightPx",
            tr("列表图片预览最大高度", "Max image height"),
            tr("历史列表中图片缩略图的最大显示高度（像素）。", "Maximum height of image thumbnails in history, in pixels."),
            tr("粘贴", "Paste"),
            24,
            cfg.clip_list_image_preview_max_height_px,
            40,
            640,
            10,
        ),
        enum_field(
            "ClipListLayoutDensity",
            tr("列表布局密度", "Density"),
            tr("紧凑为默认列表间距；宽松模式增大条目内边距与标题/正文区块间距，便于阅读与点击。", "Compact uses the default spacing. Relaxed adds padding and space between title and content for easier reading and clicking."),
            tr("粘贴", "Paste"),
            25,
            &cfg.clip_list_layout_density,
            LAYOUT_DENSITY_ITEMS,
        ),
        field(
            "DoNotRemindOnClear",
            tr("清空时不提示", "Skip clear prompt"),
            "",
            tr("常规", "General"),
            "boolean",
            26,
            json!(cfg.do_not_remind_on_clear),
        ),
        number_field(
            "SplitLinesMaxCount",
            tr("按行拆分最大行数，超过了会提示", "Split prompt threshold"),
            tr("按行拆分为多条历史时，超过此行数将提示确认。", "Ask for confirmation when splitting text into more than this many history items."),
            tr("常规", "General"),
            27,
            cfg.split_lines_max_count,
            10,
            5000,
            10,
        ),
        field(
            "MaskSensitiveText",
            tr("遮挡疑似密码和密钥", "Mask passwords & keys"),
            if cfg!(target_os = "macos") {
                tr(
                    "遮挡收藏、收藏侧栏和搜索结果中的疑似密码和密钥。历史列表和编辑框仍可能显示原文。复制提示隐藏内容，悬停预览受到限制。开启遮挡会停止跨设备自动同步，关闭遮挡后需手动重新开启同步。",
                    "Mask suspected passwords and keys in favorites, the favorites sidebar and search results. History and editors may still show the original text. Copy notifications hide their contents and hover previews are limited. Automatic clipboard sync stops. Turn sync back on manually after turning masking off.",
                )
            } else {
                tr("在收藏列表和收藏侧栏中模糊遮挡疑似密码和密钥。剪贴板历史、悬浮预览和编辑框显示原文。", "Blur suspected passwords and keys in favorites lists and the favorites sidebar. Clipboard history, hover previews and editors show the original text.")
            },
            tr("常规", "General"),
            "boolean",
            28,
            json!(cfg.mask_sensitive_text),
        ),
        enum_field(
            "ClipListTabMode",
            tr("分类栏显示", "Tab style"),
            tr("仅显示图标时，悬停可查看分类名称。", "In icons-only mode, hover over a tab to see its name."),
            tr("列表筛选", "List filters"),
            29,
            cfg.clip_list_tab_mode.as_str(),
            &[
                (ClipListTabMode::Default.as_str(), Text("默认", "Default"), Text("", "")),
                (ClipListTabMode::IconText.as_str(), Text("图标和文字", "Icon and text"), Text("", "")),
                (ClipListTabMode::Icons.as_str(), Text("仅图标", "Icons only"), Text("", "")),
            ],
        ),
        // macOS has no Windows trigger page. Use the same persisted preference
        // in History & Tabs for the native status item's general shortcut.
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        field(
            "RememberClipboardTab",
            tr("重新打开时保留上次页签", "Keep the last tab when reopening"),
            tr("按 ⌥⌘V 时回到上次使用的历史或收藏页。菜单中指定的页签不受影响。", "Use ⌥⌘V to return to the last History or Favorites tab. Explicit menu commands still open the named tab."),
            tr("列表筛选", "List filters"),
            "boolean",
            30,
            json!(cfg.remember_clipboard_tab),
        ),
        #[cfg(target_os = "macos")]
        enum_field(
            "MacClipboardWindowLocation",
            tr("剪贴板窗口打开位置", "Clipboard window position"),
            tr("自动保留上次位置。其他选项使用鼠标所在的屏幕，也适用于收藏页。",
               "Auto keeps the last position. Other choices use the screen under the pointer, including when opening Favorites."),
            tr("列表筛选", "List filters"),
            31,
            "na",
            SHOW_WINDOW_LOCATION_ITEMS,
        ),
    ];
    let choices = [
        (Placement::Primary.token(), Text("一级菜单", "Main menu"), Text("", "")),
        (Placement::Secondary.token(), Text("图片工具", "Image tools"), Text("", "")),
        (Placement::Hidden.token(), Text("隐藏", "Hide"), Text("", "")),
    ];
    for tool in TOOLS {
        fields.push(enum_field(
            tool.field,
            tool.label.get(),
            "",
            tr("图片右键菜单", "Image context menu"),
            fields.len() as i32 + 1,
            tool.resolve(cfg.image_menu.get(tool.key)).token(),
            &choices,
        ));
    }
    // C# never puts ClipMonitorOn / EnableEdgeHide / UiThemeMode / FontFamilyString on this form.
    debug_assert!(!fields.iter().any(|f| {
        matches!(
            f.get("key").and_then(|v| v.as_str()),
            Some("ClipMonitorOn" | "EnableEdgeHide" | "UiThemeMode" | "FontFamilyString" | "ShowWindowLocation" | "UseWinVShortcut")
        )
    }));
    fields
}

fn wheel_field(cfg: &QuickPasteConfig, order: i32) -> Value {
    enum_field(
        "MouseWheelTrigger",
        tr("鼠标侧键 + 滚轮", "Side button + wheel"),
        tr("按住侧键并滚动以选取条目，松开粘贴，右键取消。单击侧键仍执行原操作。", "Hold and scroll to select. Release to paste or right-click to cancel. A click alone keeps its usual action."),
        tr("快捷键", "Shortcuts"),
        order,
        &cfg.mouse_wheel_trigger,
        &[
            ("none", Text("关闭", "Off"), Text("保留鼠标侧键原有行为。", "Keep the mouse side button's original behavior.")),
            ("x1", Text("鼠标侧键 X1", "X1"), Text("按住 X1 滚动滚轮打开或切换，松开 X1 粘贴，右键取消。", "Hold X1 and scroll to open or select; release X1 to paste; right-click to cancel.")),
            ("x2", Text("鼠标侧键 X2", "X2"), Text("按住 X2 滚动滚轮打开或切换，松开 X2 粘贴，右键取消。", "Hold X2 and scroll to open or select; release X2 to paste; right-click to cancel.")),
        ],
    )
}

fn number_paste_field(cfg: &ClipConfigDto, order: i32) -> Value {
    field(
        "UsingNumberKeyToPaste",
        tr("使用数字键进行粘贴", "Number-key paste"),
        NUMBER_KEY_PASTE_DESCRIPTION.get(),
        tr("粘贴", "Paste"),
        "checkbox",
        order,
        json!(cfg.using_number_key_to_paste),
    )
}

fn shortcut_field(entry: &crate::global_hotkey::Shortcut, hotkeys: &GlobalHotkeys, order: i32) -> Value {
    let mut hotkey = field(
        entry.key, entry.label.get(), entry.hint.get(), tr("全局快捷键", "Global shortcuts"),
        "text", order, json!(entry.chord(hotkeys, false)),
    );
    hotkey["formEditor"] = json!("hotkey");
    hotkey
}

fn quick_paste_fields(cfg: &QuickPasteConfig, hotkeys: &GlobalHotkeys) -> Vec<Value> {
    // Keep the original form keys for bridge clients. Native settings project both
    // triggers into the single shortcut editor.
    let mut quick = shortcut_field(crate::global_hotkey::shortcut("HotkeyQuickPaste").unwrap(), hotkeys, 1);
    quick["group"] = json!(tr("快捷键", "Shortcuts"));
    let mut fields = vec![
        quick,
        wheel_field(cfg, 2),
        number_field(
            "ListLimit",
            tr("非置顶条数", "Unpinned items"),
            tr("便捷粘贴浮窗中最多显示的最近（非置顶）剪贴板条目数；置顶条目全部排在末尾且不计入此上限。", "Maximum recent unpinned items in quick paste. All pinned items appear at the end and do not count toward this limit."),
            tr("常规", "General"),
            3,
            cfg.list_limit,
            MIN_LIST_LIMIT,
            MAX_LIST_LIMIT,
            1,
        ),
        field(
            "RememberSelection",
            tr("记忆选中项", "Remember selection"),
            tr("启用后，在记忆有效期内再次打开便捷粘贴时，自动切换到上次条目的下一项；关闭后每次从第一项开始。", "Within the memory duration, reopen quick paste at the item after the last selection. When off, always start at the first item."),
            tr("选择记忆", "Selection memory"),
            "checkbox",
            4,
            json!(cfg.remember_selection),
        ),
        number_field(
            "SelectionMemorySeconds",
            tr("记忆有效期（秒）", "Remember for (s)"),
            tr("启用记忆选中项时，在此秒数内再次打开时应用记忆；超时后回到第一项。", "Remember the selection for this many seconds; after that, return to the first item."),
            tr("选择记忆", "Selection memory"),
            5,
            cfg.selection_memory_seconds,
            0,
            300,
            1,
        ),
        number_field(
            "BurstGapSeconds",
            tr("爆发间隔（秒）", "Burst gap (s)"),
            tr("从终点往更早推断队列时，相邻两条创建时间超过该间隔则停止收入。", "Stop extending the queue backward when adjacent items were created farther apart than this interval."),
            tr("连续粘贴", "Paste queue"),
            6,
            cfg.burst_gap_seconds,
            0,
            300,
            1,
        ),
        number_field(
            "MaxQueueLength",
            tr("队列上限", "Queue limit"),
            tr("一次连续粘贴最多包含的条目数（含终点）。", "Maximum items in one sequential paste queue, including the final item."),
            tr("连续粘贴", "Paste queue"),
            7,
            cfg.max_queue_length,
            1,
            50,
            1,
        ),
        number_field(
            "SessionIdleSeconds",
            tr("空闲超时（秒）", "Idle timeout (s)"),
            tr("武装后若超过该时间没有下一次粘贴，则自动取消连续粘贴。", "Cancel sequential paste if no further paste occurs within this time after arming."),
            tr("连续粘贴", "Paste queue"),
            8,
            cfg.session_idle_seconds,
            10,
            600,
            1,
        ),
        #[cfg(target_os = "macos")]
        field(
            "EnableDeleteShortcut",
            tr("允许快捷键删除记录", "Allow shortcut deletion"),
            tr("在便捷粘贴中按删除操作键会立即删除选中记录并关闭预览。关闭此开关仍保留键位。", "The delete action immediately removes the selected item and closes Quick Paste. Turning it off keeps the key assignment."),
            tr("常规", "General"),
            "checkbox",
            9,
            json!(cfg.enable_delete_shortcut),
        ),
    ];
    {
        #[cfg(target_os = "macos")]
        let keys = macos_quick_keys::configured(cfg);
        #[cfg(not(target_os = "macos"))]
        let keys = cfg.effective_action_keys();
        let entries = [
            (tr("主要操作", "Primary action"), tr("选中项目的第一项操作，松开触发键执行。", "Select the first available item action.")),
            (tr("次要操作", "Secondary action"), tr("选中项目的第二项操作，松开触发键执行。", "Select the second available item action.")),
            (tr("删除当前项", "Delete item"), tr("立即删除当前选中的历史项。", "Immediately delete the selected history item.")),
            (tr("粘贴并回车", "Paste and Enter"), tr("松开触发键后粘贴，再发送 Enter。", "Paste and send Enter on release.")),
            (tr("顺序粘贴", "Sequential paste"), tr("准备以选中项为末尾的队列。", "Prepare a paste queue ending at the selected item.")),
            (tr("上一项", "Previous item"), tr("方向键 ↑ 始终可用。", "Up Arrow is always available.")),
            (tr("下一项", "Next item"), tr("方向键 ↓、重复触发键始终可用。", "Down Arrow and repeating the trigger remain available.")),
        ];
        for (index, (label, description)) in entries.into_iter().enumerate() {
            let key = crate::quick_paste::QUICK_PASTE_KEY_FIELDS[index];
            #[cfg(target_os = "macos")]
            if !macos_quick_keys::FIELDS.contains(&key) { continue; }
            #[cfg(target_os = "macos")]
            let description = if macos_quick_keys::unavailable(cfg, &keys, index) {
                tr("原键位不可用，已保留原配置。请录入 A–Z 或 F1–F20。", "The original key is unavailable. Its setting was kept. Record A–Z or F1–F20.")
            } else if index == 0 {
                tr("默认未分配。按键选择主操作，松开 ⌥ 执行面板显示的操作，如贴图或在 Finder 中定位。", "Unassigned by default. Select the primary action and release ⌥ to run the action shown, such as Pin or Reveal in Finder.")
            } else if index == 1 {
                tr("默认未分配。可选择次操作，如打开已显示的完整网址。数字 1、2 仍选择记录。", "Unassigned by default. Select the secondary action, such as opening a fully displayed URL. Digits 1 and 2 still select items.")
            } else if index == 2 {
                tr("需开启“允许快捷键删除记录”。按键立即删除，松开 ⌥ 不粘贴。", "Requires Allow shortcut deletion. Deletes immediately without pasting on release.")
            } else { description };
            let mut entry = field(key, label, description, tr("操作键", "Action keys"), "text",
                10 + index as i32, json!(keys.values()[index]));
            // Reuse the existing keyboard recorder, focus, per-key restore and clear.
            entry["formEditor"] = json!("hotkey");
            fields.push(entry);
        }
    }
    fields
}

fn trigger_fields(
    hotkeys: &GlobalHotkeys,
    clip: &ClipConfigDto,
    quick_paste: &QuickPasteConfig,
    menu: &crate::extra_settings::MenuGlobalSettings,
) -> Vec<Value> {
    use crate::global_hotkey::{shortcut, Command, SHORTCUTS};
    // Preserve the first seven fields and their order for existing clients.
    let win_v = shortcut("UseWinVShortcut").unwrap();
    let mut fields = vec![
        shortcut_field(shortcut("HotkeyClipToggle").unwrap(), hotkeys, 1),
        shortcut_field(shortcut("HotkeyFavorToggle").unwrap(), hotkeys, 2),
        shortcut_field(shortcut("HotkeySuperMenu").unwrap(), hotkeys, 3),
        enum_field(
            "ShowWindowLocation",
            tr("打开剪贴板窗口时的位置", "Window position"),
            tr("用快捷键或外部命令打开时，窗口会显示在这里。鼠标和键盘触发共用此设置。", "Choose where the window opens from a shortcut or external command. Mouse and keyboard triggers share this setting."),
            tr("触发", "Triggers"),
            4,
            &clip.show_window_location,
            SHOW_WINDOW_LOCATION_ITEMS,
        ),
        field(
            "RememberClipboardTab",
            tr("重新打开时保留上次页签", "Keep the last tab when reopening"),
            tr("上次停在收藏页时，再次唤起窗口仍显示收藏。指定打开剪贴板或收藏的命令不受影响。", "If you left the window on Favorites, it reopens there. Commands that specify Clipboard or Favorites still open that tab."),
            tr("触发", "Triggers"),
            "boolean",
            5,
            json!(clip.remember_clipboard_tab),
        ),
        field(
            win_v.key,
            win_v.label.get(),
            win_v.hint.get(),
            tr("触发", "Triggers"),
            "boolean",
            6,
            json!(clip.use_win_v_shortcut),
        ),
        field(
            "EnableVvTabTextInstruction",
            tr("文本指令 vv+Tab / vvv", "Type vv+Tab / vvv"),
            tr("在任意输入框输入 vv 后按 Tab，或连按三次 v，自动退格删除已输入字母并显示剪贴板窗口。需 EaClip 在运行。", "Type vv then Tab, or v three times, in any text field. EaClip removes the typed letters and opens the clipboard window. Requires EaClip running."),
            tr("触发", "Triggers"),
            "boolean",
            7,
            json!(clip.enable_vv_tab_text_instruction),
        ),
    ];
    for entry in SHORTCUTS {
        if matches!(entry.command, Command::Clipboard | Command::Favorites | Command::WinV | Command::SuperMenu) {
            continue;
        }
        fields.push(shortcut_field(entry, hotkeys, fields.len() as i32 + 1));
    }
    fields.push(wheel_field(quick_paste, fields.len() as i32 + 1));
    fields.push(number_paste_field(clip, fields.len() as i32 + 1));
    for mut field in crate::extra_settings::menu_global_fields(menu) {
        if matches!(field["key"].as_str(), Some("TopEdgeDock" | "TopEdgeDockDelay")) {
            field["order"] = json!(fields.len() + 1);
            fields.push(field);
        }
    }
    fields
}

fn data_location_fields(data_root: &str) -> Vec<Value> {
    vec![field(
        "dataFolder",
        tr("数据文件夹", "Data folder"),
        tr("首次启动会检测并直接使用旧版数据文件夹，之后记住该位置，不搬动已有数据。填写程序目录以外的绝对路径，保存时确认并重启；更改位置不会自动迁移数据。留空恢复默认 BetterClipTauri。", "First launch detects and uses the existing data folder, then remembers it. Enter an absolute path outside the program folder; saving asks for confirmation and restart. Changing the folder does not move data. Leave blank to restore BetterClipTauri."),
        tr("位置", "Location"),
        "folder",
        1,
        json!(data_root),
    )]
}

pub fn apply_quick_paste(cfg: &mut QuickPasteConfig, values: &Value) {
    if let Some(v @ ("none" | "x1" | "x2")) = values.get("MouseWheelTrigger").and_then(|v| v.as_str()) {
        cfg.mouse_wheel_trigger = v.into();
    }
    if let Some(v) = values.get("ListLimit").and_then(|v| v.as_i64()) {
        cfg.list_limit = crate::quick_paste::clamp_list_limit(v as i32);
    }
    if let Some(v) = values.get("RememberSelection").and_then(|v| v.as_bool()) {
        cfg.remember_selection = v;
    }
    if let Some(v) = values.get("SelectionMemorySeconds").and_then(|v| v.as_i64()) {
        cfg.selection_memory_seconds = (v as i32).clamp(0, 300);
    }
    if let Some(v) = values.get("EnableDeleteShortcut").and_then(|v| v.as_bool()) {
        cfg.enable_delete_shortcut = v;
    }
    if let Some(v) = values.get("EnablePasteEnterShortcut").and_then(|v| v.as_bool()) {
        cfg.enable_paste_enter_shortcut = v;
    }
    if let Some(v) = values.get("EnableFifoShortcut").and_then(|v| v.as_bool()) {
        cfg.enable_fifo_shortcut = v;
    }
    if let Some(v) = values.get("BurstGapSeconds").and_then(|v| v.as_i64()) {
        cfg.burst_gap_seconds = (v as i32).clamp(0, 300);
    }
    if let Some(v) = values.get("MaxQueueLength").and_then(|v| v.as_i64()) {
        cfg.max_queue_length = crate::fifo::clamp_max_queue_length(v as usize) as i32;
    }
    if let Some(v) = values.get("SessionIdleSeconds").and_then(|v| v.as_i64()) {
        cfg.session_idle_seconds = crate::fifo::clamp_session_idle_seconds(v as u32) as i32;
    }
}


/// Apply a settings edit atomically, including the trigger's main key.
pub fn apply_quick_paste_keys(
    cfg: &mut QuickPasteConfig, values: &Value, trigger: &str, trigger_changed: bool,
) -> Result<(), String> {
    let mut pending = cfg.effective_action_keys();
    let reset = values.get("ResetQuickPasteKeys").and_then(Value::as_bool) == Some(true);
    if reset { pending = Default::default(); }
    let mut touched = reset;
    for key in crate::quick_paste::QUICK_PASTE_KEY_FIELDS {
        if let Some(raw) = values.get(key) {
            let value = raw.as_str().ok_or_else(|| tr("操作键必须是单键。", "Action key must be a single key.").to_string())?;
            pending.set_field(key, value);
            touched = true;
        }
    }
    if touched || trigger_changed {
        pending.validate(trigger)?;
    }
    if touched {
        for (key, value) in crate::quick_paste::QUICK_PASTE_KEY_FIELDS.into_iter()
            .zip(pending.values().map(crate::global_hotkey::normalize)) {
            pending.set_field(key, &value);
        }
        cfg.enable_delete_shortcut = !pending.delete.is_empty();
        cfg.enable_paste_enter_shortcut = !pending.paste_enter.is_empty();
        cfg.enable_fifo_shortcut = !pending.fifo.is_empty();
        cfg.action_keys = pending;
    }
    Ok(())
}

pub fn apply_hotkeys(hotkeys: &mut GlobalHotkeys, values: &Value) {
    for entry in crate::global_hotkey::SHORTCUTS {
        entry.apply(hotkeys, values);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::{ClipConfigDto, ClipFilterItemDto};
    use crate::extra_settings::ExtraSettings;

    #[test]
    fn catalog_matches_csharp_page_ids() {
        let ids: Vec<_> = catalog()["configs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            ids,
            vec![
                "global",
                "trigger",
                "quickPaste",
                "clip",
                "panel",
                "user",
                "menu_global",
                "menu_file",
                "dataLocation",
                "textAction",
            ]
        );
        assert!(!ids.iter().any(|id| id == "homeGlobal" || id == "hotkeys"));
    }

    #[test]
    fn data_management_renames_the_category_without_changing_its_folder_contract() {
        let catalog = catalog();
        let page = catalog["configs"].as_array().unwrap().iter()
            .find(|page| page["id"] == "dataLocation").unwrap();
        assert!(matches!(page["label"].as_str(), Some("数据管理" | "Data management")));
        let form = build_form("dataLocation", &ClipConfigDto::default(), &QuickPasteConfig::default(),
            &GlobalHotkeys::default(), "D:/fixture-data", &ExtraSettings::default(), &[]);
        assert_eq!(form["configId"], "dataLocation");
        assert!(matches!(form["configLabel"].as_str(), Some("数据管理" | "Data management")));
        assert_eq!(form["fields"][0]["key"], "dataFolder");
        assert_eq!(form["fields"][0]["inputType"], "folder");
        assert_eq!(form["fields"][0]["value"], "D:/fixture-data");
        assert!(matches!(form["fields"][0]["label"].as_str(), Some("数据文件夹" | "Data folder")));
    }

    #[test]
    fn clip_form_uses_frontend_input_types_and_filter_items() {
        let form = build_form(
            "clip",
            &ClipConfigDto::default(),
            &QuickPasteConfig::default(),
            &GlobalHotkeys::default(),
            "D:/tmp",
            &ExtraSettings::default(),
            &[ClipFilterItemDto {
                id: "text".into(),
                display_name: "文本".into(),
                r#type: "text".into(),
                item_type: 0,
                star_type: 0,
                icon: String::new(),
            }],
        );
        assert_eq!(form["configId"], "clip");
        let fields = form["fields"].as_array().unwrap();
        assert_eq!(fields[0]["key"], "FilterItems");
        assert_eq!(fields[0]["formEditor"], "filterItems");
        assert!(fields[0]["value"].as_str().unwrap().contains("\"displayName\":\"文本\""));
        for field in fields {
            let input = field["inputType"].as_str().unwrap();
            assert!(
                matches!(input, "boolean" | "number" | "text" | "enum" | "folder"),
                "unexpected inputType {input} on {}",
                field["key"]
            );
        }
        assert!(fields.iter().any(|f| f["key"] == "IgnoreWhiteSpace" && f["inputType"] == "boolean"));
        assert!(!fields.iter().any(|f| f["group"] == "触发"));
        let keys: Vec<_> = fields
            .iter()
            .map(|f| f["key"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            keys,
            [
                "FilterItems",
                "BlackList",
                "MaxItemSize",
                "ClearFilterWhileHide",
                "DismissBehavior",
                "EnableNoFocusMode",
                "AutoScrollToTop",
                "AutoScrollToTopIdleSeconds",
                "CollectQuickerSteps",
                "AllowDuplicateCopy",
                "ShowCopyMessage",
                "CopyToastPlacement",
                "IgnoreWhiteSpace",
                #[cfg(windows)]
                "FetchBrowserOriginalImage",
                "TextProcessExpresstion",
                "DefaultPasteDelay",
                "UseShiftInsertToPasteProc",
                "PasteWithNewLine",
                "PlainTextPasteByDefault",
                "StandardPaste",
                "UsingNumberKeyToPaste",
                "ClipListExecuteMode",
                "ClipListFontSizePx",
                "ClipListSeparatePinnedUi",
                "ClipListImageHoverPreviewEnabled",
                "ClipListImagePreviewMaxHeightPx",
                "ClipListLayoutDensity",
                "DoNotRemindOnClear",
                "SplitLinesMaxCount",
                "MaskSensitiveText",
                "ClipListTabMode",
                #[cfg(all(target_os = "macos", feature = "fusion"))]
                "RememberClipboardTab",
                #[cfg(target_os = "macos")]
                "MacClipboardWindowLocation",
            ].into_iter().chain(crate::image_menu::TOOLS.iter().map(|tool| tool.field)).collect::<Vec<_>>()
        );
        assert!(!keys.iter().any(|k| {
            matches!(
                k.as_str(),
                "ClipMonitorOn" | "EnableEdgeHide" | "UiThemeMode" | "FontFamilyString" | "ShowWindowLocation"
            )
        }));
        let font = fields.iter().find(|f| f["key"] == "ClipListFontSizePx").unwrap();
        assert_eq!(font["inputType"], "number");
        assert_eq!(font["value"], 13);
        assert_eq!(font["min"], 10);
        assert_eq!(font["max"], 24);
        assert_eq!(font["step"], 1);
        let max_item = fields.iter().find(|f| f["key"] == "MaxItemSize").unwrap();
        assert_eq!(max_item["formEditor"], "numberPresets");
        assert!(max_item["max"].is_null());
        assert_eq!(max_item["presets"], json!([25.0, 100.0, 500.0, 9999.0]));
        let dismiss = fields.iter().find(|f| f["key"] == "DismissBehavior").unwrap();
        assert_eq!(dismiss["value"], "hide");
        assert_eq!(dismiss["options"][0], "hide");
        assert_eq!(dismiss["options"][1], "edgehide");
        let auto_scroll = fields.iter().find(|f| f["key"] == "AutoScrollToTop").unwrap();
        assert_eq!(auto_scroll["inputType"], "boolean");
        assert_eq!(auto_scroll["value"], true);
        assert_eq!(auto_scroll["group"], dismiss["group"]);
        let idle = fields.iter().find(|f| f["key"] == "AutoScrollToTopIdleSeconds").unwrap();
        assert_eq!(idle["inputType"], "number");
        assert_eq!(idle["value"], 60);
        assert_eq!(idle["min"], 1);
        assert_eq!(idle["max"], 86_400);
        assert_eq!(idle["step"], 1);
        assert_eq!(idle["group"], dismiss["group"]);
        assert_eq!(
            fields.iter().find(|f| f["key"] == "BlackList").unwrap()["formEditor"],
            "processnames"
        );
        assert_eq!(
            fields.iter().find(|f| f["key"] == "SplitLinesMaxCount").unwrap()["min"],
            10
        );
        assert_eq!(
            fields
                .iter()
                .find(|f| f["key"] == "DefaultPasteDelay")
                .unwrap()["step"],
            50
        );
    }

    #[test]
    fn clip_form_keeps_legacy_action_private_and_describes_local_processing() {
        let config: ClipConfigDto = serde_json::from_value(json!({
            "ClipChangedActionId": "legacy-id",
            "TextProcessExpresstion": "$${text}!",
        })).unwrap();
        let fields = clip_fields(&config, &[]);
        assert!(!fields.iter().any(|field| field["key"] == "ClipChangedActionId"));
        assert!(!serde_json::to_string(&fields).unwrap().contains("legacy-id"));
        assert_eq!(config.clip_changed_action_id, "legacy-id");
        let preprocess = fields.iter().find(|field| field["key"] == "TextProcessExpresstion").unwrap();
        assert_eq!(preprocess["value"], "$${text}!");
        let description = preprocess["description"].as_str().unwrap();
        assert!(description.contains("$${text}!"));
        assert!(description.contains(r#"$={text}.Trim('"')"#));
        assert!(!description.contains("Quicker"));
        assert!(fields.iter().any(|field| field["key"] == "ShowCopyMessage"));
    }

    #[test]
    fn trigger_form_carries_win_v_and_favor_hotkey() {
        let form = build_form(
            "trigger",
            &ClipConfigDto::default(),
            &QuickPasteConfig::default(),
            &GlobalHotkeys::default(),
            "D:/tmp",
            &ExtraSettings::default(),
            &[],
        );
        let keys: Vec<_> = form["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["key"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            &keys[..7],
            vec![
                "HotkeyClipToggle",
                "HotkeyFavorToggle",
                "HotkeySuperMenu",
                "ShowWindowLocation",
                "RememberClipboardTab",
                "UseWinVShortcut",
                "EnableVvTabTextInstruction",
            ]
        );
        assert_eq!(form["fields"][0]["value"], "Ctrl+Oem3");
        assert_eq!(form["fields"][1]["value"], "Ctrl+Shift+Oem3");
        assert_eq!(form["fields"][2]["value"], "Win+Oem3");
        assert_eq!(form["fields"][2]["formEditor"], "hotkey");
        assert_eq!(form["fields"][3]["value"], "mouserightbottom");
        assert_eq!(form["fields"][3]["options"][3], "mouserightbottom");
        assert_eq!(form["fields"][4]["inputType"], "boolean");
        assert_eq!(form["fields"][4]["value"], false);
    }

    #[test]
    fn quick_paste_form_omits_browsable_false_shortcuts_like_csharp() {
        let form = build_form(
            "quickPaste",
            &ClipConfigDto::default(),
            &QuickPasteConfig::default(),
            &GlobalHotkeys::default(),
            "D:/tmp",
            &ExtraSettings::default(),
            &[],
        );
        let keys: Vec<_> = form["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["key"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            keys,
            vec![
                "HotkeyQuickPaste",
                "MouseWheelTrigger",
                "ListLimit",
                "RememberSelection",
                "SelectionMemorySeconds",
                "BurstGapSeconds",
                "MaxQueueLength",
                "SessionIdleSeconds",
                #[cfg(target_os = "macos")]
                "EnableDeleteShortcut",
                "QuickPastePrimaryKey",
                "QuickPasteSecondaryKey",
                "QuickPasteDeleteKey",
                #[cfg(not(target_os = "macos"))]
                "QuickPasteEnterKey",
                "QuickPasteFifoKey",
                "QuickPastePreviousKey",
                "QuickPasteNextKey",
            ]
        );
        assert_eq!(form["fields"][0]["formEditor"], "hotkey");
        assert_eq!(form["fields"][0]["group"], "快捷键");
        assert!(!keys.iter().any(|k| {
            matches!(
                k.as_str(),
                "EnablePasteEnterShortcut"
                    | "EnableFifoShortcut"
                    | "Shortcut1Action"
                    | "Shortcut2Action"
            )
        }));
    }

    #[test]
    fn quick_paste_old_json_defaults_mouse_trigger_without_resetting_values() {
        let previous = QuickPasteConfig {
            list_limit: 12,
            remember_selection: false,
            selection_memory_seconds: 45,
            burst_gap_seconds: 8,
            ..QuickPasteConfig::default()
        };
        let mut old_json = serde_json::to_value(&previous).unwrap();
        old_json.as_object_mut().unwrap().remove("MouseWheelTrigger");
        let restored: QuickPasteConfig = serde_json::from_value(old_json.clone()).unwrap();
        assert_eq!(restored.mouse_wheel_trigger, "none");
        let mut restored_json = serde_json::to_value(restored).unwrap();
        restored_json.as_object_mut().unwrap().remove("MouseWheelTrigger");
        assert_eq!(restored_json, old_json, "adding the trigger must preserve all existing settings");
    }


    #[test]
    fn quick_paste_keymap_is_compatible_and_validated_as_a_transaction() {
        let original = QuickPasteConfig::default();
        let mut old_json = serde_json::to_value(&original).unwrap();
        old_json.as_object_mut().unwrap().remove("ActionKeys");
        let mut cfg: QuickPasteConfig = serde_json::from_value(old_json).unwrap();
        assert_eq!(cfg.action_keys, original.action_keys);
        for values in [
            json!({"QuickPastePrimaryKey": "Ctrl+A"}),
            json!({"QuickPastePrimaryKey": "Escape"}),
            json!({"QuickPastePrimaryKey": "D"}),
            json!({"QuickPastePrimaryKey": "V"}),
            json!({"QuickPastePrimaryKey": "Up"}),
        ] {
            assert!(apply_quick_paste_keys(&mut cfg, &values, "Win+V", false).is_err(), "{values}");
            assert_eq!(cfg.action_keys, original.action_keys);
        }
        apply_quick_paste_keys(&mut cfg,
            &json!({"QuickPastePrimaryKey": "2", "QuickPasteSecondaryKey": "1", "QuickPasteDeleteKey": ""}),
            "Win+V", false).unwrap();
        assert_eq!(cfg.action_keys.primary, "D2");
        assert_eq!(cfg.action_keys.secondary, "D1");
        assert!(!cfg.enable_delete_shortcut);
        let saved: QuickPasteConfig = serde_json::from_value(serde_json::to_value(&cfg).unwrap()).unwrap();
        assert_eq!(saved.action_keys, cfg.action_keys);
        apply_quick_paste_keys(&mut cfg, &json!({"ResetQuickPasteKeys": true}), "Win+V", false).unwrap();
        assert_eq!(cfg.action_keys, original.action_keys);
        assert!(cfg.enable_delete_shortcut);
        assert!(apply_quick_paste_keys(&mut cfg, &json!({}), "Win+D", true).is_err());
    }

    #[test]
    fn quick_paste_mouse_trigger_form_and_save_accept_only_known_values() {
        let mut config = QuickPasteConfig::default();
        for selected in ["none", "x1", "x2"] {
            apply_quick_paste(&mut config, &json!({ "MouseWheelTrigger": selected }));
            let saved = serde_json::to_value(&config).unwrap();
            assert_eq!(saved["MouseWheelTrigger"], selected);
            config = serde_json::from_value(saved).unwrap();
            let form = build_form(
                "quickPaste",
                &ClipConfigDto::default(),
                &config,
                &GlobalHotkeys::default(),
                "D:/tmp",
                &ExtraSettings::default(),
                &[],
            );
            let field = form["fields"].as_array().unwrap().iter()
                .find(|field| field["key"] == "MouseWheelTrigger").unwrap();
            assert_eq!(field["inputType"], "enum");
            assert_eq!(field["value"], selected);
            assert_eq!(field["options"], json!(["none", "x1", "x2"]));
            assert_eq!(field["selectionItems"][0]["name"], "关闭");
        }
        for invalid in [json!("x3"), json!("X1"), json!(""), Value::Null, json!(1), json!(true)] {
            apply_quick_paste(&mut config, &json!({ "MouseWheelTrigger": invalid }));
            assert_eq!(config.mouse_wheel_trigger, "x2", "invalid input must retain the saved trigger");
        }
    }

    #[test]
    fn default_hotkeys_match_csharp_global_config() {
        let hotkeys = GlobalHotkeys::default();
        assert_eq!(hotkeys.hotkey_show_clipboard, "Ctrl+Oem3");
        assert_eq!(hotkeys.hotkey_favor_toggle, "Ctrl+Shift+Oem3");
        assert_eq!(hotkeys.hotkey_quick_paste, "Alt+Oem3");
        assert_eq!(hotkeys.hotkey_super_menu, "Win+Oem3");
    }

    #[test]
    fn apply_hotkeys_normalizes_backtick_alias_and_allows_empty() {
        let mut hotkeys = GlobalHotkeys::default();
        apply_hotkeys(
            &mut hotkeys,
            &json!({
                "HotkeyClipToggle": "Ctrl+`",
                "HotkeyFavorToggle": "Ctrl+Shift+`",
                "HotkeyQuickPaste": "",
                "HotkeySuperMenu": "Win+`"
            }),
        );
        assert_eq!(hotkeys.hotkey_show_clipboard, "Ctrl+Oem3");
        assert_eq!(hotkeys.hotkey_favor_toggle, "Ctrl+Shift+Oem3");
        assert_eq!(hotkeys.hotkey_quick_paste, "");
        assert_eq!(hotkeys.hotkey_super_menu, "Win+Oem3");
        apply_hotkeys(&mut hotkeys, &json!({"HotkeySuperMenu":""}));
        assert_eq!(hotkeys.hotkey_super_menu, "");
    }

    #[test]
    fn canonical_form_config_id_matches_csharp_resolve_and_unknown() {
        assert_eq!(canonical_form_config_id("CLIP").unwrap(), "clip");
        assert_eq!(canonical_form_config_id("hotkeys").unwrap(), "trigger");
        assert_eq!(canonical_form_config_id("menu.favor").unwrap(), "menu_global");
        assert_eq!(canonical_form_config_id("MENU_FILE").unwrap(), "menu_file");
        assert_eq!(
            canonical_form_config_id("clip_filter").unwrap_err(),
            "Unknown config id: clip_filter"
        );
        assert_eq!(
            canonical_form_config_id("nope").unwrap_err(),
            "Unknown config id: nope"
        );
    }
}
