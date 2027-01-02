//! A single page directory drives navigation, search and embedded content.
use super::*;
#[cfg(windows)]
pub(super) use rustshot::embedded_view::Workspace;
#[cfg(target_os = "macos")]
#[path = "macos_fusion.rs"]
mod mac;
#[cfg(target_os = "macos")]
pub(super) use mac::Workspace;

pub(super) struct Page {
    pub id: &'static str,
    pub parent: &'static str,
    pub icon: &'static str,
    title: [&'static str; 2],
    keys: &'static str,
}

impl Page {
    pub fn title(&self) -> &'static str {
        tr(self.title[0], self.title[1])
    }
    pub(super) fn tab_label(&self) -> &'static str {
        if self.id == "shot-capture" { tr("截图", "Capture") } else { self.title() }
    }

    pub fn route(&self) -> &'static str {
        self.id.strip_prefix("shot-").expect("capture route")
    }
}

macro_rules! page {
    ($id:literal, $parent:literal, $icon:literal, $zh:literal, $en:literal, $keys:literal) => {
        Page {
            id: concat!("shot-", $id),
            parent: $parent,
            icon: $icon,
            title: [$zh, $en],
            keys: $keys,
        }
    };
}

#[rustfmt::skip]
pub(super) const PAGES: &[Page] = &[
    page!("gallery","shot-gallery","image","图库","Library","截图历史 图片库 录屏 视频 查看器 多选 筛选 最近 截屏 媒体 相册 library history capture recording video image viewer"),
    page!("pins","shot-pins","pins","贴图管理","Pins","贴图 分组 穿透 恢复 锁定 重新打开 贴图工作区 显示器 pin groups workspace restore"),
    #[cfg(windows)]
    page!("tools","shot-gallery","grid","图片工具","Image tools","图片 对照 比较 拼图 拼接 转 PDF 批量导出 分割 取色 测量 识别条码 生成二维码 转 GIF 打开图片 视频 compare stitch split export merge barcode QR code measure"),
    #[cfg(windows)]
    page!("quick-actions","trigger","play","动作流程","Action flows","快捷动作 动作快捷键 快捷动作快捷键 快捷动作热键 动作绑定 按键 录入 组合键 quick action shortcuts hotkeys bindings 自定义 编辑动作 采集方式 输出步骤 截图配方 识别并复制 快速保存 框选即保存 框选即复制并保存 框选即贴图 复制并贴图 识别表格并复制 图片翻译贴图 当前屏保存 复制并快速保存 截图后保存 截图后立即保存 保存快捷键 quick save select & save copy & save 运行 quick action workflow recipe editor"),
    page!("capture","shot-capture","capture","截图与标注","Capture","截图与标注 框选辅助 框选放大镜 始终显示辅助线 自动吸附界面控件 完成动作 双击 编辑 画面选项 包含鼠标指针 远程桌面 远程画面兼容 capture selection magnifier annotation finish cursor remote display"),
    #[cfg(windows)]
    page!("pin","shot-capture","pin","贴图","Pinning","贴图设置 贴图时自动识别文字 保留最近关闭的贴图 恢复 滚轮缩放中心 标题位置 pinning auto OCR restore zoom title"),
    #[cfg(windows)]
    page!("toolbar","shot-capture","sliders","标注工具栏","Annotation toolbar","自定义工具栏 工具栏顺序 按钮 分组 同类合并 折叠 逐个显示 toolbar customization buttons layout grouped"),
    #[cfg(windows)]
    page!("ocr","shot-capture","ocr","文字识别","OCR","本机文字识别 识别文字后直接复制 识别模型 模型预热 OCR 模型 Tiny Small text recognition copy recognized text directly OCR model preload model"),
    #[cfg(windows)]
    page!("translation","shot-capture","ocr","翻译","Translate","文字翻译 公式识别 提供方 服务配置 翻译引擎 图片翻译 译文 language translation formula recognition provider"),
    page!("save","shot-capture","folder-open","保存与输出","Output","保存与输出 快速保存位置 快速保存目录 截图保存路径 上次保存位置 文件名 目录 格式 导出 模板 quick save naming folder path export output"),
    #[cfg(target_os = "macos")]
    page!("record","shot-capture","record","录屏","Recording","录屏设置 录制 视频 帧率 分辨率 倒计时 延迟 鼠标指针 标注 GIF 色数 MP4 recording defaults frame rate fps resolution countdown cursor annotation palette"),
    #[cfg(windows)]
    page!("hotkeys","trigger","keyboard","更多组合","Extra bindings","高级触发 截图快捷键 贴图热键 鼠标侧键 前缀键 滚轮 切换分组 触发器 CapsLock hotkeys shortcuts advanced triggers mouse wheel prefix"),
    #[cfg(windows)]
    page!("help","help","file","截图帮助","Capture help","截图操作 帮助与快捷键 录制标注 贴图操作 按键提示 操作说明 help keyboard guide"),
];

