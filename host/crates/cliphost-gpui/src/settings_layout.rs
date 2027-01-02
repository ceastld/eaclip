//! Present existing controls by task. The shared layout has no defaults, values or save rules.
use super::*;

#[derive(serde::Deserialize)]
pub(super) struct Section {
    title: [String; 2],
    hint: Option<[String; 2]>,
    pub(super) anchor: Option<String>,
    pub(super) aliases: Option<String>,
    pub(super) keys: Vec<String>,
    #[cfg(all(windows, feature = "fusion"))]
    #[serde(default)]
    pub(super) flows: Vec<String>,
}

impl Section {
    pub(super) fn title(&self) -> &str {
        #[cfg(target_os = "macos")]
        match self.keys.first().map(String::as_str) {
            Some("ClipListExecuteMode") => return tr("复制操作", "Copy actions"),
            Some("ClipListImageHoverPreviewEnabled") => return tr("图片预览", "Image previews"),
            Some("DismissBehavior") => return tr("列表滚动", "Scrolling"),
            _ => {}
        }
        tr(&self.title[0], &self.title[1])
    }

    // The leading field is stable across locale changes.
    fn disclosure(&self) -> Option<Disclosure<'_>> {
        let hint = self.hint.as_ref()?;
        Some(Disclosure {
            id: self.keys.first()?,
            title: self.title(),
            hint: tr(&hint[0], &hint[1]),
        })
    }
}

#[derive(serde::Deserialize)]
struct Layout {
    sections: HashMap<String, Vec<Section>>,
    pages: HashMap<String, [String; 2]>,
    terms: HashMap<String, Term>,
}

#[derive(serde::Deserialize)]
pub(super) struct Term {
    label: Option<[String; 2]>,
    pub(super) aliases: Option<String>,
}

impl Term {
    pub(super) fn label(&self) -> Option<&str> {
        self.label.as_ref().map(|pair| tr(&pair[0], &pair[1]))
    }
}

fn layout() -> &'static Layout {
    static LAYOUT: OnceLock<Layout> = OnceLock::new();
    LAYOUT.get_or_init(|| {
        let mut layout: Layout = serde_json::from_str(include_str!("../../../../ui-design/settings-layout.json"))
            .expect("valid built-in settings layout");
        if let Some(sections) = layout.sections.get_mut("trigger") {
            // The shared shortcut catalog includes capture fields with fusion.
            // Platform-specific page visibility is applied by the native UI.
            sections.retain(|section| section.anchor.as_deref() != Some("capture") || cfg!(feature = "fusion"));
        }
        #[cfg(target_os = "macos")]
        if let Some(term) = layout.terms.get_mut("ClipListExecuteMode") {
            term.label = None;
            term.aliases = Some("常用设置 Frequently used 点击操作 单击复制 双击复制 鼠标 click double click".into());
        }
        #[cfg(target_os = "macos")]
        if let Some(term) = layout.terms.get_mut("MaskSensitiveText") {
            // The shared label limits the scope to favorites on Windows.
            // Use the form label for both compact and standalone Mac settings.
            term.label = None;
            term.aliases.get_or_insert_with(String::new).push_str(
                " 隐私遮挡 敏感文字 敏感信息 搜索结果 复制提示 悬停预览 自动同步 privacy masking search results copy notifications hover previews automatic sync",
            );
        }
        #[cfg(target_os = "macos")]
        if let Some(sections) = layout.sections.get_mut("quickPaste") {
            for section in sections {
                section.keys.retain(|key| {
                    !cliphost_core::quick_paste::QUICK_PASTE_KEY_FIELDS.contains(&key.as_str())
                        || cliphost_core::settings_form::macos_quick_keys::FIELDS.contains(&key.as_str())
                });
            }
        }
        #[cfg(target_os = "macos")]
        if let Some(list) = layout.sections.get_mut("quickPaste").and_then(|sections| {
            sections.iter_mut().find(|s| s.keys.iter().any(|key| key == "ListLimit"))
        }) {
            list.keys.push("EnableDeleteShortcut".into());
        }
        #[cfg(not(windows))]
        if let Some(sections) = layout.sections.get_mut("clip") {
            for section in sections {
                section.keys.retain(|key| key != "FetchBrowserOriginalImage");
            }
        }
        #[cfg(target_os = "macos")]
        if let Some(tabs) = layout.sections.get_mut("clip").and_then(|sections| {
            sections.iter_mut().find(|s| s.keys.iter().any(|key| key == "ClipListTabMode"))
        }) {
            #[cfg(feature = "fusion")]
            tabs.keys.push("RememberClipboardTab".into());
            tabs.keys.push("MacClipboardWindowLocation".into());
        }
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        if let Some(recognition) = layout.sections.get_mut("clip").and_then(|sections| {
            sections.iter_mut().find(|s| s.keys.iter().any(|key| key == "ImageMenuBarcode"))
        }) {
            recognition.keys.push("ImageMenuTable".into());
        }
        #[cfg(not(feature = "fusion"))]
        if let Some(sections) = layout.sections.get_mut("clip") {
            for section in sections {
                section.keys.retain(|key| !key.starts_with("ImageMenu")
                    || cliphost_core::image_menu::TOOLS.iter().any(|tool| tool.field == key));
            }
        }
        layout
    })
}

