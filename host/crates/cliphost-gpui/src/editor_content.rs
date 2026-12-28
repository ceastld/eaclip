//! The confirmed editor workbench content layouts. Controls and events retain
//! the native editor's existing source documents, sessions and IME guards.

use gpui_rsx::rsx;
use super::*;

impl EditorWindow {
    fn content_note(&self, label: impl Into<gpui::SharedString>) -> gpui::Div {
        rsx! {
            <div flex_none text_size={px(self.tokens.typography.small_font_size)}
                text_color={color(&self.tokens.theme(self.dark).text_muted)}>
                {label.into()}
            </div>
        }
    }

    fn content_icon(&self, name: &str, width: f32) -> crate::crisp_svg::CrispSvg {
        crate::crisp_svg::svg()
            .path(self.tokens.icons.get(name).cloned().unwrap_or_default())
            .size(px(width))
            .flex_none()
            .text_color(color(&self.tokens.theme(self.dark).text_muted))
    }

    fn content_text_field(&self, label: &'static str, cx: &App) -> AnyElement {
        let theme = self.tokens.theme(self.dark);
        let value = self.body_input.read(cx).text();
        let (characters, lines) = style::text_stats(value);
        rsx! {
            <div flex flex_col flex_1 min_h={px(0.)} min_w={px(0.)}
                gap={px(style::metric("contentFieldGap", 7.))}>
                <div flex flex_none items_center justify_between
                    gap={px(style::metric("contentFieldGap", 7.))}
                    text_size={px(self.tokens.typography.small_font_size)}
                    text_color={color(&theme.text_secondary)}>
                    {label}
                    <div text_color={color(&theme.text_muted)}>
                        {format!(
                        "{characters} {} · {lines} {}",
                        tr("字符", "chars"),
                        tr("行", "lines")
                    )}
                    </div>
                </div>
                <div flex flex_col flex_1 min_h={px(style::metric("contentBodyMinHeight", 72.))}
                    min_w={px(0.)} border_1 border_color={color(&theme.border)}
                    rounded={px(style::metric("contentControlRadius", 5.))} overflow_hidden>
                    {self.body_input.clone()}
                </div>
            </div>
        }
            .into_any_element()
    }

    fn content_reference(&self, icon: &str, title: String, subtitle: &'static str) -> AnyElement {
        let theme = self.tokens.theme(self.dark);
        rsx! {
            <div flex flex_none items_center gap={px(style::metric("contentGap", 10.))}
                p={px(style::metric("referencePadding", 11.))} min_w={px(0.)} border_1
                border_color={color(&theme.border)}
                rounded={px(style::metric("contentCardRadius", 6.))} bg={color(&theme.secondary)}>
                <div flex items_center justify_center flex_none
                    size={px(style::metric("referenceIconSize", 32.))} border_1
                    border_color={color(&theme.border)}
                    rounded={px(style::metric("contentCardRadius", 6.))} bg={color(&theme.surface)}>
                    {self.content_icon(icon, 16.)}
                </div>
                <div flex flex_col flex_1 min_w={px(0.)} gap={px(style::metric("fieldGap", 4.))}>
                    <div font_weight={FontWeight::MEDIUM}>
                        {title}
                    </div>
                    {self.content_note(subtitle)}
                </div>
            </div>
        }
            .into_any_element()
    }

    pub(super) fn content_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.theme(self.dark).clone();
        let kind = self.kind().to_string();
        let enabled = self.detail.is_some()
            && !self.loading
            && !self.released
            && !self.composing(cx)
            && self.rich_input.read(cx).unapplied_error().is_none();
        let mut content = rsx! {
            <div flex flex_col flex_1 min_h={px(0.)} min_w={px(0.)}
                gap={px(style::metric("contentGap", 10.))} />
        };