#[cfg(windows)]
pub(super) const CAPTURE_SECTIONS: [&str; 5] = [
    "shot-capture", "shot-pin", "shot-ocr", "shot-translation", "shot-save",
];

pub(super) fn find(id: &str) -> Option<&'static Page> {
    let id = match id {
        "shot-action-keys" => "shot-quick-actions",
        #[cfg(windows)]
        "shot-general" => "shot-capture",
        _ => id,
    };
    PAGES.iter().find(|p| p.id == id)
}

pub(super) fn schema(id: &str) -> Option<Value> {
    let page = find(id)?;
    let mut keys = page.keys.to_owned();
    #[cfg(windows)]
    if page.id == "shot-capture" {
        keys.push_str(" 保留截图历史 保存截图历史 本机历史 截图偏好 keep capture history archive");
    }
    if page.id == "shot-quick-actions" {
        // 搜索同时接受「截图+保存」和「截图保存」。截图和 OCR 的默认入口在宿主动作列表。
        for preset in rustshot::quick_action::BUILTIN_PRESETS {
            if !matches!(preset.id, "capture" | "ocr-copy") {
                keys.push(' ');
                keys.push_str(preset.name.0);
                keys.push(' ');
                keys.push_str(&preset.name.0.replace('+', ""));
            }
        }
    }
    Some(
        json!({"configLabel":page.title(),"fields":[{"key":page.route(),"label":page.title(),"description":keys}]}),
    )
}

impl SettingsWindow {
    pub(super) fn capture_edit_pending(&self, cx: &App) -> bool {
        self.shot.as_ref().is_some_and(|shot| !shot.can_leave(cx))
    }