pub(super) fn sections(page: &str) -> &'static [Section] {
    layout()
        .sections
        .get(page)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

pub(super) fn term(key: &str) -> Option<&'static Term> {
    layout().terms.get(key)
}

pub(super) fn section(page: &str, key: &str) -> Option<&'static Section> {
    sections(page)
        .iter()
        .find(|section| section.keys.iter().any(|k| k == key))
}

pub(super) fn page_label(id: &str) -> Option<&'static str> {
    #[cfg(all(windows, feature = "fusion"))]
    if id == "trigger" { return Some(tr("动作与触发", "Actions & triggers")); }
    let labels = layout()
        .pages
        .get(if id == SYSTEM_PAGE { "global" } else { id })?;
    Some(tr(&labels[0], &labels[1]))
}

#[derive(Clone, Copy)]
pub(super) struct Disclosure<'a> {
    pub(super) id: &'a str,
    title: &'a str,
    hint: &'a str,
}

fn quick_help() -> Disclosure<'static> {
    Disclosure {
        id: "quick-help",
        title: tr("默认操作键说明", "Default-key guide"),
        hint: tr(
            "选取、连续粘贴与取消的按键说明",
            "Selecting, queuing and cancelling",
        ),
    }
}

#[derive(Default)]
pub(super) struct DisclosureState {
    open: HashSet<&'static str>,
    pub(super) reveal: Option<&'static str>,
    focus: HashMap<&'static str, FocusHandle>,
}

pub(super) struct Group<'a> {
    pub(super) title: &'a str,
    pub(super) anchor: Option<&'static str>,
    pub(super) disclosure: Option<Disclosure<'static>>,
    pub(super) fields: Vec<&'a Value>,
}

fn groups<'a>(
    page: &str,
    fields: &'a [Value],
    standalone: bool,
    search: Option<&HashSet<String>>,
    capture_enabled: bool,
) -> Vec<Group<'a>> {
    let mut remaining: Vec<_> = fields
        .iter()
        .filter(|field| {
            let key = field["key"].as_str().unwrap_or_default();
            (capture_enabled || !capture_field(page, key))
                && !(page == "menu_global" && key == "ShowSettingItem")
                && !(standalone && super::settings_triggers::moved_to_trigger(page, key))
                && search.is_none_or(|keys| keys.contains(key))
        })
        .collect();
    let mut groups: Vec<Group> = Vec::new();
    if standalone {
        for section in sections(page) {
            let mut items = Vec::new();
            for key in &section.keys {
                if let Some(index) = remaining.iter().position(|field| field["key"] == *key) {
                    items.push(remaining.remove(index));
                }
            }
            if items.is_empty() {
                continue;
            }
            groups.push(Group {
                title: section.title(),
                anchor: section.anchor.as_deref(),
                disclosure: section.disclosure().filter(|_| search.is_none()),
                fields: items,
            });
        }
        if page == "quickPaste" && search.is_none() && !groups.is_empty() {
            groups.push(Group {
                title: quick_help().title,
                anchor: None,
                disclosure: Some(quick_help()),
                fields: Vec::new(),
            });
        }
    }
    // Preserve embedded projections and any new fields not yet in the layout.
    for field in remaining {
        let title = field["group"].as_str().unwrap_or_default();
        match groups.last_mut() {
            Some(group) if group.title == title && group.disclosure.is_none() => {
                group.fields.push(field)
            }
            _ => groups.push(Group {
                title,
                anchor: None,
                disclosure: None,
                fields: vec![field],
            }),
        }
    }
    groups
}

