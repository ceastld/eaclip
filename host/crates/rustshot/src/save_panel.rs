//! 截图、贴图与图片编辑共用保存窗口；编码在后台进行，取消不写配置。
use crate::{
    capture::Image,
    export,
    save_options::{self, PngCompression, SaveConfig, SaveFormat, SaveMoment, DATE_FORMATS},
    save_store::SaveStore,
    settings_widgets::{self as widgets, ButtonKind},
    text_field::{TextField, TextFieldEvent},
    toolbar_icons::{self, Icon},
    Result,
};
use gpui::{
    div, img, point, prelude::*, px, rgb, size, AnyElement, App, AppContext, Bounds, Context, Div,
    Entity, EventEmitter, FocusHandle, FontWeight, KeyDownEvent, MouseButton, ObjectFit, Render,
    RenderImage, ScrollHandle, Stateful, Subscription, Window, WindowBounds, WindowHandle,
    WindowOptions,
};
use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc, sync::Arc};

pub(crate) enum SaveOutcome {
    Cancelled,
    Saved {
        path: PathBuf,
        warnings: Vec<String>,
    },
}
type Completion = Box<dyn FnOnce(SaveOutcome, &mut App)>;
#[derive(Clone)]
enum Control {
    Format(SaveFormat),
    Compression(PngCompression),
    Quality(i16),
    Date(usize),
    Token(&'static str),
    ToggleRecent,
    ToggleOptions,
    Recent(PathBuf),
    Browse,
    Remember,
    Save,
    Cancel,
    Overwrite,
    KeepBoth,
    CancelOverwrite,
}
pub(crate) struct SavePanel {
    image: Arc<Image>,
    preview: Option<Arc<RenderImage>>,
    protected_path: Option<PathBuf>,
    moment: SaveMoment,
    pub(crate) draft: SaveConfig,
    pub(crate) filename: Entity<TextField>,
    pub(crate) directory: Entity<TextField>,
    pub(crate) template: Entity<TextField>,
    pub(crate) quality: Entity<QualitySlider>,
    default_directory: PathBuf,
    recent: Vec<PathBuf>,
    show_recent: bool,
    show_options: bool,
    scroll: ScrollHandle,
    pub(crate) remember: bool,
    pub(crate) manual_filename: bool,
    pub(crate) status: String,
    pub(crate) encoding_pending: bool,
    save_when_ready: bool,
    encoding_running: bool,
    encoding_generation: u64,
    pub(crate) encoded: Option<Arc<Vec<u8>>>,
    pub(crate) saving: bool,
    pending_path: Option<PathBuf>,
    completion: Option<Completion>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
    pub(crate) ui_positions: Rc<RefCell<HashMap<String, (f32, f32)>>>,
}
impl SavePanel {
    pub(crate) fn open(
        image: Arc<Image>,
        protected_path: Option<PathBuf>,
        title: &str,
        on_done: impl FnOnce(SaveOutcome, &mut App) + 'static,
        cx: &mut App,
    ) -> Result<WindowHandle<Self>> {
        if image.width == 0
            || image.height == 0
            || image.bgra.len() != image.width as usize * image.height as usize * 4
        {
            return Err(tr!(
                "保存图像尺寸或像素无效",
                "The image size or pixels to save are invalid"
            )
            .into());
        }
        let title = title.to_owned();
        let dimensions = cx
            .primary_display()
            .map_or(size(px(560.), px(410.)), |display| {
                let bounds = display.bounds();
                size(
                    px(560_f32.min((f32::from(bounds.size.width) - 48.).max(320.))),
                    px(410_f32.min((f32::from(bounds.size.height) - 72.).max(280.))),
                )
            });
        let bounds = Bounds::centered(None, dimensions, cx);
        Ok(cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(320.), px(280.))),
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title(&title);
                crate::gpui_capture::foreground_auxiliary(window);
                let view = cx.new(|cx| {
                    let store = SaveStore::load();
                    let mut draft = store.config;
                    let default_directory = draft.directory.clone();
                    if let Some(directory) = store.recent_directories.first() {
                        draft.directory = directory.clone();
                    }
                    let moment = SaveMoment::now();
                    let stem = draft
                        .suggested_stem_at(image.width, image.height, moment)
                        .unwrap_or_else(|_| tr!("截图", "Screenshot").into());
                    let filename =
                        cx.new(|cx| TextField::new(stem, tr!("文件名", "File name"), cx));
                    let directory = cx.new(|cx| {
                        TextField::new(
                            draft.directory.to_string_lossy().into_owned(),
                            tr!("保存目录", "Save folder"),
                            cx,
                        )
                    });
                    let template = cx.new(|cx| {
                        TextField::new(
                            draft.filename_template.clone(),
                            crate::save_options::default_template(),
                            cx,
                        )
                    });
                    let quality = cx.new(|cx| QualitySlider::new(draft.encoding.jpeg_quality, cx));
                    let group: Vec<_> = [&filename, &directory, &template]
                        .iter()
                        .map(|field| field.downgrade())
                        .collect();
                    for field in [&filename, &directory, &template] {
                        field.update(cx, |v, cx| {
                            v.focus_handle = v.focus_handle.clone().tab_stop(true);
                            v.configure_focus(group.clone(), window, cx);
                        });
                    }
                    quality.update(cx, |v, _| {
                        v.focus = v.focus.clone().tab_stop(true);
                        v.focus_group = group;
                    });
                    let mut subscriptions = Vec::new();
                    for (kind, field) in [
                        ("filename", &filename),
                        ("directory", &directory),
                        ("template", &template),
                    ] {
                        subscriptions.push(cx.subscribe_in(
                            field,
                            window,
                            move |v: &mut Self, _, event, window, cx| match event {
                                TextFieldEvent::Submit => v.begin_save(window, cx),
                                TextFieldEvent::Changed => {
                                    if kind == "filename" {
                                        v.manual_filename = true;
                                    }
                                    v.read_fields(cx);
                                    v.show_recent = false;
                                    v.pending_path = None;
                                    v.status.clear();
                                    if kind == "template" {
                                        v.update_name(cx);
                                    }
                                    cx.notify();
                                }
                            },
                        ));
                    }
                    subscriptions.push(cx.subscribe_in(
                        &quality,
                        window,
                        |v: &mut Self, _, event: &QualityEvent, window, cx| {
                            if v.busy() {
                                return;
                            }
                            v.draft.encoding.jpeg_quality = event.0;
                            v.pending_path = None;
                            if v.draft.encoding.format == SaveFormat::Jpeg {
                                v.request_encoding(window, cx);
                            }
                            cx.notify();
                        },
                    ));
                    let focus = cx.focus_handle();
                    let mut panel = Self {
                        preview: None,
                        image,
                        protected_path,
                        moment,
                        draft,
                        filename,
                        directory,
                        template,
                        quality,
                        default_directory,
                        recent: store.recent_directories,
                        show_recent: false,
                        show_options: false,
                        scroll: ScrollHandle::new(),
                        remember: true,
                        manual_filename: false,
                        status: String::new(),
                        encoding_pending: false,
                        save_when_ready: false,
                        encoding_running: false,
                        encoding_generation: 0,
                        encoded: None,
                        saving: false,
                        pending_path: None,
                        completion: Some(Box::new(on_done)),
                        focus,
                        _subscriptions: subscriptions,
                        ui_positions: Rc::new(RefCell::new(HashMap::new())),
                    };
                    panel.request_encoding(window, cx);
                    panel.prepare_preview(window, cx);
                    panel
                });
                window.focus(&view.read(cx).filename.read(cx).focus_handle);
                let weak = view.downgrade();
                window.on_window_should_close(cx, move |_, cx| {
                    weak.update(cx, |v, cx| {
                        if v.saving {
                            return false;
                        }
                        v.complete(SaveOutcome::Cancelled, cx);
                        true
                    })
                    .unwrap_or(true)
                });
                view
            },
        )?)
    }
    fn read_fields(&mut self, cx: &App) {
        self.draft.directory = PathBuf::from(self.directory.read(cx).text());
        self.draft.filename_template = self.template.read(cx).text().to_owned();
    }
    fn prepare_preview(&self, window: &mut Window, cx: &mut Context<Self>) {
        let image = self.image.clone();
        let task = cx
            .background_executor()
            .spawn(async move { thumbnail(&image) });
        cx.spawn_in(window, async move |view, cx| {
            let preview = task.await;
            let _ = view.update(cx, |v, cx| {
                v.preview = Some(preview);
                cx.notify();
            });
        })
        .detach();
    }
    fn update_name(&mut self, cx: &mut Context<Self>) {
        if self.manual_filename {
            return;
        }
        match self
            .draft
            .suggested_stem_at(self.image.width, self.image.height, self.moment)
        {
            Ok(name) => self.filename.update(cx, |v, cx| v.set_text(name, cx)),
            Err(error) => self.status = error.to_string(),
        }
    }
    /// 同时最多一个整图编码任务，滑块变动只保留最新需求，避免后台堆积整图缓存。
    fn request_encoding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.encoding_generation = self.encoding_generation.wrapping_add(1);
        self.encoding_pending = true;
        self.encoded = None;
        self.pending_path = None;
        self.status.clear();
        if !self.encoding_running {
            self.start_encoding(window, cx);
        }
        cx.notify();
    }
    fn start_encoding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.encoding_running = true;
        let generation = self.encoding_generation;
        let encoding = self.draft.encoding;
        let image = self.image.clone();
        let task = cx.background_executor().spawn(async move {
            export::encode_image(&image, encoding)
                .map(Arc::new)
                .map_err(|e| e.to_string())
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            let _ = view.update_in(cx, |v, window, cx| {
                v.encoding_running = false;
                if generation != v.encoding_generation {
                    v.start_encoding(window, cx);
                    return;
                }
                v.encoding_pending = false;
                let submit = std::mem::take(&mut v.save_when_ready);
                if submit {
                    v.set_inputs_enabled(true, cx);
                }
                match result {
                    Ok(bytes) => {
                        v.encoded = Some(bytes);
                        if submit && v.completion.is_some() {
                            v.begin_save(window, cx);
                        }
                    }
                    Err(error) => v.status = trf!("编码失败：{error}", "Encoding failed: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn composing(&self, cx: &App) -> bool {
        [&self.filename, &self.directory, &self.template]
            .iter()
            .any(|field| field.read(cx).is_composing())
    }
    fn final_path(&mut self, cx: &App) -> Result<PathBuf> {
        self.read_fields(cx);
        self.draft.validate()?;
        let name =
            save_options::file_name(self.filename.read(cx).text(), self.draft.encoding.format)?;
        let path = self.draft.directory.join(name);
        if self
            .protected_path
            .as_ref()
            .is_some_and(|original| export::is_same_path(original, &path))
        {
            return Err(tr!(
                "请使用新的文件名，保留原始图片",
                "Use a new file name to keep the original image"
            )
            .into());
        }
        Ok(path)
    }
    fn busy(&self) -> bool {
        self.saving || self.save_when_ready
    }
    #[cfg(test)]
    pub(crate) fn submit_during_encoding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request_encoding(window, cx);
        self.begin_save(window, cx);
        self.begin_save(window, cx);
        assert!(self.save_when_ready && !self.saving);
    }
    fn begin_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() || self.pending_path.is_some() || self.composing(cx) {
            return;
        }
        self.show_recent = false;
        match self.final_path(cx) {
            // 大图仍在预编码时只需确认一次。锁定当前输入，完成后重新走重名和原图检查。
            Ok(_) if self.encoding_pending => {
                self.save_when_ready = true;
                self.status.clear();
                self.set_inputs_enabled(false, cx);
                window.focus(&self.focus);
            }
            Ok(_) if self.encoded.is_none() => {
                self.status = tr!(
                    "编码失败，请更换图片格式。",
                    "Encoding failed. Choose another format."
                )
                .into();
            }
            Ok(path) if path.exists() => {
                self.status.clear();
                self.pending_path = Some(path);
            }
            Ok(path) => self.write(path, false, window, cx),
            Err(error) => self.status = error.to_string(),
        }
        cx.notify();
    }
    fn write(
        &mut self,
        path: PathBuf,
        overwrite: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bytes) = self.encoded.clone() else {
            return;
        };
        if self
            .protected_path
            .as_ref()
            .is_some_and(|original| export::is_same_path(original, &path))
        {
            self.status = tr!(
                "请使用新的文件名，保留原始图片",
                "Use a new file name to keep the original image"
            )
            .into();
            cx.notify();
            return;
        }
        self.saving = true;
        self.pending_path = None;
        self.status = tr!("正在保存…", "Saving…").into();
        self.set_inputs_enabled(false, cx);
        let directory = self.draft.directory.clone();
        let remember = self.remember.then(|| self.draft.clone());
        let write_path = path.clone();
        // 图像和编码结果均活到写盘完成；关闭窗口不能提前发出取消。
        let image = self.image.clone();
        let task = cx.background_executor().spawn(async move {
            let _image = image;
            std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
            export::save_encoded(&bytes, &write_path, overwrite).map_err(|e| e.to_string())?;
            let warnings = SaveStore::record_success(&directory, remember)
                .err()
                .map(|e| {
                    trf!(
                        "图片已保存，但默认设置/最近目录未更新：{e}",
                        "Image saved, but the defaults/recent folders weren't updated: {e}"
                    )
                })
                .into_iter()
                .collect();
            Ok::<Vec<String>, String>(warnings)
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            let _ = view.update_in(cx, |v, window, cx| {
                v.saving = false;
                match result {
                    Ok(warnings) => {
                        v.complete(SaveOutcome::Saved { path, warnings }, cx);
                        window.remove_window();
                    }
                    Err(error) => {
                        v.set_inputs_enabled(true, cx);
                        v.status = trf!("保存失败：{error}", "Save failed: {error}");
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }
    fn set_inputs_enabled(&self, enabled: bool, cx: &mut Context<Self>) {
        for field in [&self.filename, &self.directory, &self.template] {
            field.update(cx, |v, cx| v.set_enabled(enabled, cx));
        }
        self.quality.update(cx, |v, cx| {
            v.enabled = enabled;
            cx.notify();
        });
    }
    fn complete(&mut self, outcome: SaveOutcome, cx: &mut Context<Self>) {
        if let Some(done) = self.completion.take() {
            cx.defer(move |cx| done(outcome, cx));
        }
    }
    fn control(&mut self, action: Control, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || (self.save_when_ready && !matches!(action, Control::Cancel)) {
            return;
        }
        if self.composing(cx) && !matches!(action, Control::Cancel | Control::CancelOverwrite) {
            self.status = tr!(
                "请先确认或取消输入法候选，再继续操作。",
                "Confirm or cancel the IME candidate first."
            )
            .into();
            cx.notify();
            return;
        }
        match action {
            Control::Save => self.begin_save(window, cx),
            Control::Cancel => {
                self.complete(SaveOutcome::Cancelled, cx);
                window.remove_window();
            }
            Control::Overwrite => {
                if let Some(path) = self.pending_path.take() {
                    self.write(path, true, window, cx);
                }
            }
            Control::KeepBoth => {
                if let Some(path) = self.pending_path.take() {
                    match unused_name(&path) {
                        Ok(path) => self.write(path, false, window, cx),
                        Err(error) => self.status = error.to_string(),
                    }
                }
            }
            Control::CancelOverwrite => {
                self.pending_path = None;
                self.status.clear();
                window.focus(&self.filename.read(cx).focus_handle);
            }
            Control::Remember => self.remember = !self.remember,
            Control::ToggleOptions => {
                self.show_options = !self.show_options;
                self.show_recent = false;
                if self.show_options {
                    self.scroll.scroll_to_bottom();
                } else {
                    window.focus(&self.filename.read(cx).focus_handle);
                    self.scroll.set_offset(point(px(0.), px(0.)));
                }
            }
            Control::ToggleRecent => {
                self.show_recent = !self.show_recent;
                if self.show_recent {
                    self.scroll.scroll_to_top_of_item(2);
                }
            }
            Control::Browse => {
                self.show_recent = false;
                self.browse(window, cx);
            }
            Control::Recent(path) => {
                self.show_recent = false;
                self.draft.directory = path.clone();
                self.directory.update(cx, |v, cx| {
                    v.set_text(path.to_string_lossy().into_owned(), cx)
                });
                self.pending_path = None;
                self.status.clear();
                window.focus(&self.filename.read(cx).focus_handle);
                self.scroll.set_offset(point(px(0.), px(0.)));
            }
            Control::Format(format) => {
                if self.draft.encoding.format != format {
                    self.draft.encoding.format = format;
                    self.request_encoding(window, cx);
                }
            }
            Control::Compression(compression) => {
                if self.draft.encoding.png_compression != compression {
                    self.draft.encoding.png_compression = compression;
                    self.request_encoding(window, cx);
                }
            }
            Control::Quality(delta) => {
                let value = (self.draft.encoding.jpeg_quality as i16 + delta).clamp(1, 100) as u8;
                self.quality.update(cx, |v, cx| v.change(value, cx));
            }
            Control::Date(index) => {
                self.draft.date_format = DATE_FORMATS[index].into();
                self.pending_path = None;
                self.status.clear();
                self.update_name(cx);
            }
            Control::Token(token) => self
                .template
                .update(cx, |v, cx| v.insert(token, window, cx)),
        }
        cx.notify();
    }
    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr!("选择保存目录", "Choose a save folder").into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            let chosen = receiver.await;
            let _ = view.update(cx, |v, cx| {
                match chosen {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            v.draft.directory = path.clone();
                            v.directory.update(cx, |v, cx| {
                                v.set_text(path.to_string_lossy().into_owned(), cx)
                            });
                            v.pending_path = None;
                            v.status.clear();
                        }
                    }
                    Ok(Err(error)) => v.status = error.to_string(),
                    Err(error) => v.status = error.to_string(),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(crate) fn probe(&self, id: impl Into<String>) -> AnyElement {
        probe(self.ui_positions.clone(), id.into())
    }

    fn bind(
        &self,
        control: Stateful<Div>,
        id: impl Into<String>,
        action: Control,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let control = control.relative().child(self.probe(id));
        if self.saving || (self.save_when_ready && !matches!(action, Control::Cancel)) {
            return control.opacity(0.55).cursor_default().into_any_element();
        }
        let palette = widgets::palette(cx);
        let key_action = action.clone();
        control
            .focusable()
            .tab_index(0)
            .focus(move |s| s.border_1().border_color(rgb(palette.accent_hover)))
            .on_key_down(cx.listener(move |v, event: &KeyDownEvent, w, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space")
                    && !event.keystroke.modifiers.modified()
                {
                    if !event.is_held {
                        v.control(key_action.clone(), w, cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .on_click(cx.listener(move |v, _, w, cx| v.control(action.clone(), w, cx)))
            .into_any_element()
    }

    fn button(
        &self,
        id: &'static str,
        label: &'static str,
        action: Control,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let primary = matches!(action, Control::Save | Control::KeepBoth);
        let kind = if primary {
            ButtonKind::Primary
        } else {
            ButtonKind::Secondary
        };
        let button = widgets::button(id, label, kind, widgets::palette(cx), widgets::surface(cx))
            .h(px(34.))
            .when(primary, |s| s.min_w(px(90.)));
        self.bind(button, id, action, cx)
    }

    fn summary(&self, cx: &App) -> Div {
        let p = widgets::palette(cx);
        let surface = widgets::surface(cx);
        let mut preview = div()
            .w(px(86.))
            .h(px(58.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .overflow_hidden()
            .border_1()
            .border_color(rgb(surface.line))
            .bg(rgb(surface.track));
        preview = match &self.preview {
            Some(image) => preview.child(
                img(image.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            ),
            None => preview.child(toolbar_icons::action(Icon::Image, p.muted).size(px(22.))),
        };
        let name =
            save_options::file_name(self.filename.read(cx).text(), self.draft.encoding.format)
                .unwrap_or_else(|_| tr!("请检查文件名", "Check the file name").into());
        let bytes = match &self.encoded {
            Some(bytes) => byte_label(bytes.len()),
            None if self.encoding_pending => tr!("正在计算大小…", "Calculating size…").into(),
            None => tr!("编码失败", "Encoding failed").into(),
        };
        div()
            .flex()
            .items_center()
            .gap_3()
            .flex_shrink_0()
            .pb_4()
            .border_b_1()
            .border_color(rgb(surface.line))
            .child(preview)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .id("save-final-name")
                            .truncate()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .tooltip(widgets::hint(name.clone()))
                            .child(name),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.muted))
                            .child(format!(
                                "{} × {} px   ·   {bytes}",
                                self.image.width, self.image.height
                            )),
                    ),
            )
    }

    fn field(&self, id: &'static str, field: &Entity<TextField>) -> Div {
        div()
            .relative()
            .min_w(px(0.))
            .flex_1()
            .child(field.clone())
            .child(self.probe(id))
    }

    fn destination(&self, cx: &mut Context<Self>) -> Div {
        let p = widgets::palette(cx);
        let surface = widgets::surface(cx);
        let history = widgets::icon_button(
            "save-recent",
            if self.show_recent {
                Icon::ChevronUp
            } else {
                Icon::History
            },
            !self.busy(),
            p,
        )
        .size(px(34.))
        .border_1()
        .border_color(rgb(surface.line))
        .tooltip(widgets::hint(tr!(
            "默认文件夹和最近保存位置",
            "Default and recent folders"
        )));
        let mut folder = div().flex().flex_col().gap_2().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    self.field("save-directory", &self.directory)
                        .id("save-folder-path")
                        .tooltip(widgets::hint(self.directory.read(cx).text().to_owned())),
                )
                .child(self.bind(history, "save-recent", Control::ToggleRecent, cx))
                .child(self.button("save-browse", tr!("浏览…", "Browse…"), Control::Browse, cx)),
        );
        if self.show_recent {
            let mut items = div()
                .id("save-folders")
                .max_h(px(162.))
                .overflow_y_scroll()
                .p_1()
                .rounded_md()
                .border_1()
                .border_color(rgb(surface.line))
                .bg(rgb(surface.card));
            let folders = std::iter::once(&self.default_directory).chain(
                self.recent
                    .iter()
                    .filter(|path| **path != self.default_directory),
            );
            for (index, path) in folders.enumerate() {
                let text = path.to_string_lossy().into_owned();
                let name = path
                    .file_name()
                    .map_or_else(|| text.clone(), |name| name.to_string_lossy().into_owned());
                let selected = path == &self.draft.directory;
                let item = div()
                    .id(("save-folder", index))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .h(px(30.))
                    .rounded_md()
                    .cursor_pointer()
                    .text_size(px(12.))
                    .tooltip(widgets::hint(text))
                    .when(selected, |s| s.bg(rgb(p.selected)))
                    .hover(move |s| s.bg(rgb(p.hover)))
                    .child(
                        toolbar_icons::action(
                            if index == 0 {
                                Icon::Folder
                            } else {
                                Icon::History
                            },
                            p.muted,
                        )
                        .size(px(15.)),
                    )
                    .when(index == 0, |s| {
                        s.child(
                            div()
                                .flex_shrink_0()
                                .text_color(rgb(p.accent))
                                .child(tr!("默认", "Default")),
                        )
                    })
                    .child(
                        div()
                            .min_w(px(0.))
                            .max_w(gpui::relative(0.55))
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(name),
                    )
                    .child(
                        div()
                            .min_w(px(0.))
                            .flex_1()
                            .truncate()
                            .text_color(rgb(p.muted))
                            .child(
                                path.parent()
                                    .map(|parent| parent.to_string_lossy().into_owned())
                                    .unwrap_or_default(),
                            ),
                    )
                    .when(selected, |s| {
                        s.child(toolbar_icons::action(Icon::Check, p.accent).size(px(15.)))
                    });
                items = items.child(self.bind(
                    item,
                    format!("save-folder-{index}"),
                    Control::Recent(path.clone()),
                    cx,
                ));
            }
            folder = folder.child(items);
        }
        folder
    }

    fn formats(&self, cx: &mut Context<Self>) -> Div {
        let p = widgets::palette(cx);
        let surface = widgets::surface(cx);
        let encoding = self.draft.encoding;
        let mut formats = widgets::segmented(surface);
        for (id, format) in [
            ("save-format-png", SaveFormat::Png),
            ("save-format-jpeg", SaveFormat::Jpeg),
            ("save-format-webp", SaveFormat::Webp),
            ("save-format-bmp", SaveFormat::Bmp),
        ] {
            let item = widgets::segment(id, format.label(), encoding.format == format, p, surface)
                .px(px(10.))
                .when(encoding.format == format, |s| s.text_color(rgb(p.accent)));
            formats = formats.child(self.bind(item, id, Control::Format(format), cx));
        }
        let hint = match encoding.format {
            SaveFormat::Png | SaveFormat::Webp => {
                tr!("无损，保留透明背景", "Lossless with transparency").into()
            }
            SaveFormat::Jpeg => trf!(
                "质量 {}%，透明区域变白",
                "Quality {}%, white background",
                encoding.jpeg_quality
            ),
            SaveFormat::Bmp => tr!("不压缩，透明区域变白", "Uncompressed, white background").into(),
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(formats)
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(p.muted))
                    .child(hint),
            )
    }

    fn options(&self, narrow: bool, cx: &mut Context<Self>) -> Div {
        let p = widgets::palette(cx);
        let surface = widgets::surface(cx);
        let encoding = self.draft.encoding;
        let title = match encoding.format {
            SaveFormat::Png => tr!("PNG 压缩与自动命名", "PNG compression and naming"),
            SaveFormat::Jpeg => tr!("JPEG 质量与自动命名", "JPEG quality and naming"),
            _ => tr!("自动命名", "Automatic naming"),
        };
        let toggle = div()
            .id("save-options")
            .h(px(32.))
            .rounded_md()
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .text_size(px(13.))
            .text_color(rgb(p.muted))
            .hover(move |s| s.bg(rgb(p.hover)).text_color(rgb(p.foreground)))
            .child(toolbar_icons::action(Icon::Sliders, p.muted).size(px(16.)))
            .child(title)
            .child(div().flex_1())
            .child(
                toolbar_icons::action(
                    if self.show_options {
                        Icon::ChevronUp
                    } else {
                        Icon::Chevron
                    },
                    p.muted,
                )
                .size(px(16.)),
            );
        let mut section = div()
            .flex()
            .flex_col()
            .gap_3()
            .flex_shrink_0()
            .pt_2()
            .border_t_1()
            .border_color(rgb(surface.line))
            .child(self.bind(toggle, "save-options", Control::ToggleOptions, cx));
        if !self.show_options {
            return section;
        }
        if encoding.format == SaveFormat::Jpeg {
            let quality = div()
                .flex()
                .items_center()
                .gap_2()
                .child(self.button("save-quality-minus", "−", Control::Quality(-1), cx))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .child(self.quality.clone())
                        .child(self.probe("save-quality-slider")),
                )
                .child(self.button("save-quality-plus", "+", Control::Quality(1), cx))
                .child(
                    div()
                        .w(px(40.))
                        .text_right()
                        .child(format!("{}%", encoding.jpeg_quality)),
                );
            section = section.child(form_row(tr!("图片质量", "Quality"), quality, narrow));
        } else if encoding.format == SaveFormat::Png {
            let mut levels = widgets::segmented(surface);
            for (id, label, value) in [
                (
                    "save-compression-fast",
                    tr!("速度优先", "Fast"),
                    PngCompression::Fast,
                ),
                (
                    "save-compression-balanced",
                    tr!("均衡", "Balanced"),
                    PngCompression::Balanced,
                ),
                (
                    "save-compression-small",
                    tr!("体积优先", "Smaller file"),
                    PngCompression::Small,
                ),
            ] {
                let item =
                    widgets::segment(id, label, encoding.png_compression == value, p, surface);
                levels = levels.child(self.bind(item, id, Control::Compression(value), cx));
            }
            section = section.child(form_row(
                tr!("无损压缩", "Compression"),
                div().flex().child(levels),
                narrow,
            ));
        }
        let mut tokens = div().flex().flex_wrap().items_center().gap_2().child(
            div()
                .text_size(px(12.))
                .text_color(rgb(p.muted))
                .child(tr!("插入", "Insert")),
        );
        for (id, token, label) in [
            ("save-token-date", "{date}", tr!("日期", "Date")),
            ("save-token-time", "{time}", tr!("时间", "Time")),
            ("save-token-width", "{width}", tr!("宽度", "Width")),
            ("save-token-height", "{height}", tr!("高度", "Height")),
        ] {
            let chip = widgets::chip(id, label, false, p, surface).tooltip(widgets::hint(token));
            tokens = tokens.child(self.bind(chip, id, Control::Token(token), cx));
        }
        let naming = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.field("save-template", &self.template).flex_none())
            .child(tokens)
            .when(self.manual_filename, |s| {
                s.child(widgets::note(
                    tr!(
                        "本次保留手动输入的文件名。",
                        "Your typed name is kept for this save."
                    ),
                    p,
                ))
            });
        let mut dates = div().flex().flex_wrap().gap_2();
        for (index, date) in DATE_FORMATS.iter().enumerate() {
            let item = widgets::chip(
                ("save-date", index),
                *date,
                self.draft.date_format == *date,
                p,
                surface,
            );
            dates = dates.child(self.bind(
                item,
                format!("save-date-{index}"),
                Control::Date(index),
                cx,
            ));
        }
        section
            .child(form_row(tr!("命名模板", "Template"), naming, narrow))
            .child(form_row(tr!("日期格式", "Date format"), dates, narrow))
    }
    fn footer(&self, cx: &mut Context<Self>) -> Div {
        let p = widgets::palette(cx);
        let surface = widgets::surface(cx);
        let mut footer = div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_2()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(rgb(surface.line))
            .bg(rgb(surface.card));
        if let Some(path) = &self.pending_path {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let actions = div()
                .flex()
                .flex_wrap()
                .gap_2()
                .justify_end()
                .child(self.button(
                    "save-overwrite-cancel",
                    tr!("返回修改", "Go back"),
                    Control::CancelOverwrite,
                    cx,
                ))
                .child(self.button(
                    "save-overwrite",
                    tr!("覆盖原文件", "Replace"),
                    Control::Overwrite,
                    cx,
                ))
                .child(self.button(
                    "save-keep-both",
                    tr!("保留两份", "Keep both"),
                    Control::KeepBoth,
                    cx,
                ));
            return footer
                .child(div().truncate().child(trf!(
                    "已存在同名文件「{name}」",
                    "A file named “{name}” already exists."
                )))
                .child(actions);
        }
        if !self.saving && !self.status.is_empty() {
            footer = footer.child(
                div()
                    .id("save-message")
                    .text_size(px(12.))
                    .text_color(rgb(p.danger))
                    .line_clamp(3)
                    .tooltip(widgets::hint(self.status.clone()))
                    .child(self.status.clone()),
            );
        }
        let remember = div().id("save-remember").h(px(32.)).flex().items_center().gap_2().cursor_pointer().rounded_md()
            .text_size(px(13.)).hover(move |s| s.text_color(rgb(p.accent)))
            .tooltip(widgets::hint(tr!("将文件夹、格式和命名规则用于以后的快速保存，手动输入的文件名仅用于本次。", "Use this folder, format and naming rule for future quick saves. A typed name applies only once.")))
            .child(div().size(px(16.)).rounded(px(4.)).border_1()
                .border_color(rgb(if self.remember { p.accent } else { p.muted }))
                .when(self.remember, |s| s.bg(rgb(p.accent)).child(toolbar_icons::action(Icon::Check, p.on_accent).size(px(14.)))))
            .child(tr!("设为快速保存默认值", "Use as quick save defaults"));
        let save = if self.busy() {
            tr!("正在保存…", "Saving…")
        } else {
            tr!("保存", "Save")
        };
        footer.child(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .justify_between()
                .gap_2()
                .child(self.bind(remember, "save-remember", Control::Remember, cx))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .ml_auto()
                        .child(self.button(
                            "save-cancel",
                            tr!("取消", "Cancel"),
                            Control::Cancel,
                            cx,
                        ))
                        .child(self.button("save-submit", save, Control::Save, cx)),
                ),
        )
    }
}
impl Render for SavePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::theme::sync_window(window, cx);
        let palette = widgets::palette(cx);
        let surface = widgets::surface(cx);
        let narrow = window.viewport_size().width < px(448.);
        self.ui_positions.borrow_mut().clear();
        let body = div()
            .id("save-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p_4()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.summary(cx))
            .child(form_row(
                tr!("文件名", "File name"),
                self.field("save-name", &self.filename),
                narrow,
            ))
            .child(form_row(
                tr!("保存到", "Save to"),
                self.destination(cx),
                narrow,
            ))
            .child(form_row(
                tr!("图片格式", "Format"),
                self.formats(cx),
                narrow,
            ))
            .child(self.options(narrow, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(surface.page))
            .text_color(rgb(palette.foreground))
            .font_family("Microsoft YaHei UI")
            .text_size(px(14.))
            .track_focus(&self.focus)
            .tab_group()
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, w, cx| {
                if v.saving {
                    cx.stop_propagation();
                    return;
                }
                if v.composing(cx) {
                    return;
                }
                let m = e.keystroke.modifiers;
                match e.keystroke.key.as_str() {
                    "escape" if !m.modified() => {
                        if !e.is_held {
                            let action = if v.pending_path.is_some() {
                                Control::CancelOverwrite
                            } else if v.show_recent {
                                Control::ToggleRecent
                            } else {
                                Control::Cancel
                            };
                            v.control(action, w, cx);
                        }
                    }
                    "tab" if !m.control && !m.alt && !m.platform && !v.busy() => {
                        if m.shift {
                            w.focus_prev();
                        } else {
                            w.focus_next();
                        }
                    }
                    "s" if m.control && !m.alt && !m.shift && !m.platform => v.begin_save(w, cx),
                    "enter" if !m.modified() && !e.is_held => v.begin_save(w, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(body)
            .child(self.footer(cx))
            .into_any_element()
    }
}

fn form_row(label: &'static str, body: Div, narrow: bool) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .when(narrow, |s| s.flex_col().gap_1())
        .when(!narrow, |s| s.gap_2())
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(13.))
                .child(label)
                .when(!narrow, |s| s.w(px(86.)).pt(px(8.))),
        )
        .child(
            body.min_w(px(0.))
                .when(!narrow, |s| s.flex_1())
                .when(narrow, |s| s.flex_none().w_full()),
        )
}
pub(crate) fn probe(positions: Rc<RefCell<HashMap<String, (f32, f32)>>>, id: String) -> AnyElement {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, _, _| {
            positions.borrow_mut().insert(
                id.clone(),
                (
                    f32::from(bounds.origin.x) + f32::from(bounds.size.width) / 2.,
                    f32::from(bounds.origin.y) + f32::from(bounds.size.height) / 2.,
                ),
            );
        },
    )
    .absolute()
    .left(px(0.))
    .top(px(0.))
    .size_full()
    .into_any_element()
}
fn byte_label(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.2} MiB", bytes as f64 / (1024. * 1024.))
    } else {
        format!("{:.1} KiB", bytes as f64 / 1024.)
    }
}
fn unused_name(path: &std::path::Path) -> Result<PathBuf> {
    let stem = path
        .file_stem()
        .ok_or(tr!("文件名无效", "Invalid file name"))?
        .to_string_lossy();
    let extension = path
        .extension()
        .ok_or(tr!("文件扩展名无效", "Invalid file extension"))?
        .to_string_lossy();
    for index in 2..=10_000 {
        let candidate = path.with_file_name(format!("{stem} ({index}).{extension}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(tr!(
        "同名文件太多，请更改文件名",
        "Too many files with this name; change the file name"
    )
    .into())
}
fn thumbnail(image: &Image) -> Arc<RenderImage> {
    // 缩略图显示为 86 × 58 DIP，保留三倍分辨率供高 DPI 屏使用。
    let scale = (258. / image.width as f64)
        .min(174. / image.height as f64)
        .min(1.);
    let width = (image.width as f64 * scale).round().max(1.) as u32;
    let height = (image.height as f64 * scale).round().max(1.) as u32;
    let mut bytes = vec![0; width as usize * height as usize * 4];
    for y in 0..height {
        for x in 0..width {
            let sx = ((x as f64 + 0.5) * image.width as f64 / width as f64 - 0.5)
                .clamp(0., image.width as f64 - 1.);
            let sy = ((y as f64 + 0.5) * image.height as f64 / height as f64 - 0.5)
                .clamp(0., image.height as f64 - 1.);
            let (x0, y0) = (sx.floor() as u32, sy.floor() as u32);
            let (x1, y1) = (
                (x0 + 1).min(image.width - 1),
                (y0 + 1).min(image.height - 1),
            );
            let (fx, fy) = ((sx - x0 as f64) as f32, (sy - y0 as f64) as f32);
            for c in 0..4 {
                let pixel = |x, y| image.bgra[((y * image.width + x) * 4) as usize + c] as f32;
                bytes[((y * width + x) * 4) as usize + c] =
                    ((pixel(x0, y0) * (1. - fx) + pixel(x1, y0) * fx) * (1. - fy)
                        + (pixel(x0, y1) * (1. - fx) + pixel(x1, y1) * fx) * fy)
                        .round() as u8;
            }
        }
    }
    let buffer = image::RgbaImage::from_raw(width, height, bytes).expect("bounded thumbnail");
    Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))
}
pub(crate) struct QualityEvent(pub u8);
pub(crate) struct QualitySlider {
    value: u8,
    focus: FocusHandle,
    dragging: bool,
    pub(crate) enabled: bool,
    pub(crate) focus_group: Vec<gpui::WeakEntity<TextField>>,
    bounds: Rc<RefCell<Option<Bounds<gpui::Pixels>>>>,
}
impl EventEmitter<QualityEvent> for QualitySlider {}
impl QualitySlider {
    pub(crate) fn new(value: u8, cx: &mut Context<Self>) -> Self {
        Self {
            value,
            focus: cx.focus_handle(),
            dragging: false,
            enabled: true,
            focus_group: Vec::new(),
            bounds: Rc::new(RefCell::new(None)),
        }
    }
    pub(crate) fn set_value(&mut self, value: u8, cx: &mut Context<Self>) {
        self.value = value.clamp(1, 100);
        cx.notify();
    }
    pub(crate) fn change(&mut self, value: u8, cx: &mut Context<Self>) {
        if self.enabled && self.value != value {
            self.value = value.clamp(1, 100);
            cx.emit(QualityEvent(self.value));
            cx.notify();
        }
    }
    fn at(&mut self, position: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        let bounds = *self.bounds.borrow();
        if let Some(bounds) = bounds {
            let fraction =
                f32::from(position.x - bounds.left()) / f32::from(bounds.size.width).max(1.);
            self.change((1. + fraction.clamp(0., 1.) * 99.).round() as u8, cx);
        }
    }
}
impl Render for QualitySlider {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = crate::theme::palette(cx);
        let bounds = self.bounds.clone();
        let fraction = (self.value - 1) as f32 / 99.;
        div()
            .w_full()
            .h(px(32.))
            .cursor_pointer()
            .track_focus(&self.focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, e: &gpui::MouseDownEvent, w, cx| {
                    if v.enabled
                        && !v
                            .focus_group
                            .iter()
                            .filter_map(|field| field.upgrade())
                            .any(|field| field.read(cx).is_composing())
                    {
                        w.focus(&v.focus);
                        v.dragging = true;
                        v.at(e.position, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|v, e: &gpui::MouseMoveEvent, _, cx| {
                if v.dragging {
                    v.at(e.position, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, _, _| v.dragging = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|v, _, _, _| v.dragging = false),
            )
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, _, cx| {
                let value = match e.keystroke.key.as_str() {
                    "left" | "down" => v.value.saturating_sub(1).max(1),
                    "right" | "up" => v.value.saturating_add(1).min(100),
                    "home" => 1,
                    "end" => 100,
                    _ => return,
                };
                v.change(value, cx);
                cx.stop_propagation();
            }))
            .child(
                gpui::canvas(
                    |_, _, _| (),
                    move |rect, _, w, _| {
                        *bounds.borrow_mut() = Some(rect);
                        let track = Bounds::new(
                            point(rect.left(), rect.top() + rect.size.height / 2. - px(2.)),
                            size(rect.size.width, px(4.)),
                        );
                        w.paint_quad(gpui::fill(track, rgb(palette.border)));
                        w.paint_quad(gpui::fill(
                            Bounds::new(
                                track.origin,
                                size(track.size.width * fraction, track.size.height),
                            ),
                            rgb(palette.accent),
                        ));
                        let x = (rect.size.width - px(8.)) * fraction;
                        w.paint_quad(gpui::fill(
                            Bounds::new(
                                point(rect.left() + x, rect.top() + rect.size.height / 2. - px(6.)),
                                size(px(8.), px(12.)),
                            ),
                            rgb(palette.accent),
                        ));
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }
}