    // Setup is a separate window and can change the choice while Settings is open.
    // Keep unrelated forms and drafts. Only discard an idle embedded workspace.
    pub(super) fn refresh_capture_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.host.capture_enabled() {
            #[cfg(windows)]
            { self.action_filter = None; }
            if capture_page(&self.active) {
                self.navigate(HOME_PAGE, window, cx);
            }
            if !capture_page(&self.active) && !self.capture_edit_pending(cx) {
                if let Some(shot) = self.shot.take() {
                    shot.suspend(window, cx);
                }
            }
        }
        if let Some(page) = &self.data_page {
            page.update(cx, |_, cx| cx.notify());
        }
        for form in self.forms.values() {
            form.update(cx, |_, cx| cx.notify());
        }
        self.refresh_projection(window, cx);
    }

    pub(super) fn ensure_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shot.is_some() {
            return;
        }
        #[cfg(windows)]
        {
            let host = self.host.clone();
            let mut workspace = Workspace::new(window, cx);
            workspace.on_navigate(move |page| host.open_capture_page(page));
            let owner = cx.weak_entity();
            workspace.set_settings_flow(
                CAPTURE_SECTIONS.map(|id| (id, find(id).unwrap().route())),
                move |body, cx| {
                    owner.update(cx, |this, cx| {
                        let anchors = this.capture_sections.clone();
                        // Measure the whole column at its final width, as in Clipboard.
                        let flow = div().w(px(body.width)).flex_none().flex().flex_col().gap(px(26.))
                            .children(body.sections.into_iter().map(|(id, content)| {
                                div().relative().w(px(body.width)).flex_none().flex().flex_col()
                                    .child(anchors.section_marker(id))
                                    .child(content)
                                    .when(id == "shot-capture", |section| {
                                        section.gap(px(20.)).child(this.toolbar_entry(body.toolbar_grouped, cx))
                                    })
                            }));
                        div().size_full().flex().flex_col()
                            .child(this.settings_viewport(flow, Some(anchors), body.inset, cx))
                            .into_any_element()
                    }).unwrap_or_else(|_| div().into_any_element())
                },
                cx,
            );
            self.shot = Some(workspace);
        }
        #[cfg(target_os = "macos")]
        { self.shot = Some(Workspace::new(window, cx)); }
    }

    #[cfg(windows)]
    fn toolbar_entry(&self, grouped: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.tokens.theme(self.dark);
        let palette = self.palette(theme);
        let tokens = &self.tokens.settings;
        let label = find("shot-toolbar").unwrap().title();
        let description = if grouped {
            tr("同类工具合并显示，悬停展开。", "Related tools expand on hover.")
        } else {
            tr("每个工具单独显示。", "Each tool has its own button.")
        };
        let row = widgets::row(false, false, tokens)
            .id("settings-customize-toolbar")
            .cursor_pointer()
            .hover(move |style| style.bg(palette.control_hover))
            .child(widgets::label_column(false)
                .child(widgets::label(false, theme).child(label))
                .child(widgets::description(palette).child(description)))
            .child(div().flex_none().text_size(px(13.)).text_color(color(&theme.accent))
                .child(tr("自定义…", "Customize…")))
            .on_click(cx.listener(|this, _, window, cx| this.navigate("shot-toolbar", window, cx)));
        widgets::card([row.into_any_element()], tokens, palette).into_any_element()
    }

    pub(super) fn check_workspace_leave(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if (find(&self.active).is_some() || self.active == "trigger")
            && self.capture_edit_pending(cx)
        {
            let error = tr(
                "请先保存或取消当前编辑，或关闭图片工具。",
                "Apply or cancel your changes, or close the image tool first.",
            )
            .to_owned();
            self.window_message = Some(error.clone());
            self.pending_route = None;
            self.resolve_close(Err(error));
            self.retain_save_error(window);
            cx.notify();
            return false;
        }
        true
    }

    #[cfg(windows)]
    pub(super) fn action_body(
        &mut self,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ensure_workspace(window, cx);
        let workspace = self.shot.as_mut().unwrap();
        workspace.set_action_list(self.form.clone(), SettingsForm::render_action_list, cx);
        workspace.set_theme(self.tokens.theme(self.dark), cx);
        let body = workspace.panel(
            "quick-actions",
            self.dark,
            cliphost_core::i18n::is_english(),
            width,
            window,
            cx,
        );
        match self.action_filter.take() {
            Some(true) => workspace.show_action_flows(cx),
            Some(false) => workspace.show_all_actions(cx),
            None => {}
        }
        body
    }

    pub(super) fn shot_body(
        &mut self,
        page: &'static Page,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.theme(self.dark);
        let palette = self.palette(theme);
        let accent = color(&theme.accent);
        let mut column = div()
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .overflow_hidden();
        #[cfg(target_os = "macos")]
        let tab = |key: &'static str, label: &'static str| {
            widgets::tab(format!("section-{key}").into(), page.id == key, theme, palette)
                .when(width < 500., |tab| tab.px(px(5.)))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| this.navigate(key, window, cx)))
        };
        let strip = div()
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(3.))
            .px(px(if width < 500. { 10. } else { 16. }))
            .py(px(9.))
            .border_b_1()
            .border_color(palette.row_border);
        if page.parent == "shot-capture" && page.id != "shot-toolbar" {
            #[cfg(windows)]
            {
                column = column.child(self.render_section_tabs(&self.capture_sections, width, window, cx));
            }
            #[cfg(target_os = "macos")]
            {
                column = column.child(strip.children(PAGES.iter().filter(|p| p.parent == "shot-capture").map(|p| tab(p.id, p.tab_label()))));
            }
        } else if matches!(page.id, "shot-help" | "shot-toolbar") {
            let (target, name) = ("shot-capture", tr("截图与标注", "Capture"));
            column = column.child(
                strip.child(
                    div()
                        .id("shot-return")
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_color(accent)
                        .text_size(px(13.))
                        .py(px(5.))
                        .child(
                            svg()
                                .path(
                                    self.tokens
                                        .icons
                                        .get("chevron-left")
                                        .cloned()
                                        .unwrap_or_default(),
                                )
                                .size(px(14.))
                                .text_color(accent),
                        )
                        .child(name)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.navigate(target, window, cx)
                        })),
                ),
            );
        }
        #[cfg(target_os = "macos")]
        let page_view = {
            if !self.host.capture_enabled() || !crate::macos_capture_feature::enabled() {
                // A settings reload may retire the capture backend while a
                // local draft is open. Keep Cancel available in that case.
                if page.parent != "shot-capture" || !self.capture_edit_pending(cx) {
                    return column.into_any_element();
                }
            }
            self.ensure_workspace(window, cx);
            self.shot.as_mut().unwrap().panel(
                page, self.host.clone(), self.tokens.clone(), self.dark, width, window, cx,
            )
        };
        #[cfg(windows)]
        let page_view = {
            let workspace = self.shot.as_ref().expect("initialized capture workspace");
            workspace.set_theme(theme, cx);
            workspace.panel(
                if CAPTURE_SECTIONS.contains(&page.id) { "capture" } else { page.route() },
                self.dark,
                cliphost_core::i18n::is_english(),
                width,
                window,
                cx,
            )
        };
        #[cfg(windows)]
        if page.id == "shot-hotkeys" {
            if let Some(form) = self.forms.get("trigger") {
                if let Some(action) = form.update(cx, |form, _| form.take_extra_target()) {
                    self.shot.as_ref().unwrap().select_extra_action(action, cx);
                }
            }
        }
        column
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(page_view),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn clipboard_only_search_keeps_the_switch_and_omits_capture_destinations() {
        for page in PAGES {
            assert_eq!(available_route(page.id, false), HOME_PAGE);
            assert_eq!(available_route(page.id, true), page.id);
        }
        assert_eq!(available_route("trigger/capture", false), "trigger");
        assert_eq!(available_route("trigger/gestures", false), "trigger/gestures");
        let mut index = SettingsSearchIndex::default();
        index.upsert(HOME_PAGE, "", &main_page_search_schema(HOME_PAGE).unwrap());
        for page in ["trigger", "clip"] {
            let schema = cliphost_core::settings_form::build_form(
                page, &Default::default(), &Default::default(), &Default::default(),
                "", &Default::default(), &[],
            );
            index.upsert(page, "", &schema);
        }
        let order = [HOME_PAGE, "trigger", "clip"].map(String::from);
        let hits = index.visible_matches("关闭截图", &order, false);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].field_keys.contains("captureEnabled"));
        for key in ["HotkeyCapture", "ImageMenuPin"] {
            assert!(index.visible_matches(key, &order, false).is_empty());
            assert!(!index.visible_matches(key, &order, true).is_empty());
        }
        for key in ["HotkeyClipToggle", "ImageMenuOcr"] {
            assert!(!index.visible_matches(key, &order, false).is_empty());
        }
    }

    #[cfg(windows)]
    #[test]
    fn fusion_native_pages_share_navigation_and_search() {
        let mut unique = HashSet::new();
        for page in PAGES {
            assert!(unique.insert(page.id));
            assert!(Workspace::accepts(page.route()), "{}", page.id);
            assert_eq!(
                settings_page_from_route(&format!("/main/settings/{}", page.id)).as_deref(),
                Some(page.id)
            );
            assert!(native_settings_page(page.id) && full_bleed_settings_page(page.id));
            assert!(sidebar_settings_page(page.parent));
            assert_eq!(settings_navigation_id(page.id), page.parent);
            assert!(main_page_search_schema(page.id).is_some());
        }
        for action in [
            "gallery",
            "history",
            "pins",
            "settings",
            "general",
            "tools",
            "quick-actions",
            "help",
            "hotkeys",
            "action-keys",
        ] {
            assert!(find(cliphost_core::fusion::destination(action).unwrap()).is_some());
        }
        for child in ["shot-hotkeys", "shot-action-keys"] {
            assert_eq!(settings_navigation_id(child), "trigger");
            assert!(!sidebar_settings_page(child));
        }
        assert!(!sidebar_settings_page("shot-quick-actions"));
        assert_eq!(
            settings_page_from_route("/settings/shot-action-keys").as_deref(),
            Some("shot-quick-actions")
        );
        assert!(!PAGES.iter().any(|page| page.id == "shot-general"));
        assert_eq!(
            settings_page_from_route("/main/settings/shot-general").as_deref(),
            Some("shot-capture")
        );
        for route in ["shot-quick-actions", "shot-action-keys"] {
            assert_eq!(settings_page_id(route), "trigger");
            assert_eq!(TriggerTab::flow_filter(route), Some(true));
        }
        let mut index = SettingsSearchIndex::default();
        for page in PAGES {
            index.upsert(page.id, page.title(), &schema(page.id).unwrap());
        }
        let order = PAGES.iter().map(|p| p.id.to_string()).collect::<Vec<_>>();
        for (term, dest) in [
            ("拼接", "shot-tools"),
            ("PDF", "shot-tools"),
            ("翻译引擎", "shot-translation"),
            ("保留截图历史", "shot-capture"),
            ("识别文字后直接复制", "shot-ocr"),
            ("模型预热", "shot-ocr"),
            ("自定义工具栏", "shot-toolbar"),
            ("贴图时自动识别文字", "shot-pin"),
            ("远程画面兼容", "shot-capture"),
            ("CapsLock", "shot-hotkeys"),
            ("快捷动作快捷键", "shot-quick-actions"),
            ("截图后保存", "shot-quick-actions"),
            ("框选即保存", "shot-quick-actions"),
            ("截图+保存", "shot-quick-actions"),
            ("截图保存", "shot-quick-actions"),
            ("截图+复制+保存", "shot-quick-actions"),
            ("截图复制保存", "shot-quick-actions"),
            ("复制并保存", "shot-quick-actions"),
            ("截图后立即保存", "shot-quick-actions"),
            ("编辑动作", "shot-quick-actions"),
            ("截图历史", "shot-gallery"),
        ] {
            assert!(
                index
                    .matches(term, &order)
                    .iter()
                    .any(|item| item.config_id == dest),
                "{term}"
            );
        }
    }
}