impl SettingsForm {
    pub(super) fn groups(&self) -> Vec<Group<'_>> {
        let mut groups = groups(
            &self.config_id,
            &self.fields,
            self.standalone_window && !self.compact,
            self.search_keys.as_ref(),
            self.host.capture_enabled(),
        );
        if self.show_clipboard_page() {
            groups.retain(|group| self.clipboard_page.shares_view(ClipboardPage::from_anchor(group.anchor)));
        }
        #[cfg(target_os = "macos")]
        if self.config_id == "quickPaste" {
            // The empty disclosure is the Windows keyboard and mouse guide.
            groups.retain(|group| !group.fields.is_empty());
            for group in &mut groups {
                group.disclosure = None;
            }
        }
        if self.show_trigger_tabs() {
            groups.retain(|group| self.trigger_tab.includes(group.anchor));
        }
        groups
    }

    pub(super) fn group_open(&self, group: &Group) -> bool {
        group
            .disclosure
            .is_none_or(|d| self.disclosures.open.contains(d.id))
    }

    pub(super) fn group_focus(&self, group: &Group) -> Option<FocusHandle> {
        self.disclosures.focus.get(group.disclosure?.id).cloned()
    }

    pub(super) fn field_visible(&self, key: &str) -> bool {
        if capture_field(&self.config_id, key) && !self.host.capture_enabled() {
            return false;
        }
        if let Some(keys) = &self.search_keys {
            return keys.contains(key);
        }
        if self.show_clipboard_page() {
            return self.clipboard_page.shares_view(ClipboardPage::for_key(key));
        }
        if self.show_trigger_tabs() && !self.trigger_tab.includes(
            section("trigger", key).and_then(|g| g.anchor.as_deref())
        ) {
            return false;
        }
        (cfg!(target_os = "macos") && self.config_id == "quickPaste")
            || !self.standalone_window
            || self.compact
            || section(&self.config_id, key)
                .and_then(Section::disclosure)
                .is_none_or(|d| self.disclosures.open.contains(d.id))
    }

    pub(super) fn expand_field(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.show_clipboard_page() {
            self.select_clipboard_page(ClipboardPage::for_key(key), cx);
            return;
        }
        if let Some(d) = section(&self.config_id, key).and_then(Section::disclosure) {
            if self.disclosures.open.insert(d.id) {
                self.disclosures.reveal = Some(d.id);
                self.sync_slider_visibility(cx);
                cx.notify();
            }
        }
    }

    fn toggle_section(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if self.leave_locked
            || self.projection_busy(cx)
            || self.search_keys.is_some()
            || self.sliders.values().any(|s| s.read(cx).is_interacting())
        {
            return;
        }
        if let Some(focus) = self.disclosures.focus.get(id) {
            focus.focus(window);
        }
        self.disclosures.reveal = if self.disclosures.open.remove(id) {
            None
        } else {
            self.disclosures.open.insert(id);
            Some(id)
        };
        self.sync_slider_visibility(cx);
        cx.notify();
    }

    // Use actual laid-out rows so a group opened at the bottom reveals its
    // controls, keeping the heading in view for tall sections.
    pub(super) fn reveal_rows(&self, rows: gpui::Div, cx: &Context<Self>) -> gpui::Div {
        let Some(scroll) = self.content_scroll.clone() else {
            return rows;
        };
        let owner = cx.entity_id();
        rows.on_children_prepainted(move |bounds, _, cx| {
            let (Some(first), Some(last)) = (bounds.first(), bounds.last()) else {
                return;
            };
            let view = scroll.bounds();
            let inset = px(8.);
            let delta =
                (last.bottom() + inset - view.bottom()).min(first.top() - view.top() - inset);
            if delta > px(0.) {
                let offset = scroll.offset();
                scroll.set_offset(point(offset.x, offset.y - delta));
                cx.defer(move |cx| cx.notify(owner));
            }
        })
    }

    pub(super) fn sync_slider_visibility(&self, cx: &mut Context<Self>) {
        for (key, slider) in &self.sliders {
            let enabled = !self.leave_locked && self.field_visible(key);
            slider.update(cx, |slider, cx| slider.set_enabled(enabled, cx));
        }
    }

    pub(super) fn disclosure_row(
        &self,
        d: Disclosure<'static>,
        t: &ThemeTokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.disclosures.open.contains(d.id);
        let focus = &self.disclosures.focus[d.id];
        let palette = self.palette(t);
        let id = SharedString::from(format!("settings-section-{}-{}", self.config_id, d.id));
        let hover = self.hover_progress(&id, motion::HOVER);
        let narrow = widgets::row_width(
            f32::from(window.viewport_size().width),
            &self.tokens.settings,
        ) < 410.;
        div()
            .id(id.clone())
            .w_full()
            .min_w_0()
            .min_h(px(34.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(10.))
            .py(px(5.))
            .rounded(px(6.))
            .cursor_pointer()
            .track_focus(focus)
            .border_1()
            .border_color(gpui::transparent_black())
            .focus(move |style| style.border_color(palette.focus_border))
            .bg(mix_hsla(
                gpui::transparent_black(),
                palette.row_hover,
                hover,
            ))
            .on_hover(Self::hover_listener(id, cx))
            .child(
                svg()
                    .path(
                        self.tokens
                            .icons
                            .get(if open {
                                "chevron-down"
                            } else {
                                "chevron-right"
                            })
                            .cloned()
                            .unwrap_or_default(),
                    )
                    .size(px(13.))
                    .flex_none()
                    .text_color(if open {
                        color(&t.accent)
                    } else {
                        palette.description
                    }),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .gap(px(if narrow { 2. } else { 12. }))
                    .when(narrow, |row| row.flex_col())
                    .when(!narrow, |row| row.items_center())
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::MEDIUM)
                            .when(!narrow, |label| {
                                label.min_w(px(if displayed_language() == LanguageMode::English {
                                    160.
                                } else {
                                    90.
                                }))
                            })
                            .text_color(color(&t.text))
                            .child(d.title),
                    )
                    .when(!open, |row| {
                        row.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .text_color(palette.description)
                                .child(d.hint),
                        )
                    }),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.toggle_section(d.id, window, cx)))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if !event.keystroke.modifiers.modified()
                    && matches!(event.keystroke.key.as_str(), "enter" | "space")
                {
                    if !event.is_held {
                        this.toggle_section(d.id, window, cx);
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .into_any_element()
    }

    pub(super) fn prepare_disclosures(&mut self, cx: &mut Context<Self>) {
        if !self.standalone_window || self.compact {
            return;
        }
        for d in sections(&self.config_id)
            .iter()
            .filter_map(Section::disclosure)
            .chain((self.config_id == "quickPaste").then(quick_help))
        {
            self.disclosures
                .focus
                .entry(d.id)
                .or_insert_with(|| cx.focus_handle().tab_stop(true));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema(id: &str) -> Value {
        cliphost_core::settings_form::build_form(
            id,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            "",
            &Default::default(),
            &[],
        )
    }

    #[test]
    fn layout_covers_live_schemas_once_and_keeps_future_fields_reachable() {
        for page in [
            "global",
            SYSTEM_PAGE,
            "trigger",
            "clip",
            "quickPaste",
            "panel",
            "menu_global",
            "menu_file",
        ] {
            let mut fields = schema(page)["fields"].as_array().unwrap().clone();
            let mut expected: Vec<_> = fields.iter().map(|f| f["key"].as_str().unwrap()).collect();
            let mut layout: Vec<_> = sections(page)
                .iter()
                .flat_map(|s| s.keys.iter().map(String::as_str))
                .collect();
            layout.sort();
            expected.sort();
            assert_eq!(layout, expected, "{page}");
            fields.push(json!({"key":"Future","group":"New"}));
            let groups = groups(page, &fields, true, None, true);
            let keys: Vec<_> = groups
                .iter()
                .flat_map(|g| g.fields.iter().map(|f| f["key"].as_str().unwrap()))
                .collect();
            assert!(keys.contains(&"Future"));
            assert_eq!(
                keys.len(),
                fields.len() - usize::from(page == "menu_global")
                    - if page == "quickPaste" { 2 } else { 0 }
            );
            assert!(!keys.contains(&"ShowSettingItem"));
            assert_eq!(keys.len(), keys.iter().collect::<HashSet<_>>().len());
        }
    }

    #[test]
    fn clipboard_has_five_continuous_sections_and_a_separate_image_menu() {
        let data = schema("clip");
        let fields = data["fields"].as_array().unwrap();
        let normal = groups("clip", fields, true, None, true);
        assert!(normal.iter().all(|group| group.disclosure.is_none()));
        let mut anchors = normal.iter().filter_map(|group| group.anchor)
            .filter(|anchor| ClipboardPage::default().shares_view(ClipboardPage::from_anchor(Some(anchor))))
            .collect::<Vec<_>>();
        anchors.dedup();
        assert_eq!(anchors, ClipboardPage::SECTION_IDS);
        assert!(!ClipboardPage::IMAGE_MENU.shares_view(ClipboardPage::default()));
        let mut covered = HashSet::new();
        for page in ClipboardPage::ALL {
            let before = covered.len();
            for group in normal.iter().filter(|g| g.anchor == Some(page.id)) {
                for field in &group.fields {
                    let key = field["key"].as_str().unwrap();
                    assert_eq!(ClipboardPage::for_key(key), page);
                    assert!(covered.insert(key));
                }
            }
            assert!(covered.len() > before, "{}", page.id);
        }
        assert_eq!(covered.len(), fields.len());
        assert_eq!(normal[0].fields[0]["key"], "ClipListTabMode");
        assert_eq!(normal[0].fields[1]["key"], "FilterItems");
        assert_eq!(ClipboardPage::for_key("Future"), ClipboardPage::default());
        assert_eq!(ClipboardPage::for_key("ImageMenuPin").id, "image-menu");
        #[cfg(all(target_os = "macos", feature = "fusion"))]
        assert_eq!(ClipboardPage::for_key("ImageMenuTable").id, "image-menu");
    }

    #[test]
    fn clipboard_search_spans_pages_without_changing_the_embedded_list() {
        let data = schema("clip");
        let fields = data["fields"].as_array().unwrap();
        let mut index = SettingsSearchIndex::default();
        index_settings_schema(&mut index, "clip", "", &data);
        for (query, key) in [
            ("常用设置", "ClipListExecuteMode"),
            ("复制与通知", "ShowCopyMessage"),
            ("列表与预览", "ClipListLayoutDensity"),
            ("内容处理", "SplitLinesMaxCount"),
            ("历史与分类", "FilterItems"),
            ("纯文本", "PlainTextPasteByDefault"),
            ("排除应用", "BlackList"),
            ("字号", "ClipListFontSizePx"),
            ("去重", "AllowDuplicateCopy"),
            #[cfg(windows)]
            ("ICC", "FetchBrowserOriginalImage"),
            ("分类管理", "FilterItems"),
            ("仅图标", "ClipListTabMode"),
            ("图片右键菜单", "ImageMenuPin"),
            ("auto hide", "DismissBehavior"),
            (
                section("clip", "ClipListLayoutDensity").unwrap().title(),
                "ClipListLayoutDensity",
            ),
        ] {
            let hits = index.matches(query, &["clip".into()]);
            let results = groups("clip", fields, true, Some(&hits[0].field_keys), true);
            assert!(results.iter().all(|g| g.disclosure.is_none()));
            assert!(
                results
                    .iter()
                    .flat_map(|g| &g.fields)
                    .any(|field| field["key"] == key),
                "{query}"
            );
        }
        let embedded = groups("clip", fields, false, None, true);
        assert!(embedded.iter().all(|g| g.disclosure.is_none()));
        assert!(embedded
            .iter()
            .flat_map(|g| g.fields.iter().copied())
            .eq(fields.iter()));
    }

    #[test]
    fn merged_pages_keep_old_search_terms_and_do_not_offer_hidden_menu_controls() {
        let mut index = SettingsSearchIndex::default();
        let order = ["global", SYSTEM_PAGE, "trigger", "menu_global"].map(str::to_owned);
        for id in &order {
            index_settings_schema(&mut index, id, "", &schema(id));
        }
        assert_eq!(
            index.matches(page_label("global").unwrap(), &order).len(),
            2
        );
        assert_eq!(index.matches("开机启动", &order)[0].config_id, SYSTEM_PAGE);
        assert_eq!(
            index.matches(tr("触发", "Triggers"), &order)[0].config_id,
            "trigger"
        );
        assert!(index.matches("ShowSettingItem", &order).is_empty());
        let explorer = main_page_search_schema("user").unwrap();
        index.upsert("user", "", &explorer);
        assert!(
            index.matches(tr("排除目录", "Excluded folders"), &["user".into()])[0]
                .field_keys
                .contains("exclusions")
        );
    }
}