        if self
            .detail
            .as_ref()
            .is_some_and(|detail| detail["isFolder"] == true)
            && self.target.is_favorite()
        {
            return self.folder_content_view();
        }
        if matches!(kind.as_str(), "HtmlClipItem" | "QQRichTextItem") {
            let tabs = if kind == "HtmlClipItem" {
                vec![
                    ("editor-rich-tab", tr("可视化", "Visual"), ContentTab::Rich),
                    (
                        "editor-html-tab",
                        tr("HTML 源码", "HTML source"),
                        ContentTab::Html,
                    ),
                    (
                        "editor-text-tab",
                        tr("纯文本", "Plain text"),
                        ContentTab::Body,
                    ),
                ]
            } else {
                vec![
                    (
                        "editor-im-rich-tab",
                        tr("图文", "Rich"),
                        ContentTab::Rich,
                    ),
                    (
                        "editor-im-source-tab",
                        tr("XML 源码", "XML source"),
                        ContentTab::Qq,
                    ),
                ]
            };
            let mut bar = rsx! {
                <div flex flex_none gap={px(style::metric("contentTabGap", 2.))}
                    p={px(style::metric("contentTabPadding", 3.))} border_1
                    border_color={color(&theme.border)}
                    rounded={px(style::metric("contentCardRadius", 6.))}
                    bg={color(&theme.secondary)} />
            };
            for (id, label, tab) in tabs {
                let selected = self.tab == tab;
                let hovered = color(if selected {
                    &theme.surface
                } else {
                    &theme.hover
                });
                bar = bar.child(
                    self.button_with_background(
                        id,
                        label,
                        color(if selected {
                            &theme.surface
                        } else {
                            &theme.secondary
                        }),
                        hovered,
                    )
                    .relative()
                    .child(self.paint_metadata.control(id, enabled))
                    .h(px(style::metric("contentTabHeight", 27.)))
                    .py(px(0.))
                    .px(px(style::metric("controlPaddingX", 10.)))
                    .flex()
                    .items_center()
                    .text_color(color(if selected {
                        &theme.text
                    } else {
                        &theme.text_secondary
                    }))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.change_tab(tab, window, cx)),
                    ),
                );
            }
            content = content.child(rsx! {
                <div flex flex_none>
                    {bar}
                </div>
            });
        }

        match kind.as_str() {
            "FileClipItem" => return self.paths_content_view(cx),
            "ImageClipItem" => return self.image_content_view(window, cx),
            "TextClipItem" => {
                content = content.child(self.content_text_field(tr("文本内容", "Text"), cx))
            }
            "HtmlClipItem" | "QQRichTextItem" => {
                if self.tab == ContentTab::Rich {
                    content = content.child(
                        rsx! {
                            <div flex flex_col flex_1 min_h={px(0.)} min_w={px(0.)}>
                                {self.rich_input.clone()}
                            </div>
                        },
                    );
                } else {
                    let label = match self.tab {
                        ContentTab::Html => tr("HTML 源码", "HTML source"),
                        ContentTab::Qq => tr("XML 源码", "XML source"),
                        _ => tr("纯文本内容", "Plain text"),
                    };
                    content = content.child(self.content_text_field(label, cx));
                    if kind == "HtmlClipItem" && self.tab == ContentTab::Body {
                        content = content.child(self.content_note(tr(
                            "修改纯文本后，将不再保留 HTML 格式与来源页面。",
                            "Editing plain text removes HTML formatting and its source page.",
                        )));
                    }
                }
            }
            "LinkClipItem" if self.target.is_favorite() => {
                content = content
                    .child(
                        rsx! {
                            <div flex flex_none flex_col
                                gap={px(style::metric("contentFieldGap", 7.))}
                                text_color={color(&theme.text_secondary)}>
                                {"URL"}
                                <div h={px(style::metric("contentInputHeight", 34.))} border_1
                                    border_color={color(&theme.border)}
                                    rounded={px(style::metric("contentControlRadius", 5.))}
                                    overflow_hidden>
                                    {self.body_input.clone()}
                                </div>
                            </div>
                        },
                    )
                    .child(self.content_note(tr(
                        "上方标题用作链接名称。",
                        "The title above is used as the link name.",
                    )));
            }
            "CmdClipItem" if self.target.is_favorite() => {
                content = content.child(self.content_text_field(tr("命令", "Command"), cx));
            }
            "ActionClipItem" if self.target.is_favorite() => {
                let name = self
                    .detail
                    .as_ref()
                    .map(|detail| text(detail, "actionTitle"))
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| tr("Quicker 动作", "Quicker action").into());
                content = content
                    .child(self.content_reference(
                        "play",
                        name,
                        tr("动作引用 · 只读", "Action · Read-only"),
                    ))
                    .child(self.content_text_field(tr("运行参数", "Arguments"), cx));
            }
            "StepClipItem" if self.target.is_favorite() => {
                let label = crate::favorites::step_counts(&self.draft.step_data)
                    .or_else(|| {
                        let text = self.draft.step_data.trim_start();
                        if !text.starts_with('[') || text.len() > 128 * 1024 {
                            return None;
                        }
                        let count = serde_json::from_str::<Value>(text).ok()?.as_array()?.len();
                        Some(format!("{count} {}", tr("个步骤", "steps")))
                    })
                    .unwrap_or_else(|| tr("步骤数据", "Step data").into());
                content = content
                    .child(self.content_reference(
                        "list",
                        label,
                        tr(
                            "编辑下方数据，保留步骤原有结构",
                            "Edit the data below, retaining the step structure",
                        ),
                    ))
                    .child(self.content_text_field(tr("步骤数据", "Step data"), cx));
            }
            _ => {
                content = content
                    .child(self.content_note(tr(
                        "此类型当前仅支持修改标题。",
                        "This type currently supports title edits only.",
                    )))
                    .child(self.content_text_field(
                        tr("原始信息 · 只读", "Raw data · Read-only"),
                        cx,
                    ));
            }
        }
        content.into_any_element()
    }

    fn folder_content_view(&self) -> AnyElement {
        let theme = self.tokens.theme(self.dark);
        let children = self
            .detail
            .as_ref()
            .and_then(|detail| detail["children"].as_array());
        let count = children.map_or(0, Vec::len);
        let mut list = rsx! {
            <div id={"editor-folder-children"} flex flex_col flex_1 min_h={px(0.)} min_w={px(0.)} />
        }
            .overflow_y_scroll()
            .border_1()
            .border_color(color(&theme.border))
            .rounded(px(style::metric("contentCardRadius", 6.)))
            .bg(color(&theme.surface));
        if let Some(children) = children.filter(|children| !children.is_empty()) {
            for child in children {
                let id = child.as_str().unwrap_or_default().to_string();
                let summary = self
                    .folder_children
                    .iter()
                    .find(|value| value["id"].as_str() == Some(id.as_str()));
                let name = summary
                    .and_then(|value| value["title"].as_str().or_else(|| value["name"].as_str()))
                    .filter(|name| !name.is_empty())
                    .unwrap_or(&id)
                    .to_string();
                let icon = if summary.is_some_and(|value| value["isFolder"] == true) {
                    "folder-closed"
                } else {
                    match summary
                        .and_then(|value| value["kind"].as_str())
                        .unwrap_or_default()
                    {
                        "FavoriteClipItem" | "Favorites" => "folder-closed",
                        "ImageClipItem" | "Image" => "image",
                        "FileClipItem" | "File" => "file",
                        "Directory" => "folder-open",
                        "LinkClipItem" | "Link" => "link",
                        "CmdClipItem" | "Cmd" => "keyboard",
                        "ActionClipItem" | "QuickerAction" => "play",
                        "StepClipItem" | "QuickerActionSteps" => "list",
                        "HtmlClipItem" | "Html" => "code",
                        "QQRichTextItem" | "QQRichText" => "clipboard",
                        _ => "text",
                    }
                };
                list = list.child(
                    rsx! {
                        <div flex flex_none items_center gap={px(style::metric("contentGap", 10.))}
                            min_h={px(style::metric("folderRowHeight", 44.))}
                            py={px(style::metric("folderRowPaddingY", 7.))}
                            px={px(style::metric("folderRowPaddingX", 12.))} border_b_1
                            border_color={color(&theme.border)}>
                            {self.content_icon(icon, 16.)}
                            <div flex_1 min_w={px(0.)}>
                                {name}
                            </div>
                            {self.content_note(tr("只读", "Read only"))}
                        </div>
                    },
                );
            }
        } else {
            list = list.child(
                rsx! {
                    <div flex flex_col flex_1
                        min_h={px(style::metric("contentEmptyMinHeight", 90.))} items_center
                        justify_center gap={px(style::metric("contentEmptyGap", 12.))}>
                        {self.content_icon("folder-open", 28.)}
                        {self.content_note(tr("收藏夹为空", "Empty folder"))}
                    </div>
                },
            );
        }
        rsx! {
            <div flex flex_col flex_1 min_h={px(0.)} min_w={px(0.)}
                gap={px(style::metric("contentGap", 10.))}>
                <div flex flex_none justify_between>
                    {tr("收藏夹内容", "Contents")}
                    {self.content_note(format!("{count} {}", tr("项", "items")))}
                </div>
                {list}
            </div>
        }
            .child(self.content_note(tr(
                "此处可修改收藏夹标题；内容顺序请在收藏列表中整理。",
                "Edit the folder title here; organize its contents in Favorites.",
            )))
            .into_any_element()
    }

    pub(super) fn paths_content_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let tokens = self.tokens.clone();
        let theme = tokens.theme(self.dark);
        let count = self
            .draft
            .file_paths
            .iter()
            .filter(|path| !path.trim().is_empty())
            .count();
        let toolbar = rsx! {
            <div flex flex_none flex_wrap items_center justify_between
                gap={px(style::metric("contentControlGap", 5.))}>
                <div text_color={color(&theme.text_secondary)}>
                    {format!(
                        "{}  {count} {}",
                        tr("文件路径", "File paths"),
                        tr("项", "items")
                    )}
                </div>
            </div>
        }
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(style::metric("contentControlGap", 5.)))
                    .child(
                        self.button("paths-sort", tr("排序", "Sort"), false)
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.composing(cx) {
                                    return;
                                }
                                this.draft.file_paths.sort_by_key(|path| {
                                    path.rsplit(['/', '\\'])
                                        .next()
                                        .unwrap_or(path)
                                        .to_lowercase()
                                });
                                this.changed(cx);
                                this.rebuild_paths(window, cx);
                            })),
                    )
                    .child(
                        self.button("paths-bulk", tr("批量输入", "Bulk input"), false)
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.composing(cx) {
                                    return;
                                }
                                this.file_bulk_open = !this.file_bulk_open;
                                this.sync_body(window, cx);
                                cx.notify();
                            })),
                    )
                    .child(self.button("path-add", tr("添加", "Add"), false).on_click(
                        cx.listener(|this, _, window, cx| {
                            if this.composing(cx) {
                                return;
                            }
                            this.draft.file_paths.push(String::new());
                            this.changed(cx);
                            this.rebuild_paths(window, cx);
                            if let Some(input) = this.path_inputs.last() {
                                window.focus(&input.read(cx).focus_handle());
                            }
                        }),
                    )),
            );
        let import = rsx! {
            <div flex flex_none flex_wrap gap={px(style::metric("contentControlGap", 5.))} />
        }
            .child(
                self.button(
                    "paths-clipboard",
                    tr("从剪贴板导入", "Import clipboard"),
                    false,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    if this.composing(cx) {
                        return;
                    }
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        this.append_paths(parse_file_path_lines(&text), window, cx);
                    }
                })),
            )
            .child(
                self.button(
                    "paths-pick",
                    if self.pending_tool.is_pending() {
                        tr("选择中…", "Choosing…")
                    } else {
                        tr("选择文件", "Pick files")
                    },
                    false,
                )
                .on_click(cx.listener(|this, _, window, cx| this.pick_paths(window, cx))),
            );
        let mut content = rsx! {
            <div flex flex_col flex_1 min_h={px(0.)} min_w={px(0.)}
                gap={px(style::metric("contentGap", 10.))}>
                {toolbar}
                {import}
            </div>
        };
        if self.file_bulk_open {
            content = content
                .child(self.content_text_field(tr("批量添加路径", "Add paths"), cx))
                .child(
                    rsx! {
                        <div flex flex_none flex_wrap justify_between items_center
                            gap={px(style::metric("fileBulkGap", 9.))}>
                            {self.content_note(tr(
                            "每行一条，重复路径会自动跳过。",
                            "One path per line; duplicates are skipped.",
                        ))}
                        </div>
                    }
                        .child(
                            self.button("paths-apply-bulk", tr("添加到列表", "Add"), false)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if this.composing(cx) {
                                        return;
                                    }
                                    this.append_paths(
                                        parse_file_path_lines(&this.file_bulk),
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                );
        } else {
            let mut rows = rsx! {
                <div id={"editor-file-path-list"} flex flex_col flex_1 min_h={px(0.)}
                    min_w={px(0.)} />
            }
                .overflow_y_scroll()
                .track_scroll(&self.path_scroll)
                .smooth_wheel("editor-file-path-list", &self.path_scroll, cx)
                .gap(px(style::metric("fileListGap", 8.)))
                .p(px(1.));
            if self.path_inputs.is_empty() {
                rows = rows.child(
                    rsx! {
                        <div flex flex_col flex_1
                            min_h={px(style::metric("contentEmptyMinHeight", 90.))} items_center
                            justify_center gap={px(style::metric("contentEmptyGap", 12.))}>
                            {self.content_icon("file", 26.)}
                            {self.content_note(tr("尚未添加文件路径", "No files yet"))}
                        </div>
                    },
                );
            }
            for (index, input) in self.path_inputs.iter().cloned().enumerate() {
                let path = self.draft.file_paths[index].clone();
                let name = path
                    .rsplit(['/', '\\'])
                    .next()
                    .filter(|name| !name.is_empty())
                    .unwrap_or(tr("新路径", "New path"))
                    .to_string();
                let drag = FilePathDrag {
                    target: self.target.clone(),
                    generation: self.generation,
                    version: self.edit_version,
                    index,
                    label: path,
                    position: gpui::point(px(0.), px(0.)),
                    background: color(&theme.secondary),
                    foreground: color(&theme.text),
                };
                let mut row = rsx! {
                    <div id={("file-path-row", index)} flex flex_col flex_none min_w={px(0.)}
                        py={px(style::metric("contentInputPaddingY", 9.))}
                        px={px(style::metric("controlPaddingX", 10.))}
                        gap={px(style::metric("fileHeadGap", 6.))} border_1
                        border_color={color(&theme.border)}
                        rounded={px(style::metric("contentCardRadius", 6.))}
                        bg={color(&theme.surface)} />
                }
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                        if this.composing(cx) || !event.keystroke.modifiers.alt {
                            return;
                        }
                        let next = match event.keystroke.key.as_str() {
                            "up" if index > 0 => index - 1,
                            "down" if index + 1 < this.draft.file_paths.len() => index + 1,
                            _ => return,
                        };
                        cx.stop_propagation();
                        this.draft.file_paths.swap(index, next);
                        this.changed(cx);
                        this.rebuild_paths(window, cx);
                        window.focus(&this.path_inputs[next].read(cx).focus_handle());
                    }))
                    .on_drag_move(cx.listener(
                        move |this, event: &gpui::DragMoveEvent<FilePathDrag>, _, cx| {
                            if !event.bounds.contains(&event.event.position) {
                                return;
                            }
                            let before = event.event.position.y
                                < event.bounds.origin.y + event.bounds.size.height / 2.;
                            if this.path_drop != Some((index, before)) {
                                this.path_drop = Some((index, before));
                                cx.notify();
                            }
                        },
                    ))
                    .on_drop(cx.listener(move |this, drag: &FilePathDrag, window, cx| {
                        if this.composing(cx)
                            || drag.target != this.target
                            || drag.generation != this.generation
                            || drag.version != this.edit_version
                        {
                            return;
                        }
                        let before = this
                            .path_drop
                            .take()
                            .filter(|(target, _)| *target == index)
                            .map(|(_, before)| before)
                            .unwrap_or(true);
                        if let Some(next) =
                            reorder_file_path(&mut this.draft.file_paths, drag.index, index, before)
                        {
                            this.changed(cx);
                            this.rebuild_paths(window, cx);
                            window.focus(&this.path_inputs[next].read(cx).focus_handle());
                        }
                    }));
                if let Some((target, before)) =
                    self.path_drop.filter(|(target, _)| *target == index)
                {
                    let _ = target;
                    row = row
                        .when(before, |row| row.border_t_2())
                        .when(!before, |row| row.border_b_2())
                        .border_color(color(&theme.accent));
                }
                let mut actions = div()
                    .flex()
                    .flex_none()
                    .gap(px(style::metric("fileActionGap", 2.)));
                for (id, label, direction) in [
                    ("path-up", "↑", -1isize),
                    ("path-down", "↓", 1isize),
                    ("path-remove", "×", 0isize),
                ] {
                    actions = actions.child(
                        self.button_with_background(
                            (id, index),
                            label,
                            color(&theme.surface),
                            color(&theme.hover),
                        )
                        .size(px(style::metric("fileActionSize", 23.)))
                        .p(px(0.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(color(&theme.text_muted))
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                if this.composing(cx) {
                                    return;
                                }
                                if direction == 0 {
                                    if index < this.draft.file_paths.len() {
                                        this.draft.file_paths.remove(index);
                                        this.changed(cx);
                                        this.rebuild_paths(window, cx);
                                    }
                                } else {
                                    let next = index as isize + direction;
                                    if next >= 0 && (next as usize) < this.draft.file_paths.len() {
                                        this.draft.file_paths.swap(index, next as usize);
                                        this.changed(cx);
                                        this.rebuild_paths(window, cx);
                                    }
                                }
                            },
                        )),
                    );
                }
                rows = rows.child(
                    row.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(style::metric("contentFieldGap", 7.)))
                            .child(
                                self.button_with_background(
                                    ("path-drag", index),
                                    "≡",
                                    color(&theme.surface),
                                    color(&theme.hover),
                                )
                                .size(px(style::metric("fileActionSize", 23.)))
                                .p(px(0.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor(gpui::CursorStyle::OpenHand)
                                .on_drag(
                                    drag,
                                    |drag: &FilePathDrag, position, _, cx| {
                                        let mut drag = drag.clone();
                                        drag.position = position;
                                        cx.new(|_| drag)
                                    },
                                ),
                            )
                            .child(self.content_icon("file", 15.))
                            .child(
                                rsx! {
                                    <div flex_1 min_w={px(0.)} text_ellipsis
                                        font_weight={FontWeight::MEDIUM}>
                                        {name}
                                    </div>
                                },
                            )
                            .child(actions),
                    )
                    .child(
                        rsx! {
                            <div min_w={px(0.)} h={px(style::metric("filePathHeight", 29.))}
                                rounded={px(style::metric("contentControlRadius", 5.))}
                                bg={color(&theme.secondary)} overflow_hidden>
                                {input}
                            </div>
                        },
                    ),
                );
            }
            content = content.child(rows);
        }
        content
            .child(self.content_note(tr(
                "修改或移除路径只影响本条记录，不会移动或删除文件。",
                "Changing paths affects this record; it does not move or delete files.",
            )))
            .into_any_element()
    }
}
